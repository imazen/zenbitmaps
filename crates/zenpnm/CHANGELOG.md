# Changelog

## [0.2.0] - 2026-12-21

- Configure encode and decode with `PnmEncoderConfig` / `PnmDecoderConfig`
  implementing `zencodec` 0.2 traits unconditionally (`cfg.encode(view)`,
  `cfg.decode(&bytes)`, `cfg.job()...`, plus canonical packed byte-slice
  helpers `encode_rgb8_srgb` / `encode_rgba8_srgb` / `encode_gray8_srgb`).
  Synchronous helpers take `stop: Option<&dyn Stop>` (pass `None` when
  cancellation is not needed).
  Use `pnm::decode_borrowed` for zero-copy `PixelCow::Borrowed` decoding on
  binary P5/P6/P7 (`MAXVAL=255`). Use `zenbitmaps` directly for BMP and other
  bitmap formats. Rust 1.93 is required.
- PNM/PFM-only façade re-exporting the exact same `pnm` codec implementation
  built into `zenbitmaps 0.3` (enables only its `pnm` feature by default).
- Read and write P1–P7 and PFM, including binary Netpbm sequences. Select
  integer transfer, MAXVAL, PFM byte order and PFM scale convention.
- Preserve exact integer codes and arbitrary PAM tuple metadata.
- Enable `convert` for opt-in automatic lossless pixel conversion / decode
  preference negotiation (`zenpixels-convert`), and `inventory` for structural
  inspection.
