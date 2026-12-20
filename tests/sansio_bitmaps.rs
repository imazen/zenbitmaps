//! Incremental (sans-I/O) decoding and streaming `RowEncoder` encoding of
//! PNM, PFM, farbfeld, HDR, BMP and TGA against each format's own one-shot
//! path: every file, every chunk size, every driver (`drive_from_slice`,
//! `drive_from_read_at`, `pump_read_to_sink`, `push_decoder`, `StillStreamPump`),
//! byte-identical pixels and formats; truncation fails exactly where the
//! one-shot decoder fails; bounded `max_buffer_rows` honored; `streams_before_eof`
//! honest; and the testkit's contracts hold.

#![cfg(all(feature = "zencodec", feature = "std"))]

#[path = "support/pixels.rs"]
mod pixel_fixtures;

use std::borrow::Cow;
use std::io::Cursor;
use std::num::NonZeroU32;

use enough::Unstoppable;
use zencodec::decode::{
    BatchMeta, Decode, DecodeJob, DecodeRowSink, DecoderConfig, RowStrip, SinkError, StepError,
};
#[cfg(all(feature = "bmp", feature = "tga"))]
use zencodec::encode::InputRetention;
use zencodec::encode::{
    EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, OutputTiming, RowEncoder,
};
use zencodec::source::{ReadAt, SliceReadAt, SourceError};
use zencodec_io::{
    BufferPolicy, BufferedReadAt, CollectSink, DriveError, DriveOptions, PumpError,
    drive_from_read_at, drive_from_slice, pump_read_to_sink,
};
#[cfg(any(feature = "qoi", feature = "bmp", feature = "hdr"))]
use zencodec_io::{EncoderSink, StillPumpEvent, StillStreamPump};
use zenpixels::{PixelFormat, PixelView, PixelViewMut, formats};

/// What a one-shot decode produced: packed rows and their descriptor.
#[derive(Debug, PartialEq)]
struct Pixels {
    width: u32,
    height: u32,
    descriptor: PixelFormat,
    bytes: Vec<u8>,
}

fn one_shot<C: DecoderConfig>(cfg: &C, data: &[u8]) -> Option<Pixels> {
    let out = cfg
        .clone()
        .job()
        .decoder(Cow::Borrowed(data), &[])
        .ok()?
        .decode()
        .ok()?;
    let s = out.pixels();
    let row = s.width() as usize * s.format().layout().bytes_per_pixel();
    let mut bytes = Vec::new();
    for y in 0..s.height() {
        bytes.extend_from_slice(&s.row(y)[..row]);
    }
    Some(Pixels {
        width: s.width(),
        height: s.height(),
        descriptor: s.format().clone(),
        bytes,
    })
}

fn of_sink(sink: &CollectSink) -> Pixels {
    Pixels {
        width: sink.width(),
        height: sink.height(),
        descriptor: sink.pixel_format().expect("sink began"),
        bytes: sink.bytes().to_vec(),
    }
}

/// A `ReadAt` that hides `as_slice`, so drivers take the read path.
struct Opaque<'a>(SliceReadAt<'a>);

impl ReadAt for Opaque<'_> {
    type Error = SourceError;
    fn len(&mut self) -> Result<u64, SourceError> {
        self.0.len()
    }
    fn read_exact_at(&mut self, offset: u64, out: &mut [u8]) -> Result<(), SourceError> {
        self.0.read_exact_at(offset, out)
    }
    fn read_at(&mut self, offset: u64, out: &mut [u8]) -> Result<usize, SourceError> {
        self.0.read_at(offset, out)
    }
}

/// A reader that hands out at most `chunk` bytes per call.
struct Dribble<'a> {
    data: &'a [u8],
    pos: usize,
    chunk: usize,
}

impl std::io::Read for Dribble<'_> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = (self.data.len() - self.pos).min(buf.len()).min(self.chunk);
        buf[..n].copy_from_slice(&self.data[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

/// Sink that caps `max_buffer_rows()` to a tiny limit and checks every strip respects it.
struct CappedSink {
    cap: NonZeroU32,
    inner: CollectSink,
    max_seen_rows: u32,
}

impl CappedSink {
    fn new(cap: u32) -> Self {
        Self {
            cap: NonZeroU32::new(cap).unwrap(),
            inner: CollectSink::new(),
            max_seen_rows: 0,
        }
    }
}

impl DecodeRowSink for CappedSink {
    fn max_buffer_rows(&self) -> NonZeroU32 {
        self.cap
    }
    fn begin(&mut self, width: u32, height: u32, format: PixelFormat) -> Result<(), SinkError> {
        self.inner.begin(width, height, format)
    }
    fn provide_next_buffer(
        &mut self,
        strip: RowStrip,
        format: &PixelFormat,
    ) -> Result<PixelViewMut<'_>, SinkError> {
        assert!(
            strip.height <= self.cap.get(),
            "decoder asked for {} rows, sink cap is {}",
            strip.height,
            self.cap.get()
        );
        self.max_seen_rows = self.max_seen_rows.max(strip.height);
        self.inner.provide_next_buffer(strip, format)
    }
    fn push_rows(&mut self, meta: BatchMeta, rows: PixelView<'_>) -> Result<(), SinkError> {
        assert!(
            rows.height() <= self.cap.get(),
            "decoder pushed {} rows, sink cap is {}",
            rows.height(),
            self.cap.get()
        );
        self.max_seen_rows = self.max_seen_rows.max(rows.height());
        self.inner.push_rows(meta, rows)
    }
    fn finish(&mut self) -> Result<(), SinkError> {
        self.inner.finish()
    }
}

fn incremental<C: DecoderConfig>(cfg: &C) -> Box<zencodec::decode::DynIncrementalDecoder> {
    cfg.clone()
        .job()
        .dyn_incremental_decoder(&[])
        .expect("declares incremental")
}

/// Decode `data` every way and require the one-shot pixels each time.
#[cfg(feature = "tga")]
fn check_file<C: DecoderConfig>(name: &str, cfg: C, data: &[u8]) {
    check_file_with_streaming(name, cfg, data, None);
}

fn check_file_with_streaming<C: DecoderConfig>(
    name: &str,
    cfg: C,
    data: &[u8],
    expect_streams_before_eof: Option<bool>,
) {
    assert!(C::capabilities().incremental(), "{name}: not declared");
    let want = one_shot(&cfg, data).unwrap_or_else(|| panic!("{name}: one-shot failed"));

    for window in [1usize, 3, 7, 64, 4096, data.len().max(1)] {
        let mut dec = incremental(&cfg);
        let mut sink = CollectSink::new();
        let (info, _) = drive_from_slice(&mut *dec, data, &mut sink, None, window)
            .unwrap_or_else(|e| panic!("{name} slice window {window}: {e}"));
        assert_eq!(
            (info.width, info.height),
            (want.width, want.height),
            "{name}"
        );
        assert_eq!(of_sink(&sink), want, "{name} slice window {window}");
        assert!(sink.finished());
        if let Some(exp) = expect_streams_before_eof {
            assert_eq!(
                dec.streams_before_eof(),
                Some(exp),
                "{name}: streams_before_eof mismatch"
            );
        }
        let i = dec.info().expect("info after Done");
        assert_eq!((i.width, i.height), (want.width, want.height), "{name}");
    }

    // `push_decoder` must match one-shot byte for byte (and honor max_buffer_rows).
    {
        let mut sink = CollectSink::new();
        let info = cfg
            .clone()
            .job()
            .push_decoder(Cow::Borrowed(data), &mut sink, &[])
            .unwrap_or_else(|e| panic!("{name} push_decoder: {e}"));
        assert_eq!((info.width, info.height), (want.width, want.height));
        assert!(sink.finished());
        assert_eq!(of_sink(&sink), want, "{name} push_decoder");

        let mut capped = CappedSink::new(4);
        cfg.clone()
            .job()
            .push_decoder(Cow::Borrowed(data), &mut capped, &[])
            .unwrap_or_else(|e| panic!("{name} push_decoder capped: {e}"));
        assert!(capped.inner.finished());
        assert_eq!(of_sink(&capped.inner), want, "{name} push_decoder capped");
    }

    for read_size in [1usize, 13, 64 * 1024] {
        let mut dec = incremental(&cfg);
        let mut sink = CollectSink::new();
        let mut src = Opaque(SliceReadAt::new(data));
        drive_from_read_at(
            &mut *dec,
            &mut src,
            &mut sink,
            None,
            DriveOptions::new(0, read_size),
        )
        .unwrap_or_else(|e| panic!("{name} read_at {read_size}: {e}"));
        assert_eq!(of_sink(&sink), want, "{name} read_at {read_size}");
    }

    // A stream: sequential bodies pump directly; a random-access body says
    // so, and a spooled source serves it.
    for chunk in [1usize, 5, 4096] {
        let mut dec = incremental(&cfg);
        let mut sink = CollectSink::new();
        let reader = Dribble {
            data,
            pos: 0,
            chunk,
        };
        match pump_read_to_sink(reader, &mut *dec, &mut sink, None, 512, 64 << 20) {
            Ok(_) => assert_eq!(of_sink(&sink), want, "{name} pump {chunk}"),
            Err(PumpError::NeedsRandomAccess(_)) => {
                assert_eq!(
                    dec.access_pattern(),
                    zencodec::source::AccessPattern::RandomAccess,
                    "{name}: a sequential decoder asked for random access"
                );
                let mut dec = incremental(&cfg);
                let mut sink = CollectSink::new();
                let mut src = BufferedReadAt::new(
                    Cursor::new(data),
                    BufferPolicy::Spool {
                        max_bytes: 64 << 20,
                    },
                );
                drive_from_read_at(
                    &mut *dec,
                    &mut src,
                    &mut sink,
                    None,
                    DriveOptions::default(),
                )
                .unwrap_or_else(|e| panic!("{name} spooled: {e}"));
                assert_eq!(of_sink(&sink), want, "{name} spooled");
            }
            Err(e) => panic!("{name} pump {chunk}: {e}"),
        }
    }

    match zencodec_testkit::check_incremental_capability_honesty(cfg.clone(), data) {
        Ok(()) => {}
        // The testkit requires truncation at 1/4 and 1/2 to fail. Some
        // one-shot decoders render a truncated body instead (BMP RLE leaves
        // the missing pixels zero); the incremental decoder must then do the
        // same, which check_truncation verifies at every cut.
        Err(e) if format!("{e:?}").contains("decoded without error") => {
            let accepted = [data.len() / 4, data.len() / 2]
                .iter()
                .any(|&cut| one_shot(&cfg, &data[..cut]).is_some());
            assert!(accepted, "{name}: {e:?}");
        }
        Err(e) => panic!("{name}: {e:?}"),
    }

    check_truncation(name, &cfg, data);
}

/// Every cut fails incrementally exactly when the one-shot decoder fails on
/// it, and agrees on the pixels when both succeed.
fn check_truncation<C: DecoderConfig>(name: &str, cfg: &C, data: &[u8]) {
    let cuts: Vec<usize> = if data.len() <= 600 {
        (0..data.len()).collect()
    } else {
        let mut v: Vec<usize> = (0..64).collect();
        v.extend((0..40).map(|i| data.len() * i / 40));
        v.extend(data.len() - 16..data.len());
        v
    };
    for cut in cuts {
        let part = &data[..cut];
        let oneshot = one_shot(cfg, part);
        let mut dec = incremental(cfg);
        let mut sink = CollectSink::new();
        match (
            drive_from_slice(&mut *dec, part, &mut sink, None, 37),
            oneshot,
        ) {
            (Ok(_), Some(want)) => assert_eq!(of_sink(&sink), want, "{name} cut {cut}"),
            (Err(DriveError::Step(StepError::Codec(_))), None) => {}
            (got, want) => panic!(
                "{name} cut {cut} of {}: incremental {:?}, one-shot ok={}",
                data.len(),
                got.map(|(i, _)| (i.width, i.height)),
                want.is_some()
            ),
        }
    }
}

// ── fixtures ─────────────────────────────────────────────────────────────

fn noise(n: usize, seed: u32) -> Vec<u8> {
    let mut x = seed.wrapping_mul(2_654_435_761).wrapping_add(1);
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x >> 8) as u8
        })
        .collect()
}

fn fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

#[cfg(feature = "bmp")]
fn bmp_fixture(name: &str) -> Vec<u8> {
    let path = format!("{}/tests/bmp-fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn pnm_header(magic: &str, w: u32, h: u32, maxval: Option<u32>) -> Vec<u8> {
    let mut v = format!("{magic}\n# a comment line\n{w} {h}\n").into_bytes();
    if let Some(m) = maxval {
        v.extend_from_slice(format!("{m}\n").as_bytes());
    }
    v
}

#[cfg(feature = "bmp")]
fn make_topdown_bmp(w: u32, h: u32, bpp: u16, seed: u32) -> Vec<u8> {
    let in_stride = ((w as usize * bpp as usize).div_ceil(8) + 3) & !3;
    let pixel_bytes = in_stride * h as usize;
    let palette_entries = if bpp == 8 { 256usize } else { 0 };
    let palette_bytes = palette_entries * 4;
    let offset = 14 + 40 + palette_bytes;
    let file_size = offset + pixel_bytes;

    let mut buf = Vec::with_capacity(file_size);
    buf.extend_from_slice(b"BM");
    buf.extend_from_slice(&(file_size as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&(offset as u32).to_le_bytes());
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(w as i32).to_le_bytes());
    // Negative height = top-down BMP.
    buf.extend_from_slice(&(-(h as i32)).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&bpp.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    buf.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&(palette_entries as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    for i in 0..palette_entries {
        let v = i as u8;
        buf.extend_from_slice(&[v, v.wrapping_mul(3), v.wrapping_mul(7), 0]);
    }
    buf.extend_from_slice(&noise(pixel_bytes, seed));
    buf
}

#[cfg(feature = "bmp")]
fn make_topdown_gray8_bmp(w: u32, h: u32, seed: u32) -> Vec<u8> {
    let in_stride = (w as usize + 3) & !3;
    let pixel_bytes = in_stride * h as usize;
    let offset = 54usize;
    let file_size = offset + pixel_bytes;
    let mut buf = Vec::with_capacity(file_size);
    buf.extend_from_slice(b"BM");
    buf.extend_from_slice(&(file_size as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&(offset as u32).to_le_bytes());
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(w as i32).to_le_bytes());
    buf.extend_from_slice(&(-(h as i32)).to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&8u16.to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    buf.extend_from_slice(&[0u8; 16]);
    buf.extend_from_slice(&noise(pixel_bytes, seed));
    buf
}

#[cfg(feature = "tga")]
fn make_tga(
    w: u16,
    h: u16,
    bpp: u8,
    top_down: bool,
    right_to_left: bool,
    rle: bool,
    seed: u32,
) -> Vec<u8> {
    let channels = (bpp / 8) as usize;
    let is_gray = channels == 1;
    let image_type = match (is_gray, rle) {
        (true, false) => 3u8,
        (true, true) => 11u8,
        (false, false) => 2u8,
        (false, true) => 10u8,
    };
    let mut desc = if channels == 4 { 8u8 } else { 0u8 };
    if top_down {
        desc |= 0x20;
    }
    if right_to_left {
        desc |= 0x10;
    }
    let mut out = vec![0u8; 18];
    out[2] = image_type;
    out[12..14].copy_from_slice(&w.to_le_bytes());
    out[14..16].copy_from_slice(&h.to_le_bytes());
    out[16] = bpp;
    out[17] = desc;

    let total_px = w as usize * h as usize;
    let raw = noise(total_px * channels, seed);
    if !rle {
        out.extend_from_slice(&raw);
    } else {
        // Mix RLE runs and literal packets, intentionally crossing scanline boundaries.
        let mut px = 0usize;
        let mut toggle = 0usize;
        while px < total_px {
            let rem = total_px - px;
            // Choose packet lengths that span row boundaries.
            let len = ((toggle * 11 + 5) % 23 + 1).min(rem).min(128);
            if toggle.is_multiple_of(2) {
                // RLE packet
                out.push(0x80 | (len as u8 - 1));
                out.extend_from_slice(&raw[px * channels..(px + 1) * channels]);
            } else {
                // Raw literal packet
                out.push(len as u8 - 1);
                out.extend_from_slice(&raw[px * channels..(px + len) * channels]);
            }
            px += len;
            toggle += 1;
        }
    }
    out
}

#[test]
fn pnm_every_variant() {
    let cfg = zenbitmaps::PnmDecoderConfig::new();
    // Binary 8-bit, maxval 255 (borrowed path: streams before EOF).
    for (w, h) in [(1u32, 1u32), (13, 7), (64, 33)] {
        let gray = noise((w * h) as usize, w);
        let rgb = noise((w * h * 3) as usize, h);
        let rgba = noise((w * h * 4) as usize, w + h);
        let pgm = crate::pixel_fixtures::encode_pgm(
            &gray,
            w,
            h,
            zenpixels::SampleLayout::GRAY8,
            Unstoppable,
        )
        .unwrap();
        let ppm = crate::pixel_fixtures::encode_ppm(
            &rgb,
            w,
            h,
            zenpixels::SampleLayout::RGB8,
            Unstoppable,
        )
        .unwrap();
        let pam = crate::pixel_fixtures::encode_pam(
            &rgba,
            w,
            h,
            zenpixels::SampleLayout::RGBA8,
            Unstoppable,
        )
        .unwrap();
        check_file_with_streaming(&format!("P5 {w}x{h}"), cfg.clone(), &pgm, Some(true));
        check_file_with_streaming(&format!("P6 {w}x{h}"), cfg.clone(), &ppm, Some(true));
        check_file_with_streaming(&format!("P7 {w}x{h}"), cfg.clone(), &pam, Some(true));
    }
    // Binary with a transform: maxval 100 (8-bit), maxval 1000 and 65535 (16-bit).
    let (w, h) = (11u32, 6u32);
    let mut p5_100 = pnm_header("P5", w, h, Some(100));
    p5_100.extend(noise((w * h) as usize, 3).iter().map(|v| v % 101));
    check_file_with_streaming("P5 maxval 100", cfg.clone(), &p5_100, Some(true));
    let mut p5_1000 = pnm_header("P5", w, h, Some(1000));
    for v in noise((w * h * 2) as usize, 4).chunks(2) {
        let s = u16::from_be_bytes([v[0], v[1]]) % 1001;
        p5_1000.extend_from_slice(&s.to_be_bytes());
    }
    check_file_with_streaming("P5 maxval 1000", cfg.clone(), &p5_1000, Some(true));
    let mut p6_16 = pnm_header("P6", w, h, Some(65535));
    p6_16.extend(noise((w * h * 6) as usize, 5));
    check_file_with_streaming("P6 16-bit", cfg.clone(), &p6_16, Some(true));
    let mut pam16 =
        format!("P7\nWIDTH {w}\nHEIGHT {h}\nDEPTH 1\nMAXVAL 65535\nTUPLTYPE GRAYSCALE\nENDHDR\n")
            .into_bytes();
    pam16.extend(noise((w * h * 2) as usize, 6));
    check_file_with_streaming("P7 gray16", cfg.clone(), &pam16, Some(true));
    // Bit-packed P4, a width that is not a multiple of 8.
    let mut p4 = pnm_header("P4", 13, 9, None);
    p4.extend(noise(2 * 9, 7));
    check_file_with_streaming("P4 13x9", cfg.clone(), &p4, Some(true));
    // PFM is stored bottom-up: decoded from the end with range requests.
    for (layout, ch) in [
        (zenpixels::SampleLayout::RGBF32, 3usize),
        (zenpixels::SampleLayout::GRAYF32, 1),
    ] {
        let floats: Vec<u8> = noise(17 * 9 * ch, 8)
            .iter()
            .flat_map(|&v| (v as f32 / 255.0).to_ne_bytes())
            .collect();
        let pfm = crate::pixel_fixtures::encode_pfm(&floats, 17, 9, layout, Unstoppable).unwrap();
        check_file_with_streaming(&format!("PFM {layout:?}"), cfg.clone(), &pfm, Some(false));
    }
    // ASCII variants: whole-file path (`streams_before_eof == Some(false)`).
    for (f, streams) in [
        ("p1_ascii.pbm", false),
        ("p2_ascii.pgm", false),
        ("p3_ascii.ppm", false),
        ("p4_binary.pbm", true),
        ("p5_binary.pgm", true),
        ("p6_binary.ppm", true),
    ] {
        check_file_with_streaming(f, cfg.clone(), &fixture(f), Some(streams));
    }
}

#[test]
fn farbfeld_files() {
    let cfg = zenbitmaps::FarbfeldDecoderConfig::new();
    for (w, h) in [(1u32, 1u32), (9, 5), (70, 40)] {
        let mut f = b"farbfeld".to_vec();
        f.extend_from_slice(&w.to_be_bytes());
        f.extend_from_slice(&h.to_be_bytes());
        f.extend(noise((w * h * 8) as usize, w * 31 + h));
        check_file_with_streaming(&format!("farbfeld {w}x{h}"), cfg.clone(), &f, Some(true));
    }
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_flat_and_rle() {
    let cfg = zenbitmaps::HdrDecoderConfig::new();
    // Width 5 is written flat; width 37 and 300 use new-style RLE.
    for (w, h) in [(5u32, 4u32), (37, 9), (300, 3)] {
        let floats: Vec<u8> = noise((w * h * 3) as usize, w)
            .iter()
            .enumerate()
            .flat_map(|(i, &v)| {
                // Runs and literals both: flat bands every few pixels.
                let v = if (i / 3) % 7 < 3 { 128 } else { v };
                (v as f32 / 64.0).to_ne_bytes()
            })
            .collect();
        let hdr = crate::pixel_fixtures::encode_hdr(
            &floats,
            w,
            h,
            zenpixels::SampleLayout::RGBF32,
            Unstoppable,
        )
        .unwrap();
        check_file_with_streaming(&format!("HDR {w}x{h}"), cfg.clone(), &hdr, Some(true));
    }
    check_file_with_streaming("float.hdr", cfg, &fixture("float.hdr"), Some(true));
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_color_and_exposure_agree_across_decode_paths() {
    use zencodec::decode::StreamingDecode;
    let file = b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\nEXPOSURE=2\nEXPOSURE=4\n\n-Y 1 +X 1\n\x80\x40\x20\x81";
    let cfg = zenbitmaps::HdrDecoderConfig::new();
    check_file_with_streaming("HDR cumulative exposure", cfg.clone(), file, Some(true));
    let whole = cfg.clone().decode(file).unwrap();
    let preflight = cfg.clone().job().output_info(file).unwrap();
    assert_eq!(preflight.native_format, PixelFormat::RGBF32_LINEAR);
    assert_eq!(whole.pixel_format(), &preflight.native_format);
    assert_eq!(
        whole.info().source_color.cicp,
        cfg.clone().job().probe(file).unwrap().source_color.cicp
    );
    let mut rows = cfg
        .job()
        .streaming_decoder(Cow::Borrowed(file), &[])
        .unwrap();
    let (_, row) = rows.next_batch().unwrap().unwrap();
    assert_eq!(row.format(), whole.pixel_format());
    assert_eq!(row.row(0), whole.pixels().row(0));
    let r = f32::from_ne_bytes(row.row(0)[..4].try_into().unwrap());
    assert_eq!(r, 128.5 / 1024.0);
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_srgb_encoder_linearizes_one_shot_and_rows() {
    let cfg = zenbitmaps::HdrEncoderConfig::new()
        .with_sample_policy(zenbitmaps::HdrSamplePolicy::Quantize);
    let decl = EncodeDeclaration::new(1, 1, PixelFormat::RGB8_SRGB);
    let pixels = || PixelView::new(&[128; 3], 1, 1, 3, &formats::RGB8_SRGB).unwrap();
    let whole = cfg.clone().encode(pixels()).unwrap();
    let mut rows = cfg.job().row_encoder(&decl).unwrap();
    rows.push_rows(pixels()).unwrap();
    assert_eq!(whole.data(), rows.finish().unwrap().data());
    let raw = zenbitmaps::decode_hdr(
        whole.data(),
        &zenbitmaps::HdrDecoderConfig::new(),
        Unstoppable,
    )
    .unwrap();
    let r = f32::from_ne_bytes(
        raw.as_view().as_contiguous_bytes().unwrap()[..4]
            .try_into()
            .unwrap(),
    );
    assert!(r > 0.215 && r < 0.217, "linear red = {r}");
}

#[cfg(feature = "bmp")]
#[test]
fn bmp_files() {
    let cfg = zenbitmaps::BmpDecoderConfig::new();
    for (f, streams) in [
        ("pal1.bmp", Some(false)),
        ("pal4.bmp", Some(false)),
        ("pal4rle.bmp", Some(false)),
        ("pal8.bmp", Some(false)),
        ("pal8os2.bmp", Some(false)),
        ("pal8rle.bmp", Some(false)),
        ("pal8topdown.bmp", Some(true)),
        ("rgb16-565.bmp", Some(false)),
        ("rgb24.bmp", Some(false)),
        ("rgb32.bmp", Some(false)),
        ("rgba32abf.bmp", Some(false)),
    ] {
        check_file_with_streaming(f, cfg.clone(), &bmp_fixture(f), streams);
    }
    let rgb = noise(23 * 11 * 3, 9);
    let bmp =
        crate::pixel_fixtures::encode_bmp(&rgb, 23, 11, zenpixels::SampleLayout::RGB8, Unstoppable)
            .unwrap();
    check_file_with_streaming("encoded rgb24 (bottom-up)", cfg.clone(), &bmp, Some(false));

    // Synthetic top-down uncompressed BMPs: all stream before EOF!
    for (name, data) in [
        ("topdown 24bpp", make_topdown_bmp(23, 13, 24, 101)),
        ("topdown 32bpp", make_topdown_bmp(19, 11, 32, 102)),
        ("topdown pal8", make_topdown_bmp(25, 17, 8, 103)),
        ("topdown gray8", make_topdown_gray8_bmp(21, 9, 104)),
    ] {
        check_file_with_streaming(name, cfg.clone(), &data, Some(true));
    }
}

#[cfg(feature = "tga")]
#[test]
fn tga_files() {
    let default_cfg = zenbitmaps::TgaDecoderConfig::new();
    let fast_cfg = zenbitmaps::TgaDecoderConfig::new().with_extension_color(false);
    for f in ["gray8.tga", "rgb24.tga"] {
        check_file(f, default_cfg.clone(), &fixture(f));
        check_file(f, fast_cfg.clone(), &fixture(f));
    }
    let rgba = noise(19 * 7 * 4, 10);
    let tga = crate::pixel_fixtures::encode_tga(
        &rgba,
        19,
        7,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    check_file_with_streaming(
        "encoded rgba (bottom-up, default)",
        default_cfg.clone(),
        &tga,
        Some(false),
    );
    check_file_with_streaming(
        "encoded rgba (bottom-up, no-ext)",
        fast_cfg.clone(),
        &tga,
        Some(false),
    );

    // Synthetic TGA matrix: top-down/bottom-up, LTR/RTL, raw/RLE (with cross-row runs).
    // With default extension_color = true, incremental decoding waits for EOF to
    // inspect any TGA 2.0 footer (`streams_before_eof == Some(false)`). Opting out
    // with `with_extension_color(false)` preserves pre-EOF streaming on top-down files.
    for (name, data, fast_streams) in [
        (
            "topdown raw rgb24",
            make_tga(19, 11, 24, true, false, false, 201),
            true,
        ),
        (
            "topdown raw rgba32",
            make_tga(17, 9, 32, true, false, false, 202),
            true,
        ),
        (
            "topdown raw gray8",
            make_tga(23, 7, 8, true, false, false, 203),
            true,
        ),
        (
            "topdown rtl raw rgb24",
            make_tga(15, 9, 24, true, true, false, 204),
            true,
        ),
        (
            "bottomup rtl raw rgba32",
            make_tga(13, 8, 32, false, true, false, 205),
            false,
        ),
        (
            "topdown rle rgb24",
            make_tga(21, 13, 24, true, false, true, 206),
            true,
        ),
        (
            "topdown rle rgba32",
            make_tga(19, 11, 32, true, false, true, 207),
            true,
        ),
        (
            "topdown rtl rle rgba32",
            make_tga(17, 9, 32, true, true, true, 208),
            true,
        ),
        (
            "bottomup rle rgba32",
            make_tga(19, 11, 32, false, false, true, 209),
            false,
        ),
    ] {
        check_file_with_streaming(
            &format!("{name} (default)"),
            default_cfg.clone(),
            &data,
            Some(false),
        );
        check_file_with_streaming(
            &format!("{name} (no-ext)"),
            fast_cfg.clone(),
            &data,
            Some(fast_streams),
        );
    }
}

#[test]
fn input_limit_matches_one_shot() {
    let gray = noise(64 * 64, 11);
    let pgm = crate::pixel_fixtures::encode_pgm(
        &gray,
        64,
        64,
        zenpixels::SampleLayout::GRAY8,
        Unstoppable,
    )
    .unwrap();
    let limits = zencodec::ResourceLimits::none().with_max_input_bytes(100);
    let cfg = zenbitmaps::PnmDecoderConfig::new();
    assert!(
        cfg.clone()
            .job()
            .with_limits(limits)
            .decoder(Cow::Borrowed(&pgm), &[])
            .is_err()
    );
    let mut dec = cfg
        .job()
        .with_limits(limits)
        .dyn_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let err = drive_from_slice(&mut *dec, &pgm, &mut sink, None, 64).unwrap_err();
    assert!(
        matches!(err, DriveError::Step(StepError::Codec(_))),
        "{err:?}"
    );
}

// ── StillStreamPump end-to-end streaming transcodes ──────────────────────

#[cfg(any(feature = "qoi", feature = "bmp", feature = "hdr"))]
fn run_still_pump(
    dec: Box<zencodec::decode::DynIncrementalDecoder>,
    sink: EncoderSink<impl zencodec::encode::RowEncodeStart>,
    input: &[u8],
    chunk: usize,
) -> (Vec<u8>, usize, Option<bool>) {
    let opts = DriveOptions::new(0, chunk).with_output_flush_bytes(4096);
    let mut pump = StillStreamPump::new(dec, sink, opts);
    let mut out = Vec::new();
    let mut peak_pending = 0usize;
    let mut at = 0usize;
    loop {
        match pump.step(None).unwrap() {
            StillPumpEvent::NeedInput => {
                let end = (at + chunk).min(input.len());
                let is_eof = end == input.len();
                pump.supply_input(at as u64, &input[at..end], is_eof)
                    .unwrap();
                at = end;
            }
            StillPumpEvent::OutputReady | StillPumpEvent::Yield => {
                peak_pending = peak_pending.max(pump.pending_output().len());
                pump.take_output(&mut out);
            }
            StillPumpEvent::Done(_) => {
                peak_pending = peak_pending.max(pump.pending_output().len());
                pump.take_output(&mut out);
                break;
            }
            _ => {}
        }
    }
    let streams = pump.streams_before_eof();
    let (tail, _, _, _) = pump.finish().unwrap();
    out.extend_from_slice(tail.data());
    (out, peak_pending, streams)
}

#[test]
fn still_stream_pump_transcodes_match_one_shot() {
    // 1. PPM -> QOI (borrowed passthrough decode straight into streaming QOI encode)
    #[cfg(feature = "qoi")]
    {
        let (w, h) = (96u32, 64u32);
        let rgb = noise((w * h * 3) as usize, 301);
        let ppm = crate::pixel_fixtures::encode_ppm(
            &rgb,
            w,
            h,
            zenpixels::SampleLayout::RGB8,
            Unstoppable,
        )
        .unwrap();
        let expected_qoi = crate::pixel_fixtures::encode_qoi(
            &rgb,
            w,
            h,
            zenpixels::SampleLayout::RGB8,
            Unstoppable,
        )
        .unwrap();
        let dec = zenbitmaps::PnmDecoderConfig::new()
            .job()
            .dyn_incremental_decoder(&[])
            .unwrap();
        let sink = EncoderSink::new(zenbitmaps::QoiEncoderConfig::new().job());
        let (got, _, streams) = run_still_pump(dec, sink, &ppm, 1024);
        assert_eq!(streams, Some(true));
        assert_eq!(got, expected_qoi, "PPM -> QOI via StillStreamPump");
    }

    // 2. Top-down BMP -> PNM
    #[cfg(feature = "bmp")]
    {
        let bmp = make_topdown_bmp(64, 48, 24, 302);
        let want_px = one_shot(&zenbitmaps::BmpDecoderConfig::new(), &bmp).unwrap();
        let dec = zenbitmaps::BmpDecoderConfig::new()
            .job()
            .dyn_incremental_decoder(&[])
            .unwrap();
        let sink = EncoderSink::new(zenbitmaps::PnmEncoderConfig::new().job());
        let (got_ppm, _, streams) = run_still_pump(dec, sink, &bmp, 512);
        assert_eq!(streams, Some(true));
        let round = one_shot(&zenbitmaps::PnmDecoderConfig::new(), &got_ppm).unwrap();
        assert_eq!(round, want_px, "top-down BMP -> PPM via StillStreamPump");
    }

    // 3. Top-down RLE TGA -> QOI (default waits for TGA 2.0 footer; opting out streams before EOF)
    #[cfg(all(feature = "tga", feature = "qoi"))]
    {
        let tga = make_tga(64, 48, 32, true, false, true, 303);
        let want_px = one_shot(&zenbitmaps::TgaDecoderConfig::new(), &tga).unwrap();
        for (ext_color, expect_streams) in [(true, false), (false, true)] {
            let dec = zenbitmaps::TgaDecoderConfig::new()
                .with_extension_color(ext_color)
                .job()
                .dyn_incremental_decoder(&[])
                .unwrap();
            let sink = EncoderSink::new(zenbitmaps::QoiEncoderConfig::new().job());
            let (got_qoi, _, streams) = run_still_pump(dec, sink, &tga, 512);
            assert_eq!(streams, Some(expect_streams));
            let round = one_shot(&zenbitmaps::QoiDecoderConfig::new(), &got_qoi).unwrap();
            assert_eq!(
                round, want_px,
                "top-down RLE TGA -> QOI via StillStreamPump (extension_color={ext_color})"
            );
        }
    }

    // 4. HDR -> PNM (PFM/RGBF32) round-trip
    #[cfg(feature = "hdr")]
    {
        let (w, h) = (40u32, 24u32);
        let floats: Vec<u8> = noise((w * h * 3) as usize, 304)
            .iter()
            .flat_map(|&v| (v as f32 / 64.0).to_ne_bytes())
            .collect();
        let hdr = crate::pixel_fixtures::encode_hdr(
            &floats,
            w,
            h,
            zenpixels::SampleLayout::RGBF32,
            Unstoppable,
        )
        .unwrap();
        let want_px = one_shot(&zenbitmaps::HdrDecoderConfig::new(), &hdr).unwrap();
        let dec = zenbitmaps::HdrDecoderConfig::new()
            .job()
            .dyn_incremental_decoder(&[])
            .unwrap();
        let sink = EncoderSink::new(zenbitmaps::PnmEncoderConfig::new().job());
        let (got_pfm, _, streams) = run_still_pump(dec, sink, &hdr, 512);
        assert_eq!(streams, Some(true));
        let round = one_shot(&zenbitmaps::PnmDecoderConfig::new(), &got_pfm).unwrap();
        assert_eq!(round, want_px, "HDR -> PFM via StillStreamPump");
    }
}

// ── streaming encode ─────────────────────────────────────────────────────

/// Push `pixels` in strips through `RowEncoder`, draining `pending_output`
/// after each strip, and verifying `plan().timing` equals `expected_timing`.
fn stream_encode<C: EncoderConfig>(
    cfg: &C,
    pixels: &[u8],
    w: u32,
    h: u32,
    desc: &PixelFormat,
    strip: u32,
    expected_timing: OutputTiming,
) -> (Vec<u8>, usize)
where
    <C::Job as EncodeJob>::RowEnc: RowEncoder,
{
    let stride = w as usize * desc.layout().bytes_per_pixel();
    let decl = EncodeDeclaration::new(w, h, desc.clone());
    let mut enc = cfg.clone().job().row_encoder(&decl).unwrap();
    assert_eq!(enc.plan().timing, expected_timing);
    let mut out = Vec::new();
    let mut peak = 0;
    let mut y = 0;
    while y < h {
        let n = strip.min(h - y);
        let s = PixelView::new(
            &pixels[y as usize * stride..(y + n) as usize * stride],
            w,
            n,
            stride,
            desc,
        )
        .unwrap();
        enc.push_rows(s).unwrap();
        let pending = enc.pending_output();
        peak = peak.max(pending.len());
        out.extend_from_slice(pending);
        let n_out = pending.len();
        enc.consume_output(n_out);
        y += n;
    }
    out.extend_from_slice(&enc.finish().unwrap().into_vec());
    (out, peak)
}

fn check_stream<C: EncoderConfig>(
    name: &str,
    cfg: C,
    pixels: &[u8],
    w: u32,
    h: u32,
    desc: &PixelFormat,
    expected: &[u8],
) where
    <C::Job as EncodeJob>::RowEnc: RowEncoder,
{
    assert!(C::capabilities().streaming_output(), "{name}");
    for strip in [1u32, 3, h] {
        let (out, peak) =
            stream_encode(&cfg, pixels, w, h, desc, strip, OutputTiming::streaming(0));
        assert_eq!(out, expected, "{name} strip {strip}");
        let row_out = expected.len() / h as usize + 1;
        assert!(
            peak <= 256 + strip as usize * row_out * 2,
            "{name} strip {strip}: {peak} bytes pending"
        );
    }
    // Strided strips (rows padded apart) are written a row at a time, with
    // no gathering copy; the bytes are the same.
    let row_bytes = w as usize * desc.layout().bytes_per_pixel();
    // Three pixels of padding: a stride must hold whole pixels.
    let padded_stride = row_bytes + 3 * desc.layout().bytes_per_pixel();
    let mut padded = vec![0xEEu8; padded_stride * h as usize];
    for y in 0..h as usize {
        padded[y * padded_stride..][..row_bytes]
            .copy_from_slice(&pixels[y * row_bytes..][..row_bytes]);
    }
    let decl = EncodeDeclaration::new(w, h, desc.clone());
    for strip in [1u32, 3, h] {
        let mut enc = cfg.clone().job().row_encoder(&decl).unwrap();
        let mut out = Vec::new();
        let mut y = 0;
        loop {
            out.extend_from_slice(enc.pending_output());
            let n = enc.pending_output().len();
            enc.consume_output(n);
            if y == h {
                break;
            }
            let n = strip.min(h - y);
            let s = PixelView::new(
                &padded[y as usize * padded_stride..],
                w,
                n,
                padded_stride,
                desc,
            )
            .unwrap();
            enc.push_rows(s).unwrap();
            y += n;
        }
        out.extend_from_slice(enc.finish().unwrap().data());
        assert_eq!(out, expected, "{name} strided strips of {strip}");
    }
    // Declared height is enforced.
    let stride = w as usize * desc.layout().bytes_per_pixel();
    let short_decl = EncodeDeclaration::new(w, h - 1, desc.clone());
    let mut enc = cfg.clone().job().row_encoder(&short_decl).unwrap();
    let all = PixelView::new(pixels, w, h, stride, desc).unwrap();
    assert!(
        enc.push_rows(all).is_err(),
        "{name}: more rows than declared"
    );
}

#[test]
fn pnm_streams_byte_identical() {
    let (w, h) = (23u32, 9u32);
    let cfg = zenbitmaps::PnmEncoderConfig::new();
    let rgb = noise((w * h * 3) as usize, 1);
    let ppm =
        crate::pixel_fixtures::encode_ppm(&rgb, w, h, zenpixels::SampleLayout::RGB8, Unstoppable)
            .unwrap();
    check_stream("P6", cfg.clone(), &rgb, w, h, &formats::RGB8_SRGB, &ppm);
    let rgba = noise((w * h * 4) as usize, 2);
    let pam =
        crate::pixel_fixtures::encode_pam(&rgba, w, h, zenpixels::SampleLayout::RGBA8, Unstoppable)
            .unwrap();
    check_stream("P7", cfg.clone(), &rgba, w, h, &formats::RGBA8_SRGB, &pam);
    let gray = noise((w * h) as usize, 3);
    let pgm =
        crate::pixel_fixtures::encode_pgm(&gray, w, h, zenpixels::SampleLayout::GRAY8, Unstoppable)
            .unwrap();
    check_stream("P5", cfg.clone(), &gray, w, h, &formats::GRAY8_SRGB, &pgm);
    // PFM is bottom-up: rows wait for finish and match `encode`.
    let floats: Vec<u8> = noise((w * h * 3) as usize, 4)
        .iter()
        .flat_map(|&v| (v as f32 / 255.0).to_ne_bytes())
        .collect();
    let desc = &formats::RGBF32_LINEAR;
    let one = cfg
        .clone()
        .job()
        .encoder()
        .unwrap()
        .encode(PixelView::new(&floats, w, h, w as usize * 12, desc).unwrap())
        .unwrap()
        .into_vec();
    let (out, peak) = stream_encode(&cfg, &floats, w, h, desc, 4, OutputTiming::AT_FINISH);
    assert_eq!(out, one);
    assert_eq!(peak, 0);
    zencodec_testkit::check_streaming_output_honesty(
        cfg,
        zenbitmaps::PnmDecoderConfig::new(),
        &zencodec_testkit::TestImage::rgba8_gradient(40, 24),
    )
    .unwrap();
}

#[test]
fn farbfeld_streams_byte_identical() {
    let (w, h) = (17u32, 6u32);
    let cfg = zenbitmaps::FarbfeldEncoderConfig::new();
    let rgba = noise((w * h * 4) as usize, 5);
    let ff = crate::pixel_fixtures::encode_farbfeld(
        &rgba,
        w,
        h,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();
    check_stream(
        "farbfeld",
        cfg.clone(),
        &rgba,
        w,
        h,
        &formats::RGBA8_SRGB,
        &ff,
    );
    zencodec_testkit::check_streaming_output_honesty(
        cfg,
        zenbitmaps::FarbfeldDecoderConfig::new(),
        &zencodec_testkit::TestImage::rgba8_gradient(40, 24),
    )
    .unwrap();
}

#[cfg(feature = "hdr")]
#[test]
fn hdr_streams_byte_identical() {
    let cfg = zenbitmaps::HdrEncoderConfig::new()
        .with_sample_policy(zenbitmaps::HdrSamplePolicy::Quantize);
    for (w, h) in [(5u32, 4u32), (37, 9)] {
        let floats: Vec<u8> = noise((w * h * 3) as usize, w)
            .iter()
            .flat_map(|&v| (v as f32 / 64.0).to_ne_bytes())
            .collect();
        let hdr = crate::pixel_fixtures::encode_hdr(
            &floats,
            w,
            h,
            zenpixels::SampleLayout::RGBF32,
            Unstoppable,
        )
        .unwrap();
        check_stream(
            &format!("HDR {w}x{h}"),
            cfg.clone(),
            &floats,
            w,
            h,
            &formats::RGBF32_LINEAR,
            &hdr,
        );
    }
    zencodec_testkit::check_streaming_output_honesty(
        cfg,
        zenbitmaps::HdrDecoderConfig::new(),
        &zencodec_testkit::TestImage::rgb8_gradient(40, 24),
    )
    .unwrap();
}

/// TGA and BMP store rows bottom-up: `plan_encode` / `row_encoder` report
/// `AT_FINISH` + `InputRetention::FullFrame`, nothing is pending before
/// `finish`, and the file equals the one-shot encode.
#[cfg(all(feature = "bmp", feature = "tga"))]
#[test]
fn bottom_up_formats_report_at_finish() {
    let (w, h) = (13u32, 7u32);
    let rgba = noise((w * h * 4) as usize, 9);
    let desc = &formats::RGBA8_SRGB;
    let tga = zenbitmaps::TgaEncoderConfig::new();
    let (out, peak) = stream_encode(&tga, &rgba, w, h, desc, 3, OutputTiming::AT_FINISH);
    assert_eq!(peak, 0);
    let s = PixelView::new(&rgba, w, h, w as usize * 4, desc).unwrap();
    let one = tga.clone().job().encoder().unwrap().encode(s).unwrap();
    assert_eq!(out, one.into_vec());

    let decl = EncodeDeclaration::new(w, h, desc.clone());
    let bmp = zenbitmaps::BmpEncoderConfig::new()
        .job()
        .row_encoder(&decl)
        .unwrap();
    assert_eq!(bmp.plan().timing, OutputTiming::AT_FINISH);
    assert_eq!(bmp.plan().retention, InputRetention::FullFrame);
    assert!(bmp.pending_output().is_empty());
}

/// BMP rows accumulate and `finish` runs the one-shot encode on them: the
/// same bytes for strided strips, including the dead-alpha narrowing the
/// one-shot path applies. A declaration the rows then contradict refuses.
#[cfg(feature = "bmp")]
#[test]
fn bmp_rows_match_one_shot_and_hold_to_the_declaration() {
    let (w, h) = (13u32, 7u32);
    let row = w as usize * 4;
    // Two pixels of padding: PixelView strides are pixel-aligned.
    let stride = row + 8;
    let mut opaque = noise(stride * h as usize, 21);
    for y in 0..h as usize {
        for x in 0..w as usize {
            opaque[y * stride + x * 4 + 3] = 255;
        }
    }
    for (what, data) in [
        ("noise", noise(stride * h as usize, 22)),
        ("opaque", opaque),
    ] {
        let desc = &formats::RGBA8_SRGB;
        let all = PixelView::new(&data, w, h, stride, desc).unwrap();
        let cfg = zenbitmaps::BmpEncoderConfig::new();
        let one = cfg.clone().job().encoder().unwrap().encode(all).unwrap();
        let decl = EncodeDeclaration::new(w, h, desc.clone());
        for strip in [1u32, 3, 7] {
            let mut enc = cfg.clone().job().row_encoder(&decl).unwrap();
            assert_eq!(enc.plan().timing, OutputTiming::AT_FINISH);
            let mut y = 0;
            while y < h {
                let n = strip.min(h - y);
                let rows =
                    PixelView::new(&data[y as usize * stride..], w, n, stride, desc).unwrap();
                enc.push_rows(rows).unwrap();
                assert!(enc.pending_output().is_empty());
                y += n;
            }
            let out = enc.finish().unwrap();
            assert_eq!(out.data(), one.data(), "{what} strip={strip}");
        }
    }

    let data = noise(row * h as usize, 23);
    let desc = &formats::RGBA8_SRGB;
    let rows = |n: u32| PixelView::new(&data, w, n, row, desc).unwrap();
    let row_enc = |rw: u32, rh: u32, fmt: PixelFormat| {
        let decl = EncodeDeclaration::new(rw, rh, fmt);
        zenbitmaps::BmpEncoderConfig::new().job().row_encoder(&decl)
    };
    let mut wide = row_enc(w + 1, h, desc.clone()).unwrap();
    assert!(
        wide.push_rows(rows(1)).is_err(),
        "width differs from declaration"
    );
    let mut long = row_enc(w, 2, desc.clone()).unwrap();
    assert!(long.push_rows(rows(3)).is_err(), "more rows than declared");
    let mut short = row_enc(w, h, desc.clone()).unwrap();
    short.push_rows(rows(2)).unwrap();
    assert!(short.finish().is_err(), "fewer rows than declared");
    assert!(
        row_enc(w, h, PixelFormat::RGBA16_SRGB).is_err(),
        "BMP stores no 16-bit RGBA"
    );
    // Gray8 is supported uniformly across direct, one-shot, and row encoders.
    let gray_data = noise((w * h) as usize, 24);
    let gray_view = PixelView::new(&gray_data, w, h, w as usize, &formats::GRAY8_SRGB).unwrap();
    let gray_direct = zenbitmaps::encode_bmp(
        gray_view.clone(),
        &zenbitmaps::BmpEncoderConfig::new(),
        Unstoppable,
    )
    .unwrap();
    let mut gray_rows = row_enc(w, h, PixelFormat::GRAY8_SRGB).unwrap();
    gray_rows.push_rows(gray_view).unwrap();
    assert_eq!(gray_rows.finish().unwrap().data(), gray_direct.as_slice());
    assert!(
        row_enc(w, h, desc.clone()).unwrap().finish().is_err(),
        "finish without rows"
    );
}

/// `max_output_bytes` bounds the whole file on every path, streamed bytes
/// already handed out included.
#[test]
fn output_limit_enforced_on_both_paths() {
    let (w, h) = (64u32, 64u32);
    let rgb = noise((w * h * 3) as usize, 7);
    let cfg = zenbitmaps::PnmEncoderConfig::new();
    let total =
        crate::pixel_fixtures::encode_ppm(&rgb, w, h, zenpixels::SampleLayout::RGB8, Unstoppable)
            .unwrap()
            .len() as u64;
    let decl = EncodeDeclaration::new(w, h, PixelFormat::RGB8_SRGB);
    let stream = |max: u64| -> Result<(), Box<dyn std::error::Error>> {
        let mut enc = cfg
            .clone()
            .job()
            .with_limits(zencodec::ResourceLimits::none().with_max_output(max))
            .row_encoder(&decl)?;
        for y in 0..h as usize {
            let n = enc.pending_output().len();
            enc.consume_output(n);
            let s = PixelView::new(&rgb[y * 192..(y + 1) * 192], w, 1, 192, &formats::RGB8_SRGB)?;
            enc.push_rows(s)?;
        }
        enc.finish()?;
        Ok(())
    };
    assert!(stream(total).is_ok());
    assert!(
        stream(total - 1).is_err(),
        "streamed bytes count toward the limit"
    );
    let whole = PixelView::new(&rgb, w, h, 192, &formats::RGB8_SRGB).unwrap();
    let limited_one = |max: u64| {
        cfg.clone()
            .job()
            .with_limits(zencodec::ResourceLimits::none().with_max_output(max))
            .encoder()
            .unwrap()
    };
    assert!(limited_one(total).encode(whole.clone()).is_ok());
    assert!(
        limited_one(total - 1).encode(whole).is_err(),
        "one-shot too"
    );
}

fn assert_preferred_decode<C: DecoderConfig + 'static>(
    cfg: C,
    data: &[u8],
    preferred: PixelFormat,
) {
    use zencodec::decode::StreamingDecode;
    let preference = [preferred.clone()];
    let whole = cfg
        .clone()
        .job()
        .decoder(Cow::Borrowed(data), &preference)
        .unwrap()
        .decode()
        .unwrap();
    let view = whole.pixels();
    assert_eq!(view.format().layout(), preferred.layout());
    let active: Vec<_> = (0..view.height())
        .flat_map(|y| view.row(y).to_vec())
        .collect();

    let erased = &cfg as &dyn zencodec::decode::DynDecoderConfig;
    let decoded = erased
        .dyn_job()
        .into_decoder(Cow::Borrowed(data), &preference)
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(decoded.pixel_format(), whole.pixel_format());
    for y in 0..view.height() {
        assert_eq!(decoded.pixels().row(y), view.row(y));
    }

    let mut pushed = CollectSink::new();
    let info = cfg
        .clone()
        .job()
        .push_decoder(Cow::Borrowed(data), &mut pushed, &preference)
        .unwrap();
    assert_eq!(info.native_format, *view.format());
    assert_eq!(pushed.bytes(), active);

    let mut inc = cfg
        .clone()
        .job()
        .dyn_incremental_decoder(&preference)
        .unwrap();
    let mut sink = CollectSink::new();
    let (info, _) = drive_from_slice(&mut *inc, data, &mut sink, None, 1).unwrap();
    assert_eq!(info.native_format, *view.format());
    assert_eq!(inc.output_pixel_format().as_ref(), Some(view.format()));
    assert_eq!(of_sink(&sink), of_sink(&pushed));

    if C::capabilities().streaming() {
        let mut pull = cfg
            .job()
            .streaming_decoder(Cow::Borrowed(data), &preference)
            .unwrap();
        let mut y = 0;
        while let Some((first, rows)) = pull.next_batch().unwrap() {
            assert_eq!(first, y);
            assert_eq!(rows.format(), view.format());
            for r in 0..rows.height() {
                assert_eq!(rows.row(r), view.row(y));
                y += 1;
            }
        }
        assert_eq!(y, view.height());
    }
}

#[test]
fn preferred_decode_is_lossless_and_agrees_across_delivery_paths() {
    let p6 = b"P6\n2 1\n255\n\x14\x50\x8c\xb4\x28\x64";
    let c = zenbitmaps::PnmDecoderConfig::new;
    assert_preferred_decode(c(), p6, PixelFormat::BGRA8_SRGB);
    assert_preferred_decode(
        c(),
        b"P3\n2 1\n255\n20 80 140 180 40 100",
        PixelFormat::BGRA8_SRGB,
    );
    let deep = b"P6\n1 1\n65535\n\x12\x34\x56\x78\x9a\xbc";
    let prefer = [PixelFormat::RGB8_SRGB];
    let native = c().decode(deep).unwrap();
    let whole = c()
        .job()
        .decoder(Cow::Borrowed(deep), &prefer)
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(whole.pixel_format(), &PixelFormat::RGB16_SRGB);
    assert_eq!(whole.pixels().row(0), native.pixels().row(0));
    assert_eq!(
        c().job().probe(p6).unwrap().source_color.cicp,
        c().decode(p6).unwrap().info().source_color.cicp
    );

    let capped = c()
        .job()
        .with_limits(zencodec::ResourceLimits::none().with_max_memory(6));
    let prefer = [PixelFormat::BGRA8_SRGB];
    let error = capped
        .decoder(Cow::Borrowed(p6), &prefer)
        .unwrap()
        .decode()
        .unwrap_err();
    assert!(matches!(
        error.error().category(),
        zencodec::ErrorCategory::Resource(_)
    ));
    let mut sink = CollectSink::new();
    let error = c()
        .job()
        .with_limits(zencodec::ResourceLimits::none().with_max_memory(6))
        .push_decoder(Cow::Borrowed(p6), &mut sink, &prefer)
        .unwrap_err();
    assert!(matches!(
        error.error().category(),
        zencodec::ErrorCategory::Resource(_)
    ));
    assert!(sink.pixel_format().is_none());

    assert_preferred_decode(
        zenbitmaps::FarbfeldDecoderConfig::new(),
        &fixture("rgba16.ff"),
        PixelFormat::RGBAF32_LINEAR,
    );
    #[cfg(feature = "bmp")]
    assert_preferred_decode(
        zenbitmaps::BmpDecoderConfig::new(),
        &fixture("rgb24.bmp"),
        PixelFormat::BGRA8_SRGB,
    );
    #[cfg(feature = "qoi")]
    {
        let mut data = fixture("rgb8.qoi");
        data[13] = 1;
        assert_preferred_decode(
            zenbitmaps::QoiDecoderConfig::new(),
            &data,
            PixelFormat::BGRA8_SRGB,
        );
        let out = zenbitmaps::QoiDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(&data), &prefer)
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(
            out.pixel_format().transfer(),
            Some(zenpixels::Transfer::Linear)
        );
    }
    #[cfg(feature = "tga")]
    assert_preferred_decode(
        zenbitmaps::TgaDecoderConfig::new(),
        &fixture("rgb24.tga"),
        PixelFormat::BGRA8_SRGB,
    );
    #[cfg(feature = "hdr")]
    assert_preferred_decode(
        zenbitmaps::HdrDecoderConfig::new(),
        &fixture("float.hdr"),
        PixelFormat::RGBAF32_LINEAR,
    );
}
