//! Paired native/scalar runtime tiers for all six bitmap codec families.
//! Timings include allocation; setup and exact encoded/pixel checks are untimed.
#[path = "../tests/support/pixels.rs"]
mod pixel_fixtures;

use enough::Unstoppable;
use zenbench::prelude::*;
use zenbitmaps::DecoderConfig as _;

#[cfg(target_arch = "aarch64")]
type TierToken = archmage::NeonToken;
#[cfg(target_arch = "x86_64")]
type TierToken = archmage::X64V3Token;
fn set_simd(enabled: bool) {
    #[cfg(any(target_arch = "aarch64", target_arch = "x86_64"))]
    TierToken::dangerously_disable_token_process_wide(!enabled)
        .expect("runtime tier must be toggleable");
    #[cfg(not(any(target_arch = "aarch64", target_arch = "x86_64")))]
    panic!("native tier benchmark requires ARM or x86_64: {enabled}");
}
fn encode(kind: usize, pixels: &[u8], side: u32, layout: zenpixels::SampleLayout) -> Vec<u8> {
    match kind {
        0 => crate::pixel_fixtures::encode_ppm(pixels, side, side, layout, Unstoppable),
        1 => crate::pixel_fixtures::encode_farbfeld(pixels, side, side, layout, Unstoppable),
        2 => crate::pixel_fixtures::encode_bmp(pixels, side, side, layout, Unstoppable),
        3 => crate::pixel_fixtures::encode_qoi(pixels, side, side, layout, Unstoppable),
        4 => crate::pixel_fixtures::encode_tga(pixels, side, side, layout, Unstoppable),
        5 => crate::pixel_fixtures::encode_hdr(pixels, side, side, layout, Unstoppable),
        _ => unreachable!(),
    }
    .unwrap()
}
fn decode(kind: usize, data: &[u8]) -> zenpixels::PixelCow<'_> {
    let pixels = match kind {
        0 => return zenbitmaps::decode(data, Unstoppable).unwrap(),
        1 => zenbitmaps::FarbfeldDecoderConfig::new()
            .decode(data)
            .unwrap()
            .into_buffer(),
        2 => zenbitmaps::BmpDecoderConfig::new()
            .decode(data)
            .unwrap()
            .into_buffer(),
        3 => zenbitmaps::QoiDecoderConfig::new()
            .decode(data)
            .unwrap()
            .into_buffer(),
        4 => zenbitmaps::TgaDecoderConfig::new()
            .decode(data)
            .unwrap()
            .into_buffer(),
        5 => zenbitmaps::HdrDecoderConfig::new()
            .decode(data)
            .unwrap()
            .into_buffer(),
        _ => unreachable!(),
    };
    zenpixels::PixelCow::Owned(pixels)
}
zenbench::main!(|suite| {
    const { assert!(cfg!(feature = "simd"), "enable the simd feature") };
    for side in [64u32, 256, 1024, 4096] {
        let count = side as usize * side as usize;
        let rgb: &'static [u8] = Box::leak(
            (0..count)
                .flat_map(|i| {
                    [
                        (i ^ (i / side as usize)) as u8,
                        (i * 3) as u8,
                        (i * 7) as u8,
                    ]
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );
        let rgba16: &'static [u8] = Box::leak(
            (0..count)
                .flat_map(|i| {
                    [i as u16, (i * 3) as u16, (i * 7) as u16, u16::MAX]
                        .map(u16::to_ne_bytes)
                        .into_iter()
                        .flatten()
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );
        let rgbf: &'static [u8] = Box::leak(
            (0..count)
                .flat_map(|i| {
                    let v = (i % 997) as f32 / 997.0;
                    [v, v * 0.5, v * 0.25]
                        .map(f32::to_ne_bytes)
                        .into_iter()
                        .flatten()
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        );
        for (kind, name) in ["ppm", "farbfeld", "bmp", "qoi", "tga", "hdr"]
            .into_iter()
            .enumerate()
        {
            let (pixels, layout) = match kind {
                1 => (rgba16, zenpixels::SampleLayout::RGBA16),
                5 => (rgbf, zenpixels::SampleLayout::RGBF32),
                _ => (rgb, zenpixels::SampleLayout::RGB8),
            };
            set_simd(false);
            let scalar = encode(kind, pixels, side, layout);
            set_simd(true);
            let native = encode(kind, pixels, side, layout);
            assert_eq!(scalar, native, "{name}/{side} encoded bytes");
            let encoded: &'static [u8] = Box::leak(native.into_boxed_slice());
            set_simd(false);
            let scalar = decode(kind, encoded);
            set_simd(true);
            let native = decode(kind, encoded);
            assert_eq!(
                (scalar.width(), scalar.height(), scalar.format().layout()),
                (native.width(), native.height(), native.format().layout())
            );
            assert_eq!(native.width(), side);
            assert_eq!(native.height(), side);
            assert_eq!(
                scalar.as_view().as_contiguous_bytes().unwrap(),
                native.as_view().as_contiguous_bytes().unwrap(),
                "{name}/{side} pixels"
            );
            for decoding in [true, false] {
                suite.compare(
                    format!(
                        "{name}/{}/{side}",
                        if decoding { "decode" } else { "encode" }
                    ),
                    move |g| {
                        g.throughput(Throughput::Elements(count as u64));
                        for (arm, enabled) in [("native", true), ("scalar", false)] {
                            g.bench(arm, move |b| {
                                b.with_input(move || set_simd(enabled)).run(move |_| {
                                    if decoding {
                                        black_box(decode(kind, encoded));
                                    } else {
                                        black_box(encode(kind, pixels, side, layout));
                                    }
                                })
                            });
                        }
                    },
                );
            }
        }
    }
    set_simd(true);
});
