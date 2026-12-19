# Changelog

## [0.2.0] - 2026-12-19

- Use `PixelView` for raster input and `PixelBuf` for decoded images.
  Use `zenbitmaps` with the `bmp` feature for BMP. Rust 1.93 is required.
- Share the Netpbm and PFM implementation and reference tests with
  `zenbitmaps 0.3`. The default build enables only its `pnm` feature.
- Read and write P1–P7 and PFM, including binary Netpbm sequences. Select
  integer transfer, MAXVAL, PFM byte order and PFM scale convention.
- Preserve exact integer codes and arbitrary PAM tuple metadata.
- Enable `zencodec` for codec traits and `inventory` for structural inspection.
