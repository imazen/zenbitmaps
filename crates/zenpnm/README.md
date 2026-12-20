# zenpnm

Read and write Netpbm PBM, PGM, PPM, PAM, and floating-point PFM images using
zenpixels views and buffers. The codec and reference tests live in the
[zenbitmaps workspace](https://github.com/imazen/zenbitmaps).

```toml
[dependencies]
zenpnm = "0.2"
```

```rust
use zenpnm::{
    PnmTransfer, PnmVariant, Unstoppable, decode_pnm_raster, encode_pnm_variant,
    zenpixels::{PixelFormat, PixelView},
};

let rgb = [20, 70, 99, 40, 80, 190];
let format = PixelFormat::RGB8_SRGB;
let view = PixelView::from_bytes(&rgb, 2, 1, &format)?;
let file = encode_pnm_variant(view, PnmVariant::BinaryPpm, Unstoppable)?;
let image = decode_pnm_raster(&file, PnmTransfer::Srgb, None, Unstoppable)?;
assert_eq!(image.row(0), &rgb);
assert_eq!(image.format(), &format);
# Ok::<(), Box<dyn std::error::Error>>(())
```

Choose `PnmTransfer` when interpreting integer files. Use
`decode_pnm_codes` to recover original sample codes and MAXVAL. For arbitrary
PAM tuple depths, use `decode_pam_codes` or `decode_pam_next_codes`.
`PfmOptions` selects byte order and scale for float output.

The default build supports `no_std` with allocation and enables Netpbm and
PFM through `zenbitmaps 0.3`. Enable `std` for standard library integration,
`zencodec` for the codec traits, or `inventory` for structural inspection
through those traits.

## Upgrading from 0.1

Version 0.2 requires Rust 1.93. Use `encode_pnm_variant` with a `PixelView`
and `decode_pnm_raster` to receive a `PixelBuf`. Use `encode_pfm_view`
and `decode_pfm_raster` for PFM. Operations return `At<BitmapError>`.
For BMP, use `zenbitmaps` with the `bmp` feature. The `rgb` and `imgref`
features now live on `zenpixels`.

### Production Supply Chain

`zenbitmaps` implements the codec, and `zenpixels` provides the raster
types. The façade enables only `pnm` on its default bitmap dependency.

Dual-licensed under MIT or Apache-2.0.

`PnmIntegerOptions` requires exact normalized samples by default. Use
`PnmSamplePolicy::Round` for MAXVAL rounding, `PnmAlphaPolicy::Discard` for
dropping straight alpha, and `PnmGrayPolicy::WeightedLuma` for intentional
RGB8-to-PGM reduction. The exact-code APIs work directly with file codes.
