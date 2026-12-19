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

Default builds support `no_std` with allocation. Enable `std` for standard
library integration, `zencodec` for the codec traits, or `inventory` for
structural inspection through those traits.

Version 0.2 requires Rust 1.93. For applications migrating from 0.1, replace
raw raster input with `PixelView` and receive the decoded raster as a
`PixelBuf`. The BMP APIs are in `zenbitmaps`.

Dual-licensed under MIT or Apache-2.0.
