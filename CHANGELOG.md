# Changelog

[![commits since latest release](https://img.shields.io/github/commits-since/imazen/zenbitmaps/latest?style=flat-square)](https://github.com/imazen/zenbitmaps/releases)

All notable changes to this project will be documented in this file.

## [0.3.0] - 2026-12-21

### Upgrading from 0.2

- Enable `pnm` for Netpbm and PFM, or `farbfeld` for farbfeld. `all` includes
  both (and excludes `convert`, `ico`, `dib-png`, and `dib-jpeg`). Format
  detection recognizes their signatures with either feature disabled and decode
  reports the required feature.
- `zenpnm 0.2` is a PNM/PFM-only façade re-exporting the exact same `pnm`
  codec code from `zenbitmaps` (Netpbm and PFM remain built directly into
  `zenbitmaps` under the `pnm` feature).
- `zencodec` 0.2 traits are now always enabled on every format config pair
  (`<Fmt>EncoderConfig` / `<Fmt>DecoderConfig`) and re-exported at the crate
  root. Enable the opt-in `convert` feature (`zenpixels-convert`) for automatic
  lossless encode adaptation, dead-lane compaction, and lossless decode
  preference negotiation; without `convert`, unsupported formats return an
  error listing the exact accepted native formats and opt-in guidance.
- Integer PNM samples decode to the full range of their native sample type.
  Use the exact-code APIs to recover the file's original codes and MAXVAL.
  PFM and Radiance decode to native float rasters.

### Raster and zencodec-native API

- Each enabled format exposes one canonical `<Fmt>EncoderConfig` /
  `<Fmt>DecoderConfig` pair implementing `zencodec` 0.2 traits unconditionally
  (`cfg.encode(view)`, `cfg.decode(&bytes)`, `cfg.probe(&bytes)`, and
  `cfg.job()...` for limits, cancellation, streaming/row IO, and inventory),
  removing the redundant per-format `encode_<fmt>` / `decode_<fmt>` free
  functions. Format-specific helpers live in the `pnm`, `bmp`, `dib`, `tga`,
  and `ico` modules.
- Split `zenpixels-convert` out behind an opt-in `convert` feature (excluded
  from `default` and `all`) so standalone format builds stay lean and
  dependency-light while keeping one unified API path.
- Encoders accept `zenpixels` views and expose explicit named canonical packed
  byte-slice convenience methods (`encode_rgb8_srgb`, `encode_rgba8_srgb`,
  `encode_gray8_srgb`, `encode_rgba16_ne_srgb`, `encode_rgbf32_ne_linear`) on
  both configs and `zencodec` encoders, validating dimensions, overflow, exact
  length, alignment, limits, and cancellation.
- Synchronous public helpers (`decode`, `decode_with_limits`, `decode_into`,
  `encode_*_srgb`, `encode_rgbf32_ne_linear`, and format-module helpers) now
  take `stop: Option<&dyn Stop>` instead of `impl Stop` / `Unstoppable`; pass
  `None` when cancellation is not needed. Job/streaming APIs continue to use
  `zencodec`'s `SharedPulse` / `StopToken`.
- `decode`, `decode_with_limits`, and `pnm::decode_borrowed` return `PixelCow`
  so binary PNM/PAM with `MAXVAL=255` can still borrow input bytes zero-copy.
  `DecoderConfig::decode` returns an owned `DecodeOutput`. `decode_into` accepts
  a matching `PixelViewMut`.
- Removed legacy raw pixel/layout entry points and redundant root aliases;
  the default codec graph no longer pulls `rgb`, `imgref`, `zenpixels-convert`,
  or direct `linear-srgb`, keeping standalone format builds lightweight.
- Netpbm MAXVAL reduction and Radiance shared-exponent quantization are
  rejected by default. Enable them through the format's sample policy.
  Netpbm also has separate opt-ins for alpha discard and RGB luma reduction.
  For general lossy conversions, convert explicitly with `zenpixels-convert`
  (`ConvertPolicy::codec_fit()`, `ConvertPolicy::permissive()`, or
  `ConvertPolicy::display_sdr_bt2408()`).

### Format support

- **Netpbm and PFM:** Write all P1–P7 variants and explicit `PnmVariant::Pfm`.
  Select integer transfer, MAXVAL, alpha discard, weighted luma, and PFM byte
  order and scale across direct, one-shot, and row APIs. Read and write binary
  image sequences, PAM alpha and arbitrary PAM tuples, with exact-code rows
  for wide tuples.
- **BMP and DIB:** Preserve embedded ICC, linked ICC references, calibrated
  RGB, orientation and resolution. Read and write OS/2 bitmap arrays, RLE24
  and Huffman 1D (decode-only, built-in zero-dependency pure safe-Rust T.4 1D
  MH decoder; `ccitt` dependency and `bmp::encode_os2_huffman` removed). Write
  Windows indexed, RLE4/RLE8 and packed bitfield BMPs.
  The independent `dib-png` and `dib-jpeg` features decode, probe, stream,
  inventory, and wrap `BI_PNG` and `BI_JPEG` payloads with their outer color
  metadata.
- **ICO:** Single-image `IcoEncoderConfig` / `IcoDecoderConfig` with
  `zencodec` traits, `IcoCollectionConfig` (`CollectionFactory` / `Collection`
  with lazy `DynReadAt` access), structural `inventory`, and multi-entry
  writers for PNG, indexed, RGB24, RGBA8, and packed-bitfield entries. `ico`
  enables both compressed DIB codecs.
- **TGA:** Read grayscale-alpha, 16-bit palette indices, and TGA 2.0 extension
  gamma and alpha association by default (`with_extension_color(false)` opts
  into TGA 1.0 streaming before EOF). Expose TGA 2.0 encoder options on
  `TgaEncoderConfig`, plus full extension/developer metadata and indexed
  writers in `tga`.
- **Radiance HDR:** Read and write RGBE and XYZE, with selectable axes and
  flat or RLE output. Decode legacy repeat runs. Preserve declared primaries
  and reverse exposure and RGB color correction in the declared RGB frame.
- **QOI:** Write sRGB or linear-sRGB transfer signaling across RGB/BGR/BGRX/
  RGBA/BGRA and preserve the full RGBA decoder state for RGB output. Strict
  end-marker and exact-length validation is enabled by default
  (`with_strict(false)` or permissive `DecodePolicy::strict(false)` opts out).
- **Farbfeld:** Read and write exact big-endian RGBA16, including RGB samples
  under zero alpha, through whole-image and row APIs.

### Correctness and validation

- Decode uncompressed 24-bit and 32-bit TGA in strips for both left origins,
  with cancellation checks every 16 rows.
- Enforce peak live `max_memory_bytes` across encode and decode paths (including
  retained frame buffers, streaming/compaction scratch, and auxiliary outputs),
  tighten per-format encode/decode resource estimate bounds in `zencodec`
  planners, layout-aware opacity validation (including packed `ARGB1555`), exact
  Radiance header decimal roundtrip in `Exact` mode, display-order checks on
  buffered PFM/HDR row encoders, and accurate CICP/ICC propagation in
  `ImageInfo`. Reject unsupported packing, color, range, and alpha before
  encoding; a failed row push invalidates the encoder.
- Preserve DIB boundaries and external alpha masks. Decode palette-free RLE8
  as grayscale and reject unsupported RLE depth combinations.
- Add independent reference artifacts for native samples, color metadata and
  supported delivery modes. Resolve zenpng 0.2.0 and zenpixels-convert 0.6.2
  from the registry.

## [0.2.0] - 2026-12-09

- Release against published crates.io `zenpixels 0.6`, `zenpixels-convert 0.6.1`, `zencodec 0.2`, `garb 0.3.0`, `enough 0.4.5`, and `whereat 0.1.5`, dropping all `[patch.crates-io]` git pins.
- Use zenpixels/zenpixels-convert 0.6 and zencodec 0.2. Dispatch compacted and original encoder views through separate borrows, preserving narrowing, pixels and row-stream behavior.
- All six `zencodec` encoders now resolve and enumerate operating points through typed and erased APIs. Each advertises one fixed decode tier that accepts all decode-complexity requests, with no tunable encode effort or independent alpha quality.

- Retain measured current-sample exact depth for integer PNM decode, and expose native U16 PGM/PPM/PAM encoding through both whole-image and row paths. Focused controls include padded short-final-row input and independent Netpbm numeric readback.
- Independent Netpbm diagnostic reproduces noncanonical Gray16 MAXVAL handling for P5/P7 without changing the established decode contracts (`4016e793`).

- Fresh zeroed buffers request allocator-zeroed storage in every allocation mode; allocation failure policy and buffer contents are preserved.

- TGA shared row encoding now retains and enforces declared dimensions and descriptor, rejects one-shot encoding after row admission, and preserves Pulse cancellation at each boundary. See `docs/tga-row-contract.md`.

### QUEUED BREAKING CHANGES

- The optional zencodec adapter uses the zenpixels 0.6 raster family; callers must use the same pixel/core sources.

- Deep integer PNM now returns full-range U16: Gray16 normalizes MAXVAL, PPM/PAM RGB uses the new `PixelLayout::Rgb16`, and PAM RGBA uses `Rgba16`. Callers expecting raw gray codes or narrowed RGB8/RGBA8 must migrate. PAM encoding supports all three deep layouts.

- The zencodec trait implementations follow zencodec's Pulse operation-control
  contract (zencodec 0.2; written at ideal-api `f73a7e0e`, pinned to the family
  revision `f5a7fd46`): every encode/decode job implements
  `with_pulse` and retains the caller's `SharedPulse`, incremental `step` takes
  `Option<&dyn Pulse>`, and byte requests are `InputRequest`
  (`c1805f4a`, optional migration `e82fe143`). Pulses are
  checked for cancellation only; no zenbitmaps stage reports progress.

### Dependency compatibility

- The optional-control root now uses core `feb09f9f`, paired pixels `283655c5`
  and PNG `7b6d1436`. Native PNG tests share the core family, removing the old
  split without changing its layout assertion. The portable root passed 26
  pulse/QOI/bitmap controls on `c14ee708`; strict Clippy found an inventory-only
  helper compiled without its consumer. Repair `ad38b84a` now passes strict
  Clippy with and without inventory. The standalone fuzz graph now resolves
  one shared family and all fuzz bins compile after the targeted pixel update;
  only core, pixels and converter changed in its lock (`ed818526`).
  The combined three-codec wrapper
  retained its failure: rc1, 373s, peak-RSS 0.81GiB, min-avail 13902MiB,
  peak-load 2.45 (not per-codec performance).

- Pin the zencodec 0.2 family revision (ideal-api `79676215`, after
  `f5a7fd46`) in the root and fuzz manifests (the fuzz crate was still on
  `5ed2dade`), and require zencodec and the testkit `>=0.2.0, <0.4.0`: with a
  0.1 range the lock could give zenbitmaps the registry 0.1.26 that the
  bench-only zenpng 0.1.4 needs. That zenpng stays on crates.io zencodec 0.1 in
  its own graph, so its compatibility patch is dropped. Review pin only: not for
  main until zencodec 0.2 ships.

- Admit archmage/magetypes 0.9.31-beta.1 in the current-main tool graph while retaining compatible stable requirements (`bde1123f`). Strict library lint and all 24 library tests pass.

### Changed

- Upgrade `archmage` requirement to `0.9.33` and advance the `zenflate` (`7270e38f`), `zenpixels` (`7badb147`), `zencodec` (`119f3133`), and `zenpng` (`daab17d5`) patch pins in root and fuzz manifests.

- Update dependency floors (`enough` 0.4.5, `zenbench` 0.1.11, `zenutils-apidoc` 0.1.1) and advance the `zenflate` patch pin to `f6c96cc6` (`zenflate` 0.4.1).

- Accept the archmage and magetypes 0.9.31 stable release.

- Farbfeld RGBA8 encoding appends each expanded pixel in one call instead of one
  call per sample; output bytes are unchanged. `tests/farbfeld_rgba8_regression.rs`
  checks every 8-bit value in each channel position, row tails and the 16-row
  cancellation cadence against an independent `v * 257` big-endian expectation.
  On one Neoverse-N1 host, encode time fell 54.6–76.1 % across six RGBA8 sizes
  and 10.2 % at 1×1, with RGBA16, RGB8 and decode controls within ±1 %
  (`benchmarks/farbfeld_fixed_pixel_n1_confirm_2026-10-18.pointer.md`); x86-64 is
  unmeasured.

### Fixed

- BMP Strict-mode image data size check uses overflow-checked arithmetic (`checked_mul` / `checked_add`) so huge dimensions return `BitmapError::InvalidHeader` instead of panicking or wrapping on 32-bit and 64-bit targets (#27).
- BMP OS/2 (`ihsize < 36`) palette size calculation now assigns and uses the parsed `hsize` / `ihsize` before computing palette entry count, fixing short-palette OS/2 BMPs and 16-byte header palette entry sizing (#25).
- `zencodec` `decode()` for BMP and QOI (plus QOI `output_info`, streaming, and incremental decode paths) now preserves BMP `Resolution` (pixels per meter) and QOI `cicp` / transfer descriptor (`Srgb` vs `Linear`) matching `probe()` without altering decoded pixel bytes (#28).
- CI `i686` cross job now passes `--security-opt seccomp=unconfined` in `CROSS_CONTAINER_OPTS` for Rust 1.100 `clone3` compatibility.

- Under zencodec's refusing default `Encoder::begin`, TGA's row path refused
  `begin`; TGA now checks the declaration and reports `AT_FINISH`. BMP gains a row
  path whose `finish` runs the one-shot encode on the pushed rows (byte-identical,
  declaration enforced). A pulse that stops inside native strip decoding is
  `StepError::Cancelled` with its reason, as at the step boundary, instead of a
  codec error (`c1805f4a`; `tests/pulse_controls.rs`, `tests/sansio_bitmaps.rs`).

- BMP BI_BITFIELDS masks wider than 8 bits (10:10:10:2, 11:11:10) were narrowed
  to 8 bits per channel, dropping 2–3 low bits of every sample. They now decode to
  `Rgba16` by bit replication, so each code shifts back out exactly; masks of 8 bits
  or fewer (565, 555, 8:8:8:8) still decode to 8-bit layouts. A missing alpha mask
  gives opaque alpha and `has_alpha = false` in probe. Masks wider than 16 bits are
  refused with `UnsupportedVariant`. Behaviour change: typed 8-bit decodes
  (`decode_bmp_pixels::<Rgba<u8>>`) of such files now return `LayoutMismatch`
  instead of truncated pixels. Regressions in `tests/bmp_wide_bitfields.rs`.

- Streaming PNM, farbfeld and HDR encodes wrote each pushed strip with the one-shot
  encoder into a temporary file, cut its header off and copied the rest into the
  output buffer. Each format's row writer now appends a strip straight to the output
  buffer (strided strips a row at a time, with no gathering copy), and a failed strip
  leaves nothing behind. The bytes are unchanged; a packed strip into a drained stream
  now allocates nothing where it made 4 allocations (`tests/stream_allocations.rs`,
  which fails on the old path). Strided strips are checked byte-identical in
  `tests/sansio_bitmaps.rs`.
- Farbfeld encoding of supported layouts with zero height returns the existing header-only result on 32-bit targets, including widths whose row-byte products overflow; initial cancellation and unsupported-layout rejection are preserved (`7036ed64`).

### Added

- Before/after Coz source-attribution profiles for the farbfeld RGBA8 change, with a
  hash-verified NAS archive of its confirmation evidence
  (`benchmarks/farbfeld_fixed_pixel_coz_2026-10-18.pointer.md`); no timing claim.

- Add a development-only same-binary farbfeld benchmark with per-process byte parity, retained artifacts and fixed Confirm controls.

- Retain a development-only farbfeld parity tool with immutable source snapshots, native i686 coverage and independent byte oracles.

- Standalone farbfeld Coz/timing worker with complete-operation counters and
  full-output SHA256 checks; production code unchanged (eb8988d2).
- QOI incremental decoding on zencodec's sans-I/O contract (PR 32,
  `25a9561`, `b404e58`, and the v2 port): `QoiIncrementalDecoder` holds no
  input and decodes every row the offered bytes guarantee straight into the
  sink; `DecodeCapabilities::incremental` is declared.
- Incremental decode for every format on a shared strip decoder: binary
  PNM (P4-P7) and farbfeld decode strips in place, PFM reads its bottom-up
  rows with range requests, HDR decodes the scanlines the offered bytes
  guarantee (worst case 8 bytes per pixel), and ASCII PNM, BMP and TGA report
  the header early and decode through their one-shot path at the end. Pixels
  match one-shot decoding at every chunk size and truncation point
  (`tests/sansio_bitmaps.rs`).
- Streaming encode output for PNM (P5/P6/P7), farbfeld and HDR: `begin`
  writes the header, `push_rows` encodes each strip, `pending_output` streams
  it, byte-identical to the one-shot encoders; PFM buffers until `finish`.
  These encoders now declare `push_rows` and `streaming_output`.
- QOI streaming encode: `push_rows` encodes each strip as it arrives,
  byte-identical to the one-shot encoder; `begin` writes the final header so
  `pending_output`/`consume_output` stream the file while rows arrive.
  Declares `push_rows` and `streaming_output`.
- `Encoder::take_output` on every streaming encoder: PNM, farbfeld and HDR keep
  their output in zencodec's `OutputBuffer` and hand it over without a copy; QOI
  hands over its strip buffer when nothing was partly consumed.
- Farbfeld `encode` and `begin` refuse a zero width (encode panicked in
  `chunks_exact(0)`; the decoder already refuses such files). Found by the
  testkit's rule that `begin` agrees with `encode` on zero sizes.
- `begin` reports zencodec's `OutputTiming` (zencodec PR 149): PNM P5/P6/P7,
  QOI, farbfeld and HDR answer `streaming(0)` (each strip is written as it
  arrives); PFM, stored bottom-up, answers `AT_FINISH`, as do TGA and BMP
  through the trait default. Tests assert each answer.
- Streaming-output rules (zencodec PR 149's contract, from an adversarial
  review): a second `begin` says "called twice"; `encode` after `begin` or
  `push_rows` is refused; the job's `max_output_bytes` now bounds the whole
  file on every PNM, QOI, farbfeld and HDR encode path, counting bytes
  already handed out. Before, no encode path checked it (the decode-side
  checks used the memory limit).

### Dependency integration

- Align temporary zencodec/zenmeta/testkit pins with the checked fidelity and operation-matrix contracts (`4fda4391`). Replace coordinated git pins with released versions before publication.


### Tests

- Run shared policy admission and inventory boundary/dispatch checks on all six
  adapters, including strided RGB8 and floating-point HDR inputs.


### Fixed

- Mount the host-prefetched inventory corpus in i686 CI so unchanged conformance tests can access it.

- Poll cancellation while walking QOI opcodes and retain the first typed stop reason; a stopped walk never returns its partial inventory.

### QUEUED BREAKING CHANGES

- Published 0.1.5 audit: `BitmapError::UnsupportedVariant` gained a payload,
  and 39 codec-trait errors now use `At<CodecError>` (already in `2c3df105`).
  See [metadata integration](docs/METADATA_INTEGRATION.md).

### Metadata inventory

- Poll cancellation within PNM header/ASCII scans, HDR rows, TGA RLE/developer entries and BMP RLE/palette/truncation walks; retain the first stop reason and discard partial maps. Input limits now precede header interpretation (`6ea35e2b` supplies the typed error contract).

- Input-byte limits return typed `InputSize` errors before scanning in all six formats; pixel and output limits retain decoder-rejection annotations.

- Reuse PR23 (`4c383dbf`) walkers, original crash fixtures and BMP parser fixes
  behind default-off `inventory`; preserve typed unsupported/invariant errors.
  Native/i686, ExifTool and ImageMagick checks passed.

### Changed
- Dependency floors raised to the tested versions: `enough` 0.4.4, `archmage` 0.9.29, `garb` 0.2.8, `imgref` 1.12.3, `rgb` 0.8.53, `thiserror` 2.0.21; dev: `zenbench` 0.1.10, `codec-corpus` 1.1.0. All compatible; no majors were available (8da8c57).

- **`zencodec` / `zencodec-testkit` / `zenpixels` / `zenpixels-convert`
  requirements now span the published minor and the next one**: `zencodec
  >=0.1.26, <0.3.0`, `zencodec-testkit >=0.1.0, <0.3.0`, `zenpixels >=0.2.13,
  <0.4.0`, `zenpixels-convert >=0.2.13, <0.4.0`. For a `0.x` crate Cargo treats
  the minor as the major, so the previous plain requirements meant `^0.1.26` =
  `>=0.1.26, <0.2.0` and a `zencodec 0.2.0` release would have been invisible
  until this manifest was hand-edited. Floors are unchanged and nothing newer is
  published, so resolution is identical (`cargo metadata --all-features`: one
  copy of each). **Caveat now recorded next to the dev-dep:** the *published*
  `zencodec-testkit 0.1.0` still declares `zencodec ^0.1.26`, so it must
  republish with the widened range before `zencodec 0.2.0` ships or this graph
  would carry two `zencodec` copies. The standing current-plus-next rule is
  documented in the zencodec repo's `CLAUDE.md`.

- **Third-party lockfile refresh — 22 packages, no manifest change needed.**
  `Cargo.lock` only. Run as `cargo update -p …` naming each of the 84
  third-party packages individually, with every zen-family crate
  (`zencodec`, `zencodec-testkit`, `zenpixels`, `zenpixels-convert`, `zenbench`,
  `zenutils-fuzz`, `codec-corpus`, `enough`, `whereat`, `archmage`, `garb`)
  excluded, so nothing in the sibling graph moved. Notable: `thiserror`
  2.0.18 → 2.0.20, `imgref` 1.12.2 → 1.12.3, `bytemuck` 1.25.0 → 1.25.2,
  `bytemuck_derive` 1.10.2 → 1.12.0, `libc` 0.2.186 → 0.2.189, `memchr`
  2.8.2 → 2.8.3, `serde` 1.0.228 → 1.0.229, `bitflags` 2.13.0 → 2.13.1, plus
  `clap`/`proc-macro2`/`quote`/`syn`/`serde_json`/`zmij`/`libredox`/`rustversion`.
  Every direct third-party requirement (`imgref "1.12"`, `rgb "0.8"`,
  `thiserror "2.0"`) is a caret range that already admits the newest release,
  so no manifest edit was required — `cargo outdated --root-deps-only` reports
  only zen-family crates behind, and those are deliberately out of scope here.
  All 417 tests pass, `cargo clippy --all-targets -- -D warnings` (the CI
  invocation) is clean, `cargo fmt --all --check` is clean, the committed
  public-API snapshot is unchanged, and `cargo hack check --rust-version`
  still passes at the declared MSRV of 1.93.

  The two **nested** tracked lockfiles were refreshed under the same
  constraint: `fuzz/Cargo.lock` (14 packages — `getrandom` 0.3.4 → 0.4.3,
  `libc` 0.2.189, `cc` 1.4.4) and `apidoc/Cargo.lock` (14 packages —
  `rustdoc-types` 0.57.4, `serde` 1.0.229, `syn` 3.0.4). Both still
  `cargo check --all-targets` clean, and the committed public-API snapshot is
  still current under the newer `rustdoc-types`/`public-api`.

### Fixed

- PNM encode polls cancellation between bounded payload chunks instead of
  copying the whole image at once (edc6ed5). Copy chunks span 64 KiB–1 MiB;
  Gray8-to-Rgb8 chunks span 16–256 Ki samples. This avoids tiny copies for
  narrow images. Byte-equivalence and narrow-image polling tests pass.

- **Pushes to `main` now cancel their superseded CI runs.** `ci.yml` keyed its
  concurrency group on `${{ github.head_ref || github.run_id }}`.
  `github.head_ref` is populated only for `pull_request` events, so on a push it
  was empty and the group fell through to `github.run_id` — unique per run, so no
  two pushes ever shared a group and `cancel-in-progress` could never fire. Every
  push started a full matrix that ran to completion even when several commits
  landed seconds apart. Now keyed on `${{ github.ref }}`, which is set for both
  event types, so PR cancellation is unchanged and consecutive pushes supersede
  each other.

- **CI's `Clippy` job was red since at least 2026-08-27**: `swap_rb_3` /
  `swap_rb_4` are called only from the `bmp`, `tga` and `qoi` modules, all of
  which are off at the default feature set (`default = []`), so
  `cargo clippy --all-targets -- -D warnings` failed on `dead_code`. Both are
  now gated on `any(feature = "bmp", feature = "tga", feature = "qoi")`, as are
  the two tests that exercise them — CI's `cargo test --features bmp` leg keeps
  those running, so no coverage is lost. No behaviour change.

- **The `Fuzz regression` CI job could not fail.** It ran
  `cargo test --test fuzz_regression 2>/dev/null || echo "No regression test
  found…"` inside an `if [ -d fuzz/regression ]` guard, so a genuinely failing
  suite, a missing corpus, and a missing harness all reported green.
  `tests/fuzz_regression.rs` has existed the whole time, so the fallback was
  masking real failures rather than covering a missing target. The step is now
  a bare `cargo test --test fuzz_regression`, and the harness asserts at least
  `MIN_SEEDS` (5) replayable seeds are present — `zenutils_fuzz::RegressionSuite`
  treats a missing or empty seed dir as a clean no-op, so an emptied or renamed
  `fuzz/regression/` previously passed without replaying anything.
  Mutation-verified: removing the corpus and injecting a panic into the `decode`
  target each fail the test with exit code 101.

- **1/2/4-bpp uncompressed BMP rows were read without the mandatory 4-byte
  row alignment**, silently scrambling every scanline after the first for any
  width whose packed row size isn't a multiple of 4 (issue #20, 2026-08-26
  ultracode sweep, adversarially verified — the 8/16/24-bit branches already
  skipped the aligned stride; the standard pal1/pal4 fixtures are 127 px wide
  and accidentally aligned, which is why they never caught it). The sub-byte
  branch now skips to the aligned stride per row. Regression: hand-crafted
  9x3 1-bpp fixture with junk padding bytes; mutation-verified (fails with
  the skip removed). Also cleared the new clippy `-D warnings` wall
  (chunks_exact → as_chunks, expand_bits rewritten on `as_chunks_mut`).

### Added

- Implement `zencodec::CategorizedError` for `BitmapError` (the origin-first
  `ErrorCategory` taxonomy, now published as zencodec `0.1.26`; originally
  landed against the pre-release `caterr-reshape` branch via a since-removed
  temporary `[patch.crates-io]` pin) plus a
  `From<BitmapError> for At<zencodec::CodecError>` bridge, so every
  `zencodec` trait adapter (`type Error`) is now `At<zencodec::CodecError>`
  (Pattern B) instead of the bare `At<BitmapError>` (Pattern A) — the
  category and originating codec name (`"zenbitmaps"`) now survive
  dyn-dispatch type erasure. New `BitmapError::OutOfMemory(String)` (genuine
  `try_reserve`/allocator-exhaustion failures and `checked_mul` address-space
  overflows — the latter also covers the pre-existing `DimensionsTooLarge`
  variant, which now categorizes as `Resource(OutOfMemory)` too) and
  `BitmapError::DecompressionBomb(String)` (the BMP RLE-ratio and
  1024×-amplification guards, now routed to the new
  `LimitKind::DecompressionRatio` instead of a generic `InvalidData`) —
  distinct from a configured `ResourceLimits` cap
  (`BitmapError::LimitExceeded`, unchanged shape, still categorizes to
  `Resource(Limits(kind))` via a message-prefix classifier locked by a test
  against every real construction site). QOI header decode errors
  (`rapid_qoi::DecodeError`) are matched variant-by-variant instead of
  stringified via `{e:?}` — `NotEnoughData` now categorizes as
  `Image(UnexpectedEof)` and `InvalidMagic` as `Image(Unsupported(Type))`,
  rather than both collapsing into one `InvalidHeader(String)` bucket. Added
  `tests/truncation_series.rs` (zencodec-testkit
  `check_decode_truncation_series`, one test per format) verifying a
  truncated encoded file always categorizes as incomplete-input, never an
  internal/OOM/caller-fault category.
- Honor `zencodec::AllocPreference` (3-mode, per-site) at untrusted decode
  allocations, and implement `estimate_decode_resources` for all six bitmap
  `DecoderConfig`s. Each format's full-image output buffer (sized from the
  untrusted header dimensions) now defaults to the fallible `try_reserve` path —
  a malicious header gets a graceful `BitmapError::LimitExceeded` rather than an
  abort — while bounded per-row / palette scratch keeps the fast infallible
  `vec!`. `ResourceLimits::prefer_fallible_allocations` overrides every site at
  the zencodec decode boundary (`Fallible`/`Infallible` force one path,
  `CodecDefault` keeps each site's default); the bare `decode()` API is
  unchanged. New crate-local `AllocPref` (mirror of `AllocPreference`, so the
  always-compiled decode pipeline needn't name the optional dep) + `alloc_util`
  helpers. `estimate_decode_resources` delegates to a shared
  `codec::trivial_decode_resources`: working set ≈ output buffer only
  (`ThreadingInformation::SERIAL`, core-adjusted), structural not calibrated.
- vCPU-aware resource estimation via zencodec's unified `estimate` API. All six
  bitmap `EncoderConfig`s (PNM, BMP, farbfeld, HDR, TGA, QOI) now override
  `estimate_encode_resources(&ImageCharacteristics, &ComputeEnvironment)`,
  returning a core-adjusted `ResourceEstimate`. They share a
  `codec::trivial_encode_resources` helper: these formats encode in a single
  serial pass (`ThreadingInformation::SERIAL`) with peak ≈ input + output and a
  linear pixel-count time term. The per-format output ratios (~1.0× for the raw
  formats, ~0.6× for QOI) are structural placeholders, not a measured fit.

### Changed

- **BREAKING (0.2.0):** `BitmapError::UnsupportedVariant` now carries a
  leading `UnsupportedKind` tag (`Type` | `Feature`) ahead of the existing
  `String` message: `UnsupportedVariant(String)` →
  `UnsupportedVariant(UnsupportedKind, String)`. `Type` = the format,
  container, or named sub-format/profile isn't implemented at all (an
  unrecognized BMP compression scheme or bit depth, a PNM sub-format like
  PBM, a whole format disabled at compile time); `Feature` = the format (and
  specific sub-variant) *is* handled, but a narrower configuration within it
  (a bit depth, pixel-layout combination, header field value) isn't. Maps to
  `ErrorCategory::Image(ImageError::Unsupported(UnsupportedImageKind::Type |
  ::Feature))`. **Migration:** `BitmapError::UnsupportedVariant(msg)` →
  `BitmapError::UnsupportedVariant(_, msg)`, or `UnsupportedVariant(..)` if
  the kind and message are both irrelevant to the match. The zencodec
  adapters' own "caller supplied a pixel format this encoder can't produce"
  case no longer constructs `UnsupportedVariant` at all — it now rejects via
  the existing `zencodec::UnsupportedOperation::PixelFormat` axis (already
  used for the codec's other capability-negotiation failures), which is a
  caller-request-origin failure, not an image-format one.
- deps: zencodec is now the published crates.io `0.1.26` and the conformance
  harness dev-dependency is the published `zencodec-testkit 0.1.0`; the
  temporary `[patch.crates-io] zencodec = { git, .. }` pin for the
  pre-release taxonomy (and its interim v0.1.26 release-tag retarget,
  `4cb72a4`) is removed — the whole dependency graph resolves from crates.io.
- deps: migrate to published zencodec 0.1.24 estimate API; drop the temporary
  `[patch.crates-io] zencodec = { git, rev = "0f71295" }` pin (the `estimate` API
  is now on crates.io). The shared `codec::trivial_encode_resources` helper follows
  the refined `ResourceEstimate` API: `ResourceEstimate::new(typ, time_ms as u64)`
  (`wall_ms` is now `u64`, was `f32`), `.with_peak_max(typ + input)` (replaces the
  dropped `.with_peak_range(min, max)`), and the `.with_output_bytes(..)` call is
  gone. All six codec configs delegate to it, so the change is one site.
- **BREAKING (0.2.0):** the public error type is now `At<BitmapError>`
  (`whereat::At` wrapping the `BitmapError` enum), re-exported as
  `zenbitmaps::At` alongside a `pub type Result<T> = Result<T, At<BitmapError>>`.
  Every `decode*`/`encode*`/`probe_bmp` entry point — and the `zencodec`
  adapters' associated `Error` types — now return the wrapped form, which
  carries a captured `file:line` location (and, via
  `whereat::define_at_crate_info!`, a GitHub source link) for server-side
  stack traces on malformed-input failures. **Migration:** match on the inner
  enum through `err.error()` (returns `&BitmapError`), e.g.
  `matches!(result.as_ref().map_err(|e| e.error()), Err(BitmapError::LimitExceeded(_)))`
  or `match err.error() { BitmapError::UnrecognizedFormat => .. }`. The
  `BitmapError` enum itself (variant names, `#[non_exhaustive]`) is unchanged;
  only the wrapper is new. Bumps to 0.2.0 (leftmost-non-zero 0.x break).
- Decode now applies a default 120 MP pixel cap (`DEFAULT_MAX_PIXELS`) even when
  no explicit `Limits` are supplied, matching the always-on 1 GiB
  `DEFAULT_MAX_MEMORY_BYTES` byte cap and the wider fleet's 120 MP house
  convention. **Behavior change:** a header declaring more than 120 MP is now
  rejected at the pre-flight dimension check before allocation, whereas
  previously the byte cap alone admitted far larger pixel counts for low-bpp
  formats (e.g. a ~1 G grayscale-px header fit under 1 GiB and decoded). The
  dimension check (`check_dimensions`) now reads the default via `unwrap_or`,
  so it fires on the no-limits path the same way the byte cap already did.
  Opt out by setting `Limits { max_pixels: Some(u64::MAX), .. }`; set a
  smaller `max_pixels` to lower the ceiling. Closes #13. Regression:
  `tests/default_pixel_cap.rs` + `limits::tests`.

### Fixed

- **Historical PPM roundtrip fix ([#10](https://github.com/imazen/zenbitmaps/issues/10)).**
  The first repair narrowed deep ASCII P3 to match binary P6. Full-range
  RGB16 later superseded that workaround. Both paths now retain 16-bit
  samples. See `p3_ascii_ppm_16bit_retains_rgb16` and
  `p3_ascii_and_p6_binary_16bit_agree` in [roundtrip](tests/roundtrip.rs)
  and the [original seed](fuzz/regression/fuzz_roundtrip/pnm-p3-16bit-rgb8-roundtrip-zenbitmaps-10).
- **`Gray16` decode byte order is now consistent across binary and ASCII PNM
  (#12).** `PixelLayout::Gray16` is documented native-endian, but the binary
  P5/P7 path returned the on-disk *big-endian* bytes verbatim
  (`decode_integer_transform`) while the ASCII P2 path emitted *native-endian*
  `u16` (`decode_ascii_samples`), so the same logical 16-bit image decoded to two
  different `pixels()` buffers on little-endian hosts — a consumer reinterpreting
  the bytes as `&[u16]` got byte-swapped values from binary inputs. The binary
  decode path now byte-swaps big-endian on-disk samples to host order, and
  `encode_pam` writes `Gray16` back out big-endian (converting from the
  native-endian buffer), mirroring the farbfeld `Rgba16` convention.
  **Behavior change (little-endian hosts only):** `decode()` of a binary 16-bit
  PGM/PAM now returns native-endian bytes where it previously returned
  big-endian; the on-disk PAM produced by `encode_pam` is unchanged
  (big-endian). `decode → encode_pam → decode` stays pixel-lossless, and is a
  no-op on big-endian hosts. Regressions: `tests/roundtrip.rs`
  (`p5_binary_gray16_decodes_native_endian`, `p5_binary_and_p2_ascii_gray16_agree`,
  `p7_pam_binary_gray16_agrees_with_ascii`, `pam_roundtrip_gray16_lossless`,
  `encode_pam_gray16_writes_big_endian_on_disk`).

### Docs

- README: overhauled to the zen* house conventions — standardized badge row
  (CI/crates.io/lib.rs/docs.rs/MSRV/license, flat-square, no `branch=`), a
  `## Quick start`, the rendered crosslink footer, and a generated, badge-free
  `README.crates.md` (`readme = "README.crates.md"`) so the GitHub and crates.io
  surfaces can't drift. Replaced the headline GiB/s table with a support matrix
  plus `benchmarks/README.md` methodology (no unverified numbers carried over),
  bumped the documented dependency version to 0.2, and corrected the QOI credit
  to a vendored rapid-qoi core.
- README: document the byte conventions that were previously undocumented and
  could cause silent pixel corruption in a downstream renderer — PFM row order
  (decoder normalizes the on-disk bottom-to-top scanlines to top-down) and
  endianness (scale sign selects file byte order; samples returned as
  native-endian `f32` with the scale magnitude applied), and `Gray16` byte order
  (decode returns native-endian `u16` from both binary P5/P7 and ASCII P2;
  `encode_pam` writes big-endian on disk — see #12, which reconciled the code
  paths these docs originally described as divergent). Also added the real
  `encode_*`/`DecodeOutput` signatures and
  field-vs-method shapes, the `encode_ppm` `maxval = 255` / RGB-only contract and
  its accepted/rejected layouts, the `Limits` units + the always-on 1 GiB
  `DEFAULT_MAX_MEMORY_BYTES` default cap (and that the zero-copy borrowed path is
  gated by dimension limits, not `max_memory_bytes`), and corrected the
  PPM/PAM decode-output layout table (PNM never yields `GrayAlpha*`/`Rgb16`/
  `Rgba16`; 16-bit RGB/RGBA downscale to 8-bit). Found via an insulated
  external-developer usability test of the published README.

### Fixed

- QOI/BMP encode of chroma-free RGB no longer fails with
  `UnsupportedVariant`. The load-bearing narrowing (see "Added" below)
  collapses an all-gray RGB(A) view to Gray8, but QOI and BMP have no
  grayscale encode path (QOI: RGB/RGBA/BGRA; BMP: 24-bit RGB / 32-bit
  RGBA), so the reduced buffer hit the encoders' error arm — an all-gray
  RGB image (e.g. solid black) panicked on encode. `reduce_for_raw_encode`
  is now codec-aware: each encoder passes a predicate for the layouts it
  can emit, and the reduction is used only if encodable, else the original
  (broader) view is encoded. Narrowing only ever loses encodability via
  the →Gray path, so PNM and TGA (which encode grayscale) are unchanged.
  Regression: `codec::tests::{qoi,bmp}_all_gray_rgb_not_narrowed_to_unencodable_gray`.
- RLE BMP decompression-bomb DoS: a 158-byte RLE4 BMP declaring width 1 / height ≈ 2.7e8 decoded in ~18 s (found by the fuzz farm). The ~134 MB declared output passed the 1 GiB cap, so the decoder allocated it and ran per-output-pixel post-processing over 268M pixels. Fixes: (1) `decode_rle4` now stops at input exhaustion (`!self.bytes.eof()`), matching `decode_rle8plus` — without it a truncated stream spun `*line` down from the declared height; (2) `decode_rle` rejects an output larger than the compressed stream could plausibly encode (256×-input ratio guard, 64 KiB floor). The repro now rejects in ~3 ms. Regression: `tests/bmp_rle_dos_regression.rs`.
- ASCII PNM (P2/P3) with `maxval > 255` now decodes as true 16-bit. `decode_ascii_samples` emitted a single downscaled `u8` per sample even though `maxval > 255` selects a 16-bit layout (e.g. Gray16) — producing half the bytes the layout declares. That overran `PixelBuffer::as_slice` (OOB panic, reached via `zencodecs::push_decode`, fuzz zenpipe#51) and silently dropped 16-bit precision. 16-bit samples are now emitted as 2 raw native-endian bytes (matching the binary Gray16 path) and out-of-range samples are clamped to `maxval`. Regression: `tests/pnm_ascii_16bit_regression.rs`.

### Added

- Load-bearing descriptor narrowing on the zencodec encode path
  (zenpixels-convert 0.2.13 `load_bearing` #30): PNM/QOI/BMP/TGA
  encoders reduce the input view to its bit-exact load-bearing form
  before format mapping — dead alpha drops (RGBA→RGB: PAM→PPM, QOI
  4→3 channels, BMP 32→24, TGA 32→24), chroma-free RGB collapses to
  gray, bit-replicated U16 narrows to U8. Raw formats pay full price
  for dead lanes (no entropy coder downstream), so the reduction wins
  more here than for any compressed codec. Live alpha / real chroma /
  genuine high bits suppress the reduction (scan-proven, never lossy);
  wiring test pins PPM-vs-PAM both ways. Farbfeld (fixed RGBA16) and
  HDR (RGBE) are structurally exempt.

### Changed

- zencodec 0.1.19 → 0.1.22; zenpixels 0.2.10 → 0.2.13;
  zenpixels-convert 0.2.13 added (optional, rides the `zencodec`
  feature).

### Changed

- Removed `tests/` and `benches/` from the published package `include` list; downstream consumers no longer receive ~444 KB of test fixtures and bench sources (local build/test/bench unaffected).
- Vendored the QOI codec core (descriptor, pixel traits, encode/decode kernels)
  from `rapid-qoi` v0.6.x into `src/qoi/rapid_qoi/`, and dropped the external
  `rapid-qoi` Cargo dependency (the `qoi` feature is now self-contained). The
  vendored kernel carries the `QOI_OP_RUN` clamp fix at the source, so both the
  whole-image and the streaming/row-by-row decode paths share one unified,
  clamped implementation; the previous native workaround
  (`src/qoi/run_decode.rs`) was retired and replaced by a thin
  `QoiDecodeState` wrapper over the vendored `decode_range`. Upstream's
  `bytemuck` slice casts were replaced with safe `<[u8]>::as_chunks` so the
  crate stays `#![forbid(unsafe_code)]`-clean with no new direct dependency.
  Attribution preserved in each vendored file (© zakarumych, MIT OR
  Apache-2.0). Decoded pixels verified byte-identical to the reference `qoi`
  crate (0.4.1) across the corpus + synthetic run-heavy/run-at-edge images,
  both whole-image and row-by-row (e580b5e).

### Fixed

- BMP 8-bit grayscale (Gray8) decode is now byte-for-byte lossless on
  decode→encode→decode roundtrips. The 8bpp scanline reader shared the 24-bit
  RGB code path and wrongly applied the BGR↔RGB channel swap
  (`chunks_exact_mut(3).swap(0, 2)`) to single-channel Gray8 rows, scrambling
  pixels in 3-byte groups and dropping the trailing remainder on odd widths.
  The swap is now gated on `num_components == 3`, so Gray8 passes through
  untouched while 24-bit RGB behaviour is unchanged. This fixes the long-open
  `Fuzz (fuzz_roundtrip)` failure on 8bpp BMPs (the no-palette Gray8 crash and
  the paletted finding-#1 class). Encoders were already correct; the bug was
  purely in decode. Regression tests in `tests/roundtrip.rs` cover odd/even
  width Gray8 and odd-width paletted 8bpp (8860526d).
- QOI decode no longer panics (`mid > len`) on spec-valid files where a
  `QOI_OP_RUN` chunk's run-length reaches the output-buffer edge / crosses a
  row boundary. The vendored `decode_range` clamps the run to the remaining
  output and carries the leftover across rows. Regression tests in
  `tests/roundtrip.rs` (a15fe87, #6, fixes #5).

### Changed

- `tests/fuzz_regression.rs` now uses the shared `zen-fuzz-regress`
  test-helper crate (DEDUP-J2). Behaviour is unchanged — same
  `fuzz/regression/` seeds, same two targets (`decode`, `roundtrip`),
  same panic-propagation failure semantics. The in-file `collect_seeds`
  scaffolding is now provided by `RegressionSuite`.

### Added

- Versioned public-API surface snapshot at `docs/public-api/zenbitmaps.txt`,
  originally regenerated by the main test suite. The runner now lives in
  [apidoc](apidoc/tests/public_api_doc.rs). Use `just api-doc` to regenerate
  the snapshots and `just api-doc-check` to check them without updating.
- `tests/fuzz_regression.rs` regression-harness template ported from
  zenwebp (DEDUP-J). Walks `fuzz/regression/` (incl. per-target subdirs)
  and runs every seed through `decode`, `decode_bmp` (gated on `bmp`),
  `decode_farbfeld`, and the `encode_pam`/`encode_bmp[_rgba]` roundtrip
  on the stable toolchain — no nightly required.

## [0.1.5] - 2026-04-17

### Changed

- Bump zencodec to 0.1.19 (release prep)

## [0.1.4] - 2026-04-10

### Added

- Nightly fuzz workflow: 60s smoke on push, 5 min nightly (ff3c341)
- Fuzz dictionary for BMP/PNM targets (f3e0750)
- BMP roundtrip fuzz crash regression seed (748be18)
- Declare `hdr` and `tga` features, add zenbench dev-dep (4eb96f1)

### Changed

- Bump zencodec to 0.1.13 (31be1d7)

### Fixed

- Restore `qoi` and `simd` features and deps for semver compatibility (737f138)
- Reject BMP decompression bombs with insufficient pixel data (be8312b)
- Correct BMP paletted row padding and palette handling (#3) (34521b2, fa3bdd9)
- Make memory cap configurable and remove dead code (6c27738)
- Replace nonexistent `Limits::check_memory` with `check_output_size` (9a63e82)
- Reject oversized dimensions to prevent OOM from crafted input (816eda1)

## 0.1.3 — 2026-04-01

### Changed

- Bump zencodec to 0.1.12
- Bump zenpixels/zenpixels-convert to 0.2.2
- Bump archmage, magetypes, enough, whereat, linear-srgb dependencies

## 0.1.0 — 2026-03-28

Initial release.

### Formats

- **PNM family** (always available): P5 (PGM), P6 (PPM), P7 (PAM), PFM — 8-bit, 16-bit, and float
- **Farbfeld** (always available): RGBA 16-bit
- **BMP** (`bmp` feature): all standard bit depths (1/2/4/8/16/24/32), RLE4/RLE8, BITFIELDS, palette expansion, bottom-up/top-down, grayscale detection, configurable permissiveness levels

### Decode

- Auto-detect format from magic bytes via `decode()` / `detect_format()`
- Zero-copy PNM decoding for maxval=255 (the common case) — no allocation, no copy
- Native byte order BMP decoding via `decode_bmp_native()` (skips BGR-to-RGB swizzle)
- Resource limits via `Limits` (max width, height, pixels, memory)
- Cooperative cancellation via `enough::Stop` on all decode paths

### Encode

- PGM, PPM, PAM, PFM, farbfeld, and BMP encoders
- All encoders accept BGR/BGRA/BGRX input (automatic swizzle)
- Checked arithmetic throughout — no silent overflow on output size calculation

### Type safety

- `rgb` feature: typed pixel API (`RGB8`, `RGBA8`, `as_pixels()`, `encode_*_pixels()`)
- `imgref` feature: 2D buffer API (`ImgVec`/`ImgRef`, `as_imgref()`, `decode_into()`)
- `zencodec` feature: zencodec trait integration for pipeline use

### Design

- `no_std` + `alloc`, `#![forbid(unsafe_code)]`, panic-free
- `BitmapError` is `#[non_exhaustive]`
- Fuzz targets included for PNM, BMP, and farbfeld decode paths

## Bitmap regression history

These entries link earlier fixes to their current checks.

- [PNM byte order](https://github.com/imazen/zenbitmaps/issues/12) once
  differed between ASCII and binary gray images. The [roundtrip tests](tests/roundtrip.rs)
  cover native-endian decode and big-endian PAM output. The same suite covers
  the Gray8 BMP corruption in `bmp_roundtrip_gray8_odd_width_tall` and
  `bmp_roundtrip_paletted8_odd_width`.
- [Fuzzing memory limits](https://github.com/imazen/zenbitmaps/issues/7)
  led to checks for [oversized declarations](tests/default_pixel_cap.rs),
  [RLE expansion](tests/bmp_rle_dos_regression.rs) and
  [regression seeds](tests/fuzz_regression.rs). The [farbfeld encoder](src/farbfeld/encode.rs)
  checks zero-height output before computing a potentially overflowing stride.
- The [PNM transfer regression](tests/pam_gray_alpha.rs) covers the earlier
  mismatch between RGB8 preflight and decode. [Inventory policy tests](tests/inventory_review.rs)
  now use `try_with_policy`. The [inventory traversal test](tests/inventory_review2.rs)
  exercises cancellation during long scans. The [TGA row contract](docs/tga-row-contract.md)
  records the repair for ignored row declarations.
