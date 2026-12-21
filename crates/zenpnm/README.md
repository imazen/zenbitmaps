# zenpnm

Read and write Netpbm PBM, PGM, PPM, PAM, and floating-point PFM images using
zenpixels views and buffers, configured with the canonical `zencodec` config
pair (`PnmEncoderConfig` / `PnmDecoderConfig`). The codec and reference tests
live in the [zenbitmaps workspace](https://github.com/imazen/zenbitmaps).

```toml
[dependencies]
zenpnm = "0.2"
```

```rust
use zenpnm::{
    PnmDecoderConfig, PnmEncoderConfig, PnmTransfer, PnmVariant, Unstoppable, decode_pnm,
    encode_pnm,
    zenpixels::{PixelFormat, PixelView},
};

let rgb = [20, 70, 99, 40, 80, 190];
let format = PixelFormat::RGB8_SRGB;
let view = PixelView::from_bytes(&rgb, 2, 1, &format)?;
let file = encode_pnm(
    view,
    &PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm),
    Unstoppable,
)?;
let image = decode_pnm(
    &file,
    &PnmDecoderConfig::new().with_integer_transfer(PnmTransfer::Srgb),
    Unstoppable,
)?;
assert_eq!(image.as_view().row(0), &rgb);
assert_eq!(image.format(), &format);

// Canonical packed 8-bit sRGB byte-slice option over the same config:
let from_bytes = PnmEncoderConfig::new().encode_rgb8_srgb(&rgb, 2, 1, Unstoppable)?;
assert_eq!(from_bytes, file);
# Ok::<(), Box<dyn std::error::Error>>(())
```

Choose `PnmTransfer` on `PnmDecoderConfig` when interpreting integer files.
Use `pnm::decode_codes` to recover original sample codes and MAXVAL. For
arbitrary PAM tuple depths, use `pnm::decode_pam_codes` or
`pnm::decode_pam_next_codes`. `PfmOptions` selects byte order and scale for
float output via `PnmEncoderConfig::with_pfm_options`.

The default build supports `no_std` with allocation and enables Netpbm and
PFM through `zenbitmaps 0.3`. Enable `std` for standard library integration,
`zencodec` for the codec traits, or `inventory` for structural inspection
through those traits.

## Upgrading from 0.1

Version 0.2 requires Rust 1.93. Use `encode_pnm` with `PnmEncoderConfig` and a
`PixelView` (or `PnmEncoderConfig::encode_rgb8_srgb` / `encode_rgba8_srgb` /
`encode_gray8_srgb` for canonical packed byte slices) and `decode_pnm` with
`PnmDecoderConfig` to receive a zero-copy-capable `PixelCow`. Operations return
`At<BitmapError>`. For BMP, use `zenbitmaps` with the `bmp` feature. The `rgb`
and `imgref` features now live on `zenpixels`.

### Production Supply Chain

`zenbitmaps` implements the codec, and `zenpixels` provides the raster
types. The façade enables only `pnm` on its default bitmap dependency.

Dual-licensed under MIT or Apache-2.0.

`PnmIntegerOptions` requires exact normalized samples by default. Use
`PnmSamplePolicy::Round` for MAXVAL rounding, `PnmAlphaPolicy::Discard` for
dropping straight alpha, and `PnmGrayPolicy::WeightedLuma` for intentional
RGB8-to-PGM reduction. The exact-code APIs in `pnm` work directly with file
codes.
