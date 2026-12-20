//! A strip pushed into a drained streaming encode is written straight into
//! the encoder's output buffer by the format's row writer. Once that buffer
//! has grown to a strip, a packed strip allocates nothing: no per-strip
//! temporary file, no header to cut off, no copy into the output.
//!
//! The counting allocator is process-wide, so this file holds one test.
#![cfg(all(feature = "pnm", feature = "farbfeld"))]
#![cfg(feature = "zencodec")]

use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::alloc::System;

use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};
#[cfg(feature = "qoi")]
use zenpixels::PixelViewMut;
use zenpixels::{PixelFormat, PixelView, formats};

#[global_allocator]
static GLOBAL: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

fn noise(n: usize) -> Vec<u8> {
    let mut x = 0x2545_f491u32;
    (0..n)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            x as u8
        })
        .collect()
}

/// Allocations and reallocations made by the third push of a strip into a
/// stream drained after every push.
fn third_push_allocs<C: EncoderConfig>(cfg: C, desc: &PixelFormat) -> usize
where
    <C::Job as EncodeJob>::RowEnc: RowEncoder,
{
    let (w, strip, h) = (512u32, 8u32, 32u32);
    let stride = w as usize * desc.layout().bytes_per_pixel();
    let mut px = noise(stride * h as usize);
    if desc.sample() == zenpixels::SampleType::F32 {
        for word in px.as_chunks_mut::<4>().0 {
            *word = (f32::from(word[0]) / 255.0).to_ne_bytes();
        }
    }
    let decl = EncodeDeclaration::new(w, h, desc.clone());
    let mut enc = cfg.job().row_encoder(&decl).unwrap();
    let drain = |enc: &mut <C::Job as EncodeJob>::RowEnc| {
        let n = enc.pending_output().len();
        enc.consume_output(n);
    };
    drain(&mut enc);
    let mut counted = 0;
    for i in 0..3u32 {
        let rows = &px[(i * strip) as usize * stride..][..strip as usize * stride];
        let slice = PixelView::new(rows, w, strip, stride, desc).unwrap();
        let region = Region::new(GLOBAL);
        enc.push_rows(slice).unwrap();
        let change = region.change();
        counted = change.allocations + change.reallocations;
        drain(&mut enc);
    }
    counted
}

/// Allocations and reallocations made by the third `push_rows_in_place` of a
/// strip into a stream drained after every push (zero-alloc BGRA swizzle path).
#[cfg(feature = "qoi")]
fn third_push_in_place_allocs<C: EncoderConfig>(cfg: C, desc: &PixelFormat) -> usize
where
    <C::Job as EncodeJob>::RowEnc: RowEncoder,
{
    let (w, strip, h) = (512u32, 8u32, 32u32);
    let stride = w as usize * desc.layout().bytes_per_pixel();
    let mut px = noise(stride * h as usize);
    let decl = EncodeDeclaration::new(w, h, desc.clone());
    let mut enc = cfg.job().row_encoder(&decl).unwrap();
    let drain = |enc: &mut <C::Job as EncodeJob>::RowEnc| {
        let n = enc.pending_output().len();
        enc.consume_output(n);
    };
    drain(&mut enc);
    let mut counted = 0;
    for i in 0..3u32 {
        let rows = &mut px[(i * strip) as usize * stride..][..strip as usize * stride];
        let slice = PixelViewMut::new(rows, w, strip, stride, desc).unwrap();
        let region = Region::new(GLOBAL);
        enc.push_rows_in_place(slice).unwrap();
        let change = region.change();
        counted = change.allocations + change.reallocations;
        drain(&mut enc);
    }
    counted
}

#[test]
fn a_packed_strip_into_a_drained_stream_allocates_nothing() {
    use zenbitmaps::{FarbfeldEncoderConfig, PnmEncoderConfig};
    #[allow(unused_mut)]
    let mut cases: Vec<(&str, usize)> = vec![
        (
            "PPM",
            third_push_allocs(PnmEncoderConfig::new(), &formats::RGB8_SRGB),
        ),
        (
            "PGM",
            third_push_allocs(PnmEncoderConfig::new(), &formats::GRAY8_SRGB),
        ),
        (
            "PAM",
            third_push_allocs(PnmEncoderConfig::new(), &formats::RGBA8_SRGB),
        ),
        (
            "PPM from BGRA",
            third_push_allocs(PnmEncoderConfig::new(), &formats::BGRA8_SRGB),
        ),
        (
            "farbfeld",
            third_push_allocs(FarbfeldEncoderConfig::new(), &formats::RGBA8_SRGB),
        ),
    ];
    // HDR reuses its `rgbe_scratch` scanline across strips: 0 allocations.
    #[cfg(feature = "hdr")]
    {
        cases.push((
            "HDR RGB8",
            third_push_allocs(
                zenbitmaps::HdrEncoderConfig::new()
                    .with_sample_policy(zenbitmaps::HdrSamplePolicy::Quantize),
                &formats::RGB8_SRGB,
            ),
        ));
        cases.push((
            "HDR RGBF32",
            third_push_allocs(
                zenbitmaps::HdrEncoderConfig::new()
                    .with_sample_policy(zenbitmaps::HdrSamplePolicy::Quantize),
                &formats::RGBF32_LINEAR,
            ),
        ));
    }
    #[cfg(feature = "qoi")]
    {
        cases.push((
            "QOI RGB8",
            third_push_allocs(zenbitmaps::QoiEncoderConfig::new(), &formats::RGB8_SRGB),
        ));
        cases.push((
            "QOI RGBA8",
            third_push_allocs(zenbitmaps::QoiEncoderConfig::new(), &formats::RGBA8_SRGB),
        ));
        cases.push((
            "QOI BGRA8 (push_rows)",
            third_push_allocs(zenbitmaps::QoiEncoderConfig::new(), &formats::BGRA8_SRGB),
        ));
        cases.push((
            "QOI BGRA8 (push_rows_in_place)",
            third_push_in_place_allocs(zenbitmaps::QoiEncoderConfig::new(), &formats::BGRA8_SRGB),
        ));
    }
    for (name, n) in cases {
        eprintln!("[encode-stream-allocs] {name}: 3rd-strip allocs = {n}");
        assert_eq!(
            n, 0,
            "{name}: a strip into a drained stream made {n} allocations"
        );
    }
}
