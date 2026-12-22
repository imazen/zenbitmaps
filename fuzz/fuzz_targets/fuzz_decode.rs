#![no_main]
use libfuzzer_sys::fuzz_target;
use zenbitmaps::DecoderConfig as _;

fuzz_target!(|data: &[u8]| {
    // Try auto-detect decode (PNM, BMP, farbfeld) — must never panic
    let _ = zenbitmaps::decode(data, enough::Unstoppable);

    // Try each format explicitly — must never panic
    let _ = zenbitmaps::BmpDecoderConfig::new().decode(data);
    let _ = zenbitmaps::FarbfeldDecoderConfig::new().decode(data);
});
