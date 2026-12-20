//! Low-memory streaming decode proofs using a counting global allocator:
//!
//! 1. **Zero steady-state per-strip allocations** on 512×256 images for BOTH
//!    `dyn_incremental_decoder` AND `push_decoder` across all streaming formats:
//!    PNM (P5/P6/P7 borrowed zero-copy `push_rows`, P4, P6 16-bit, PFM bottom-up),
//!    farbfeld, HDR RLE, QOI RGBA, BMP (top-down RGB24, bottom-up RGB24,
//!    top-down pal8, bottom-up pal4, rgb16-565, rgba32), and TGA (top-down RGB24,
//!    bottom-up RGBA32, top-down RLE RGBA32).
//! 2. **Bounded O(strip) peak memory** (`peak_bytes < frame_bytes / 4` on
//!    512×512) for `push_decoder`, `StillStreamPump` transcode into `EncoderSink`,
//!    `HdrStreamingDecoder`, and `TgaStreamingDecoder`.
//!
//! The counting allocator is process-wide, so this file holds a single test.
#![cfg(all(feature = "pnm", feature = "farbfeld"))]
#![cfg(all(feature = "zencodec", feature = "std"))]

#[path = "support/pixels.rs"]
mod pixel_fixtures;

use std::alloc::{GlobalAlloc, Layout, System};
use std::borrow::Cow;
use std::num::NonZeroU32;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicUsize, Ordering};

use enough::Unstoppable;
#[cfg(any(feature = "hdr", feature = "tga"))]
use zencodec::decode::StreamingDecode;
use zencodec::decode::{
    BatchMeta, DecodeJob, DecodeRowSink, DecoderConfig, Event, Input, RowStrip, SinkError,
};
#[cfg(feature = "qoi")]
use zencodec::encode::EncoderConfig;
#[cfg(feature = "qoi")]
use zencodec_io::{DriveOptions, EncoderSink, StillPumpEvent, StillStreamPump};
use zenpixels::{PixelFormat, PixelView, PixelViewMut};

/// Tracking allocator recording both total allocation count and peak live bytes
/// during a measurement window.
struct TrackingAlloc;

static TRACKING: AtomicBool = AtomicBool::new(false);
static ALLOC_COUNT: AtomicUsize = AtomicUsize::new(0);
static LIVE_BYTES: AtomicIsize = AtomicIsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for TrackingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() && TRACKING.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            let live = LIVE_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed)
                + layout.size() as isize;
            if live > 0 {
                PEAK_BYTES.fetch_max(live as usize, Ordering::Relaxed);
            }
        }
        ptr
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc_zeroed(layout) };
        if !ptr.is_null() && TRACKING.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            let live = LIVE_BYTES.fetch_add(layout.size() as isize, Ordering::Relaxed)
                + layout.size() as isize;
            if live > 0 {
                PEAK_BYTES.fetch_max(live as usize, Ordering::Relaxed);
            }
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        if TRACKING.load(Ordering::Relaxed) {
            LIVE_BYTES.fetch_sub(layout.size() as isize, Ordering::Relaxed);
        }
        unsafe { System.dealloc(ptr, layout) };
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new_ptr = unsafe { System.realloc(ptr, layout, new_size) };
        if !new_ptr.is_null() && TRACKING.load(Ordering::Relaxed) {
            ALLOC_COUNT.fetch_add(1, Ordering::Relaxed);
            let delta = new_size as isize - layout.size() as isize;
            let live = LIVE_BYTES.fetch_add(delta, Ordering::Relaxed) + delta;
            if live > 0 {
                PEAK_BYTES.fetch_max(live as usize, Ordering::Relaxed);
            }
        }
        new_ptr
    }
}

#[global_allocator]
static GLOBAL: TrackingAlloc = TrackingAlloc;

fn reset_tracking() {
    TRACKING.store(false, Ordering::SeqCst);
    ALLOC_COUNT.store(0, Ordering::SeqCst);
    LIVE_BYTES.store(0, Ordering::SeqCst);
    PEAK_BYTES.store(0, Ordering::SeqCst);
}

fn measure_allocs<R>(f: impl FnOnce() -> R) -> (R, usize, usize) {
    reset_tracking();
    TRACKING.store(true, Ordering::SeqCst);
    let r = f();
    TRACKING.store(false, Ordering::SeqCst);
    (
        r,
        ALLOC_COUNT.load(Ordering::SeqCst),
        PEAK_BYTES.load(Ordering::SeqCst),
    )
}

/// Reusable strip sink with a fixed `max_buffer_rows` cap that hashes every
/// pixel byte it receives without retaining the frame.
struct StripHashSink {
    cap: NonZeroU32,
    buf: Vec<u8>,
    format: Option<PixelFormat>,
    width: u32,
    height: u32,
    bpp: usize,
    strips_provided: usize,
    strips_pushed_borrowed: usize,
    rows_received: u32,
    hash: u64,
    /// Allocation count recorded between strip 2 and strip 3 (steady state).
    steady_strip_allocs: usize,
    counting_steady: bool,
    steady_start_allocs: usize,
}

impl StripHashSink {
    fn new(cap: u32) -> Self {
        Self {
            cap: NonZeroU32::new(cap).unwrap(),
            buf: Vec::new(),
            format: None,
            width: 0,
            height: 0,
            bpp: 0,
            strips_provided: 0,
            strips_pushed_borrowed: 0,
            rows_received: 0,
            hash: 0xcbf2_9ce4_8422_2325,
            steady_strip_allocs: 0,
            counting_steady: false,
            steady_start_allocs: 0,
        }
    }

    fn mix(&mut self, bytes: &[u8]) {
        // Sample-mix to stay fast while forcing the optimizer to materialize writes.
        let mut h = self.hash;
        for &b in bytes.iter().step_by(17) {
            h ^= b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
        self.hash = h;
    }

    fn total_strips(&self) -> usize {
        self.strips_provided + self.strips_pushed_borrowed
    }
}

impl DecodeRowSink for StripHashSink {
    fn max_buffer_rows(&self) -> NonZeroU32 {
        self.cap
    }

    fn begin(&mut self, width: u32, height: u32, format: PixelFormat) -> Result<(), SinkError> {
        self.width = width;
        self.height = height;
        self.bpp = format.layout().bytes_per_pixel();
        self.format = Some(format);
        let need = width as usize * self.cap.get() as usize * self.bpp;
        // Pre-allocate the single reusable strip buffer outside steady-state counting.
        self.buf.resize(need, 0);
        Ok(())
    }

    fn provide_next_buffer(
        &mut self,
        strip: RowStrip,
        _format: &PixelFormat,
    ) -> Result<PixelViewMut<'_>, SinkError> {
        let idx = self.total_strips();
        if idx == 3 && self.counting_steady {
            self.steady_strip_allocs =
                ALLOC_COUNT.load(Ordering::Relaxed) - self.steady_start_allocs;
            self.counting_steady = false;
        }
        let stride = self.width as usize * self.bpp;
        let len = stride * strip.height as usize;
        if idx == 2 {
            self.steady_start_allocs = ALLOC_COUNT.load(Ordering::Relaxed);
            self.counting_steady = true;
        }
        self.strips_provided += 1;
        self.rows_received += strip.height;
        let fmt = self.format.as_ref().expect("begin before provide");
        PixelViewMut::new(&mut self.buf[..len], strip.width, strip.height, stride, fmt)
            .map_err(|e| Box::new(e) as SinkError)
    }

    fn push_rows(&mut self, _meta: BatchMeta, rows: PixelView<'_>) -> Result<(), SinkError> {
        let idx = self.total_strips();
        if idx == 3 && self.counting_steady {
            self.steady_strip_allocs =
                ALLOC_COUNT.load(Ordering::Relaxed) - self.steady_start_allocs;
            self.counting_steady = false;
        }
        if idx == 2 {
            self.steady_start_allocs = ALLOC_COUNT.load(Ordering::Relaxed);
            self.counting_steady = true;
        }
        self.strips_pushed_borrowed += 1;
        self.rows_received += rows.height();
        if let Some(bytes) = rows.as_contiguous_bytes() {
            self.mix(bytes);
        } else {
            for y in 0..rows.height() {
                self.mix(rows.row(y));
            }
        }
        Ok(())
    }

    fn finish(&mut self) -> Result<(), SinkError> {
        if self.counting_steady {
            self.steady_strip_allocs =
                ALLOC_COUNT.load(Ordering::Relaxed) - self.steady_start_allocs;
            self.counting_steady = false;
        }
        // Touch buffer bytes from provided strips so nothing is optimized away.
        if self.strips_provided > 0 && !self.buf.is_empty() {
            let sample = self.buf[0];
            self.mix(&[sample]);
        }
        Ok(())
    }
}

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

#[cfg(feature = "bmp")]
fn make_bmp(w: u32, h: u32, bpp: u16, top_down: bool, bitfields_565: bool, seed: u32) -> Vec<u8> {
    let in_stride = ((w as usize * bpp as usize).div_ceil(8) + 3) & !3;
    let pixel_bytes = in_stride * h as usize;
    let palette_entries = match bpp {
        4 => 16usize,
        8 => 256usize,
        _ => 0usize,
    };
    let palette_bytes = palette_entries * 4;
    let masks_bytes = if bitfields_565 { 12usize } else { 0usize };
    let offset = 14 + 40 + masks_bytes + palette_bytes;
    let file_size = offset + pixel_bytes;

    let mut buf = Vec::with_capacity(file_size);
    buf.extend_from_slice(b"BM");
    buf.extend_from_slice(&(file_size as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    buf.extend_from_slice(&(offset as u32).to_le_bytes());
    buf.extend_from_slice(&40u32.to_le_bytes());
    buf.extend_from_slice(&(w as i32).to_le_bytes());
    let h_field = if top_down { -(h as i32) } else { h as i32 };
    buf.extend_from_slice(&h_field.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes());
    buf.extend_from_slice(&bpp.to_le_bytes());
    let comp = if bitfields_565 { 3u32 } else { 0u32 };
    buf.extend_from_slice(&comp.to_le_bytes());
    buf.extend_from_slice(&(pixel_bytes as u32).to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&2835u32.to_le_bytes());
    buf.extend_from_slice(&(palette_entries as u32).to_le_bytes());
    buf.extend_from_slice(&0u32.to_le_bytes());
    if bitfields_565 {
        buf.extend_from_slice(&0xF800u32.to_le_bytes());
        buf.extend_from_slice(&0x07E0u32.to_le_bytes());
        buf.extend_from_slice(&0x001Fu32.to_le_bytes());
    }
    for i in 0..palette_entries {
        let v = (i * 255 / palette_entries.max(1)) as u8;
        buf.extend_from_slice(&[v, v.wrapping_mul(3), v.wrapping_mul(5), 0]);
    }
    buf.extend_from_slice(&noise(pixel_bytes, seed));
    buf
}

#[cfg(feature = "tga")]
fn make_tga(w: u16, h: u16, bpp: u8, top_down: bool, rle: bool, seed: u32) -> Vec<u8> {
    let channels = (bpp / 8) as usize;
    let mut out = vec![0u8; 18];
    out[2] = if rle { 10 } else { 2 };
    out[12..14].copy_from_slice(&w.to_le_bytes());
    out[14..16].copy_from_slice(&h.to_le_bytes());
    out[16] = bpp;
    out[17] = (if channels == 4 { 8 } else { 0 }) | (if top_down { 0x20 } else { 0 });
    let total_px = w as usize * h as usize;
    let raw = noise(total_px * channels, seed);
    if !rle {
        out.extend_from_slice(&raw);
    } else {
        let mut px = 0usize;
        let mut i = 0usize;
        while px < total_px {
            let len = ((i * 7 + 3) % 19 + 1).min(total_px - px).min(128);
            if i.is_multiple_of(2) {
                out.push(0x80 | (len as u8 - 1));
                out.extend_from_slice(&raw[px * channels..(px + 1) * channels]);
            } else {
                out.push(len as u8 - 1);
                out.extend_from_slice(&raw[px * channels..(px + len) * channels]);
            }
            px += len;
            i += 1;
        }
    }
    out
}

/// Drive a `DynIncrementalDecoder` directly over `data` (zero driver window allocs)
/// and count steady-state allocations during strip 3.
fn measure_incremental_steady<C: DecoderConfig>(
    cfg: C,
    data: &[u8],
    cap_rows: u32,
) -> (usize, usize, usize) {
    let mut dec = cfg.job().dyn_incremental_decoder(&[]).unwrap();
    let mut sink = StripHashSink::new(cap_rows);
    let total = data.len() as u64;
    let mut at = 0usize;
    let mut strip_idx = 0usize;
    let mut steady_allocs = 0usize;

    loop {
        let input = Input::new(at as u64, &data[at..]).with_total_len(total);
        let tracking_this_strip = strip_idx == 2;
        if tracking_this_strip {
            reset_tracking();
            TRACKING.store(true, Ordering::SeqCst);
        }
        let p = dec.step(input, &mut sink, None).unwrap();
        if tracking_this_strip {
            TRACKING.store(false, Ordering::SeqCst);
            steady_allocs = ALLOC_COUNT.load(Ordering::SeqCst);
        }
        at = at.saturating_add(p.consumed).min(data.len());
        match p.event {
            Event::Done(_) => break,
            Event::Rows { .. } => strip_idx += 1,
            Event::Need => {
                if let Some(off) = dec.requested()[0].offset() {
                    at = off as usize;
                }
            }
            _ => {}
        }
    }
    assert!(
        strip_idx >= 4,
        "expected at least 4 strips, got {strip_idx}"
    );
    (
        steady_allocs,
        sink.strips_pushed_borrowed,
        sink.strips_provided,
    )
}

/// Measure `push_decoder` steady-state allocations on strip 3.
fn measure_push_steady<C: DecoderConfig>(
    cfg: C,
    data: &[u8],
    cap_rows: u32,
) -> (usize, usize, usize) {
    let mut sink = StripHashSink::new(cap_rows);
    let (_, _, _) = measure_allocs(|| {
        cfg.job()
            .push_decoder(Cow::Borrowed(data), &mut sink, &[])
            .unwrap()
    });
    assert!(
        sink.total_strips() >= 4,
        "expected >= 4 strips, got {}",
        sink.total_strips()
    );
    (
        sink.steady_strip_allocs,
        sink.strips_pushed_borrowed,
        sink.strips_provided,
    )
}

#[test]
fn streaming_decoders_zero_steady_allocs_and_bounded_peak_ram() {
    // ── Part 1: 0 steady-state per-strip allocations on 512×256 ──────────
    let (w, h) = (512u32, 256u32);
    let cap = 16u32; // 16 strips of 16 rows

    let gray = noise((w * h) as usize, 1);
    let rgb = noise((w * h * 3) as usize, 2);
    let rgba = noise((w * h * 4) as usize, 3);
    let pgm =
        crate::pixel_fixtures::encode_pgm(&gray, w, h, zenpixels::SampleLayout::GRAY8, Unstoppable)
            .unwrap();
    let ppm =
        crate::pixel_fixtures::encode_ppm(&rgb, w, h, zenpixels::SampleLayout::RGB8, Unstoppable)
            .unwrap();
    let pam =
        crate::pixel_fixtures::encode_pam(&rgba, w, h, zenpixels::SampleLayout::RGBA8, Unstoppable)
            .unwrap();

    let mut p4 = format!("P4\n{w} {h}\n").into_bytes();
    p4.extend(noise((w as usize / 8) * h as usize, 4));

    let mut p6_16 = format!("P6\n{w} {h}\n65535\n").into_bytes();
    p6_16.extend(noise((w * h * 6) as usize, 5));

    let pfm_floats: Vec<u8> = noise((w * h * 3) as usize, 6)
        .iter()
        .flat_map(|&v| (v as f32 / 255.0).to_ne_bytes())
        .collect();
    let pfm = crate::pixel_fixtures::encode_pfm(
        &pfm_floats,
        w,
        h,
        zenpixels::SampleLayout::RGBF32,
        Unstoppable,
    )
    .unwrap();

    let ff = crate::pixel_fixtures::encode_farbfeld(
        &rgba,
        w,
        h,
        zenpixels::SampleLayout::RGBA8,
        Unstoppable,
    )
    .unwrap();

    #[allow(clippy::type_complexity)]
    let check_zero = |name: &str,
                      inc: (usize, usize, usize),
                      push: (usize, usize, usize),
                      expect_borrowed: bool| {
        eprintln!(
            "[decode-steady-allocs] {name:<26} inc_allocs={} push_allocs={} borrowed={} provided={}",
            inc.0, push.0, inc.1, inc.2
        );
        assert_eq!(
            inc.0, 0,
            "{name}: dyn_incremental_decoder allocated on strip 3"
        );
        assert_eq!(push.0, 0, "{name}: push_decoder allocated on strip 3");
        if expect_borrowed {
            assert!(
                inc.1 > 0 && inc.2 == 0,
                "{name}: expected zero-copy borrowed push_rows (borrowed={}, provided={})",
                inc.1,
                inc.2
            );
            assert!(
                push.1 > 0 && push.2 == 0,
                "{name}: expected zero-copy borrowed push_rows on push_decoder"
            );
        }
    };

    let pnm_cfg = zenbitmaps::PnmDecoderConfig::new();
    check_zero(
        "PNM P5 (borrowed)",
        measure_incremental_steady(pnm_cfg.clone(), &pgm, cap),
        measure_push_steady(pnm_cfg.clone(), &pgm, cap),
        true,
    );
    check_zero(
        "PNM P6 (borrowed)",
        measure_incremental_steady(pnm_cfg.clone(), &ppm, cap),
        measure_push_steady(pnm_cfg.clone(), &ppm, cap),
        true,
    );
    check_zero(
        "PNM P7 (borrowed)",
        measure_incremental_steady(pnm_cfg.clone(), &pam, cap),
        measure_push_steady(pnm_cfg.clone(), &pam, cap),
        true,
    );
    check_zero(
        "PNM P4 bit-packed",
        measure_incremental_steady(pnm_cfg.clone(), &p4, cap),
        measure_push_steady(pnm_cfg.clone(), &p4, cap),
        false,
    );
    check_zero(
        "PNM P6 16-bit",
        measure_incremental_steady(pnm_cfg.clone(), &p6_16, cap),
        measure_push_steady(pnm_cfg.clone(), &p6_16, cap),
        false,
    );
    check_zero(
        "PFM bottom-up",
        measure_incremental_steady(pnm_cfg, &pfm, cap),
        measure_push_steady(zenbitmaps::PnmDecoderConfig::new(), &pfm, cap),
        false,
    );
    check_zero(
        "Farbfeld",
        measure_incremental_steady(zenbitmaps::FarbfeldDecoderConfig::new(), &ff, cap),
        measure_push_steady(zenbitmaps::FarbfeldDecoderConfig::new(), &ff, cap),
        false,
    );

    #[cfg(feature = "hdr")]
    {
        let hdr = crate::pixel_fixtures::encode_hdr(
            &pfm_floats,
            w,
            h,
            zenpixels::SampleLayout::RGBF32,
            Unstoppable,
        )
        .unwrap();
        check_zero(
            "HDR RLE",
            measure_incremental_steady(zenbitmaps::HdrDecoderConfig::new(), &hdr, cap),
            measure_push_steady(zenbitmaps::HdrDecoderConfig::new(), &hdr, cap),
            false,
        );
    }

    #[cfg(feature = "qoi")]
    {
        let qoi = crate::pixel_fixtures::encode_qoi(
            &rgba,
            w,
            h,
            zenpixels::SampleLayout::RGBA8,
            Unstoppable,
        )
        .unwrap();
        check_zero(
            "QOI RGBA",
            measure_incremental_steady(zenbitmaps::QoiDecoderConfig::new(), &qoi, cap),
            measure_push_steady(zenbitmaps::QoiDecoderConfig::new(), &qoi, cap),
            false,
        );
    }

    #[cfg(feature = "bmp")]
    {
        let bmp_cfg = zenbitmaps::BmpDecoderConfig::new();
        for (name, data) in [
            ("BMP top-down RGB24", make_bmp(w, h, 24, true, false, 10)),
            ("BMP bottom-up RGB24", make_bmp(w, h, 24, false, false, 11)),
            ("BMP top-down pal8", make_bmp(w, h, 8, true, false, 12)),
            ("BMP bottom-up pal4", make_bmp(w, h, 4, false, false, 13)),
            ("BMP rgb16-565", make_bmp(w, h, 16, false, true, 14)),
            ("BMP rgba32", make_bmp(w, h, 32, false, false, 15)),
        ] {
            check_zero(
                name,
                measure_incremental_steady(bmp_cfg.clone(), &data, cap),
                measure_push_steady(bmp_cfg.clone(), &data, cap),
                false,
            );
        }
    }

    #[cfg(feature = "tga")]
    {
        let tga_cfg = zenbitmaps::TgaDecoderConfig::new();
        for (name, data) in [
            (
                "TGA top-down RGB24",
                make_tga(w as u16, h as u16, 24, true, false, 20),
            ),
            (
                "TGA bottom-up RGBA32",
                make_tga(w as u16, h as u16, 32, false, false, 21),
            ),
            (
                "TGA top-down RLE RGBA32",
                make_tga(w as u16, h as u16, 32, true, true, 22),
            ),
        ] {
            check_zero(
                name,
                measure_incremental_steady(tga_cfg.clone(), &data, cap),
                measure_push_steady(tga_cfg.clone(), &data, cap),
                false,
            );
        }
    }

    // ── Part 2: Bounded O(strip) peak RAM on 512×512 (< frame_bytes / 4) ──
    let (bw, bh) = (512u32, 512u32);
    #[cfg(feature = "qoi")]
    let big_rgba = noise((bw * bh * 4) as usize, 50);
    let big_rgb = noise((bw * bh * 3) as usize, 51);
    #[cfg(any(feature = "bmp", feature = "tga", feature = "qoi"))]
    let frame_rgba_bytes = (bw * bh * 4) as usize; // 1,048,576 B (1 MiB)
    let frame_rgb_bytes = (bw * bh * 3) as usize; // 786,432 B
    #[cfg(feature = "hdr")]
    let frame_f32_rgb_bytes = (bw * bh * 12) as usize; // 3,145,728 B (3 MiB)
    #[cfg(feature = "hdr")]
    let frame_f32_rgba_bytes = (bw * bh * 16) as usize; // 4,194,304 B (4 MiB)

    // 2a. push_decoder peak RAM
    let big_ppm = crate::pixel_fixtures::encode_ppm(
        &big_rgb,
        bw,
        bh,
        zenpixels::SampleLayout::RGB8,
        Unstoppable,
    )
    .unwrap();
    let (_, _, peak_ppm_push) = measure_allocs(|| {
        let mut sink = StripHashSink::new(16);
        zenbitmaps::PnmDecoderConfig::new()
            .job()
            .push_decoder(Cow::Borrowed(&big_ppm), &mut sink, &[])
            .unwrap();
    });
    eprintln!(
        "[peak-ram] push_decoder PPM 512x512: peak={} B vs frame={} B ({:.1}%)",
        peak_ppm_push,
        frame_rgb_bytes,
        peak_ppm_push as f64 * 100.0 / frame_rgb_bytes as f64
    );
    assert!(peak_ppm_push < frame_rgb_bytes / 4);

    #[cfg(feature = "bmp")]
    {
        let big_bmp = make_bmp(bw, bh, 32, false, false, 52);
        let (_, _, peak_bmp_push) = measure_allocs(|| {
            let mut sink = StripHashSink::new(16);
            zenbitmaps::BmpDecoderConfig::new()
                .job()
                .push_decoder(Cow::Borrowed(&big_bmp), &mut sink, &[])
                .unwrap();
        });
        eprintln!(
            "[peak-ram] push_decoder BMP bottom-up 32bpp 512x512: peak={} B vs frame={} B ({:.1}%)",
            peak_bmp_push,
            frame_rgba_bytes,
            peak_bmp_push as f64 * 100.0 / frame_rgba_bytes as f64
        );
        assert!(peak_bmp_push < frame_rgba_bytes / 4);
    }

    #[cfg(feature = "hdr")]
    {
        let big_f32: Vec<u8> = noise((bw * bh * 3) as usize, 53)
            .iter()
            .flat_map(|&v| (v as f32 / 64.0).to_ne_bytes())
            .collect();
        let big_hdr = crate::pixel_fixtures::encode_hdr(
            &big_f32,
            bw,
            bh,
            zenpixels::SampleLayout::RGBF32,
            Unstoppable,
        )
        .unwrap();
        let (_, _, peak_hdr_push) = measure_allocs(|| {
            let mut sink = StripHashSink::new(16);
            zenbitmaps::HdrDecoderConfig::new()
                .job()
                .push_decoder(Cow::Borrowed(&big_hdr), &mut sink, &[])
                .unwrap();
        });
        eprintln!(
            "[peak-ram] push_decoder HDR RLE 512x512: peak={} B vs frame={} B ({:.1}%)",
            peak_hdr_push,
            frame_f32_rgba_bytes,
            peak_hdr_push as f64 * 100.0 / frame_f32_rgba_bytes as f64
        );
        assert!(peak_hdr_push < frame_f32_rgba_bytes / 4);

        // HdrStreamingDecoder O(width) peak RAM
        let (_, _, peak_hdr_stream) = measure_allocs(|| {
            let mut stream = zenbitmaps::HdrDecoderConfig::new()
                .job()
                .streaming_decoder(Cow::Borrowed(&big_hdr), &[])
                .unwrap();
            let mut rows = 0u32;
            while let Some((_y, batch)) = stream.next_batch().unwrap() {
                rows += batch.height();
            }
            assert_eq!(rows, bh);
        });
        eprintln!(
            "[peak-ram] HdrStreamingDecoder 512x512: peak={} B vs frame={} B ({:.2}%)",
            peak_hdr_stream,
            frame_f32_rgb_bytes,
            peak_hdr_stream as f64 * 100.0 / frame_f32_rgb_bytes as f64
        );
        assert!(peak_hdr_stream < frame_f32_rgb_bytes / 4);
    }

    #[cfg(feature = "tga")]
    {
        let big_tga_rle = make_tga(bw as u16, bh as u16, 32, true, true, 54);
        let (_, _, peak_tga_stream) = measure_allocs(|| {
            let mut stream = zenbitmaps::TgaDecoderConfig::new()
                .job()
                .streaming_decoder(Cow::Borrowed(&big_tga_rle), &[])
                .unwrap();
            let mut rows = 0u32;
            while let Some((_y, batch)) = stream.next_batch().unwrap() {
                rows += batch.height();
            }
            assert_eq!(rows, bh);
        });
        eprintln!(
            "[peak-ram] TgaStreamingDecoder top-down RLE 512x512: peak={} B vs frame={} B ({:.2}%)",
            peak_tga_stream,
            frame_rgba_bytes,
            peak_tga_stream as f64 * 100.0 / frame_rgba_bytes as f64
        );
        assert!(peak_tga_stream < frame_rgba_bytes / 4);
    }

    // 2b. StillStreamPump transcode (QOI -> PNM) with drained output: O(strip) peak RAM!
    #[cfg(feature = "qoi")]
    {
        let big_qoi = crate::pixel_fixtures::encode_qoi(
            &big_rgba,
            bw,
            bh,
            zenpixels::SampleLayout::RGBA8,
            Unstoppable,
        )
        .unwrap();
        let mut total_out_bytes = 0usize;
        let (_, _, peak_pump) = measure_allocs(|| {
            let dec = zenbitmaps::QoiDecoderConfig::new()
                .job()
                .into_incremental_decoder(&[])
                .unwrap();
            let sink = EncoderSink::new(zenbitmaps::PnmEncoderConfig::new().job())
                .with_max_buffer_rows(NonZeroU32::new(16).unwrap());
            let opts = DriveOptions::new(0, 16 * 1024).with_output_flush_bytes(16 * 1024);
            let mut pump = StillStreamPump::new(dec, sink, opts);
            let mut at = 0usize;
            loop {
                match pump.step(None).unwrap() {
                    StillPumpEvent::NeedInput => {
                        let end = (at + 16 * 1024).min(big_qoi.len());
                        let is_eof = end == big_qoi.len();
                        pump.supply_input(at as u64, &big_qoi[at..end], is_eof)
                            .unwrap();
                        at = end;
                    }
                    StillPumpEvent::OutputReady | StillPumpEvent::Yield => {
                        let n = pump.pending_output().len();
                        total_out_bytes += n;
                        pump.consume_output(n);
                    }
                    StillPumpEvent::Done(_) => {
                        let n = pump.pending_output().len();
                        total_out_bytes += n;
                        pump.consume_output(n);
                        break;
                    }
                    _ => {}
                }
            }
            let (tail, _, _, _) = pump.finish().unwrap();
            total_out_bytes += tail.data().len();
        });
        assert!(total_out_bytes > frame_rgba_bytes);
        eprintln!(
            "[peak-ram] StillStreamPump QOI->PAM 512x512: peak={} B vs frame={} B ({:.1}%)",
            peak_pump,
            frame_rgba_bytes,
            peak_pump as f64 * 100.0 / frame_rgba_bytes as f64
        );
        assert!(peak_pump < frame_rgba_bytes / 4);
    }

    // ── Exact peak-allocation proofs for capped encoders (zero transient overshoot) ──
    {
        use zenbitmaps::{Limits, PnmEncoderConfig, PnmVariant, encode_pnm};
        use zencodec::ResourceLimits;
        use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

        // 1x1 Plain PGM ("P2\n1 1\n255\n" = 11 B + "255\n" = 4 B -> 15 B total).
        let pgm_px = [255u8];
        let pgm_view = PixelView::from_bytes(&pgm_px, 1, 1, PixelFormat::GRAY8_SRGB).unwrap();
        let pgm_decl = EncodeDeclaration::new(1, 1, PixelFormat::GRAY8_SRGB);

        let (pgm_row_out, _, pgm_row_peak) = measure_allocs(|| {
            let mut enc = PnmEncoderConfig::new()
                .with_variant(PnmVariant::PlainPgm)
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(15))
                .row_encoder(&pgm_decl)
                .unwrap();
            enc.push_rows(pgm_view.clone()).unwrap();
            enc.finish().unwrap().into_vec()
        });
        assert_eq!(pgm_row_out.as_slice(), b"P2\n1 1\n255\n255\n");
        assert!(
            pgm_row_peak <= 15,
            "1x1 Plain PGM row encoder peak live bytes {pgm_row_peak} exceeded 15-byte cap"
        );

        let pgm_cfg = PnmEncoderConfig::new()
            .with_variant(PnmVariant::PlainPgm)
            .with_limits(Limits {
                max_memory_bytes: Some(15),
                ..Default::default()
            });
        let (pgm_direct, _, pgm_direct_peak) =
            measure_allocs(|| encode_pnm(pgm_view, &pgm_cfg, Unstoppable).unwrap());
        assert_eq!(pgm_direct.as_slice(), b"P2\n1 1\n255\n255\n");
        assert!(
            pgm_direct_peak <= 15,
            "1x1 Plain PGM direct encode peak live bytes {pgm_direct_peak} exceeded 15-byte cap"
        );

        // Strided 1x2 Gray8 native binary PGM (stride=2, "P5\n1 2\n255\n" = 11 B + 2 B = 13 B):
        // zero gather copy, fails at cap=12 before allocating, succeeds at cap=13 with peak <= 13 B.
        let gray_fmt = PixelFormat::GRAY8_SRGB;
        let strided_gray = [10u8, 0xFF, 20u8, 0xFF];
        let strided_view = PixelView::new(&strided_gray, 1, 2, 2, &gray_fmt).unwrap();
        let pgm_bin_12 = PnmEncoderConfig::new()
            .with_variant(PnmVariant::BinaryPgm)
            .with_limits(Limits {
                max_memory_bytes: Some(12),
                ..Default::default()
            });
        assert!(encode_pnm(strided_view.clone(), &pgm_bin_12, Unstoppable).is_err());
        // Wide strided 512x2 Gray8 (stride=520) under 200 B cap must never allocate a 1024 B gather.
        let wide_strided_gray = vec![7u8; 520 * 2];
        let wide_gray_view = PixelView::new(&wide_strided_gray, 512, 2, 520, &gray_fmt).unwrap();
        let pgm_bin_200 = PnmEncoderConfig::new()
            .with_variant(PnmVariant::BinaryPgm)
            .with_limits(Limits {
                max_memory_bytes: Some(200),
                ..Default::default()
            });
        let (wide_err, _, wide_err_peak) =
            measure_allocs(|| encode_pnm(wide_gray_view, &pgm_bin_200, Unstoppable));
        assert!(wide_err.is_err());
        assert!(
            wide_err_peak < 1024,
            "rejected strided 512x2 PGM allocated {wide_err_peak} B (>= 1024 B gather)"
        );
        let pgm_bin_13 = PnmEncoderConfig::new()
            .with_variant(PnmVariant::BinaryPgm)
            .with_limits(Limits {
                max_memory_bytes: Some(13),
                ..Default::default()
            });
        let (bin_ok, _, bin_ok_peak) =
            measure_allocs(|| encode_pnm(strided_view, &pgm_bin_13, Unstoppable).unwrap());
        assert_eq!(bin_ok.as_slice(), b"P5\n1 2\n255\n\x0a\x14");
        assert!(
            bin_ok_peak <= 13,
            "strided native binary PGM peak live bytes {bin_ok_peak} exceeded 13-byte cap"
        );
    }

    #[cfg(feature = "hdr")]
    {
        use zenbitmaps::{HdrCompression, HdrEncoderConfig, HdrSamplePolicy, Limits, encode_hdr};
        use zencodec::ResourceLimits;
        use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};

        // 1x1 linear RGB float [0.5, 0.25, 0.125] with Quantize: 99 B header + 4 B RGBE = 103 B
        // output + 4 B scanline scratch = 107 B simultaneous peak.
        let hdr_px: [f32; 3] = [0.5, 0.25, 0.125];
        let hdr_view = PixelView::from_samples(&hdr_px, 1, 1, PixelFormat::RGBF32_LINEAR).unwrap();
        let cap_103 = HdrEncoderConfig::new()
            .with_sample_policy(HdrSamplePolicy::Quantize)
            .with_limits(Limits {
                max_memory_bytes: Some(103),
                ..Default::default()
            });
        assert!(encode_hdr(hdr_view.clone(), &cap_103, Unstoppable).is_err());
        assert!(
            cap_103
                .job()
                .encoder()
                .unwrap()
                .encode(hdr_view.clone())
                .is_err()
        );

        let cap_107 = HdrEncoderConfig::new()
            .with_sample_policy(HdrSamplePolicy::Quantize)
            .with_limits(Limits {
                max_memory_bytes: Some(107),
                ..Default::default()
            });
        let (hdr_direct, _, hdr_direct_peak) =
            measure_allocs(|| encode_hdr(hdr_view.clone(), &cap_107, Unstoppable).unwrap());
        assert_eq!(hdr_direct.len(), 103);
        assert_eq!(hdr_direct.capacity(), 103);
        assert!(
            hdr_direct_peak <= 107,
            "1x1 direct HDR peak live bytes {hdr_direct_peak} exceeded 107-byte cap"
        );

        let (hdr_generic, _, hdr_generic_peak) = measure_allocs(|| {
            HdrEncoderConfig::new()
                .with_sample_policy(HdrSamplePolicy::Quantize)
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(107))
                .encoder()
                .unwrap()
                .encode(hdr_view.clone())
                .unwrap()
                .into_vec()
        });
        assert_eq!(hdr_generic, hdr_direct);
        assert_eq!(hdr_generic.capacity(), 103);
        assert!(
            hdr_generic_peak <= 107,
            "1x1 generic HDR peak live bytes {hdr_generic_peak} exceeded 107-byte cap"
        );

        // Strided 16x2 all-zero RGBF32 (stride=204 B): zero 384-byte gather copy.
        // Header (100 B) + 2 RLE rows (24 B) + 64 B scratch = 188 B peak:
        // succeeds under 200 B cap with peak <= 200 B, and fails at 150 B without allocating 384 B.
        let hdr_fmt = PixelFormat::RGBF32_LINEAR;
        let strided_hdr_buf = vec![0u8; 204 * 2];
        let strided_hdr_view = PixelView::new(&strided_hdr_buf, 16, 2, 204, &hdr_fmt).unwrap();
        let (strided_hdr_ok, _, strided_hdr_peak) = measure_allocs(|| {
            HdrEncoderConfig::new()
                .with_sample_policy(HdrSamplePolicy::Quantize)
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(200))
                .encoder()
                .unwrap()
                .encode(strided_hdr_view.clone())
                .unwrap()
                .into_vec()
        });
        assert!(!strided_hdr_ok.is_empty());
        assert!(
            strided_hdr_peak <= 200,
            "strided 16x2 HDR peak live bytes {strided_hdr_peak} exceeded 200 B cap"
        );
        let (strided_hdr_err, _, strided_hdr_err_peak) = measure_allocs(|| {
            HdrEncoderConfig::new()
                .with_sample_policy(HdrSamplePolicy::Quantize)
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(150))
                .encoder()
                .unwrap()
                .encode(strided_hdr_view)
        });
        assert!(strided_hdr_err.is_err());
        assert!(
            strided_hdr_err_peak < 384,
            "strided 16x2 HDR allocated {strided_hdr_err_peak} B (>= 384 B gather) before failing"
        );

        // Buffered 1x1 RGBF32 Flat HDR RowEncoder: 12 B retained frame + 4 B scratch + 103 B
        // output = 119 B peak. Must fail at 107 B and 118 B, succeed at 119 B with peak <= 119 B.
        let hdr_decl = EncodeDeclaration::new(1, 1, PixelFormat::RGBF32_LINEAR);
        for cap in [107u64, 118u64] {
            let res = HdrEncoderConfig::new()
                .with_compression(HdrCompression::Flat)
                .with_sample_policy(HdrSamplePolicy::Quantize)
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(cap))
                .row_encoder(&hdr_decl)
                .and_then(|mut enc| {
                    enc.push_rows(hdr_view.clone())?;
                    enc.finish()
                });
            assert!(
                res.is_err(),
                "buffered 1x1 Flat HDR row encoder must reject cap={cap} (peak=119 B)"
            );
        }
        let (buf_hdr_out, _, buf_hdr_peak) = measure_allocs(|| {
            let mut enc = HdrEncoderConfig::new()
                .with_compression(HdrCompression::Flat)
                .with_sample_policy(HdrSamplePolicy::Quantize)
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(119))
                .row_encoder(&hdr_decl)
                .unwrap();
            enc.push_rows(hdr_view).unwrap();
            enc.finish().unwrap().into_vec()
        });
        assert_eq!(buf_hdr_out, hdr_direct);
        assert!(
            buf_hdr_peak <= 119,
            "buffered 1x1 Flat HDR row encoder peak live bytes {buf_hdr_peak} exceeded 119-byte cap"
        );
    }

    #[cfg(feature = "qoi")]
    {
        use zenbitmaps::QoiEncoderConfig;
        use zencodec::ResourceLimits;
        use zencodec::encode::{EncodeDeclaration, EncodeJob, RowEncoder};

        let black = [0u8, 0, 0];
        let qoi_view = PixelView::from_bytes(&black, 1, 1, PixelFormat::RGB8_SRGB).unwrap();
        let qoi_decl = EncodeDeclaration::new(1, 1, PixelFormat::RGB8_SRGB);
        let (qoi_out, _, qoi_peak) = measure_allocs(|| {
            let mut enc = QoiEncoderConfig::new()
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(25))
                .row_encoder(&qoi_decl)
                .unwrap();
            enc.push_rows(qoi_view).unwrap();
            enc.finish().unwrap().into_vec()
        });
        assert_eq!(qoi_out.len(), 23);
        assert!(
            qoi_peak <= 25,
            "1x1 QOI row encoder peak live bytes {qoi_peak} exceeded 25-byte cap"
        );
    }

    // ── Sol delta sibling witnesses: strided TGA, buffered PFM, buffered BMP compaction ──
    #[cfg(feature = "tga")]
    {
        use zenbitmaps::{Limits, TgaEncoderConfig, encode_tga};
        use zencodec::ResourceLimits;
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        // 1x2 RGB8 TGA with 6-byte stride (18 B header + 6 B pixels = 24 B exact, zero row scratch).
        let rgb_fmt = PixelFormat::RGB8_SRGB;
        let strided_tga = [10u8, 20, 30, 0xAA, 0xBB, 0xCC, 40, 50, 60, 0xDD, 0xEE, 0xFF];
        let strided_tga_view = PixelView::new(&strided_tga, 1, 2, 6, &rgb_fmt).unwrap();
        let tga_cap23 = TgaEncoderConfig::new().with_limits(Limits {
            max_memory_bytes: Some(23),
            ..Default::default()
        });
        assert!(encode_tga(strided_tga_view.clone(), &tga_cap23, Unstoppable).is_err());
        assert!(
            tga_cap23
                .job()
                .encoder()
                .unwrap()
                .encode(strided_tga_view.clone())
                .is_err()
        );

        let tga_cap24 = TgaEncoderConfig::new().with_limits(Limits {
            max_memory_bytes: Some(24),
            ..Default::default()
        });
        let (tga_direct, _, tga_direct_peak) = measure_allocs(|| {
            encode_tga(strided_tga_view.clone(), &tga_cap24, Unstoppable).unwrap()
        });
        assert_eq!(tga_direct.len(), 24);
        assert_eq!(tga_direct.capacity(), 24);
        assert!(
            tga_direct_peak <= 24,
            "strided 1x2 TGA direct peak live bytes {tga_direct_peak} exceeded 24-byte cap"
        );

        let (tga_generic, _, tga_generic_peak) = measure_allocs(|| {
            TgaEncoderConfig::new()
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(24))
                .encoder()
                .unwrap()
                .encode(strided_tga_view)
                .unwrap()
                .into_vec()
        });
        assert_eq!(tga_generic, tga_direct);
        assert_eq!(tga_generic.capacity(), 24);
        assert!(
            tga_generic_peak <= 24,
            "strided 1x2 TGA generic peak live bytes {tga_generic_peak} exceeded 24-byte cap"
        );
    }

    {
        use zenbitmaps::PnmEncoderConfig;
        use zencodec::ResourceLimits;
        use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

        // 1x1 RGBF32 buffered PFM ([0.5, 0.25, 0.125]): 12 B retained frame + 24 B PFM = 36 B exact.
        let pfm_px: [f32; 3] = [0.5, 0.25, 0.125];
        let pfm_view = PixelView::from_samples(&pfm_px, 1, 1, PixelFormat::RGBF32_LINEAR).unwrap();
        let pfm_decl = EncodeDeclaration::new(1, 1, PixelFormat::RGBF32_LINEAR);
        assert!(
            PnmEncoderConfig::new()
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(35))
                .row_encoder(&pfm_decl)
                .and_then(|mut enc| {
                    enc.push_rows(pfm_view.clone())?;
                    enc.finish()
                })
                .is_err()
        );
        let (pfm_out, _, pfm_peak) = measure_allocs(|| {
            let mut enc = PnmEncoderConfig::new()
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(36))
                .row_encoder(&pfm_decl)
                .unwrap();
            enc.push_rows(pfm_view).unwrap();
            enc.finish().unwrap().into_vec()
        });
        assert_eq!(pfm_out.len(), 24);
        assert!(
            pfm_peak <= 36,
            "buffered 1x1 PFM row encoder peak live bytes {pfm_peak} exceeded 36-byte cap"
        );
    }

    #[cfg(feature = "bmp")]
    {
        use zenbitmaps::BmpEncoderConfig;
        use zencodec::ResourceLimits;
        use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

        // 64x1 RGBA8 [17, x, 19, 255] buffered BMP under 634-byte cap (256 B retained + 378 B V4
        // RGBA8 BMP = 634 B): skips optional compaction rather than peaking at 734 B.
        let mut rgba = Vec::with_capacity(64 * 4);
        for x in 0..64u8 {
            rgba.extend_from_slice(&[17, x, 19, 255]);
        }
        let bmp_view = PixelView::from_bytes(&rgba, 64, 1, PixelFormat::RGBA8_SRGB).unwrap();
        let bmp_decl = EncodeDeclaration::new(64, 1, PixelFormat::RGBA8_SRGB);
        let (bmp_out, _, bmp_peak) = measure_allocs(|| {
            let mut enc = BmpEncoderConfig::new()
                .job()
                .with_limits(ResourceLimits::none().with_max_memory(634))
                .row_encoder(&bmp_decl)
                .unwrap();
            enc.push_rows(bmp_view).unwrap();
            enc.finish().unwrap().into_vec()
        });
        assert!(!bmp_out.is_empty());
        assert!(
            bmp_peak <= 634,
            "buffered 64x1 RGBA8 BMP row encoder peak live bytes {bmp_peak} exceeded 634-byte cap"
        );
    }

    // ── Sol compaction metadata-free witnesses: 256x1 RGBA8 sRGB ──
    {
        use zencodec::ResourceLimits;
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};

        let mut rgba = Vec::with_capacity(256 * 4);
        for x in 0..256u32 {
            rgba.push((x & 0xFF) as u8);
            rgba.push((47 * x + 4) as u8);
            rgba.push((61 * x + 19) as u8);
            rgba.push(255);
        }
        let view = PixelView::from_bytes(&rgba, 256, 1, PixelFormat::RGBA8_SRGB).unwrap();

        // PNM: 768 B compacted slab + 781 B P6 output = 1,549 B exact (Arc<ColorOrigin> freed).
        {
            let uncapped = zenbitmaps::PnmEncoderConfig::new()
                .job()
                .encoder()
                .unwrap()
                .encode(view.clone())
                .unwrap()
                .into_vec();
            let (out, _, peak) = measure_allocs(|| {
                zenbitmaps::PnmEncoderConfig::new()
                    .job()
                    .with_limits(ResourceLimits::none().with_max_memory(1_549))
                    .encoder()
                    .unwrap()
                    .encode(view.clone())
                    .unwrap()
                    .into_vec()
            });
            assert_eq!(out, uncapped);
            assert!(
                peak <= 1_549,
                "compacted 256x1 RGBA8 PNM peak live bytes {peak} exceeded 1,549-byte cap"
            );
        }

        #[cfg(feature = "tga")]
        {
            // TGA: 768 B compacted slab + 786 B RGB8 TGA = 1,554 B exact.
            let uncapped = zenbitmaps::TgaEncoderConfig::new()
                .job()
                .encoder()
                .unwrap()
                .encode(view.clone())
                .unwrap()
                .into_vec();
            let (out, _, peak) = measure_allocs(|| {
                zenbitmaps::TgaEncoderConfig::new()
                    .job()
                    .with_limits(ResourceLimits::none().with_max_memory(1_554))
                    .encoder()
                    .unwrap()
                    .encode(view.clone())
                    .unwrap()
                    .into_vec()
            });
            assert_eq!(out, uncapped);
            assert!(
                peak <= 1_554,
                "compacted 256x1 RGBA8 TGA peak live bytes {peak} exceeded 1,554-byte cap"
            );
        }

        #[cfg(feature = "qoi")]
        {
            // QOI: 768 B compacted slab + 1,046 B RGB8 QOI = 1,814 B exact.
            let uncapped = zenbitmaps::QoiEncoderConfig::new()
                .job()
                .encoder()
                .unwrap()
                .encode(view.clone())
                .unwrap()
                .into_vec();
            let (out, _, peak) = measure_allocs(|| {
                zenbitmaps::QoiEncoderConfig::new()
                    .job()
                    .with_limits(ResourceLimits::none().with_max_memory(1_814))
                    .encoder()
                    .unwrap()
                    .encode(view.clone())
                    .unwrap()
                    .into_vec()
            });
            assert_eq!(out, uncapped);
            assert!(
                peak <= 1_814,
                "compacted 256x1 RGBA8 QOI peak live bytes {peak} exceeded 1,814-byte cap"
            );
        }

        #[cfg(feature = "bmp")]
        {
            // BMP: 768 B compacted slab + 822 B 24-bit BMP = 1,590 B peak when compacted (2,102 B
            // threshold), and uncompacted V4 RGBA8 (1,146 B) when below threshold.
            let (out, _, peak) = measure_allocs(|| {
                zenbitmaps::BmpEncoderConfig::new()
                    .job()
                    .with_limits(ResourceLimits::none().with_max_memory(2_102))
                    .encoder()
                    .unwrap()
                    .encode(view)
                    .unwrap()
                    .into_vec()
            });
            assert_eq!(out.len(), 822);
            assert!(
                peak <= 1_590,
                "compacted 256x1 RGBA8 BMP peak live bytes {peak} exceeded 1,590 B"
            );
        }
    }
}
