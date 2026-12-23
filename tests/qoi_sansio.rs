//! QOI on zencodec's sans-I/O contract: the incremental decoder against
//! the one-shot decoder at every chunk size, `push_decoder` parity, the
//! streaming `RowEncoder` (including `push_rows_in_place` BGRA) against
//! the one-shot encoder byte for byte, truncation, limits, and a zero-copy
//! decode-to-encode transcode with bounded output via `EncoderSink` and
//! `StillStreamPump`.

#![cfg(all(feature = "qoi", feature = "std"))]

#[path = "support/pixels.rs"]
mod pixel_fixtures;

use std::borrow::Cow;

use zenbitmaps::{QoiDecoderConfig, QoiEncoderConfig};
use zencodec::decode::{
    Decode, DecodeJob, DecoderConfig, Event, IncrementalDecode, Input, StepError,
};
use zencodec::encode::{
    EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, InputRetention, OutputTiming, RowEncoder,
};
use zencodec_io::{
    CollectSink, DriveError, DriveOptions, EncoderSink, StillPumpEvent, StillStreamPump,
    drive_from_slice, pump_read_to_sink,
};
use zenpixels::{PixelFormat, PixelView, PixelViewMut, formats};

/// Deterministic images with runs that cross row boundaries, flat areas,
/// noise and gradients: everything QOI's opcodes react to.
fn image(kind: u32, w: u32, h: u32, channels: usize) -> Vec<u8> {
    let mut v = Vec::with_capacity(w as usize * h as usize * channels);
    let mut lcg = 0x1234_5678u32 ^ kind;
    for y in 0..h {
        for x in 0..w {
            lcg = lcg.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let px: [u8; 4] = match kind {
                0 => [(x ^ y) as u8, (x * 3) as u8, (y * 7) as u8, 255], // codecs.rs pattern
                1 => [
                    (lcg >> 24) as u8,
                    (lcg >> 16) as u8,
                    (lcg >> 8) as u8,
                    lcg as u8,
                ], // noise
                2 => [(x / 16) as u8 * 16, 40, (y / 16) as u8 * 16, 255], // flat blocks: long runs
                3 => [0, 0, 0, 255],                                     // one run per image
                _ => [(x as u8).wrapping_add(y as u8), 128, 64, 200],
            };
            v.extend_from_slice(&px[..channels]);
        }
    }
    v
}

fn encode_oneshot(pixels: &[u8], w: u32, h: u32, channels: usize) -> Vec<u8> {
    let cfg = QoiEncoderConfig::new();
    if channels == 4 {
        cfg.encode_rgba8_srgb(pixels, w, h, None).unwrap()
    } else {
        cfg.encode_rgb8_srgb(pixels, w, h, None).unwrap()
    }
}

fn desc(channels: usize) -> &'static PixelFormat {
    if channels == 4 {
        &formats::RGBA8_SRGB
    } else {
        &formats::RGB8_SRGB
    }
}

fn cases() -> Vec<(u32, u32, u32, usize)> {
    let mut v = Vec::new();
    for kind in 0..5 {
        for &(w, h) in &[
            (1u32, 1u32),
            (3, 2),
            (17, 9),
            (64, 64),
            (200, 33),
            (256, 256),
        ] {
            for ch in [3usize, 4] {
                v.push((kind, w, h, ch));
            }
        }
    }
    v
}

#[test]
fn streaming_encoder_is_byte_identical_to_one_shot() {
    for (kind, w, h, ch) in cases() {
        let pixels = image(kind, w, h, ch);
        let expected = encode_oneshot(&pixels, w, h, ch);
        let stride = w as usize * ch;
        let decl = EncodeDeclaration::new(w, h, desc(ch).clone());
        for strip in [1u32, 2, 7, 16, h] {
            let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
            let mut y = 0;
            while y < h {
                let rows = (h - y).min(strip);
                let start = y as usize * stride;
                let s = PixelView::new(
                    &pixels[start..start + rows as usize * stride],
                    w,
                    rows,
                    stride,
                    desc(ch),
                )
                .unwrap();
                enc.push_rows(s).unwrap();
                y += rows;
            }
            let out = enc.finish().unwrap().into_vec();
            assert_eq!(out, expected, "kind {kind} {w}x{h}x{ch} strip {strip}");
        }
        // The one-shot zencodec path may narrow opaque RGBA to RGB (its
        // load-bearing reduction); its bytes decode to the same pixels.
        let one = QoiEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(PixelView::new(&pixels, w, h, stride, desc(ch)).unwrap())
            .unwrap()
            .into_vec();
        let (_, _, och, opix) = decode_oneshot(&one);
        if och == ch {
            assert_eq!(opix, pixels);
        } else {
            assert_eq!(och, 3, "narrowing only drops dead alpha");
            let rgb: Vec<u8> = pixels
                .as_chunks::<4>()
                .0
                .iter()
                .flat_map(|p| p[..3].to_vec())
                .collect();
            assert_eq!(opix, rgb);
        }
    }
}

#[test]
fn streaming_encoder_swizzles_bgra_and_in_place() {
    let (w, h) = (37u32, 11u32);
    let rgba = image(1, w, h, 4);
    let mut bgra = rgba.clone();
    for p in bgra.as_chunks_mut::<4>().0 {
        p.swap(0, 2);
    }
    let expected = encode_oneshot(&rgba, w, h, 4);
    let decl = EncodeDeclaration::new(w, h, PixelFormat::BGRA8_SRGB);

    // Immutable push_rows
    let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
    let s = PixelView::new(&bgra, w, h, w as usize * 4, &formats::BGRA8_SRGB).unwrap();
    enc.push_rows(s).unwrap();
    assert_eq!(enc.finish().unwrap().into_vec(), expected);

    // Zero-alloc in-place swizzle via push_rows_in_place (both contiguous and strided)
    let mut bgra_copy = bgra.clone();
    let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
    let s = PixelViewMut::new(&mut bgra_copy, w, h, w as usize * 4, &formats::BGRA8_SRGB).unwrap();
    enc.push_rows_in_place(s).unwrap();
    assert_eq!(enc.finish().unwrap().into_vec(), expected);

    let row_bytes = w as usize * 4;
    let padded_stride = row_bytes + 8;
    let mut strided = vec![0xEEu8; padded_stride * h as usize];
    for y in 0..h as usize {
        strided[y * padded_stride..][..row_bytes]
            .copy_from_slice(&bgra[y * row_bytes..][..row_bytes]);
    }
    let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
    let s = PixelViewMut::new(&mut strided, w, h, padded_stride, &formats::BGRA8_SRGB).unwrap();
    enc.push_rows_in_place(s).unwrap();
    assert_eq!(enc.finish().unwrap().into_vec(), expected);
}

fn decode_oneshot(data: &[u8]) -> (u32, u32, usize, Vec<u8>) {
    let out = QoiDecoderConfig::new().decode(data).unwrap();
    let ch = out.pixel_format().layout().bytes_per_pixel();
    (
        out.width(),
        out.height(),
        ch,
        out.pixels().as_contiguous_bytes().unwrap().to_vec(),
    )
}

#[test]
fn incremental_and_push_decoder_match_one_shot_at_every_chunk_size() {
    for (kind, w, h, ch) in cases() {
        let pixels = image(kind, w, h, ch);
        let data = encode_oneshot(&pixels, w, h, ch);
        let (ow, oh, och, opix) = decode_oneshot(&data);
        assert_eq!((ow, oh, och), (w, h, ch));
        assert_eq!(opix, pixels);
        for chunk in [1usize, 7, 64, 4096, data.len()] {
            let mut dec = QoiDecoderConfig::new()
                .job()
                .dyn_incremental_decoder(&[])
                .unwrap();
            assert_eq!(dec.streams_before_eof(), None);
            let mut sink = CollectSink::new();
            let (info, stats) = drive_from_slice(&mut *dec, &data, &mut sink, None, chunk)
                .unwrap_or_else(|e| panic!("kind {kind} {w}x{h}x{ch} chunk {chunk}: {e}"));
            assert_eq!(dec.streams_before_eof(), Some(true));
            assert_eq!((info.width, info.height), (w, h));
            assert_eq!(sink.pixel_format(), Some(desc(ch).clone()));
            assert!(sink.finished());
            assert_eq!(
                sink.bytes(),
                &pixels[..],
                "kind {kind} {w}x{h}x{ch} chunk {chunk}"
            );
            assert_eq!(sink.rows_written(), h as u64, "{stats:?}");
            assert_eq!(dec.info().map(|i| (i.width, i.height)), Some((w, h)));
        }
        // Through push_decoder too.
        let mut sink = CollectSink::new();
        let info = QoiDecoderConfig::new()
            .job()
            .push_decoder(Cow::Borrowed(&data), &mut sink, &[])
            .unwrap();
        assert_eq!((info.width, info.height), (w, h));
        assert_eq!(sink.pixel_format(), Some(desc(ch).clone()));
        assert!(sink.finished());
        assert_eq!(
            sink.bytes(),
            &pixels[..],
            "push_decoder kind {kind} {w}x{h}x{ch}"
        );
        // Through the sequential stream pump too.
        let mut dec = QoiDecoderConfig::new()
            .job()
            .dyn_incremental_decoder(&[])
            .unwrap();
        let mut sink = CollectSink::new();
        pump_read_to_sink(
            std::io::Cursor::new(&data),
            &mut *dec,
            &mut sink,
            None,
            512,
            1 << 20,
        )
        .unwrap();
        assert_eq!(sink.bytes(), &pixels[..]);
    }
}

#[test]
fn direct_strips_are_used_when_input_suffices() {
    // 64x64 RGB flat blocks: compressed input is tiny, so after the
    // whole file is fed every strip goes straight into the sink in
    // 64-row strips (one `Rows` event of 64 rows).
    let (w, h, ch) = (64u32, 64u32, 3usize);
    let pixels = image(2, w, h, ch);
    let data = encode_oneshot(&pixels, w, h, ch);
    let mut dec = QoiDecoderConfig::new()
        .job()
        .dyn_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let total = data.len() as u64;
    let p = dec.step(Input::empty(), &mut sink, None).unwrap();
    assert_eq!((p.consumed, p.event), (0, Event::Need));
    assert_eq!(dec.streams_before_eof(), None);
    let p = dec
        .step(Input::new(0, &data).with_total_len(total), &mut sink, None)
        .unwrap();
    assert_eq!(p.consumed, 14, "the header only");
    assert!(matches!(p.event, Event::Metadata(_)));
    assert_eq!(dec.streams_before_eof(), Some(true));
    let p = dec
        .step(
            Input::new(14, &data[14..]).with_total_len(total),
            &mut sink,
            None,
        )
        .unwrap();
    match p.event {
        Event::Rows { rows, .. } => assert_eq!(rows, 64),
        other => panic!("{other:?}"),
    }
    assert!(p.consumed < data.len() - 14, "the end marker is left");
    let rest = 14 + p.consumed;
    let p = dec
        .step(
            Input::new(rest as u64, &data[rest..]).with_total_len(total),
            &mut sink,
            None,
        )
        .unwrap();
    assert!(p.event.is_done());
    assert_eq!(sink.bytes(), &pixels[..]);
}

#[test]
fn truncated_input_is_an_error_at_every_cut() {
    let (w, h, ch) = (40u32, 24u32, 4usize);
    let pixels = image(1, w, h, ch);
    let data = encode_oneshot(&pixels, w, h, ch);
    for cut in [
        0usize,
        5,
        13,
        14,
        20,
        data.len() / 2,
        data.len() - 9,
        data.len() - 1,
    ] {
        // Default config is strict: every cut (including inside the 8-byte
        // end marker) must fail across both direct and incremental paths.
        let mut dec = QoiDecoderConfig::new()
            .job()
            .dyn_incremental_decoder(&[])
            .unwrap();
        let mut sink = CollectSink::new();
        let one_shot = QoiDecoderConfig::new().decode(&data[..cut]);
        assert!(
            matches!(
                drive_from_slice(&mut *dec, &data[..cut], &mut sink, None, 64),
                Err(DriveError::Step(StepError::Codec(_)))
            ),
            "default strict mode must reject cut {cut}"
        );
        assert!(one_shot.is_err(), "cut {cut}: strict paths disagree");

        // Explicit permissive config accepts cuts inside the 8-byte end marker
        // while still rejecting any cut inside pixel data.
        let permissive = QoiDecoderConfig::new().with_strict(false);
        let mut dec = permissive
            .clone()
            .job()
            .dyn_incremental_decoder(&[])
            .unwrap();
        let mut sink = CollectSink::new();
        let one_shot = permissive.clone().decode(&data[..cut]);
        match drive_from_slice(&mut *dec, &data[..cut], &mut sink, None, 64) {
            Err(DriveError::Step(StepError::Codec(_))) => {
                assert!(one_shot.is_err(), "cut {cut}: permissive paths disagree")
            }
            Ok(_) if cut >= data.len() - 8 => {
                assert!(one_shot.is_ok(), "cut {cut}: permissive paths disagree");
                assert_eq!(sink.bytes(), &pixels[..]);
            }
            other => panic!("cut {cut}: {other:?}"),
        }
    }
}

#[test]
fn testkit_honesty_checks_pass_for_qoi() {
    let (w, h, ch) = (40u32, 24u32, 4usize);
    let pixels = image(0, w, h, ch);
    let data = encode_oneshot(&pixels, w, h, ch);
    zencodec_testkit::check_incremental_capability_honesty(QoiDecoderConfig::new(), &data).unwrap();
    zencodec_testkit::check_seekable_capability_honesty(QoiDecoderConfig::new(), &data).unwrap();
    for img in [
        zencodec_testkit::TestImage::rgba8_gradient(40, 24),
        // One pixel wide (the run edge case), tall enough that the check can
        // verify the lag: it refuses images of fewer than lag + 2 strips.
        zencodec_testkit::TestImage::rgba8_gradient(1, 64),
        zencodec_testkit::TestImage::rgba8_gradient(97, 33),
    ] {
        zencodec_testkit::check_streaming_output_honesty(
            QoiEncoderConfig::new(),
            QoiDecoderConfig::new(),
            &img,
        )
        .unwrap();
    }
}

#[test]
fn input_limit_is_enforced_on_fed_bytes() {
    let (w, h, ch) = (64u32, 64u32, 4usize);
    let pixels = image(1, w, h, ch);
    let data = encode_oneshot(&pixels, w, h, ch);
    let limits = zencodec::ResourceLimits::none().with_max_input_bytes(100);
    let mut dec = QoiDecoderConfig::new()
        .job()
        .with_limits(limits)
        .dyn_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let err = drive_from_slice(&mut *dec, &data, &mut sink, None, 64).unwrap_err();
    assert!(
        matches!(err, DriveError::Step(StepError::Codec(_))),
        "{err:?}"
    );
}

#[test]
fn transcode_through_encoder_sink_matches_one_shot() {
    for (kind, w, h, ch) in cases() {
        let pixels = image(kind, w, h, ch);
        let data = encode_oneshot(&pixels, w, h, ch);
        let mut dec = QoiDecoderConfig::new()
            .job()
            .dyn_incremental_decoder(&[])
            .unwrap();
        let mut sink = EncoderSink::new(QoiEncoderConfig::new().job());
        drive_from_slice(&mut *dec, &data, &mut sink, None, 1024).unwrap();
        assert_eq!(sink.rows_pushed(), h as u64);
        assert_eq!(sink.output_timing(), Some(OutputTiming::streaming(0)));
        assert_eq!(
            sink.input_retention(),
            Some(InputRetention::bounded_strip(0))
        );
        let out = sink.finish().unwrap().into_vec();
        assert_eq!(out, data, "kind {kind} {w}x{h}x{ch}");
    }
}

#[test]
fn one_shot_zencodec_decode_still_agrees() {
    let (w, h, ch) = (33u32, 9u32, 3usize);
    let pixels = image(4, w, h, ch);
    let data = encode_oneshot(&pixels, w, h, ch);
    let out = QoiDecoderConfig::new()
        .job()
        .decoder(Cow::Borrowed(&data), &[])
        .unwrap()
        .decode()
        .unwrap();
    let ps = out.pixels();
    let mut got = Vec::new();
    for y in 0..ps.height() {
        got.extend_from_slice(ps.row(y));
    }
    assert_eq!(got, pixels);
}

#[test]
fn every_small_chunk_size_is_pixel_exact() {
    // Odd window sizes put the boundary inside every opcode kind (1, 2, 4
    // and 5 bytes) and inside runs that cross rows.
    for (kind, w, h, ch) in [
        (1u32, 13u32, 7u32, 4usize),
        (1, 9, 5, 3),
        (2, 40, 6, 3),
        (4, 17, 9, 4),
        (3, 21, 4, 4),
    ] {
        let pixels = image(kind, w, h, ch);
        let data = encode_oneshot(&pixels, w, h, ch);
        for chunk in 1..=40usize {
            let mut dec = QoiDecoderConfig::new()
                .job()
                .dyn_incremental_decoder(&[])
                .unwrap();
            let mut sink = CollectSink::new();
            drive_from_slice(&mut *dec, &data, &mut sink, None, chunk)
                .unwrap_or_else(|e| panic!("kind {kind} {w}x{h}x{ch} chunk {chunk}: {e}"));
            assert_eq!(
                sink.bytes(),
                &pixels[..],
                "kind {kind} {w}x{h}x{ch} chunk {chunk}"
            );
            let mut dec = QoiDecoderConfig::new()
                .job()
                .dyn_incremental_decoder(&[])
                .unwrap();
            let mut sink = CollectSink::new();
            pump_read_to_sink(
                OneShotReader {
                    data: &data,
                    pos: 0,
                    max: chunk,
                },
                &mut *dec,
                &mut sink,
                None,
                512,
                1 << 20,
            )
            .unwrap_or_else(|e| panic!("pump kind {kind} chunk {chunk}: {e}"));
            assert_eq!(sink.bytes(), &pixels[..], "pump kind {kind} chunk {chunk}");
        }
    }
}

/// A reader that returns at most `max` bytes per call.
struct OneShotReader<'a> {
    data: &'a [u8],
    pos: usize,
    max: usize,
}

impl std::io::Read for OneShotReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = (self.data.len() - self.pos).min(buf.len()).min(self.max);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Push `pixels` in strips of `strip` rows, draining `pending_output` after
/// every strip. Returns the concatenated output and the largest amount of
/// output ever pending.
fn encode_streaming(pixels: &[u8], w: u32, h: u32, ch: usize, strip: u32) -> (Vec<u8>, usize) {
    let stride = w as usize * ch;
    let decl = EncodeDeclaration::new(w, h, desc(ch).clone());
    let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
    assert_eq!(enc.plan().timing, OutputTiming::streaming(0));
    assert_eq!(enc.plan().retention, InputRetention::bounded_strip(0));
    let mut out = Vec::new();
    let mut peak = 0;
    let mut y = 0;
    while y < h {
        let rows = (h - y).min(strip);
        let start = y as usize * stride;
        let s = PixelView::new(
            &pixels[start..start + rows as usize * stride],
            w,
            rows,
            stride,
            desc(ch),
        )
        .unwrap();
        enc.push_rows(s).unwrap();
        let pending = enc.pending_output();
        peak = peak.max(pending.len());
        out.extend_from_slice(pending);
        let n = pending.len();
        enc.consume_output(n);
        y += rows;
    }
    out.extend_from_slice(&enc.finish().unwrap().into_vec());
    (out, peak)
}

#[test]
fn declared_encoder_streams_output_and_stays_byte_identical() {
    assert!(QoiEncoderConfig::capabilities().streaming_output());
    assert!(QoiEncoderConfig::capabilities().push_rows());
    for (kind, w, h, ch) in cases() {
        let pixels = image(kind, w, h, ch);
        let expected = encode_oneshot(&pixels, w, h, ch);
        for strip in [1u32, 7, h] {
            let (out, peak) = encode_streaming(&pixels, w, h, ch, strip);
            assert_eq!(out, expected, "kind {kind} {w}x{h}x{ch} strip {strip}");
            // A strip's output is at most 5 bytes per pixel plus the header.
            assert!(
                peak <= 14 + (strip as usize * w as usize) * 5,
                "kind {kind} {w}x{h}x{ch} strip {strip}: {peak} bytes pending"
            );
        }
    }
}

#[test]
fn declared_height_and_format_are_enforced() {
    let (w, h, ch) = (8u32, 4u32, 4usize);
    let pixels = image(1, w, h, ch);
    let stride = w as usize * ch;
    let strip = |rows: u32| {
        PixelView::new(&pixels[..rows as usize * stride], w, rows, stride, desc(ch)).unwrap()
    };

    let decl2 = EncodeDeclaration::new(w, 2, desc(ch).clone());
    let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl2).unwrap();
    enc.push_rows(strip(2)).unwrap();
    assert!(enc.push_rows(strip(1)).is_err(), "more rows than declared");

    let decl = EncodeDeclaration::new(w, h, desc(ch).clone());
    let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
    enc.push_rows(strip(2)).unwrap();
    assert!(enc.finish().is_err(), "fewer rows than declared");

    let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
    let bgra = PixelView::new(&pixels[..stride], w, 1, stride, &formats::BGRA8_SRGB).unwrap();
    assert!(
        enc.push_rows(bgra).is_err(),
        "layout changed after declaration"
    );

    let bad = EncodeDeclaration::new(w, h, PixelFormat::GRAY8_SRGB);
    assert!(
        QoiEncoderConfig::new().job().plan_encode(&bad).is_err(),
        "unsupported format rejected by plan_encode"
    );
}

#[test]
fn streaming_transcode_keeps_output_bounded() {
    // Decode a QOI stream and re-encode it via StillStreamPump with output
    // drained after every flush: the bytes match, and output never piles up.
    let (w, h, ch) = (256u32, 256u32, 4usize);
    let pixels = image(1, w, h, ch);
    let data = encode_oneshot(&pixels, w, h, ch);
    let dec = QoiDecoderConfig::new()
        .job()
        .into_incremental_decoder(&[])
        .unwrap();
    let sink = EncoderSink::new(QoiEncoderConfig::new().job());
    let opts = DriveOptions::new(0, 4096).with_output_flush_bytes(16 * 1024);
    let mut pump = StillStreamPump::new(dec, sink, opts);
    let mut out = Vec::new();
    let mut peak = 0usize;
    let mut at = 0usize;
    loop {
        match pump.step(None).unwrap() {
            StillPumpEvent::NeedInput => {
                let end = (at + 4096).min(data.len());
                let is_eof = end == data.len();
                pump.supply_input(at as u64, &data[at..end], is_eof)
                    .unwrap();
                at = end;
            }
            StillPumpEvent::OutputReady | StillPumpEvent::Yield => {
                peak = peak.max(pump.pending_output().len());
                pump.take_output(&mut out);
            }
            StillPumpEvent::Done(_) => {
                peak = peak.max(pump.pending_output().len());
                pump.take_output(&mut out);
                break;
            }
            _ => {}
        }
    }
    assert_eq!(pump.streams_before_eof(), Some(true));
    let (tail, _info, _stats, _scratch) = pump.finish().unwrap();
    out.extend_from_slice(tail.data());
    assert_eq!(out, data);
    // One 64-row strip of noise is at most 64 * 256 * 5 bytes encoded.
    assert!(peak <= 64 * 256 * 5 + 14, "{peak} bytes pending");
}

#[test]
fn qoi_roundtrips_linear_transfer_through_every_encode_path() {
    use zencodec::ColorEmitPolicy;
    use zencodec::encode::EncodePolicy;
    use zenpixels::Transfer;

    let policy = EncodePolicy::none().with_color(ColorEmitPolicy::Balanced);
    for (format, pixels, expected, channels) in [
        (
            PixelFormat::RGB8_SRGB,
            &[12, 24, 180, 180, 24, 12][..],
            &[12, 24, 180, 180, 24, 12][..],
            3,
        ),
        (
            PixelFormat::RGBA8_SRGB,
            &[12, 24, 180, 0, 180, 24, 12, 255][..],
            &[12, 24, 180, 0, 180, 24, 12, 255][..],
            4,
        ),
        (
            PixelFormat::BGRA8_SRGB,
            &[180, 24, 12, 0, 12, 24, 180, 255][..],
            &[12, 24, 180, 0, 180, 24, 12, 255][..],
            4,
        ),
    ] {
        let format = format.with_transfer(Transfer::Linear).unwrap();
        assert!(QoiEncoderConfig::supported_pixel_formats().contains(&format));
        let view = PixelView::new(pixels, 1, 2, channels, &format).unwrap();
        let declaration = EncodeDeclaration::new(1, 2, format.clone());
        let job = || {
            QoiEncoderConfig::new()
                .job()
                .try_with_policy(policy)
                .unwrap()
        };
        assert!(job().plan_encode(&declaration).is_ok());
        let output = job().encoder().unwrap().encode(view.clone()).unwrap();
        assert_eq!(&output.data()[12..14], &[channels as u8, 1]);
        let mut rows = job().row_encoder(&declaration).unwrap();
        for row in pixels.chunks_exact(channels) {
            rows.push_rows(PixelView::new(row, 1, 1, channels, &format).unwrap())
                .unwrap();
        }
        let streamed = rows.finish().unwrap();
        assert_eq!(streamed.data(), output.data());
        let decoded = QoiDecoderConfig::new().decode(output.data()).unwrap();
        assert_eq!(decoded.pixel_format().transfer(), Some(Transfer::Linear));
        assert_eq!(decoded.pixels().as_contiguous_bytes().unwrap(), expected);
    }
}

#[test]
fn strict_qoi_validates_pixel_count_and_marker_in_all_decode_paths() {
    use std::borrow::Cow;
    use zencodec::decode::{Decode, DecodeJob, DecodePolicy, DecoderConfig, StreamingDecode};
    use zencodec_io::{CollectSink, drive_from_slice};

    let valid = b"qoif\0\0\0\x01\0\0\0\x01\x03\0\xfe\x12\x34\x56\0\0\0\0\0\0\0\x01";
    let mut wrong_marker = valid.to_vec();
    *wrong_marker.last_mut().unwrap() = 2;
    let mut trailer = valid.to_vec();
    trailer.push(0);
    let overlong = b"qoif\0\0\0\x01\0\0\0\x01\x03\0\xc1\0\0\0\0\0\0\0\x01";
    for (data, accept) in [
        (&valid[..], true),
        (&valid[..valid.len() - 1], false),
        (&wrong_marker, false),
        (&trailer, false),
        (&overlong[..], false),
    ] {
        let job = || {
            zenbitmaps::QoiDecoderConfig::new()
                .job()
                .try_with_policy(DecodePolicy::none().with_strict(true))
                .unwrap()
        };
        assert_eq!(QoiDecoderConfig::new().decode(data).is_ok(), accept);
        assert_eq!(
            job()
                .decoder(Cow::Borrowed(data), &[])
                .unwrap()
                .decode()
                .is_ok(),
            accept
        );
        assert_eq!(
            job()
                .streaming_decoder(Cow::Borrowed(data), &[])
                .unwrap()
                .next_batch()
                .is_ok(),
            accept
        );
        let mut increment = job().dyn_incremental_decoder(&[]).unwrap();
        assert_eq!(
            drive_from_slice(&mut *increment, data, &mut CollectSink::new(), None, 2).is_ok(),
            accept
        );
    }
}

#[test]
fn strict_qoi_keeps_all_opcodes_and_both_transfer_flags() {
    use zenpixels::{PixelView, Transfer, formats};

    // RGBA, RGB, DIFF, LUMA, RUN (spans rows), INDEX, RGBA.
    let stream = [
        0xff, 17, 33, 65, 123, 0xfe, 30, 60, 90, 0x5e, 0xa4, 0x7a, 0xc2, 40, 0xff, 1, 2, 3, 0,
    ];
    let expected = [
        [17, 33, 65, 123],
        [30, 60, 90, 123],
        [29, 61, 90, 123],
        [32, 65, 96, 123],
        [32, 65, 96, 123],
        [32, 65, 96, 123],
        [32, 65, 96, 123],
        [17, 33, 65, 123],
        [1, 2, 3, 0],
    ];
    for (flag, transfer) in [(0, Transfer::Srgb), (1, Transfer::Linear)] {
        let format = formats::RGBA8_SRGB.clone().with_transfer(transfer).unwrap();
        let view = PixelView::from_bytes(expected.as_flattened(), 3, 3, &format).unwrap();
        let encoded = QoiEncoderConfig::new().encode(view).unwrap().into_vec();
        assert_eq!(encoded[13], flag);
        let mut manual = b"qoif\0\0\0\x03\0\0\0\x03\x04\0".to_vec();
        manual[13] = flag;
        manual.extend_from_slice(&stream);
        manual.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);
        for data in [&encoded, &manual] {
            let decoded = QoiDecoderConfig::new().decode(data).unwrap();
            assert_eq!(decoded.pixel_format(), &format);
            assert_eq!(
                decoded.pixels().as_contiguous_bytes().unwrap(),
                expected.as_flattened()
            );
        }
    }
}

#[test]
fn qoi_encoder_never_emits_consecutive_index_opcodes() {
    use zenpixels::{PixelFormat, PixelView};

    // RGB A,B,A,A,B where A=(1,0,0), B=(2,0,0) triggered rapid-qoi 0.6.3's
    // forbidden consecutive QOI_OP_INDEX (0x38, 0x38) bug.
    let a = [1u8, 0, 0];
    let b = [2u8, 0, 0];
    let pixels: Vec<u8> = [a, b, a, a, b].into_iter().flatten().collect();

    let view = PixelView::from_bytes(&pixels, 5, 1, PixelFormat::RGB8_SRGB).unwrap();
    let one_shot = QoiEncoderConfig::new().encode(view).unwrap().into_vec();

    // Also verify across row boundaries (5 rows of 1 pixel each).
    let decl = EncodeDeclaration::new(1, 5, PixelFormat::RGB8_SRGB);
    let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
    for px in [a, b, a, a, b] {
        let row = PixelView::from_bytes(&px, 1, 1, PixelFormat::RGB8_SRGB).unwrap();
        enc.push_rows(row).unwrap();
    }
    let streamed = enc.finish().unwrap().into_vec();
    assert_eq!(&one_shot[14..], &streamed[14..]);

    // Body starts at byte 14, ends 8 bytes before EOF.
    let body = &one_shot[14..one_shot.len() - 8];
    assert_eq!(body, &[0x7a, 0x7a, 0x38, 0xc0, 0x3b]);
    assert!(
        body.windows(2).all(|w| !(w[0] < 0x40 && w[0] == w[1])),
        "forbidden consecutive QOI_OP_INDEX in {body:02x?}"
    );
    // Verify roundtrip pixels match exactly.
    let decoded = QoiDecoderConfig::new().decode(&one_shot).unwrap();
    assert_eq!(decoded.pixels().as_contiguous_bytes().unwrap(), pixels);
}

#[test]
fn qoi_row_encoder_rejects_mismatched_color_transfer() {
    use zenpixels::{PixelFormat, PixelView, PixelViewMut, Transfer};

    let linear_rgb = PixelFormat::RGB8_SRGB
        .with_transfer(Transfer::Linear)
        .unwrap();
    let decl = EncodeDeclaration::new(2, 1, PixelFormat::RGB8_SRGB);
    let mut raw = [10u8, 20, 30, 40, 50, 60];

    let mut enc = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
    let view = PixelView::from_bytes(&raw, 2, 1, &linear_rgb).unwrap();
    assert!(enc.push_rows(view).is_err());

    let mut enc2 = QoiEncoderConfig::new().job().row_encoder(&decl).unwrap();
    let view_mut = PixelViewMut::from_bytes(&mut raw, 2, 1, &linear_rgb).unwrap();
    assert!(enc2.push_rows_in_place(view_mut).is_err());
    assert_eq!(raw, [10, 20, 30, 40, 50, 60]);
}

#[test]
fn qoi_cancellation_fires_within_wide_single_row() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use zenpixels::{PixelFormat, PixelView};

    struct StopAfterChecks {
        limit: usize,
        count: Arc<AtomicUsize>,
    }
    impl enough::Stop for StopAfterChecks {
        fn check(&self) -> Result<(), enough::StopReason> {
            let n = self.count.fetch_add(1, Ordering::Relaxed) + 1;
            if n >= self.limit {
                Err(enough::StopReason::Cancelled)
            } else {
                Ok(())
            }
        }
    }

    // 200_000 > 3 * CANCEL_BLOCK_PIXELS (65_536).
    let width = 200_000u32;
    let pixels = vec![0u8; width as usize * 4];
    let view = PixelView::from_bytes(&pixels, width, 1, PixelFormat::RGBA8_SRGB).unwrap();
    let encoded = QoiEncoderConfig::new().encode(view.clone()).unwrap();

    let count_enc = Arc::new(AtomicUsize::new(0));
    let pulse_enc = zencodec::SharedPulse::new(zencodec::how_far::StopOnly::new(StopAfterChecks {
        limit: 3,
        count: Arc::clone(&count_enc),
    }));
    let job_enc = QoiEncoderConfig::new().job().with_pulse(pulse_enc);
    assert!(job_enc.encoder().unwrap().encode(view).is_err());
    assert!(count_enc.load(Ordering::Relaxed) >= 3);

    let count_dec = Arc::new(AtomicUsize::new(0));
    let pulse_dec = zencodec::SharedPulse::new(zencodec::how_far::StopOnly::new(StopAfterChecks {
        limit: 3,
        count: Arc::clone(&count_dec),
    }));
    let job_dec = QoiDecoderConfig::new().job().with_pulse(pulse_dec);
    assert!(
        job_dec
            .decoder(Cow::Borrowed(encoded.data()), &[])
            .unwrap()
            .decode()
            .is_err()
    );
    assert!(count_dec.load(Ordering::Relaxed) >= 3);
}

#[test]
fn qoi_default_pixel_cap_applies_to_streaming_and_incremental() {
    let mut huge = b"qoif".to_vec();
    huge.extend_from_slice(&12_000u32.to_be_bytes());
    huge.extend_from_slice(&12_000u32.to_be_bytes());
    huge.extend_from_slice(&[3, 0, 0, 0, 0, 0, 0, 0, 0, 1]);

    // 144 MP > 120 MP default cap, with NO explicit limits set.
    assert!(
        QoiDecoderConfig::new()
            .job()
            .streaming_decoder(Cow::Borrowed(&huge), &[])
            .is_err()
    );
    let mut inc = QoiDecoderConfig::new()
        .job()
        .into_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let mut pos = 0usize;
    let err = loop {
        let input = Input::new(pos as u64, &huge[pos..]).with_total_len(huge.len() as u64);
        match inc.step(input, &mut sink, None) {
            Ok(prog) => pos += prog.consumed,
            Err(e) => break e,
        }
    };
    assert!(matches!(err, StepError::Codec(_)));
}

#[test]
fn qoi_incremental_streams_solid_black_before_eof() {
    use zenpixels::{PixelFormat, PixelView};

    let pixels = vec![0u8; 64 * 64 * 3];
    let view = PixelView::from_bytes(&pixels, 64, 64, PixelFormat::RGB8_SRGB).unwrap();
    let encoded = QoiEncoderConfig::new().encode(view).unwrap().into_vec();
    assert!(encoded.len() < 14 + 64 * 5);

    let mut inc = QoiDecoderConfig::new()
        .job()
        .into_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let mut pos = 0usize;
    let mut rows_before_eof = 0u32;
    // Feed full file with `total_len: None` (EOF unknown!).
    for _ in 0..200 {
        let input = Input::new(pos as u64, &encoded[pos..]);
        let prog = inc.step(input, &mut sink, None).unwrap();
        pos += prog.consumed;
        if let Event::Rows { rows, .. } = prog.event {
            rows_before_eof += rows;
        }
        if rows_before_eof == 64 {
            break;
        }
    }
    assert_eq!(rows_before_eof, 64);
    assert_eq!(sink.bytes(), pixels);
}

#[test]
fn qoi_permissive_mode_still_rejects_excessive_final_run() {
    use zencodec::decode::StreamingDecode as _;

    // 2x1 RGB with a single QOI_OP_RUN(62) (0xFD), overflowing declared dimensions.
    let mut bad = b"qoif\0\0\0\x02\0\0\0\x01\x03\x00".to_vec();
    bad.push(0xFD);
    bad.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0, 1]);

    let perm = QoiDecoderConfig::new().with_strict(false);
    assert!(perm.clone().decode(&bad).is_err());
    let mut stream = perm
        .clone()
        .job()
        .streaming_decoder(Cow::Borrowed(&bad), &[])
        .unwrap();
    assert!(stream.next_batch().is_err());
    let mut inc = perm.job().into_incremental_decoder(&[]).unwrap();
    let mut sink = CollectSink::new();
    let mut pos = 0usize;
    let err = loop {
        let input = Input::new(pos as u64, &bad[pos..]).with_total_len(bad.len() as u64);
        match inc.step(input, &mut sink, None) {
            Ok(prog) => pos += prog.consumed,
            Err(e) => break e,
        }
    };
    assert!(matches!(err, StepError::Codec(_)));
}

#[test]
fn qoi_cancellation_fires_during_padded_oneshot_encode() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use zenpixels::{PixelFormat, PixelView};

    struct StopAfterChecks {
        limit: usize,
        count: Arc<AtomicUsize>,
    }
    impl enough::Stop for StopAfterChecks {
        fn check(&self) -> Result<(), enough::StopReason> {
            let n = self.count.fetch_add(1, Ordering::Relaxed) + 1;
            if n >= self.limit {
                Err(enough::StopReason::Cancelled)
            } else {
                Ok(())
            }
        }
    }

    // 2000x100 = 200_000 pixels (> 3 * CANCEL_BLOCK_PIXELS) with row padding.
    // RGB8 has no alpha channel, so opacity validation does not poll; poll #1
    // fires inside copy_view_to_contiguous_stop before encoding begins.
    let (w, h) = (2000u32, 100u32);
    let stride = w as usize * 3 + 16;
    let buf = vec![0u8; stride * h as usize];
    let view = PixelView::new(&buf, w, h, stride, PixelFormat::RGB8_SRGB).unwrap();

    let count = Arc::new(AtomicUsize::new(0));
    let pulse = zencodec::SharedPulse::new(zencodec::how_far::StopOnly::new(StopAfterChecks {
        limit: 1,
        count: Arc::clone(&count),
    }));
    let job = QoiEncoderConfig::new().job().with_pulse(pulse);
    let err = job.encoder().unwrap().encode(view).unwrap_err();
    assert_eq!(
        err.error().category(),
        zencodec::ErrorCategory::Stopped(enough::StopReason::Cancelled)
    );
    assert_eq!(count.load(Ordering::Relaxed), 1);
}

#[test]
fn qoi_padded_tall_strip_does_not_poll_storm() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use zencodec::decode::StreamingDecode as _;
    use zenpixels::{PixelFormat, PixelView, PixelViewMut};

    struct CountPolls(Arc<AtomicUsize>);
    impl enough::Stop for CountPolls {
        fn check(&self) -> Result<(), enough::StopReason> {
            self.0.fetch_add(1, Ordering::Relaxed);
            Ok(())
        }
    }

    // 1x65_536 padded RGB8 strip: 65_536 single-pixel rows.
    let (w, h) = (1u32, 65_536u32);
    let stride = 16usize; // 3 pixel bytes + 13 padding bytes per row
    let mut buf = vec![0u8; stride * h as usize];
    let decl = EncodeDeclaration::new(w, h, PixelFormat::RGB8_SRGB);

    let enc_polls = Arc::new(AtomicUsize::new(0));
    let pulse = zencodec::SharedPulse::new(zencodec::how_far::StopOnly::new(CountPolls(
        Arc::clone(&enc_polls),
    )));
    let mut enc = QoiEncoderConfig::new()
        .job()
        .with_pulse(pulse)
        .row_encoder(&decl)
        .unwrap();
    enc.push_rows(PixelView::new(&buf, w, h, stride, PixelFormat::RGB8_SRGB).unwrap())
        .unwrap();
    let encoded = enc.finish().unwrap().into_vec();
    let enc_n = enc_polls.load(Ordering::Relaxed);
    assert!(
        enc_n > 0 && enc_n <= 4,
        "push_rows polled {enc_n} times on 1x65536 padded strip"
    );

    let ip_polls = Arc::new(AtomicUsize::new(0));
    let pulse = zencodec::SharedPulse::new(zencodec::how_far::StopOnly::new(CountPolls(
        Arc::clone(&ip_polls),
    )));
    let mut enc = QoiEncoderConfig::new()
        .job()
        .with_pulse(pulse)
        .row_encoder(&decl)
        .unwrap();
    enc.push_rows_in_place(
        PixelViewMut::new(&mut buf, w, h, stride, PixelFormat::RGB8_SRGB).unwrap(),
    )
    .unwrap();
    let _ = enc.finish().unwrap();
    let ip_n = ip_polls.load(Ordering::Relaxed);
    assert!(
        ip_n > 0 && ip_n <= 4,
        "push_rows_in_place polled {ip_n} times on 1x65536 padded strip"
    );

    let dec_polls = Arc::new(AtomicUsize::new(0));
    let pulse = zencodec::SharedPulse::new(zencodec::how_far::StopOnly::new(CountPolls(
        Arc::clone(&dec_polls),
    )));
    let mut stream = QoiDecoderConfig::new()
        .job()
        .with_pulse(pulse)
        .streaming_decoder(Cow::Borrowed(&encoded), &[])
        .unwrap();
    let mut rows = 0u32;
    while stream.next_batch().unwrap().is_some() {
        rows += 1;
    }
    assert_eq!(rows, h);
    let dec_n = dec_polls.load(Ordering::Relaxed);
    assert_eq!(
        dec_n, h as usize,
        "streaming_decoder should poll once per next_batch call (no double-poll), got {dec_n}"
    );
}

#[test]
fn qoi_retained_cancellation_stops_at_next_decode_boundary() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use zencodec::decode::StreamingDecode as _;
    use zenpixels::{PixelFormat, PixelView};

    struct FlagStop(Arc<AtomicBool>);
    impl enough::Stop for FlagStop {
        fn check(&self) -> Result<(), enough::StopReason> {
            if self.0.load(Ordering::Relaxed) {
                Err(enough::StopReason::Cancelled)
            } else {
                Ok(())
            }
        }
    }

    let (w, h) = (64u32, 2000u32);
    let pixels = vec![0u8; w as usize * h as usize * 3];
    let encoded = QoiEncoderConfig::new()
        .encode(PixelView::from_bytes(&pixels, w, h, PixelFormat::RGB8_SRGB).unwrap())
        .unwrap()
        .into_vec();

    // Native incremental decoder cancels on the very next empty-input step.
    let flag = Arc::new(AtomicBool::new(false));
    let pulse = zencodec::SharedPulse::new(zencodec::how_far::StopOnly::new(FlagStop(Arc::clone(
        &flag,
    ))));
    let mut inc = QoiDecoderConfig::new()
        .job()
        .with_pulse(pulse)
        .into_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let prog = inc
        .step(Input::new(0, &encoded[..14]), &mut sink, None)
        .unwrap();
    assert_eq!(prog.consumed, 14);
    flag.store(true, Ordering::Relaxed);
    assert!(matches!(
        inc.step(Input::new(14, &[]), &mut sink, None),
        Err(StepError::Cancelled(enough::StopReason::Cancelled))
    ));

    // Erased incremental decoder cancels on the very next empty-input step.
    let flag = Arc::new(AtomicBool::new(false));
    let pulse = zencodec::SharedPulse::new(zencodec::how_far::StopOnly::new(FlagStop(Arc::clone(
        &flag,
    ))));
    let mut dyn_inc = QoiDecoderConfig::new()
        .job()
        .with_pulse(pulse)
        .dyn_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let prog = dyn_inc
        .step(Input::new(0, &encoded[..14]), &mut sink, None)
        .unwrap();
    assert_eq!(prog.consumed, 14);
    flag.store(true, Ordering::Relaxed);
    assert!(matches!(
        dyn_inc.step(Input::new(14, &[]), &mut sink, None),
        Err(StepError::Cancelled(enough::StopReason::Cancelled))
    ));

    // Pull streaming decoder emits zero rows after cancellation.
    let flag = Arc::new(AtomicBool::new(false));
    let pulse = zencodec::SharedPulse::new(zencodec::how_far::StopOnly::new(FlagStop(Arc::clone(
        &flag,
    ))));
    let mut stream = QoiDecoderConfig::new()
        .job()
        .with_pulse(pulse)
        .streaming_decoder(Cow::Borrowed(&encoded), &[])
        .unwrap();
    assert!(stream.next_batch().unwrap().is_some());
    flag.store(true, Ordering::Relaxed);
    assert!(stream.next_batch().is_err());
}

#[test]
fn qoi_incremental_streams_fragmented_solid_black_before_eof() {
    use zenpixels::{PixelFormat, PixelView};

    // 64x2000 solid-black RGB8 QOI is ~2.1 KiB total, well above worst_row (320 B).
    let (w, h) = (64u32, 2000u32);
    let pixels = vec![0u8; w as usize * h as usize * 3];
    let view = PixelView::from_bytes(&pixels, w, h, PixelFormat::RGB8_SRGB).unwrap();
    let encoded = QoiEncoderConfig::new().encode(view).unwrap().into_vec();
    assert!(encoded.len() > w as usize * 5 * 4);

    // 1. Caller strictly respecting requested()[0] after Event::Need with total_len: None.
    let mut inc = QoiDecoderConfig::new()
        .job()
        .into_incremental_decoder(&[])
        .unwrap();
    assert!(inc.requested().is_empty());
    let mut sink = CollectSink::new();
    let mut pos = 0usize;
    let mut end = 0usize;
    let mut rows_before_eof = 0u32;
    let mut first_rows_pos = None;
    for _ in 0..4096 {
        let input = Input::new(pos as u64, &encoded[pos..end]);
        let prog = inc.step(input, &mut sink, None).unwrap();
        pos += prog.consumed;
        match prog.event {
            Event::Need => {
                let zencodec::decode::InputRequest::AtLeast { offset, min_len } =
                    inc.requested()[0]
                else {
                    panic!("unexpected request: {:?}", inc.requested()[0]);
                };
                assert_eq!(offset, pos as u64);
                assert!(
                    min_len <= w as usize * 5,
                    "requested {min_len} bytes (> worst_row)"
                );
                end = (pos + min_len).min(encoded.len());
            }
            Event::Rows { rows, .. } => {
                assert!(inc.requested().is_empty());
                if first_rows_pos.is_none() {
                    first_rows_pos = Some(pos);
                }
                rows_before_eof += rows;
            }
            _ => assert!(inc.requested().is_empty()),
        }
        if rows_before_eof == h {
            break;
        }
    }
    assert!(first_rows_pos.unwrap() < encoded.len() / 2);
    assert_eq!(rows_before_eof, h);
    assert!(
        pos < encoded.len(),
        "must emit all rows before reaching end marker"
    );
    assert_eq!(sink.bytes(), pixels);

    // 2. Direct QoiIncrementalDecoder::step honors an already-cancelled borrowed pulse.
    struct Cancelled;
    impl enough::Stop for Cancelled {
        fn check(&self) -> Result<(), enough::StopReason> {
            Err(enough::StopReason::Cancelled)
        }
    }
    let cancelled = zencodec::how_far::StopOnly::new(Cancelled);
    let mut direct = QoiDecoderConfig::new()
        .job()
        .into_incremental_decoder(&[])
        .unwrap();
    let err = direct
        .step(
            Input::new(0, &encoded),
            &mut CollectSink::new(),
            Some(&cancelled),
        )
        .unwrap_err();
    assert!(matches!(err, StepError::Cancelled(_)));

    // 3. Caller trickling 1 byte at a time with total_len: None.
    let (sw, sh) = (64u32, 64u32);
    let small = vec![0u8; sw as usize * sh as usize * 3];
    let small_qoi = QoiEncoderConfig::new()
        .encode(PixelView::from_bytes(&small, sw, sh, PixelFormat::RGB8_SRGB).unwrap())
        .unwrap()
        .into_vec();
    let mut inc = QoiDecoderConfig::new()
        .job()
        .into_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let mut pos = 0usize;
    let mut end = 0usize;
    let mut rows = 0u32;
    while rows < sh && end < small_qoi.len() {
        end = (end + 1).min(small_qoi.len());
        let prog = inc
            .step(
                Input::new(pos as u64, &small_qoi[pos..end]),
                &mut sink,
                None,
            )
            .unwrap();
        pos += prog.consumed;
        if let Event::Rows { rows: r, .. } = prog.event {
            rows += r;
        }
    }
    assert_eq!(rows, sh);
    assert!(pos < small_qoi.len());
    assert_eq!(sink.bytes(), small);
}
