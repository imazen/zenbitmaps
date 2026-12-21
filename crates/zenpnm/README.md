# zenpnm

Pure safe-Rust **PNM/PAM/PFM-only** façade re-exporting the Netpbm (PBM, PGM,
PPM, PAM) and floating-point PFM codec from
[zenbitmaps](https://github.com/imazen/zenbitmaps) (exact same code and API,
configured via `PnmEncoderConfig` / `PnmDecoderConfig` over `zenpixels` views
and buffers).

PNM and PFM are built directly into `zenbitmaps` (`features = ["pnm"]`)
alongside BMP, ICO, farbfeld, QOI, TGA, and Radiance HDR — if you already use
`zenbitmaps` or want other bitmap formats, use `zenbitmaps` directly.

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

## Supported formats & features

| Variant | Bit depths / samples | Decode | Encode | Streaming / Row IO (`zencodec`) | Notes |
| --- | --- | --- | --- | --- | --- |
| `P1` PBM (ASCII) | 1-bit bilevel | Yes | Yes | Full-input decode; streaming `RowEncoder` | Exact polarity and line wrapping |
| `P4` PBM (binary) | 1-bit packed | Yes | Yes | Strip incremental/push; streaming `RowEncoder` | Multi-image binary sequences (`decode_next` / `append_frame`) |
| `P2` PGM (ASCII) | `MAXVAL` 1–65535 (8/16-bit) | Yes | Yes | Full-input decode; streaming `RowEncoder` | Full-range normalization; exact codes via `pnm::decode_codes` |
| `P5` PGM (binary) | `MAXVAL` 1–65535 (8/16-bit) | Yes (`PixelCow::Borrowed` at `255`) | Yes | Strip incremental/push; streaming `RowEncoder` | Multi-image binary sequences; zero-copy borrow at `MAXVAL=255` |
| `P3` PPM (ASCII) | `MAXVAL` 1–65535 (8/16-bit) | Yes | Yes | Full-input decode; streaming `RowEncoder` | Full-range normalization; exact codes via `pnm::decode_codes` |
| `P6` PPM (binary) | `MAXVAL` 1–65535 (8/16-bit) | Yes (`PixelCow::Borrowed` at `255`) | Yes | Strip incremental/push; streaming `RowEncoder` | Multi-image binary sequences; zero-copy borrow at `MAXVAL=255` |
| `P7` PAM (standard) | `MAXVAL` 1–65535 (1–4 ch) | Yes (`PixelCow::Borrowed` at `255`) | Yes | Strip incremental/push; streaming `RowEncoder` | Gray, GrayAlpha, RGB, RGBA; multi-image binary sequences |
| `P7` PAM (arbitrary / wide) | 1–255+ channels | Yes | Yes | Direct `pnm` helpers | `pnm::inspect_pam`, `pnm::decode_pam_codes`, `pnm::decode_pam_next_codes`, `pnm::encode_pam_codes` |
| `Pf` / `PF` PFM | 32-bit float (GrayF32 / RgbF32) | Yes | Yes | Byte-range incremental/push; buffered `RowEncoder` | Normalized to top-down native-endian `f32`; configurable `PfmByteOrder` & `PfmScaleConvention` |

### Options, policies & features

- **Color & exactness policies:** Choose `PnmTransfer` (`Srgb` default, `Bt709`, `Linear`, `Unknown`) on `PnmDecoderConfig` / `PnmIntegerOptions`. `PnmIntegerOptions` enforces exact normalized samples by default (`PnmSamplePolicy::Exact`); opt into `PnmSamplePolicy::Round` for `MAXVAL` rounding, `PnmAlphaPolicy::Discard` for dropping straight alpha, and `PnmGrayPolicy::WeightedLuma` for BT.601 RGB8-to-PGM reduction.
- **PFM options:** `PfmOptions` selects byte order and scale convention (`PfmScaleConvention`) via `PnmEncoderConfig::with_pfm_options`.
- **Limits & cancellation:** Enforces `max_width`, `max_height`, `max_pixels` (120 MP decode default), peak live `max_memory_bytes` (1 GiB decode default; retained + scratch + output on encode), and `enough::Stop`.
- **Cargo features:** Default build is `no_std` + `alloc` with `pnm` enabled via `zenbitmaps 0.3`. Optional features: `std`, `zencodec` (codec traits + incremental/row APIs), and `inventory` (structural file-region inspection).

See the full [format support matrices](https://github.com/imazen/zenbitmaps/blob/main/docs/format-coverage.md#netpbm-and-pfm-pnm) in `zenbitmaps`.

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
