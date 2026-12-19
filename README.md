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

Pure Rust codecs for bitmap, icon, and Radiance HDR files. Read and write
zenpixels rasters with resource limits and cooperative cancellation.

## Quick start

The [zenpnm package](https://github.com/imazen/zenbitmaps/tree/main/crates/zenpnm) exposes the same typed codec for
applications that use Netpbm or PFM.

```toml
[dependencies]
zenbitmaps = { version = "0.3", features = ["pnm"] }
zenpixels = "0.6"
# zenbitmaps = { version = "0.3", features = ["all"] }
```

```rust
use zenbitmaps::{PnmIntegerOptions, PnmTransfer, PnmVariant, Unstoppable};
use zenpixels::{PixelFormat, PixelView};

let samples = [255u8, 0, 0, 0, 255, 0];
let format = PixelFormat::RGB8_SRGB;
let view = PixelView::from_bytes(&samples, 2, 1, &format).expect("two RGB pixels");
let ppm = zenbitmaps::encode_pnm_variant_with_options(
    view, PnmVariant::BinaryPpm, PnmIntegerOptions::new(), Unstoppable,
)?;
let decoded = zenbitmaps::decode_pnm_raster(
    &ppm, PnmTransfer::Srgb, None, Unstoppable,
)?;
assert_eq!(decoded.as_view().row(0), samples);
# Ok::<(), zenbitmaps::At<zenbitmaps::BitmapError>>(())
```

**Signatures & types.** Dimensions are `u32` everywhere (`encode_*(.., width: u32,
height: u32, layout: PixelLayout, stop: impl Stop)`; `decode`/`decode_with_limits`
take `&[u8]`). On `DecodeOutput<'a>`, `width` / `height` (`u32`) and `layout`
(`PixelLayout`) are public **fields**; `pixels() -> &[u8]`, `is_borrowed() -> bool`,
and `into_owned() -> DecodeOutput<'static>` are **methods**. `PixelLayout` and
`ImageFormat` are `#[non_exhaustive]` enums — a `match` on either needs a wildcard
(`_ =>`) arm.

**PNM options.** `PnmIntegerOptions` selects MAXVAL and transfer.
`decode_pnm_codes` exposes exact integer codes, and `decode_pam_next_codes`
reads sequences of arbitrary PAM tuples. `encode_pfm_view` and
`decode_pfm_raster` expose the PFM byte order and scale convention where
applicable.

### Output pixel layout (read `decoded.layout`)

`decode()` returns pixels in the source format's **native** layout — it does
**not** normalize to RGBA8. Use `decoded.pixels()` for the packed bytes and
`decoded.layout` (a [`PixelLayout`]) to learn what those bytes are:

| Source | `decoded.layout` |
|--------|------------------|
| BMP | `Rgb8` (24-bit), `Rgba8` (32-bit), or `Gray8` |
| PGM (P2/P5) | `Gray8` or `Gray16` |
| PPM (P3/P6) | `Rgb8` or `Rgb16` |
| PAM (P7) | Grayscale or RGB, optionally with alpha, as 8- or 16-bit samples |
| farbfeld | always `Rgba16` |
| PFM | `RgbF32` (`PF`) or `GrayF32` (`Pf`) — top-down, native-endian `f32` (see [byte conventions](#byte-conventions-for-float--16-bit-read-before-rendering)) |
| QOI | `Rgb8` or `Rgba8` |

To force a specific layout (e.g. RGBA8), convert from `decoded.layout` with a
pixel-conversion crate such as [`zenpixels-convert`]. Note `as_pixels::<P>()`
*reinterprets* the existing bytes (and errors on a layout mismatch) — it is a
zero-copy view, **not** a converter.

[`zenpixels-convert`]: https://crates.io/crates/zenpixels-convert

### Byte conventions for float & 16-bit (read before rendering)

These are the details a server needs to avoid an upside-down or byte-swapped
image. They are **not** obvious from the format names, so they are spelled out
here. (`decoded.pixels()` always returns packed bytes in `decoded.layout`.)

**PFM (`GrayF32` / `RgbF32`):**
- **Row order is normalized to top-down.** PFM stores scanlines *bottom-to-top*
  on disk; the decoder reverses them so `decoded.pixels()` is **top-left-origin**
  like every other format here. You do **not** need to flip it — render row 0 at
  the top. (Encode does the inverse: `encode_pfm` writes your top-down buffer back
  out bottom-to-top.)
- **Samples are returned as native-endian `f32`.** On disk PFM carries a signed
  scale whose **sign selects byte order** (negative = little-endian file,
  positive = big-endian file); the decoder reads accordingly and re-emits each
  sample as host-native `f32` bytes. Reinterpret `decoded.pixels()` as `&[f32]`
  directly (or use the `rgb` feature's typed view) — no byte-swap needed.
- **The scale magnitude is applied to every sample**, i.e. returned value =
  `file_value * scale.abs()`. The scale is consumed during decode and is **not**
  surfaced separately, so values are already in the file's intended units.
  A non-finite or zero scale is rejected (`InvalidHeader`).
- `encode_pfm` always writes a scale of `-1.0` (little-endian, unit scale).

**16-bit integer (`Gray16`, `Rgb16`, `Rgba16`):**

Samples use native-endian `u16` in memory. Integer PNM with `MAXVAL > 255`
normalizes each channel to 0–65535 with nearest-integer rounding. This includes
PAM alpha; `MAXVAL` maps to 65535. ASCII and binary inputs give identical bytes.
Read pairs with `u16::from_ne_bytes`; a byte slice need not have U16 alignment.
`encode_pam` writes these layouts as big-endian samples with `MAXVAL 65535`,
so decoding and re-encoding a canonical buffer preserves its pixels.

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
    None => { /* unknown */ }
    _ => { /* future formats */ }
}
```

`decode()` uses this internally and dispatches to the right codec.

## Supported formats

| Format | Feature | Decode | Encode | Detection |
|--------|---------|--------|--------|-----------|
| **PNM** (PBM/PGM/PPM/PAM/PFM) | `pnm` | P1–P7, Pf/PF | P1–P7, Pf/PF | `P1`-`P7`/`Pf`/`PF` magic |
| **Farbfeld** | `farbfeld` | ✓ | ✓ | `farbfeld` magic |
| **BMP** | `bmp` | Indexed, truecolor, bitfields, Windows RLE, OS/2 RLE24 and Huffman | Indexed, RGB/RGBA, packed bitfields, Windows and OS/2 compression | `BM` magic |
| **ICO** | `ico` | PNG and classic bitmap entries | RGBA8 PNG, indexed, RGB24, RGBA8 and bitfield entries | ICO directory |
| **QOI** | `qoi` | ✓ | ✓ | `qoif` magic |
| **TGA** | `tga` | ✓ | ✓ | header heuristic + v2 footer |
| **Radiance HDR** | `hdr` | ✓ | ✓ | `#?RADIANCE` / `#?RGBE` |

See [format conformance coverage](https://github.com/imazen/zenbitmaps/blob/main/docs/format-coverage.md) for implementation
and reference-test status by variant.

**PNM family** (`pnm` feature):
- P1 (PBM ASCII), P4 (PBM binary) — 1-bit black/white
- P2 (PGM ASCII), P5 (PGM binary) — grayscale, 8-bit and 16-bit
- P3 (PPM ASCII), P6 (PPM binary) — RGB, 8-bit and 16-bit
- P7 (PAM) — standard display tuples and arbitrary exact-code tuples, 8-bit and 16-bit
- PFM — floating-point grayscale and RGB (32-bit per channel)
- Integer PNM supports explicit BT.709, sRGB and linear transfer. PFM samples are linear.
- Decode and encode: P1–P7 and Pf/PF
- Magic: `P1`-`P7`/`Pf`/`PF`

**Farbfeld** (`farbfeld` feature):
- RGBA 16-bit per channel, big-endian
- Magic: `farbfeld`

**BMP** (`bmp` feature):
- All standard bit depths: 1, 2, 4, 8, 16, 24, 32
- Storage includes uncompressed, RLE4, RLE8, bitfields, OS/2 RLE24 and Huffman 1D.
- `BmpArray` reads OS/2 bitmap arrays. `encode_bmp_array` writes arrays of RGB images.
- Palette expansion, bottom-up/top-down, grayscale detection
- `BmpPermissiveness` levels: Strict, Standard (default), Permissive
- Native byte order decoding via `decode_bmp_native()` (skips BGR→RGB swizzle)
- Embedded V5 ICC profiles travel with the samples. Inspect calibrated and linked color with `inspect_bmp_color_reference`, and supply an ICC profile with `decode_bmp_resolving_color`.
- OS/2 Huffman 1D uses [ccitt](https://crates.io/crates/ccitt), a pure Rust T.4 codec
  that forbids unsafe code. The `bmp` feature enables it.
- Writers support RGB/RGBA, explicit palettes and masks, density settings and both orientations. The zencodec writer preserves active RGB ICC profiles in V5 output.
- Magic: `BM`

**QOI** (`qoi` feature, vendored core from [rapid-qoi](https://github.com/zakarumych/rapid-qoi)):
- RGB8 and RGBA8, lossless
- `encode_qoi_view` writes linear or sRGB transfer signaling. `decode_qoi_strict` validates the exact raster and end marker.
- Row-level streaming decode via `decode_range`
- Streaming encode via `push_rows`/`finish`
- Magic: `qoif`

**TGA** (`tga` feature):
- Read and write raw and RLE truecolor, grayscale and indexed images.
- Truecolor (15/16/24/32-bit), Gray8 and GrayAlpha8, and 8- or 16-bit palette indices
- All four origins and legacy two-way and four-way scanline interleave
- `decode_tga_raster` attaches TGA 2.0 gamma and alpha association. Extension and developer APIs retain auxiliary data, including color-correction tables and thumbnails.
- Uncompressed scanlines decode directly into display order, with fused BGR/BGRA swizzling
- Detection: header heuristic (TGA has no magic bytes)

**Radiance HDR** (`hdr` feature):
- RGBE and XYZE with flat and run-length storage. The decoder also accepts legacy repeat runs. Both axis orders and directions are available.
- `decode_hdr_raster` delivers linear RGB or photometric XYZ. It reverses exposure and applies XYZ color correction in the declared or supplied RGB primaries.
- RGBE↔f32 via IEEE 754 bit manipulation (no libm, no unsafe)
- `encode_hdr_view` selects file orientation and storage and writes exposure, RGB correction, view and aspect metadata.
- Magic: `#?RADIANCE` / `#?RGBE`

## Windows icons and compressed DIBs

With `ico`, use `ico::Ico::parse` to select a resolution by directory index
and decode it to a zenpixels buffer. `ico::encode_entries` writes PNG and
classic bitmap entries in the same icon, including palette indices, packed
bitfields, RGB and straight RGBA.

The `ico` feature enables both compressed DIB codecs. To use either codec
on its own, enable `dib-png` or `dib-jpeg` for the corresponding Windows GDI
payload.
`dib::decode_dib` reads a separate information header and payload.
`decode_bmp_raster` reads BMP files, including enabled compressed payloads.
`dib::compressed_dib_header` and `dib::wrap_bmp` reuse the encoded payload.
An embedded ICC profile can travel in the image or the outer V5 header.
`dib::decode_dib_resolving_color` resolves calibrated and linked color
through a caller-supplied ICC profile. JPEG payloads support 8-bit grayscale
and RGB.

These features use the optional AGPL-3.0-only-or-commercial zenpng and zenjpeg
dependencies. Select each feature as needed.

## Zero-copy decoding

Binary PGM and PPM with MAXVAL 255 can decode into a borrowed slice of the input buffer. Formats requiring transformation (BMP row flip, farbfeld endian swap, 16-bit, non-255 maxval, PFM) allocate.

With the `rgb` feature, `as_pixels()` gives you a zero-copy typed view:

```rust
let decoded = decode(&data, Unstoppable)?;
let pixels: &[RGB8] = decoded.as_pixels()?; // zero-copy reinterpret
```

With the `imgref` feature, `as_imgref()` gives you a zero-copy 2D view:

```rust
let decoded = decode(&data, Unstoppable)?;
let img: imgref::ImgRef<'_, RGB8> = decoded.as_imgref()?; // zero-copy 2D view
```

`to_imgvec()` is also available when you need an owned copy.

## BGRA pipeline

BMP files store pixels in BGR/BGRA order. Use `decode_bmp_native()` to skip the BGR→RGB swizzle and work directly in native byte order:

```rust
let decoded = decode_bmp_native(&bmp_data, Unstoppable)?;
// decoded.layout is Bgr8, Bgra8, or Gray8

// PAM accepts BGR/BGRA input and writes RGB/RGBA samples
let pam = encode_pam(decoded.pixels(), decoded.width, decoded.height,
                     decoded.layout, Unstoppable)?;
```

PGM, PPM, PAM, farbfeld, and BMP encoders all accept Bgr8, Bgra8, and Bgrx8 input.

## Fast paths and pixel conversion

Enable `simd` alongside the formats you use, for example
`features = ["bmp", "tga", "qoi", "simd"]` on the `zenbitmaps` dependency.
The `all` feature includes `simd`. Keep packed pixels in the layout your
consumer accepts. `decode_bmp_native()` exposes BGR/BGRA to consumers that
can use those layouts. The raw BMP and TGA encoders can copy matching BGR/BGRA
scanlines directly into the file. For QOI, supply packed RGB8 or RGBA8 to
avoid a channel reorder before compression.

Add [garb](https://crates.io/crates/garb) to accelerate standalone packed
channel swaps and bit-depth conversions in your application. Add
[`zenpixels-convert`] 0.6 for explicit conversion between pixel formats,
including their color interpretation and alpha. With a `zenpixels::PixelView`
and the destination `PixelFormat` selected, use
`PixelPlan::convert(&source, &destination, &ConvertPolicy::lossless())`
for exact conversions. Use `PixelPlan::convert_into` to reuse an allocated
destination across images.

`DecodeOutput::as_pixel_view()` borrows the decoded samples as a
`zenpixels::PixelView`, including the color description. Use
`DecodeOutput::into_pixel_buf()` for owned storage. Both are available with
default features.

## Typed pixel API (`rgb` feature)

With the `rgb` feature, you get type-safe pixel encode/decode using the `rgb` crate's types:

```rust
use zenbitmaps::*;
use enough::Unstoppable;

let pixels = vec![RGB8 { r: 255, g: 0, b: 0 }, RGB8 { r: 0, g: 255, b: 0 }];
let encoded = encode_ppm_pixels(&pixels, 2, 1, Unstoppable)?;
let (decoded, w, h) = decode_pixels::<RGB8>(&encoded, Unstoppable)?;
# Ok::<(), zenbitmaps::At<zenbitmaps::BitmapError>>(())
```

Available types: `RGB8`, `RGBA8`, `BGR8`, `BGRA8` (type aliases for `rgb` crate types).

## ImgRef/ImgVec API (`imgref` feature)

With the `imgref` feature (implies `rgb`), you can work with 2D image buffers that handle stride/padding:

```rust
let img = imgref::ImgVec::new(pixels, width, height);
let encoded = encode_ppm_img(img.as_ref(), Unstoppable)?;
let decoded_img = decode_img::<RGB8>(&encoded, Unstoppable)?;
```

`decode_into()` decodes directly into a pre-allocated `ImgRefMut` buffer, handling arbitrary stride.

## Cooperative cancellation

Every function takes a `stop` parameter implementing `enough::Stop`. Pass `Unstoppable` when you don't need cancellation. For server use, pass a token that checks a shutdown flag — decode/encode will bail out promptly via `BitmapError::Cancelled`.

The simplest constructible token is `almost_enough::Stopper` (`cargo add almost-enough`) — `Clone`, with all clones sharing one flag. `stop` is taken by value, so hand `decode`/`encode` a clone and keep one to cancel from a watchdog thread:

```rust
use zenbitmaps::decode;

let stopper = almost_enough::Stopper::new();
let watch = stopper.clone();   // hand a clone to a watchdog/deadline thread
// std::thread::spawn(move || { /* on shutdown */ watch.cancel(); });
let decoded = decode(&data, stopper)?;   // pass the token by value
// once cancelled, decode/encode returns Err(BitmapError::Cancelled(..)).
```

## Resource limits

```rust
use zenbitmaps::*;
use enough::Unstoppable;

let limits = Limits {
    max_width: Some(4096),
    max_height: Some(4096),
    max_pixels: Some(16_000_000),
    max_memory_bytes: Some(64 * 1024 * 1024),
    ..Default::default()
};
# let data = encode_ppm(&[0u8; 3], 1, 1, PixelLayout::Rgb8, Unstoppable).unwrap();
let decoded = decode_with_limits(&data, &limits, Unstoppable)?;
# Ok::<(), zenbitmaps::At<zenbitmaps::BitmapError>>(())
```

**Semantics:**
- All limit fields are `Option<u64>`. `max_width`/`max_height` are in **pixels**;
  `max_pixels` is **width × height**; `max_memory_bytes` is in **bytes**. A
  breach returns `BitmapError::LimitExceeded`. Dimension/pixel limits are checked
  against the header *before* allocating, so a crafted header is rejected cheaply.
- `max_memory_bytes` caps the **decoded output buffer** — the post-expansion size
  (e.g. a 16-bit→8-bit PGM counts the 8-bit output; a PFM counts the `f32`
  output: `width × height × channels × 4`). It does **not** cap the input slice.
- **There is always a default cap.** Even plain `decode()` (no `_with_limits`)
  applies `DEFAULT_MAX_MEMORY_BYTES` (**1 GiB**) when you don't set
  `max_memory_bytes`, so a malicious header can't request an unbounded allocation.
  Set `max_memory_bytes: Some(n)` to raise or lower it for your workload.
- The **zero-copy borrowed path is not subject to `max_memory_bytes`** (it
  allocates nothing — it returns a slice into your input), but it is still
  gated by `max_width`/`max_height`/`max_pixels`. So for untrusted input, set the
  dimension/pixel limits, not just the memory limit.
- **For untrusted input, prefer `decode_with_limits`** with explicit
  `max_width`/`max_height`/`max_pixels` (and a `max_memory_bytes` tuned to your
  budget) rather than relying on the 1 GiB default — 1 GiB is a backstop against
  OOM, not a per-request size policy.

## Errors (for a server)

`decode*`/`encode*` return [`At<BitmapError>`][whereat] (re-exported as
`zenbitmaps::At`). The [`whereat::At`][whereat] wrapper carries the `file:line`
(and a GitHub source link) where the error was raised, which is what you want in
a server log or stack trace. The inner enum is `BitmapError`; call `.error()` on
the `At` to borrow it (`&BitmapError`) and match on that. `BitmapError` is
`#[non_exhaustive]`, so keep a wildcard arm. Map it to an HTTP status like so:

```rust
use zenbitmaps::{decode, BitmapError};
use enough::Unstoppable;

let webp_or_bmp_bytes: &[u8] = &[];
let status = match decode(webp_or_bmp_bytes, Unstoppable) {
    Ok(_decoded) => 200,
    Err(e) => match e.error() {                        // e is At<BitmapError>; .error() -> &BitmapError
        BitmapError::DimensionsTooLarge { .. }
        | BitmapError::LimitExceeded(_) => 413,        // Payload Too Large
        BitmapError::UnrecognizedFormat
        | BitmapError::UnsupportedVariant(_) => 415,   // Unsupported Media Type
        // (with `--features zencodec`, also map `BitmapError::UnsupportedOperation(_) => 415`)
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
| `rgb` | Typed pixel API (`RGB8`, `RGBA8`, `as_pixels()`, `encode_*_pixels()`) |
| `imgref` | 2D buffer API (`ImgVec`/`ImgRef`, `as_imgref()`, `decode_into()`) — implies `rgb` |
| `zencodec` | zencodec trait integration: streaming decode/encode, sans-I/O incremental decode and streaming encode output (see below), probe, CICP (implies `rgb` + `imgref`) |
| `inventory` | Report file regions and their roles through the zencodec decoder job |
| `std` | Enable `std` support (not required — `no_std` + `alloc` by default) |
| `all` | PNM, farbfeld, BMP, QOI, TGA, HDR, SIMD and typed pixel APIs |

The `zencodec` feature uses zencodec 0.2 and zenpixels 0.6. Pass an
empty preference list for native output. Whole-image, push, incremental,
and available pull decoders honor lossless layout preferences, preserving
color interpretation and live alpha. `output_info()` describes native output.
RGBE and RGB PFM deliver linear RGB F32. XYZE delivers photometric CIE XYZ
F32. PNM integer samples use the common sRGB interpretation. Netpbm's nominal
PGM and PPM transfer is BT.709, and these formats carry no tag that
distinguishes the two.

RGBE decode reverses cumulative `EXPOSURE` and RGB `COLORCORR`. Explicit
primaries travel with the decoded samples. Files with unspecified RGB
primaries use the linear BT.709/D65 convention. The zencodec encoder
linearizes sRGB8 before writing RGBE. The raw `encode_hdr` API treats RGB8
byte values as linear.

Binary PNM, farbfeld, top-down HDR rows, and QOI decode from bounded strips.
PFM, uncompressed BMP, and bottom-up uncompressed TGA can request byte ranges.
ASCII PNM, BMP RLE, bottom-up TGA RLE, and HDR stored bottom-up or by column
need the whole input. QOI, integer PNM, farbfeld, and HDR can emit bytes before
completion, while PFM, BMP, and TGA row encoders buffer the frame. A failed row push ends that
encoding session. Native writers accept their declared packed formats
and refuse unsupported sample packing, color spaces, and alpha modes.

## API

All public functions are flat, one-shot calls at crate root.

**Decode (auto-detect):**
- `detect_format(data)` — identify format from magic bytes
- `decode(data, stop)` — auto-detect and decode
- `decode_with_limits(data, limits, stop)`

**Decode (format-specific):**
- `decode_farbfeld` / `decode_farbfeld_with_limits`
- `decode_bmp` / `decode_bmp_with_limits` — RGB output (`bmp`)
- `decode_bmp_native` / `decode_bmp_native_with_limits` — BGR output (`bmp`)
- `decode_bmp_permissive` / `..._with_limits` (`bmp`)
- `decode_qoi` / `decode_qoi_with_limits` (`qoi`)
- `decode_tga` / `decode_tga_with_limits` (`tga`)
- `decode_hdr` / `decode_hdr_with_limits` (`hdr`)
- `probe_bmp(data)` — BMP metadata without decode (`bmp`)

**Encode (raw bytes):**
- `encode_ppm`, `encode_pgm`, `encode_pam`, `encode_pfm` — PNM family
- `encode_farbfeld` — farbfeld
- `encode_bmp`, `encode_bmp_rgba` — BMP (`bmp`)
- `encode_qoi` — QOI (`qoi`)
- `encode_tga` — TGA (`tga`)
- `encode_hdr` — Radiance HDR (`hdr`)

**Typed pixel** (`rgb`): `decode_pixels`, `encode_ppm_pixels`, `encode_pam_pixels`, etc.

**ImgRef/ImgVec** (`imgref`): `decode_img`, `decode_into`, `encode_ppm_img`, etc.

**Types:**
- `DecodeOutput<'a>` — decoded image (`.pixels()`, `.width`, `.height`, `.layout`, `.is_borrowed()`, `.as_pixels()`, `.as_imgref()`, `.to_imgvec()`)
- `ImageFormat` — format enum (Pnm, Bmp, Farbfeld, Qoi, Tga, Hdr)
- `PixelLayout` — pixel format (Gray8, Gray16, Rgb8, Rgb16, Rgba8, Rgba16, Bgr8, Bgra8, Bgrx8, GrayF32, RgbF32)
- `BmpPermissiveness` — decode strictness (Strict, Standard, Permissive) (`bmp`)
- `Limits` — resource limits (max width/height/pixels/memory)
- `BitmapError` — error enum, `#[non_exhaustive]`. The public error is
  `At<BitmapError>` — match on `.error()` (see [Errors](#errors-for-a-server)).
- `At<E>` — `whereat` location-tracking error wrapper (re-export);
  `Result<T> = Result<T, At<BitmapError>>` is the crate's result alias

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
- TGA, HDR: from-scratch implementations, no external dependencies

### Production Supply Chain

The core uses `zenpixels` for rasters and Imazen's `enough` and `whereat`
for operation control and errors. `bytemuck` supplies checked byte casts and
allocator helpers. `thiserror` derives error implementations. The optional
`rgb` and `imgref` adapters expose those crates' pixel and image types.

The optional `bmp` feature uses `ccitt` for OS/2 Huffman data. The `simd`
feature uses `garb` and `archmage` for runtime dispatch. The `zencodec`
adapter uses `zenpixels-convert` for lossless layout conversion and
`linear-srgb` for transfer conversion. Compressed DIB and ICO support
add `zenpng` or `zenjpeg` as described above.

## AI-Generated Code Notice

Developed with Claude (Anthropic). Not all code manually reviewed. Review critical paths before production use.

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
