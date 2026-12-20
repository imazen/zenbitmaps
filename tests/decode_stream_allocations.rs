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
}
