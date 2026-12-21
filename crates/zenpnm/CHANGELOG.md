# Changelog

## [0.2.0] - 2026-12-21

- Configure encode and decode with `PnmEncoderConfig` / `PnmDecoderConfig`
  paired with `encode_pnm` / `decode_pnm`. Accept `PixelView` (or canonical
  packed byte-slice methods on `PnmEncoderConfig`) for raster input and return
  a zero-copy-capable `PixelCow` from `decode_pnm`. Use `zenbitmaps` with the
  `bmp` feature for BMP. Rust 1.93 is required.
- PNM/PFM-only façade re-exporting the exact same `pnm` codec implementation
  built into `zenbitmaps 0.3` (enables only its `pnm` feature by default).
- Read and write P1–P7 and PFM, including binary Netpbm sequences. Select
  integer transfer, MAXVAL, PFM byte order and PFM scale convention.
- Preserve exact integer codes and arbitrary PAM tuple metadata.
- Enable `zencodec` for codec traits and `inventory` for structural inspection.
