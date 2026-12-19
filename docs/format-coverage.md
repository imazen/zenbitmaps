# Format conformance coverage

Each valid file variant needs an independent fixture or reference-tool check.
For each writer, check the emitted header and metadata and compare the decoded
samples with a reference reader. For a variant shared by the whole-buffer and
row APIs, compare samples and color interpretation on both paths. Keep
malformed-input cases separate so rejecting an invalid file does not count as
coverage for a valid variant.

The [reference fixture inventory](../tests/fixtures/README.md#format-variant-artifacts)
records the origin and oracle for each checked-in artifact. The conformance
suites also generate fixtures for the supported combinations of axes, rows,
packing, policies and feature flags. Run the full suite and measure Rust source
coverage with `cargo llvm-cov --locked --all-features`.

## BMP and DIB

Present: Windows and OS/2 header parsing, supported indexed and truecolor
layouts, bitfields, RLE4/RLE8, both vertical orientations, and V5 embedded RGB ICC
read and write. Writers emit uncompressed RGB, RGBA, or the legacy palette-free
grayscale variant.

- [x] Read and write calibrated V4/V5 RGB endpoints, gamma, and intent. Preserve
  linked ICC names and support caller-provided profile resolution.
- [x] Read and write OS/2 v2 RLE24 and validate it against Deark.
- [x] Accept OS/2 headers shortened at complete field boundaries.
- [x] Read and write OS/2 Huffman 1D and verify it against Deark.
- [x] Read and write arrays of OS/2 bitmap members, preserving display sizes.
- [x] Write Windows indexed files with explicit palettes, 1/2/4/8-bit
  indices, RLE4/RLE8, packed bitfields, top-down rows and resolution.

References: [Windows bitmap headers](https://learn.microsoft.com/en-us/windows/win32/gdi/bitmap-header-types),
[bitmap storage](https://learn.microsoft.com/en-us/windows/win32/gdi/bitmap-storage),
and [V5 header fields](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapv5header).

## Windows icons and compressed DIBs

Present: multi-image ICO with PNG and bitmap decode, AND-mask transparency,
and RGBA8 PNG encode. Windows BI_PNG and 8-bit grayscale/RGB BI_JPEG payloads
decode to typed zenpixels with payload ICC profiles and can be wrapped as
separate GDI DIB headers or BMP files.

- [x] Write classic ICO bitmap entries with AND masks and embedded ICC.
- [x] Write indexed, 24-bit RGB and wide-bitfield ICO entries with AND masks
  and check the encoded sample representation against reference readers.
- [x] Preserve embedded BMP V5 outer ICC profiles on compressed payloads.
- [x] Read and write calibrated RGB and linked outer color on compressed DIBs,
  with caller-controlled ICC resolution.

## Netpbm and PFM

Present: P1–P7 and Pf/PF decode, P1–P7 and little-endian PFM encode.
Integer samples decode to full range. Existing integer PNM APIs use the
sRGB convention.

- [x] Select arbitrary MAXVAL on encode and expose exact source codes for P1 through P7.
- [x] Inspect arbitrary PAM tuple names and repeated TUPLTYPE values, and
  read and write exact sample codes in generic zenpixels layouts through 255
  channels. Recognized grayscale and RGB alpha tuples also have display paths.
- [x] Read and write PAM depths beyond the interleaved layout capacity using
  one-channel zenpixels rows of exact codes.
- [x] Read and write binary multi-image sequences and select BT.709, sRGB, or linear transfer explicitly.
- [x] Write either PFM byte order and non-unit scales in the historical
  zenbitmaps or Netpbm convention. Validate the Netpbm writer and reader with
  `pamtopfm` and `pfmtopam`.

References: [PBM](https://netpbm.sourceforge.net/doc/pbm.html),
[PGM](https://netpbm.sourceforge.net/doc/pgm.html),
[PPM](https://netpbm.sourceforge.net/doc/ppm.html),
[PAM](https://netpbm.sourceforge.net/doc/pam.html),
and [PFM](https://netpbm.sourceforge.net/doc/pfm.html).

## TGA

Present: uncompressed and RLE truecolor, grayscale and color-map decode,
including all four origins, grayscale with alpha, and 16-bit palette
indices. The writer emits raw or run-length encoded RGB, RGBA, gray, or gray
with alpha.
The typed raster decoder and opt-in zencodec extension mode retain exact
stored samples and attach extension gamma and alpha association.

- [x] Read the TGA 2.0 extension and honor gamma and alpha association.
- [x] Write v2 gamma, pixel aspect and alpha association.
- [x] Read and write developer data, color corrections, postage stamps, scanline
  tables and author fields.
- [x] Write raw and RLE palette files and packed truecolor variants with
  all four origins. Support both 8-bit and 16-bit palette indices.
- [x] Read and write legacy two-way and four-way TGA interleave.

Reference: [Truevision TGA 2.0 specification](https://raw.githubusercontent.com/DEAKSoftware/Truevision-TGA/master/truevision-tga.pdf).

## Radiance picture

Present: RGBE and XYZE, flat and both Radiance run-length decoders, every valid axis order
and direction, and exposure normalization. The writer emits RGBE or XYZE
from the matching native sample format.

- [x] Write RGBE exposure, RGB COLORCORR, pixel aspect and camera view. The
  zenpixels writer carries explicit RGB primaries and writes scalar exposure
  in XYZE. The decoder reverses chained RGB color correction and exposure.
- [x] Select flat or scanline-RLE output and either axis order or direction.
- [x] Reverse XYZE color correction in the declared or supplied RGB frame,
  and preserve that frame on write.
- [x] Verify legacy repeat digits against Radiance 6.0.4.

Reference: [Radiance file formats](https://floyd.lbl.gov/radiance/refer/filefmts.pdf).

## QOI

Present: RGB and RGBA, all chunk operations, sRGB and linear transfer flags
on decode and typed zencodec encode. The byte encoder emits sRGB. Existing
tests compare exact one-shot and row-encoded bytes and independent RGBA
samples.

- [x] Support both transfer flags in the standalone zenpixels writer. Verify
  all six opcodes and both transfer flags against the upstream reference.
- [x] Validate the exact pixel count and end marker in opt-in strict decode,
  including streaming and incremental delivery.

Reference: [QOI specification](https://qoiformat.org/qoi-specification.pdf).

## Farbfeld

Present: big-endian RGBA16 read and write, including row IO, and an external
fixture with nonzero RGB at zero alpha.

- [x] Verify exact RGBA16 read and write interoperability with farbfeld 4
  for padded views, boundary sizes and truncated inputs.

Reference: [farbfeld format](https://tools.suckless.org/farbfeld/).
