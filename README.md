# <img src="https://raw.githubusercontent.com/imazen/zenbitmaps/main/assets/icon.svg" width="32" height="32" align="absmiddle" alt=""> zenbitmaps

<!-- crates.io:skip-start -->
[![CI](https://img.shields.io/github/actions/workflow/status/imazen/zenbitmaps/ci.yml?branch=main&style=flat-square&label=CI)](https://github.com/imazen/zenbitmaps/actions/workflows/ci.yml)
[![crates.io](https://img.shields.io/crates/v/zenbitmaps?style=flat-square)](https://crates.io/crates/zenbitmaps)
[![docs.rs](https://img.shields.io/docsrs/zenbitmaps/latest?style=flat-square)](https://docs.rs/zenbitmaps/latest/zenbitmaps/)
[![MSRV](https://img.shields.io/badge/MSRV-1.93-52525b?style=flat-square)](https://github.com/imazen/zenbitmaps/blob/main/Cargo.toml)
[![fuzzing](https://img.shields.io/badge/fuzzing-continuous-0f766e?style=flat-square)](#license--support)
<!-- crates.io:skip-end -->

<a href="#license--support">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://www.imazen.io/badges/zenbitmaps-dark.svg">
    <source media="(prefers-color-scheme: light)" srcset="https://www.imazen.io/badges/zenbitmaps-light.svg">
    <img alt="Imazen-Supported zenbitmaps spec plate" src="https://www.imazen.io/badges/zenbitmaps.svg">
  </picture>
</a>

Pure safe-Rust codecs for bitmap, icon, and Radiance HDR files. Read and write
zenpixels rasters with resource limits and cooperative cancellation.

## Quick start

```toml
[dependencies]
zenbitmaps = { version = "0.3", features = ["pnm"] }
zenpixels = "0.6"
# zenbitmaps = { version = "0.3", features = ["all"] }
```

```rust
use zenbitmaps::{
    DecoderConfig, EncoderConfig, PnmDecoderConfig, PnmEncoderConfig, PnmVariant,
};
use zenpixels::{PixelFormat, PixelView};

let samples = [255u8, 0, 0, 0, 255, 0];
let view = PixelView::from_bytes(&samples, 2, 1, PixelFormat::RGB8_SRGB).expect("two RGB pixels");
let cfg = PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm);
let ppm = cfg.clone().encode(view)?;
let decoded = PnmDecoderConfig::new().decode(ppm.data())?;
assert_eq!(decoded.pixels().row(0), samples);

// Canonical packed byte-slice option over the same config and policy:
let ppm_bytes = cfg.encode_rgb8_srgb(&samples, 2, 1, None)?;
assert_eq!(ppm_bytes, ppm.data());
# Ok::<(), Box<dyn std::error::Error>>(())
```

Each format exposes one canonical `<Fmt>EncoderConfig` / `<Fmt>DecoderConfig`
pair implementing `zencodec` 0.2 traits unconditionally (re-exported at the crate
root, so no separate `zencodec` dependency is needed):

- **One-shot:** `cfg.encode(view)` / `cfg.decode(&bytes)` / `cfg.probe(&bytes)`
- **Limits, cancellation, streaming/row IO, and inventory:** `cfg.job()...`
- **Canonical packed byte slices:** `encode_rgb8_srgb`, `encode_rgba8_srgb`,
  `encode_gray8_srgb`, `encode_rgba16_ne_srgb` (2-byte `u16` aligned), and
  `encode_rgbf32_ne_linear` (4-byte `f32` aligned) directly on the config or encoder.

Note that the `all` feature enables the six lightweight built-in formats
(`pnm`, `farbfeld`, `bmp`, `qoi`, `tga`, `hdr`, plus `simd`, `rgb`, `imgref`)
and excludes `convert`, `ico`, `dib-png`, and `dib-jpeg`.

`decode`, `decode_with_limits`, and `pnm::decode_borrowed` return a `PixelCow`
(borrowing zero-copy for binary PNM/PAM with `MAXVAL=255`). Use `as_view()` to
borrow the pixels, `format()` for their layout and color, or `into_owned()` for
an owned `PixelBuf`. `DecoderConfig::decode` returns a `DecodeOutput` (owning a
`PixelBuf` plus `ImageInfo` metadata; access pixels via `.pixels()` or
`.into_buffer()`).

`PnmIntegerOptions` selects MAXVAL and transfer on `PnmEncoderConfig`, and
`PnmVariant::Pfm` + `PfmOptions` configure PFM byte order and scale conventions.
Format-specific Netpbm helpers (`pnm::decode_borrowed`, `pnm::decode_codes`,
`pnm::decode_pam_next_codes`, `pnm::inspect_pam`, `pnm::decode_next`,
`pnm::append_frame`) live in the `pnm` module.

Decoding preserves the file's native layout, including U16 samples, QOI alpha,
and linear float samples in PFM and Radiance.

### Pixel format conversion (lossless & opting in to lossy)

By default, pixel conversion is **off** to keep builds small and dependency-light:
each encoder accepts only its exact native `PixelFormat`s, and decoders emit
native formats. Passing an unsupported `PixelFormat` returns
`UnsupportedOperation::PixelFormat` with an error message listing the exact
accepted native formats and pointing to the opt-ins below.

- **Automatic lossless conversion (`features = ["convert"]`):** pulls in
  [zenpixels-convert] to enable:
  - strictly lossless encode adaptation (for example `GRAY8 -> QOI RGB8`,
    `GRAYA8 -> BMP/QOI/ICO RGBA8`, `RGB8 -> ICO RGBA8`, `RGB16 -> Farbfeld RGBA16`),
  - lossless dead-lane compaction on one-shot encode (dropping provably
    all-opaque alpha or chroma-free RGB unless an explicit variant pins the
    container), and
  - lossless decode format-preference negotiation
    (`cfg.job().decoder(Cow::Borrowed(&bytes), &[PixelFormat::BGRA8_SRGB])`).
  - Lossy conversions (depth reduction, dropping live alpha, gamut clipping,
    HDR-to-SDR tone mapping) are still rejected.
- **Format-specific lossy opt-ins (no `convert` feature required):**
  - `PnmIntegerOptions::with_sample_policy(PnmSamplePolicy::Round)` (nearest-code
    MAXVAL rounding), `with_alpha_policy(PnmAlphaPolicy::Discard)` (drop straight
    alpha for PGM/PPM), `with_gray_policy(PnmGrayPolicy::WeightedLuma)` (BT.601
    RGB8-to-PGM luma).
  - `HdrEncoderConfig::with_sample_policy(HdrSamplePolicy::Quantize)` (RGBE/XYZE
    shared-exponent quantization).
- **Explicit lossy conversion via [zenpixels-convert]:** choose the policy that
  matches what you want to allow, convert the view, and pass the result to any
  encoder config:
  - `ConvertPolicy::codec_fit()` — rounds bit depth, clips out-of-gamut values,
    converts studio range, and drops proven-opaque alpha while refusing to
    silently discard live transparency.
  - `ConvertPolicy::permissive()` — rounds bit depth, clips gamut, converts
    range, and discards alpha unconditionally.
  - `ConvertPolicy::display_sdr_bt2408()` — tone-maps HDR (`RGBF32_LINEAR`, PQ,
    HLG) to SDR before encoding to 8-bit formats such as BMP, QOI, or TGA.

```rust
use zenbitmaps::{BmpEncoderConfig, EncoderConfig};
use zenpixels::{PixelFormat, PixelView};
use zenpixels_convert::{ConvertPolicy, PixelConvertExt};

// 16-bit RGBA input cannot fit losslessly in 8-bit RGB BMP — opt in explicitly:
let rgba16: [u16; 4] = [65535, 32768, 0, 12800];
let view = PixelView::from_samples(&rgba16, 1, 1, PixelFormat::RGBA16_SRGB)?;

// `codec_fit()` rounds depth while protecting live alpha (use RGBA8_SRGB target);
// `permissive()` also allows discarding alpha to reach RGB8_SRGB:
let rgb8 = view.convert_to(&PixelFormat::RGB8_SRGB, &ConvertPolicy::permissive())?;
let bmp = BmpEncoderConfig::new().encode(rgb8.as_view())?;
assert!(!bmp.is_empty());
```

### Byte conventions for float & 16-bit (read before rendering)

Decoded rows are presented in display order with samples in native byte order.

**PFM (`GrayF32` / `RgbF32`):**
- **Row order is normalized to top-down.** PFM stores scanlines *bottom-to-top*
  on disk; the decoder reverses them so the decoded raster is **top-left-origin**
  like every other format here. You do **not** need to flip it — render row 0 at
  the top. (Encode does the inverse: `PnmEncoderConfig` with `PnmVariant::Pfm` or a
  float view writes your top-down buffer back out bottom-to-top.)
- **Samples are returned as native-endian `f32`.** On disk PFM carries a signed
  scale whose **sign selects byte order** (negative = little-endian file,
  positive = big-endian file); the decoder reads accordingly and re-emits each
  sample as host-native `f32` bytes. Use `decoded.as_view().row_as::<f32>(y)` to read typed samples.
- **The scale magnitude is applied to every sample**, i.e. returned value =
  `file_value * scale.abs()`. The scale is consumed during decode and is **not**
  surfaced separately, so values are already in the file's intended units.
  A non-finite or zero scale is rejected (`InvalidHeader`).
- `PfmOptions::new()` writes a scale of `-1.0` (little-endian, unit scale).

**16-bit integer (`Gray16`, `Rgb16`, `Rgba16`):**

Samples use native-endian `u16` in memory. Integer PNM with `MAXVAL > 255`
normalizes each channel to 0–65535 with nearest-integer rounding. This includes
PAM alpha; `MAXVAL` maps to 65535. ASCII and binary inputs give identical bytes.
Read pairs with `u16::from_ne_bytes`; a byte slice need not have U16 alignment.
`PnmEncoderConfig` with `PnmVariant::Pam` writes these layouts as big-endian samples
with `MAXVAL 65535`, so decoding and re-encoding a canonical buffer preserves
its pixels.

## Format detection

`detect_format()` identifies the format from magic bytes without decoding:

```rust
use zenbitmaps::*;

match detect_format(&data) {
    Some(ImageFormat::Pnm) => { /* PGM, PPM, PAM, or PFM */ }
    Some(ImageFormat::Bmp) => { /* Windows bitmap */ }
    Some(ImageFormat::Farbfeld) => { /* farbfeld RGBA16 */ }
    Some(ImageFormat::Qoi) => { /* QOI */ }
    Some(ImageFormat::Hdr) => { /* Radiance HDR */ }
    Some(ImageFormat::Tga) => { /* TGA (Targa) */ }
    Some(ImageFormat::Ico) => { /* Windows icon */ }
    None => { /* unknown */ }
    _ => { /* future formats */ }
}
```

`decode()` uses this internally and dispatches to the right codec.

## Supported formats

| Format | Feature | Decode | Encode | Streaming / Row IO (`zencodec`) | Color, Metadata & Inventory |
| --- | --- | --- | --- | --- | --- |
| **PNM / PAM / PFM** | `pnm` | P1–P7, Pf/PF (zero-copy borrow for binary P5/P6/P7 `MAXVAL=255`) | P1–P7, Pf/PF, arbitrary `MAXVAL`, binary sequences, wide PAM codes | Strip/range incremental & push decode; streaming `RowEncoder` (P1–P7), buffered (PFM) | `PnmTransfer` (sRGB/BT.709/linear/unknown), PFM endianness & scale, inventory |
| **Farbfeld** | `farbfeld` | Big-endian RGBA16 (preserves RGB under zero alpha) | RGBA16 (exact widening from 8-bit sRGB) | Strip incremental & push decode; streaming `RowEncoder` | Full-range sRGB, straight alpha, inventory |
| **BMP / DIB** | `bmp` (+ `dib-png`, `dib-jpeg`) | 1/2/4/8/16/24/32-bit, OS/2 v1/v2 & arrays, RLE4/8/24, Huffman 1D, bitfields (to 16-bit/ch), `BI_PNG`, `BI_JPEG` | Indexed, Gray8 (`Palette`/`Implicit`), 16/24/32-bit, bitfields, RLE4/8/24, OS/2 arrays, `BI_PNG`/`BI_JPEG` wrappers | Uncompressed strip/range incremental & push decode (`BI_PNG`/`BI_JPEG` supported); buffered `RowEncoder` | V5 embedded/linked ICC, calibrated RGB, DPI, top-down/bottom-up, `BmpPermissiveness`, `bmp::decode_native`, inventory |
| **ICO** | `ico` | PNG and classic DIB + AND-mask (`Largest`/`Index`/`BestFit`, multi-entry `Ico`, lazy `IcoCollectionConfig`) | PNG RGBA8 (default) or classic 32-bit DIB; multi-entry PNG, indexed, RGB24, RGBA8, bitfields | Incremental & push decode; buffered `RowEncoder`; lazy `DynReadAt` `Collection` | Preserves PNG/V5 ICC, CICP, and RGB under zero alpha; inventory (ICO `type=1`; CUR unsupported) |
| **QOI** | `qoi` | RGB8, RGBA8 (`strict: true` default; opt-in permissive) | RGB8, RGBA8, BGR8, BGRA8, BGRX8 | Pull streaming, incremental, & push decode; streaming `QoiRowEncoder` | sRGB and linear-sRGB transfer, vendored `rapid-qoi` core, inventory |
| **TGA** | `tga` | Raw & RLE truecolor (15/16/24/32-bit), Gray8/GrayAlpha8, 8/16-bit indexed, 4 origins, 2/4-way interleave | Raw & RLE truecolor, Gray8/GrayAlpha8, 8/16-bit indexed, 4 origins, 2/4-way interleave | Pull streaming, incremental, & push decode (`with_extension_color(false)` streams before EOF); buffered `RowEncoder` | TGA 2.0 gamma & alpha association (default-on), aspect, author, text, scanline/color tables, stamp, developer dir, inventory |
| **Radiance HDR** | `hdr` | RGBE & XYZE; flat, adaptive RLE, & legacy repeat RLE; all 8 axis orders | RGBE & XYZE; flat or adaptive RLE; all 8 axis orders | Pull streaming, incremental, & push decode (`-Y +X` strips); streaming `RowEncoder` (`-Y +X`, other axes buffer) | Cumulative `EXPOSURE`, `COLORCORR` in RGB frame, `PRIMARIES`, `PIXASPECT`, `VIEW`, `HdrSamplePolicy::Exact`/Quantize, inventory |

For complete per-variant matrices (headers, bit depths, compressions, origins, policies, streaming boundaries, and explicit non-goals), see [format support matrices](https://github.com/imazen/zenbitmaps/blob/main/docs/format-coverage.md).

## Windows icons and compressed DIBs

With `ico`, use `IcoEncoderConfig` / `IcoDecoderConfig` (`.encode(view)` /
`.decode(&bytes)` or `.job()`) for single-image icon encode/decode with
configurable entry format (`Png` or `Bitmap`) and entry selection (`Largest`,
`Index`, `BestFit`), `ico::Ico::parse` and `ico::encode_entries` for direct
multi-entry access, or `IcoCollectionConfig` (`CollectionFactory` / `Collection`)
for lazy `ReadAt` multi-image access in `CodecSet::with_collection`.

The `ico` feature enables both compressed DIB codecs. To use either codec
on its own, enable `dib-png` or `dib-jpeg` for the corresponding Windows GDI
payload.
`dib::decode_dib` reads a separate information header and payload.
`BmpDecoderConfig` (probe, decode, push, incremental, and inventory) reads BMP
files including enabled `BI_PNG`/`BI_JPEG` payloads.
`dib::compressed_dib_header` and `dib::wrap_bmp` reuse the encoded payload.
An embedded ICC profile can travel in the image or the outer V5 header.
`dib::decode_dib_resolving_color` resolves calibrated and linked color
through a caller-supplied ICC profile. JPEG payloads support 8-bit grayscale
and RGB.

These features use the optional AGPL-3.0-only-or-commercial zenpng and zenjpeg
dependencies. Select each feature as needed.

## Borrowing and writing pixels

Binary PGM and PPM with MAXVAL 255 can borrow pixels directly from the input.
Use `PixelCow::is_borrowed()` to check and `as_view()` to access the rows.
`decode_into` copies active samples into a caller's `PixelViewMut` after
checking dimensions and the complete pixel format, including color. It
preserves destination padding.

Enable `rgb` or `imgref` to use zenpixels' typed adapters. For example,
`PixelView::from_imgref` creates a strided view with explicit color, and
`decoded.as_view().as_imgref()` borrows a matching pixel type.

BMP can decode directly to BGR or BGRA with `bmp::decode_native`. The BMP and
TGA writers copy matching BGR or BGRA rows directly into the file. Enable
`simd` for the accelerated channel swaps, or use packed RGB8 and RGBA8 for
QOI to avoid a swizzle.

## Encoding policies

- `PnmSamplePolicy::Exact` rejects normalized values that a selected MAXVAL
  cannot round-trip. Choose `Round` for nearest-code rounding. Use the exact
  PAM code API to write file codes directly.
- `PnmAlphaPolicy::Discard` permits discarding straight alpha for full-range
  binary PGM and PPM. Choose `PnmGrayPolicy::WeightedLuma` to reduce RGB8 to
  binary PGM using BT.601 weights on the stored components.
- `HdrSamplePolicy::Exact` requires the samples to survive RGBE or XYZE
  readback. Choose `Quantize` explicitly to permit shared-exponent
  quantization. Negative, non-finite, and overflowing samples are errors
  under either policy. Set the policy on `HdrWriteOptions` or
  `HdrEncoderConfig`.
- For other color or layout changes, convert explicitly with
  `zenpixels-convert` before passing the view to the writer. BMP's typed
  writer preserves an active RGB ICC profile.

## Cooperative cancellation

Every synchronous helper takes `stop: Option<&dyn enough::Stop>`. Pass `None` when you don't need cancellation. For server use, pass `Some(&stopper)` with a token that checks a shutdown flag — decode/encode will bail out promptly via `BitmapError::Cancelled`.

The simplest constructible token is `almost_enough::Stopper` (`cargo add almost-enough`) — `Clone`, with all clones sharing one flag. Keep one clone to cancel from a watchdog thread and borrow another into `decode`/`encode`:

```rust
use zenbitmaps::decode;

let stopper = almost_enough::Stopper::new();
let watch = stopper.clone();   // hand a clone to a watchdog/deadline thread
// std::thread::spawn(move || { /* on shutdown */ watch.cancel(); });
let decoded = decode(&data, Some(&stopper))?;   // borrow as Option<&dyn Stop>
// once cancelled, decode/encode returns Err(BitmapError::Cancelled(..)).
```

## Resource limits

```rust
use zenbitmaps::*;

let limits = Limits {
    max_width: Some(4096),
    max_height: Some(4096),
    max_pixels: Some(16_000_000),
    max_memory_bytes: Some(64 * 1024 * 1024),
    ..Default::default()
};
# let data = b"P6\n1 1\n255\n\x00\x00\x00";
let decoded = decode_with_limits(data, &limits, None)?;
# Ok::<(), zenbitmaps::At<zenbitmaps::BitmapError>>(())
```

**Semantics:**
- All limit fields are `Option<u64>`. `max_width`/`max_height` are in **pixels**;
  `max_pixels` is **width × height**; `max_memory_bytes` is in **bytes**. A
  breach returns `BitmapError::LimitExceeded`. Dimension/pixel limits are checked
  against the header *before* allocating, so a crafted header is rejected cheaply.
- `max_memory_bytes` caps the decoded output buffer and, on encode, peak live
  heap memory (retained frame, scratch/compaction, and encoded output). A 16-bit
  PGM counts two bytes per sample and a PFM counts four. The decode limit applies
  to the raster rather than the input slice.
- **There are always default decode caps.** Even plain `decode()` (no
  `_with_limits`) applies `DEFAULT_MAX_MEMORY_BYTES` (**1 GiB**) and
  `DEFAULT_MAX_PIXELS` (**120 MP**) when you don't set `max_memory_bytes` or
  `max_pixels`, so a malicious header can't request an unbounded allocation.
  Set `max_memory_bytes: Some(n)` or `max_pixels: Some(n)` to raise or lower
  either for your workload.
- The **zero-copy borrowed path is not subject to `max_memory_bytes`** (it
  allocates nothing — it returns a slice into your input), but it is still
  gated by `max_width`/`max_height`/`max_pixels`. So for untrusted input, set the
  dimension/pixel limits, not just the memory limit.
- **For untrusted input, prefer `decode_with_limits`** with explicit
  `max_width`/`max_height`/`max_pixels` (and a `max_memory_bytes` tuned to your
  budget) rather than relying on the 1 GiB default — 1 GiB is a backstop against
  OOM, not a per-request size policy.

## Errors (for a server)

`decode`, `decode_with_limits`, `decode_into`, canonical `encode_*_srgb`
methods, and format-module helpers return [`At<BitmapError>`][whereat]
(re-exported as `zenbitmaps::At`). `EncoderConfig::encode`,
`DecoderConfig::decode`, and `.job()` operations return `At<CodecError>`
(re-exported as `zenbitmaps::CodecError`), which exposes structured
`e.error().category()`, `e.unsupported_operation()`, and preserves the
underlying `BitmapError` via `zencodec::CodecErrorExt::find_cause::<BitmapError>(&e)`
(or `e.find_cause::<BitmapError>()`).

The [`whereat::At`][whereat] wrapper carries the `file:line`
(and a GitHub source link) where the error was raised, which is what you want in
a server log or stack trace. Call `.error()` on the `At` to borrow the inner
error (`&BitmapError` or `&CodecError`) and match on it. `BitmapError` is
`#[non_exhaustive]`, so keep a wildcard arm. Map it to an HTTP status like so:

```rust
use zenbitmaps::{decode, BitmapError};

let webp_or_bmp_bytes: &[u8] = &[];
let status = match decode(webp_or_bmp_bytes, None) {
    Ok(_decoded) => 200,
    Err(e) => match e.error() {                        // e is At<BitmapError>; .error() -> &BitmapError
        BitmapError::DimensionsTooLarge { .. }
        | BitmapError::LimitExceeded(_) => 413,        // Payload Too Large
        BitmapError::UnrecognizedFormat
        | BitmapError::UnsupportedVariant(_, _)
        | BitmapError::UnsupportedOperation(_) => 415, // Unsupported Media Type
        BitmapError::Cancelled(_) => 499,              // client closed request
        // malformed input: InvalidHeader, InvalidData, UnexpectedEof, ...
        _ => 400,                                      // Bad Request
    },
};
# let _ = status;
```

The `At` itself `Display`s and `Debug`s with the location prefix, so logging `e`
directly (`tracing::error!("{e}")`) records where it came from.

## Features

Enable each codec you use. Format detection recognizes signatures regardless of
which codecs are enabled. When upgrading from 0.2, add `pnm`, `farbfeld`, or
both to keep using those codecs.

| Feature | What it adds |
|---------|-------------|
| `pnm` | Netpbm (P1–P7) and PFM decode/encode |
| `farbfeld` | Farbfeld RGBA16 decode/encode |
| `bmp` | BMP decode/encode (all bit depths, RLE, bitfields, palettes) |
| `ico` | Windows icons and both compressed DIB codecs |
| `dib-png` | GDI BI_PNG DIB decode and wrapping via zenpng |
| `dib-jpeg` | GDI BI_JPEG DIB decode and wrapping via zenjpeg |
| `qoi` | QOI decode/encode (vendored rapid-qoi core, streaming, lossless) |
| `tga` | TGA decode/encode (truecolor, grayscale, color-mapped, RLE) |
| `hdr` | Radiance HDR decode and encode (RGBE, XYZE, RLE, f32 output) |
| `simd` | Runtime SIMD for channel swaps, packed 16-bit PNM byte order, and HDR RGBE conversion |
| `rgb` | zenpixels interop with `rgb` pixel types |
| `imgref` | zenpixels interop with `ImgVec` and `ImgRef` — implies `rgb` |
| `convert` | Opt-in automatic lossless pixel conversion, dead-lane compaction, and decode preference negotiation via `zenpixels-convert` |
| `inventory` | Report file regions and their roles through the zencodec decoder job |
| `std` | Enable `std` support (not required — `no_std` + `alloc` by default) |
| `all` | PNM, farbfeld, BMP, QOI, TGA, HDR, SIMD and typed pixel APIs (excludes `convert`, `ico`, `dib-png`, `dib-jpeg`) |

Every enabled format implements `zencodec` 0.2 and `zenpixels` 0.6 traits
unconditionally (streaming decode/encode, sans-I/O incremental decode, probe,
CICP/ICC, and ICO collections). Pass an empty preference list for native output.
With the `convert` feature enabled, whole-image, push, incremental, and
available pull decoders also honor lossless layout preferences (preserving color
interpretation and live alpha), and one-shot encoders perform lossless
adaptation and dead-lane compaction. `output_info()` always describes native
output. RGBE and RGB PFM deliver linear RGB F32. XYZE delivers photometric CIE
XYZ F32. PNM integer samples use the common sRGB interpretation. Netpbm's
nominal PGM and PPM transfer is BT.709, and these formats carry no tag that
distinguishes the two.

RGBE decode reverses cumulative `EXPOSURE` and RGB `COLORCORR`. Explicit
primaries travel with the decoded samples. Files with unspecified RGB
primaries use the linear BT.709/D65 convention. The HDR encoder linearizes
sRGB8 before writing RGBE; the view carries the transfer function.

Binary PNM, farbfeld, top-down HDR rows, and QOI decode from bounded strips.
PFM, uncompressed BMP, and bottom-up uncompressed TGA can request byte ranges.
ASCII PNM, BMP RLE, bottom-up TGA RLE, and HDR stored bottom-up or by column
need the whole input. QOI, integer PNM, farbfeld, and HDR can emit bytes before
completion, while PFM, BMP, and TGA row encoders buffer the frame. A failed row
push ends that encoding session. Native writers accept their declared packed
formats and refuse unsupported sample packing, color spaces, and alpha modes
(telling you which native formats are accepted and how to opt in to `convert`
or explicit `zenpixels-convert` policies).

## Codec API

| Format | Config pair (`EncoderConfig` / `DecoderConfig`) | Canonical byte-slice methods |
|---|---|---|
| PNM / PFM | `PnmEncoderConfig` / `PnmDecoderConfig` | `encode_rgb8_srgb`, `encode_rgba8_srgb`, `encode_gray8_srgb` |
| farbfeld | `FarbfeldEncoderConfig` / `FarbfeldDecoderConfig` | `encode_rgba8_srgb`, `encode_rgba16_ne_srgb` |
| BMP | `BmpEncoderConfig` / `BmpDecoderConfig` | `encode_rgb8_srgb`, `encode_rgba8_srgb` |
| QOI | `QoiEncoderConfig` / `QoiDecoderConfig` | `encode_rgb8_srgb`, `encode_rgba8_srgb` |
| TGA | `TgaEncoderConfig` / `TgaDecoderConfig` | `encode_rgb8_srgb`, `encode_rgba8_srgb` |
| Radiance HDR | `HdrEncoderConfig` / `HdrDecoderConfig` | `encode_rgbf32_ne_linear` |
| ICO | `IcoEncoderConfig` / `IcoDecoderConfig` | `encode_rgba8_srgb` |

`detect_format` reports the format without decoding pixels. `bmp::probe`
reads metadata and the native pixel format (including `BI_PNG`/`BI_JPEG`
payloads). Specialized format helpers live in the `pnm`, `bmp`, `dib`, `tga`,
and `ico` modules. Use `BmpPermissiveness` via
`BmpDecoderConfig::with_permissiveness` to select strict, standard, or recovery
decoding for classic BMP.

When migrating from the byte-and-layout API, construct a `PixelView` from
your buffer and its `PixelFormat`. Use the view writers and read decoded
samples through `as_view().row(y)`. `BitmapError` remains the error type,
wrapped in `At` for location tracking.

<!-- crates.io:skip-start -->
## Performance

`benches/codecs.rs` measures decode and encode throughput for all six codecs on a
1000×1000 image with [zenbench](https://github.com/imazen/zenbench): interleaved
A/B timing, single-threaded, every buffer already in memory (no I/O in the timed
region), output consumed via `black_box`. PNM decode of maxval-255 input is
zero-copy (a borrowed slice — no allocation), so it reports memcpy-class numbers;
TGA decode uses memcpy + a batch BGR↔RGB swizzle for 24/32-bit uncompressed
images, and the `simd` feature accelerates that swizzle via
[garb](https://lib.rs/crates/garb) on the TGA and QOI encode paths.

```bash
git clone https://github.com/imazen/zenbitmaps && cd zenbitmaps
cargo bench --bench codecs --all-features     # build WITHOUT -C target-cpu=native
```

Methodology, environment, and per-machine reproduction:
[benchmarks/README.md](https://github.com/imazen/zenbitmaps/blob/main/benchmarks/README.md).
<!-- crates.io:skip-end -->

## Credits

- PNM: draws from [zune-ppm](https://github.com/etemesi254/zune-image) by Caleb Etemesi (MIT/Apache-2.0/Zlib)
- BMP: forked from [zune-bmp](https://github.com/etemesi254/zune-image) 0.5.2 by Caleb Etemesi (MIT/Apache-2.0/Zlib)
- Farbfeld: forked from [zune-farbfeld](https://github.com/etemesi254/zune-image) 0.5.2 by Caleb Etemesi (MIT/Apache-2.0/Zlib)
- QOI: vendored core from [rapid-qoi](https://github.com/zakarumych/rapid-qoi) by Zakarum (MIT/Apache-2.0)
- OS/2 Huffman 1D: ITU-T T.4 1D tables cross-checked against [fax](https://github.com/pdf-rs/fax) (MIT)
- TGA, HDR: from-scratch implementations, no external dependencies

### Production Supply Chain

The core uses `zenpixels` for rasters, `zencodec` + `how-far` for unified
codec traits and streaming/row IO, and Imazen's `enough` and `whereat` for
cancellation and located errors. `bytemuck` supplies checked byte casts and
allocator helpers. `thiserror` derives error implementations. The optional
`rgb` and `imgref` adapters expose those crates' pixel and image types.

The `bmp` feature includes a built-in zero-dependency T.4 1D Modified Huffman
decoder for OS/2 Huffman 1D bitmaps (no encoder). The `simd`
feature uses `garb` and `archmage` for runtime dispatch. The optional `convert`
feature adds `zenpixels-convert` for automatic lossless pixel conversion,
dead-lane compaction, and decode preference negotiation. Compressed DIB and ICO
support add `zenpng` or `zenjpeg` as described above.

## AI-Generated Code Notice

Developed with AI coding assistance. Not all code has been manually line-reviewed; review critical paths before production use.

## License & Support
**Imazen-Supported:** Tier 1 — Core Production · **API (Semver):** Evolving

Sustainably maintained by [Imazen](https://www.imazen.io). Our business, for the last 15 years, has been entirely focused on providing reliable OSS libraries, tools, and imaging servers to developers. Need our dual-licensed `zen*` codecs or imaging servers in closed-source or SaaS projects? One [All Products Pack](https://www.imazen.io/pricing) commercial-permissive license covers all of them (starting at $1 for qualifying startups/OSS).

Licensed under either of [Apache License, Version 2.0](https://github.com/imazen/zenbitmaps/blob/main/LICENSE-APACHE) or [MIT license](https://github.com/imazen/zenbitmaps/blob/main/LICENSE-MIT) at your option.

## Part of the Imazen Ecosystem

| | |
|:--|:--|
| **Codecs** ¹ | [zenjpeg] · [zenpng] · [zenwebp] · [zengif] · [zenavif] · [zenjxl] · [zenjxl-decoder] · [jxl-encoder] · **zenbitmaps** · [zentiff] · [ultrahdr] |
| Internals & compression | [rav1d-safe] · [zenavif-parse] · [zenavif-serialize] · [zenav1-svt] · [zenflate] · [zenzstd] · [zenhash] |
| Processing & color | [zenresize] · [zenquant] · [zenblend] · [zenfilters] · [zensally] · [zentone] · [zenpixels] · [zenpixels-convert] · [linear-srgb] · [garb] · [zenyuv] · [lcms] |
| Pipeline, metrics & ML | [zenpipe] · [zencodec] · [zencodecs] · [zenlayout] · [zennode] · [zenwasm] · [zensim] · [zensim-regress] · [fast-ssim2] · [butteraugli] · [zenanalyze] · [zenpredict] · [zenpicker] · [zenanalyze-api] · [imazen-26] |
| Rust foundations | [archmage] · [magetypes] · [magemath] · [enough] · [how-far] · [how-far-really] · [whereat] · [zenbench] · [winarm-cpufeatures] · [cargo-copter] · [cargo-read] |
| Products & catalog | [Imageflow] ([.NET][imageflow-dotnet] · [Node][imageflow-node] · [Go][imageflow-go]) · [Imageflow Server] · [ImageResizer] (C#) · [All 80+ crates & support tiers](https://www.imazen.io/open-source) · [All Products Pack](https://www.imazen.io/pricing) |

<sub>¹ 100% safe, pure-Rust codecs</sub>

[Imazen Open Source](https://www.imazen.io/open-source) · [All Products Pack ($1+)](https://www.imazen.io/pricing) · [@imazen](https://github.com/imazen) · [@lilith](https://github.com/lilith) · [lib.rs/~lilith](https://lib.rs/~lilith)

[zenjpeg]: https://github.com/imazen/zenjpeg
[zenpng]: https://github.com/imazen/zenpng
[zenwebp]: https://github.com/imazen/zenwebp
[zengif]: https://github.com/imazen/zengif
[zenavif]: https://github.com/imazen/zenavif
[zenjxl]: https://github.com/imazen/zenjxl
[zenjxl-decoder]: https://github.com/imazen/zenjxl-decoder
[jxl-encoder]: https://github.com/imazen/jxl-encoder
[zentiff]: https://github.com/imazen/zenextras
[ultrahdr]: https://github.com/imazen/ultrahdr
[rav1d-safe]: https://github.com/imazen/rav1d-safe
[zenavif-parse]: https://github.com/imazen/zenavif
[zenavif-serialize]: https://github.com/imazen/zenavif
[zenav1-svt]: https://github.com/imazen/zenav1-svt
[zenflate]: https://github.com/imazen/zenflate
[zenzstd]: https://github.com/imazen/zenzstd
[zenhash]: https://github.com/imazen/zenhash
[zenresize]: https://github.com/imazen/zenresize
[zenquant]: https://github.com/imazen/zenquant
[zenblend]: https://github.com/imazen/zenblend
[zenfilters]: https://github.com/imazen/zenpipe
[zensally]: https://github.com/imazen/zensally
[zentone]: https://github.com/imazen/zentone
[zenpixels]: https://github.com/imazen/zenpixels
[zenpixels-convert]: https://github.com/imazen/zenpixels
[linear-srgb]: https://github.com/imazen/linear-srgb
[garb]: https://github.com/imazen/garb
[zenyuv]: https://github.com/imazen/zenjpeg
[lcms]: https://github.com/imazen/lcms
[zenpipe]: https://github.com/imazen/zenpipe
[zencodec]: https://github.com/imazen/zencodec
[zencodecs]: https://github.com/imazen/zenpipe
[zenlayout]: https://github.com/imazen/zenpipe
[zennode]: https://github.com/imazen/zennode
[zenwasm]: https://github.com/imazen/zenwasm
[zensim]: https://github.com/imazen/zensim
[zensim-regress]: https://github.com/imazen/zensim
[fast-ssim2]: https://github.com/imazen/fast-ssim2
[butteraugli]: https://github.com/imazen/butteraugli
[zenanalyze]: https://github.com/imazen/zenanalyze
[zenpredict]: https://github.com/imazen/zenanalyze
[zenpicker]: https://github.com/imazen/zenanalyze
[zenanalyze-api]: https://github.com/imazen/zenanalyze
[imazen-26]: https://github.com/imazen/imazen-26
[archmage]: https://github.com/imazen/archmage
[magetypes]: https://github.com/imazen/archmage
[magemath]: https://github.com/imazen/archmage
[enough]: https://github.com/imazen/enough
[how-far]: https://github.com/imazen/how-far
[how-far-really]: https://github.com/imazen/how-far
[whereat]: https://github.com/lilith/whereat
[zenbench]: https://github.com/imazen/zenbench
[winarm-cpufeatures]: https://github.com/imazen/winarm-cpufeatures
[cargo-copter]: https://github.com/imazen/cargo-copter
[cargo-read]: https://github.com/imazen/cargo-read
[Imageflow]: https://github.com/imazen/imageflow
[Imageflow Server]: https://github.com/imazen/imageflow-dotnet-server
[ImageResizer]: https://github.com/imazen/resizer
[imageflow-dotnet]: https://github.com/imazen/imageflow-dotnet
[imageflow-node]: https://github.com/imazen/imageflow-node
[imageflow-go]: https://github.com/imazen/imageflow-go
