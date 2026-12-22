# Format Support Matrices & Conformance Coverage

Every supported format variant is verified against independent reference readers,
checked-in fixtures, or conformance tests comparing one-shot `zencodec`,
incremental/streaming, and row-encoder paths. See the
[reference fixture inventory](../tests/fixtures/README.md#format-variant-artifacts)
for artifact provenance and oracles, and measure source coverage with
`cargo llvm-cov --locked --all-features`.

All enabled formats implement `zencodec` 0.2 traits unconditionally. Pixel-format
conversion (lossless encode adaptation, dead-lane compaction, and decode
preference negotiation) is opt-in via the `convert` feature (`zenpixels-convert`).

## Cross-format overview

| Format | Feature | Decode | Encode | Streaming / Row IO (`zencodec`) | Color & Metadata | Inventory |
| --- | --- | --- | --- | --- | --- | --- |
| **PNM / PAM / PFM** | `pnm` | P1–P7, Pf/PF (zero-copy borrow for binary P5/P6/P7 `MAXVAL=255`) | P1–P7, Pf/PF (arbitrary `MAXVAL`, binary sequences) | Incremental + push decode (strip for binary PNM, byte-range for PFM); true streaming `RowEncoder` (P1–P7), buffered `RowEncoder` (PFM) | `PnmTransfer` (sRGB, BT.709, linear, unknown); linear f32 PFM with scale & endianness | Yes |
| **Farbfeld** | `farbfeld` | Big-endian RGBA16 (preserves RGB under zero alpha) | RGBA16 (lossless widening from 8-bit sRGB RGB/RGBA/BGR/BGRA/BGRX/Gray) | Incremental + push decode (bounded strips); true streaming `RowEncoder` | Full-range sRGB, straight alpha | Yes |
| **BMP / DIB** | `bmp` (+ `dib-png`, `dib-jpeg`) | 1/2/4/8/16/24/32-bit, OS/2 v1/v2 & arrays, RLE4/RLE8/RLE24, Huffman 1D, bitfields (to 16-bit/ch), `BI_PNG`, `BI_JPEG` | 1/2/4/8-bit indexed, Gray8 (`Palette` / `Implicit`), 16/24/32-bit, bitfields, RLE4/RLE8/RLE24, OS/2 arrays, `BI_PNG`/`BI_JPEG` wrappers | Incremental + push decode (uncompressed byte-range/strip; `BI_PNG`/`BI_JPEG` supported); buffered `RowEncoder` | V5 embedded ICC, linked ICC & calibrated RGB inspection/resolution, DPI, top-down/bottom-up | Yes |
| **ICO** | `ico` | PNG and classic DIB + AND-mask entries (`Largest`, `Index`, `BestFit`, multi-entry `Ico`, lazy `IcoCollectionConfig`) | PNG RGBA8 (default) or classic 32-bit DIB; multi-entry PNG, indexed, RGB24, RGBA8, bitfields | Incremental + push decode; buffered `RowEncoder`; lazy `DynReadAt` `Collection` | Preserves PNG/V5 ICC, CICP, and non-zero RGB under zero alpha | Yes |
| **QOI** | `qoi` | RGB8, RGBA8 (`strict: true` default; opt-in permissive) | RGB8, RGBA8, BGR8, BGRA8, BGRX8 | Pull streaming, incremental, and push decode (bounded strips); true streaming `QoiRowEncoder` | sRGB and linear-sRGB transfer signaling | Yes |
| **TGA** | `tga` | Uncompressed & RLE truecolor (15/16/24/32-bit), Gray8/GrayAlpha8, 8/16-bit indexed, 4 origins, 2/4-way interleave | Uncompressed & RLE truecolor, Gray8/GrayAlpha8, 8/16-bit indexed, 4 origins, 2/4-way interleave | Pull streaming, incremental, and push decode (strip/range for uncompressed; `with_extension_color(false)` streams before EOF); buffered `RowEncoder` | TGA 2.0 gamma & alpha association (default-on), aspect, author, text, scanline table, color correction, postage stamp, developer directory | Yes |
| **Radiance HDR** | `hdr` | RGBE & XYZE; flat, adaptive RLE, and legacy repeat RLE; all 8 axis orders | RGBE & XYZE; flat or adaptive RLE; all 8 axis orders | Pull streaming, incremental, and push decode (top-down `-Y +X` strips); true streaming `RowEncoder` (`-Y +X`, other axes buffer) | Cumulative `EXPOSURE`, `COLORCORR` in declared/supplied RGB frame, `PRIMARIES`, `PIXASPECT`, `VIEW` | Yes |

All seven formats enforce `max_width`, `max_height`, `max_pixels` (default 120 MP on decode), peak live `max_memory_bytes` (default 1 GiB on decode; retained frame + scratch/compaction + output on encode), and cooperative cancellation (`enough::Stop` / `zencodec::Pulse`).

---

## BMP and DIB (`bmp`, `dib-png`, `dib-jpeg`)

### Headers and containers

| Feature | Decode | Encode | Notes / API |
| --- | --- | --- | --- |
| Windows `BITMAPINFOHEADER` (40 B) | Yes | Yes | Default 8/24-bit and indexed/RLE output |
| Windows V2 (52 B) / V3 (56 B) | Yes | Via `bmp` bitfields | RGB / RGBA bitfield masks |
| Windows V4 (108 B) | Yes | Yes | Default 32-bit straight-alpha output (`BI_BITFIELDS` + sRGB) and calibrated RGB |
| Windows V5 (124 B) | Yes | Yes | Embedded RGB ICC (`PROFILE_EMBEDDED`) and linked ICC references (`PROFILE_LINKED`) |
| OS/2 v1 `BITMAPCOREHEADER` (12 B) | Yes | Via `bmp` | 3-byte BGR palette entries; shortened OS/2 v2 headers accepted at complete field boundaries |
| OS/2 v2 (64 B) & shortened variants | Yes | Yes | Including RLE24 (decode+encode) and Huffman 1D (decode-only) |
| OS/2 Bitmap Array (`BA`) | Yes | Yes | `bmp::BmpArray` / `bmp::encode_array` preserving display sizes |
| Standalone GDI DIB (no 14 B file header) | Yes | Yes | `dib::decode_dib`, `dib::compressed_dib_header`, `dib::wrap_bmp` (`dib-png` / `dib-jpeg`) |

### Bit depths, compression, and pixel options

| Feature | Decode | Encode | Notes |
| --- | --- | --- | --- |
| 1 / 2 / 4 / 8-bit indexed (`BI_RGB`) | Yes | Yes | `bmp::encode_indexed` (`BmpIndexEncoding`: Indexed1/2/4/8, Rle4, Rle8) |
| 8-bit grayscale (`GRAY8_SRGB`) | Yes (implicit ramp) | Yes | `BmpGrayEncoding::Palette` (default, 256-entry identity RGB palette; decodes as `RGB8_SRGB`) or `BmpGrayEncoding::Implicit` (palette-free; decodes as `GRAY8_SRGB`) |
| 16-bit RGB / RGBA (`BI_RGB` 555 & `BI_BITFIELDS`) | Yes | Yes | `bmp::encode_bitfields` for packed 16-bit and 32-bit layouts |
| 24-bit RGB / BGR (`BI_RGB`) | Yes | Yes | `bmp::decode_native` returns BGR/BGRA without swizzle |
| 32-bit RGBA / BGRA / BGRX (`BI_RGB`, `BI_BITFIELDS`, `BI_ALPHABITFIELDS`) | Yes | Yes | Validates stored alpha on `AlphaMode::Opaque` |
| Wide bitfields (>8 bits/channel, e.g. 10:10:10:2, 11:11:10) | Yes (`Rgba16`) | Yes (`bmp::encode_bitfields`) | Masks >16 bits/channel rejected (`UnsupportedVariant`) |
| Windows `BI_RLE8` / `BI_RLE4` | Yes | Yes | Bottom-up required by spec; palette-free RLE8 decodes as grayscale; RLE amplification bomb guard active |
| OS/2 `RLE24` | Yes | Yes | Validated against Deark |
| OS/2 Huffman 1D | Yes | No | Built-in zero-dep pure safe-Rust T.4 1D MH decoder; validated against Deark (encode dropped) |
| `BI_PNG` (`dib-png` feature) | Yes | Yes (`dib::wrap_bmp`) | Full `BmpDecoderConfig` probe/decode/push/incremental/inventory support; preserves payload and outer V5 ICC |
| `BI_JPEG` (`dib-jpeg` feature) | Yes (8-bit gray & RGB) | Yes (`dib::wrap_bmp`) | Full `BmpDecoderConfig` probe/decode/push/incremental/inventory support; non-8-bit/CMYK JPEG frames rejected |
| Top-down & bottom-up row order | Yes | Yes | `BmpEncoderConfig::with_top_down` |
| Physical resolution (DPI / `pels_per_meter`) | Yes (`bmp::probe`) | Yes | `BmpEncoderConfig::with_pels_per_meter` |
| Embedded ICC, linked ICC, calibrated RGB | Yes | Yes | `bmp::inspect_color_reference`, `bmp::decode_resolving_color`, `dib::decode_dib_resolving_color` |
| Permissiveness levels | Yes | — | `BmpPermissiveness`: `Strict`, `Standard` (default), `Permissive` |
| `zencodec` streaming & row IO | Incremental + push | Buffered `RowEncoder` | Uncompressed BMP supports byte-range/strip incremental decode; RLE/Huffman need full input; pull `streaming_decoder` not implemented |

References: [Windows bitmap headers](https://learn.microsoft.com/en-us/windows/win32/gdi/bitmap-header-types),
[bitmap storage](https://learn.microsoft.com/en-us/windows/win32/gdi/bitmap-storage),
[V5 header fields](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapv5header).

---

## Windows ICO (`ico`)

`ico` enables both `dib-png` and `dib-jpeg`. Dimensions are limited to 1–256 pixels per side by the ICO directory format.

| Feature | Decode | Encode | Notes / API |
| --- | --- | --- | --- |
| PNG entries (`\x89PNG` payload) | Yes | Yes (default) | `IcoEntryFormat::Png`; preserves ICC, CICP, and non-zero RGB under zero alpha |
| Classic 32-bit DIB + AND mask | Yes | Yes | `IcoEntryFormat::Bitmap` on `IcoEncoderConfig` or `ico::encode_entries` |
| Classic 1/4/8-bit indexed, 24-bit RGB, packed bitfields | Yes | Yes | Multi-entry `ico::encode_entries` with AND-mask generation & embedded V5 ICC |
| Single-image selection | Yes | Yes | `IcoDecoderConfig` with `IcoEntrySelection::Largest` (default), `Index(u16)`, or `BestFit { width, height }` |
| Multi-image directory access | Yes | Yes | Direct `ico::Ico::parse` / `ico::encode_entries`; `zencodec` `IcoCollectionConfig` (`CollectionFactory` / `Collection` with lazy `DynReadAt` reads) |
| `zencodec` delivery & inventory | Incremental + push | Buffered `RowEncoder` | Pull `streaming_decoder` not implemented; structural directory + entry `inventory` supported |
| Windows CUR (`type == 2`, hotspots) | No | No | Rejected as `UnrecognizedFormat` (ICO `type == 1` only) |

---

## Netpbm and PFM (`pnm`)

Built directly into `zenbitmaps` under the `pnm` feature. The `zenpnm` crate is
a PNM/PFM-only façade re-exporting this exact same implementation.

| Variant | Bit depths / samples | Decode | Encode | Streaming / Row IO | Notes |
| --- | --- | --- | --- | --- | --- |
| `P1` PBM (ASCII) | 1-bit bilevel | Yes | Yes | Full-input decode; streaming `RowEncoder` | Polarity and row wrapping exact |
| `P4` PBM (binary) | 1-bit packed | Yes | Yes | Bounded-strip incremental/push decode; streaming `RowEncoder` | Multi-image binary sequences supported |
| `P2` PGM (ASCII) | `MAXVAL` 1–65535 (8/16-bit) | Yes | Yes | Full-input decode; streaming `RowEncoder` | Normalizes to full-range U8/U16; exact codes via `pnm::decode_codes` |
| `P5` PGM (binary) | `MAXVAL` 1–65535 (8/16-bit) | Yes (zero-copy at `255`) | Yes | Bounded-strip incremental/push decode; streaming `RowEncoder` | `PixelCow::Borrowed` when `MAXVAL == 255`; binary sequences supported |
| `P3` PPM (ASCII) | `MAXVAL` 1–65535 (8/16-bit) | Yes | Yes | Full-input decode; streaming `RowEncoder` | Normalizes to full-range U8/U16; exact codes via `pnm::decode_codes` |
| `P6` PPM (binary) | `MAXVAL` 1–65535 (8/16-bit) | Yes (zero-copy at `255`) | Yes | Bounded-strip incremental/push decode; streaming `RowEncoder` | `PixelCow::Borrowed` when `MAXVAL == 255`; binary sequences supported |
| `P7` PAM (standard tuples) | `MAXVAL` 1–65535 (8/16-bit, 1–4 ch) | Yes (zero-copy at `255`) | Yes | Bounded-strip incremental/push decode; streaming `RowEncoder` | Gray, GrayAlpha, RGB, RGBA (`PixelCow::Borrowed` at `MAXVAL == 255`); binary sequences supported |
| `P7` PAM (arbitrary / wide tuples) | 1–255+ channels, custom `TUPLTYPE` | Yes | Yes | Direct API (`pnm` module) | `pnm::inspect_pam`, `pnm::decode_pam_codes`, `pnm::decode_pam_next_codes`, `pnm::encode_pam_codes` |
| `Pf` / `PF` PFM | 32-bit float (GrayF32 / RgbF32) | Yes | Yes | Byte-range incremental/push decode; buffered `RowEncoder` | Bottom-up normalized to top-down; LE/BE (`PfmByteOrder`); historical or Netpbm scale (`PfmScaleConvention`); validated with `pamtopfm`/`pfmtopam` |

### PNM options and policies

| Option / Policy | Default | Opt-in values | Behavior |
| --- | --- | --- | --- |
| `PnmTransfer` | `Srgb` | `Bt709`, `Linear`, `Unknown` | Integer PNM transfer interpretation (PFM is always linear) |
| `PnmSamplePolicy` | `Exact` | `Round` | Rejects lossy `MAXVAL` quantization unless `Round` is selected |
| `PnmAlphaPolicy` | `Reject` | `Discard` | Rejects dropping straight alpha for PGM/PPM unless `Discard` is selected |
| `PnmGrayPolicy` | `Reject` | `WeightedLuma` | Rejects RGB8-to-PGM reduction unless `WeightedLuma` (BT.601) is selected |
| Multi-image sequences | — | `pnm::decode_next` / `pnm::append_frame` | Binary P4/P5/P6/P7 sequences |
| Input layouts on encode | — | RGB8, BGR8, BGRX8, RGBA8, BGRA8, Gray8, GrayAlpha8, Gray16, GrayAlpha16, Rgb16, Rgba16, GrayF32, RgbF32 | Streaming `RowEncoder` preserves declared layout; with `convert`, one-shot encode also performs lossless adaptation and dead-lane compaction unless variant is pinned |

References: [PBM](https://netpbm.sourceforge.net/doc/pbm.html),
[PGM](https://netpbm.sourceforge.net/doc/pgm.html),
[PPM](https://netpbm.sourceforge.net/doc/ppm.html),
[PAM](https://netpbm.sourceforge.net/doc/pam.html),
[PFM](https://netpbm.sourceforge.net/doc/pfm.html).

---

## TGA (`tga`)

| Feature | Decode | Encode | Notes |
| --- | --- | --- | --- |
| Truecolor (15 / 16 / 24 / 32-bit) | Yes | Yes | Raw and RLE; 16-bit ARGB1555 validates stored opacity; BGR/BGRA direct-copy encode |
| Grayscale (8-bit Gray8 & 16-bit GrayAlpha8) | Yes | Yes | Raw and RLE |
| Color-mapped / indexed (8-bit & 16-bit indices) | Yes | Yes | Raw and RLE via `tga::encode_indexed` (15/16/24/32-bit palette entries) |
| All 4 pixel origins | Yes | Yes | Bottom-left, bottom-right, top-left, top-right (`TgaOrigin`) |
| Legacy 2-way & 4-way scanline interleave | Yes | Yes | `TgaInterleave`; rejected with TGA 2.0 footer per spec |
| TGA 2.0 extension color (gamma & alpha association) | Yes (default-on) | Yes | `TgaDecoderConfig::with_extension_color(true)` is default; `with_extension_color(false)` opts into TGA 1.0 streaming before EOF |
| TGA 2.0 auxiliary metadata | Yes | Yes | Author, extension text, pixel aspect, gamma, scanline table, color-correction table, postage stamp, developer directory (`tga` module + `TgaEncoderConfig`) |
| `zencodec` delivery & inventory | Pull streaming, incremental, push | Buffered `RowEncoder` | Uncompressed streams in strips/ranges when extension color is disabled; RLE/interleave buffer as needed; `inventory` supported |

Reference: [Truevision TGA 2.0 specification](https://raw.githubusercontent.com/DEAKSoftware/Truevision-TGA/master/truevision-tga.pdf).

---

## Radiance HDR (`hdr`)

| Feature | Decode | Encode | Notes |
| --- | --- | --- | --- |
| `32-bit_rle_rgbe` (`RGBF32_LINEAR`) | Yes | Yes | IEEE 754 bit conversion (no `libm`, no `unsafe`, optional `simd`) |
| `32-bit_rle_xyze` (CIE XYZ f32) | Yes | Yes | Reverses and preserves `COLORCORR` in declared/supplied RGB frame |
| Compression (flat, adaptive RLE, legacy repeat RLE) | Yes (all 3) | Flat & adaptive RLE | Legacy repeat digits verified against Radiance 6.0.4 |
| All 8 axis orders & directions (`-Y +X`, `+Y +X`, etc.) | Yes | Yes | `HdrOrientation` |
| Header metadata (`EXPOSURE`, `COLORCORR`, `PRIMARIES`, `PIXASPECT`, `VIEW`) | Yes | Yes | Cumulative `EXPOSURE` and RGB `COLORCORR` reversed on decode; explicit primaries preserved (BT.709/D65 default) |
| Quantization policy (`HdrSamplePolicy`) | — | `Exact` (default) / `Quantize` | Rejects lossy RGBE/XYZE quantization by default; negative/NaN/Inf/overflow rejected under both |
| Input layouts on encode | — | `RGBF32_LINEAR`, `XYZ_F32`, `RGB8_SRGB` (linearized), linear `RGB8` | With `convert`, lossless adaptation from `GRAY8_SRGB` etc. is also enabled; lossy inputs require explicit `zenpixels-convert` (`ConvertPolicy::permissive()`) |
| `zencodec` delivery & inventory | Pull streaming, incremental, push | Streaming `RowEncoder` (`-Y +X`) / buffered (other axes) | Top-down `-Y +X` streams in bounded strips; other axes require whole frame; `inventory` supported |

Reference: [Radiance file formats](https://floyd.lbl.gov/radiance/refer/filefmts.pdf).

---

## QOI (`qoi`)

Vendored safe-Rust core from [rapid-qoi](https://github.com/zakarumych/rapid-qoi).

| Feature | Decode | Encode | Notes |
| --- | --- | --- | --- |
| Pixel layouts | `RGB8`, `RGBA8` | `RGB8`, `RGBA8`, `BGR8`, `BGRA8`, `BGRX8` | Preserves full 4-channel decoder state for RGB output; validates opacity on `AlphaMode::Opaque` |
| Color transfer | sRGB & linear-sRGB | sRGB & linear-sRGB | Header `colorspace` byte (`0` = sRGB, `1` = linear RGB, alpha always linear/straight) |
| All 6 QOI opcodes (`RGB`, `RGBA`, `INDEX`, `DIFF`, `LUMA`, `RUN`) | Yes | Yes | Verified against upstream reference |
| End-marker & exact-length validation | `strict: true` (default) | Always valid 8-byte trailer | `QoiDecoderConfig::with_strict(false)` or `DecodePolicy::strict(false)` opts into permissive decode |
| `zencodec` delivery & inventory | Pull streaming, incremental, push | True streaming `QoiRowEncoder` | Bounded-strip streaming decode; exact capped output allocation under `max_memory_bytes`; `inventory` supported |

Reference: [QOI specification](https://qoiformat.org/qoi-specification.pdf).

---

## Farbfeld (`farbfeld`)

| Feature | Decode | Encode | Notes |
| --- | --- | --- | --- |
| Big-endian 16-bit RGBA (`RGBA16_SRGB`) | Yes | Yes | Preserves non-zero RGB samples under zero alpha; verified against farbfeld 4 |
| 8-bit sRGB input widening | — | Yes | Lossless `v * 257` widening for `RGBA8`, `BGRA8`, `RGB8`, `BGR8`, `BGRX8`, `GRAY8` sRGB |
| `zencodec` delivery & inventory | Incremental + push | True streaming `RowEncoder` | Bounded-strip incremental decode; pull `streaming_decoder` not implemented; `inventory` supported |

Reference: [farbfeld format](https://tools.suckless.org/farbfeld/).
