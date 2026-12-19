# zenbitmaps

The [workspace](Cargo.toml) contains zenbitmaps and [zenpnm](crates/zenpnm).
Both use the same Netpbm implementation. Keep the decoded samples and their
color interpretation consistent across whole-image, incremental and row APIs.

## Choosing features

The default feature set is empty. Detection still recognizes PNM and farbfeld
signatures. Decoding either without its feature reports which feature to enable.

| Feature | Formats or behavior |
| --- | --- |
| `pnm` | PBM, PGM, PPM, PAM (P1–P7) and floating-point PFM |
| `farbfeld` | Big-endian RGBA16 |
| `bmp` | Windows and OS/2 BMP and DIB, including indexed, packed, RLE and Huffman 1D data |
| `dib-png`, `dib-jpeg` | Enable `bmp` and the corresponding embedded codec |
| `ico` | Multi-image icons and both compressed DIB codecs |
| `qoi`, `tga`, `hdr` | QOI, Targa and Radiance RGBE/XYZE, respectively |

`all` includes the six built-in formats (`pnm`, `farbfeld`, `bmp`, `qoi`, `tga`,
`hdr`), SIMD, `rgb` and `imgref`. Enable `ico`, compressed DIB codecs, `std`,
`zencodec` adapters or `inventory` separately as needed. `inventory` enables
`zencodec`. See the [format checklist](docs/format-coverage.md) and
[reference fixtures](tests/fixtures/README.md#format-variant-artifacts).

## API and regression checks

- Follow [codec-design](https://github.com/imazen/codec-design) and the
  `zencodec` traits. Use `with_` setters and bare getter names. Keep
  `#![forbid(unsafe_code)]` and support `no_std` with `alloc`.
- Prefer additions, deprecations and feature gates. Queue unavoidable breaks
  under `QUEUED BREAKING CHANGES` in the [changelog](CHANGELOG.md) for one
  approved leading-digit bump.
- Integer PNM rasters normalize samples to the full native range. Use
  `decode_pnm_codes` for the original codes and MAXVAL. Binary 16-bit PNM
  samples are big-endian on disk and native-endian in memory. Check
  `gray16_nonmax_maxval_binary_ascii_agree` and
  `p3_ascii_and_p6_binary_16bit_agree` in [roundtrip](tests/roundtrip.rs).
- The default P6 adapter reports sRGB on preflight and decode. Run
  [`pnm_rgb_transfer_matches_preflight_on_owned_and_incremental_paths`](tests/pam_gray_alpha.rs)
  to compare the descriptor and sample bytes.
- Test feature dispatch with [`pnm_detection_and_feature_dispatch` and
  `farbfeld_detection_and_feature_dispatch`](tests/format_features.rs).
  Check [`pnm_binary_over_cap_header_rejected_without_huge_alloc`](tests/default_pixel_cap.rs)
  for rejection before allocating a large raster.
- Check [`long_inventory_walks_retain_one_shot_timeout`](tests/inventory_review2.rs)
  for cancellation during traversal. For [TGA row encoding](docs/tga-row-contract.md),
  run [`declared_tga_rejects_incomplete_rows`](tests/tga_declared_rows.rs).

## Commands

- `cargo check --all-features` checks the library.
- `just test` runs the all-features tests. `just feature-check` also checks
  reduced configurations.
- `just clippy` checks all targets and features with warnings denied.
- `just check-no-std` checks the no-default-features build on wasm32.
- `just api-doc-check` verifies public API snapshots. `just fmt` formats the
  code and regenerates the snapshots. Review any changes.

## Open work

[Issue #60](https://github.com/imazen/zenbitmaps/issues/60) tracks format
coverage and the public raster API. Check the issue and the conformance
checklist before picking up a variant. Historical fixes and regression
references are in the [changelog](CHANGELOG.md#bitmap-regression-history).

## Credits

PNM implementation draws from [zune-ppm](https://github.com/etemesi254/zune-image),
BMP from [zune-bmp](https://github.com/etemesi254/zune-image) 0.5.2,
and farbfeld from [zune-farbfeld](https://github.com/etemesi254/zune-image) 0.5.2,
all by Caleb Etemesi (MIT/Apache-2.0/Zlib licensed).

See FEEDBACK.md if it exists.
