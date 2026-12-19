# Color conformance fixtures

These small fixtures pin independent decoder results in `tests/color_fixtures.rs`
and BMP metadata in `tests/bmp_color.rs`. The test rasters are asymmetric,
with odd widths where applicable, distinct color channels, and nonzero RGB
under zero alpha.

| Files | Source and independent check |
| --- | --- |
| `bmp-v5-display-p3.bmp` | A 2×2 BMP with a LittleCMS 2 RGB profile generated from Display P3 primaries, D65 white, and the sRGB transfer curve. ExifTool extracts the exact embedded ICC bytes. ImageMagick emits the original RGB values and LittleCMS yields different values when it converts the image to sRGB. |
| `dib-pillow-display-p3.png`, `dib-pillow-display-p3.jpg` | Pillow 12.3 generated PNG and RGB JPEG with the same Display P3 ICC as the BMP fixture. The JPEG has EXIF orientation 6. Tests require the 8×16 stored dimensions and Pillow's exact decoded samples. |
| `ico-pillow-bitmap.ico` | Pillow 12.3 generated a 16×16 classic bitmap icon from the PNG fixture's samples. The file includes colored pixels under transparent alpha. |
| `p7-rgba-max1023.pam`, `p7-deep-rgba.pam` | A 3×2 RGBA raster with a 1023 maximum value and the result of running Netpbm `pamdepth 65535` on it. The test checks the exact normalized U16 words for both files. |
| `pfm-asymmetric.pfm` | Netpbm `pamtopfm` output. FFmpeg decoded the stored linear floats, which the test compares in RGB display order. |
| `rgba8-odd.qoi`, `rgba8-right-origin.tga` | ImageMagick encoded both from the same RGBA samples. The TGA rows were reversed in the file and the right-origin flag was set. FFmpeg reproduced the original RGBA exactly for both. |
| `rgba16-odd.ff` | ImageMagick encoded and independently read back the same 16-bit RGBA samples. Suckless farbfeld specifies straight alpha and recommends sRGB. |
| `hdr-exponents.hdr` | Hand-built flat RGBE data with two exponent levels, black, and `EXPOSURE=2`. Radiance 6.0.4 `pvalue -h -H -o -df` reproduced all nine expected floats bit for bit. FFmpeg 8.0.1 uses the low edge of the quantization interval and returns values at the stored exposure. |

FFmpeg 9.1, ImageMagick 7.1.2-38 with LittleCMS, ExifTool 13.50, Netpbm
11.10.2, and Radiance 6.0.4 were used to cross-check these fixtures. The Rust tests run without
those tools. PNM integer tests check normalized sample values. The sample
files do not encode a choice between the BT.709 convention and common sRGB
variants.

References are the [Microsoft BMP V5 header](https://learn.microsoft.com/en-us/windows/win32/api/wingdi/ns-wingdi-bitmapv5header),
the [Netpbm PGM format](https://netpbm.sourceforge.net/doc/pgm.html), the
[QOI specification](https://qoiformat.org/qoi-specification.pdf), the
[farbfeld specification](https://tools.suckless.org/farbfeld/), and the
[Radiance picture format](https://radsite.lbl.gov/radiance/refer/Notes/picture_format.html).

## Format variant artifacts

The files in `variants/` use synthetic pixels and metadata. The tests in
`tests/variant_artifacts.rs` assert exact native samples, dimensions, color
interpretation and metadata. The zencodec paths compare preflight, one-shot,
push and incremental delivery where the corresponding job supports the format.

| Files in `variants/` | Construction and independent checks |
| --- | --- |
| `os2-rle24-{byte,pixel,delta}.bmp` | Hand-authored OS/2 packets covering both literal-count conventions and an RLE delta. Deark 1.7.3 reads the equivalent pixel-count raster and the delta file. |
| `os2-huffman.bmp`, `os2-short-palette-array.bmp` | Synthetic bilevel pattern and two bitmap members with short palettes and rasters after the directory. Deark decodes the Huffman raster and extracts the array members. |
| `bmp-calibrated-v4.bmp`, `bmp-linked-v5.bmp`, `bmp-rgb565.bmp` | Synthetic RGB samples and explicit fixed-point calibration, linked name, or bitfields. ExifTool reads the color records. Pillow and Deark verify the pixel samples. |
| `bmp-gray-top-down.bmp` | Hand-authored top-down indexed grayscale with an explicit 256-entry palette. Pillow verifies the display rows and the typed BMP writer matches the file. |
| `dib-png-padded-icc.bmp`, `dib-png-linked.bmp` | The same synthetic PNG raster with a linked or padded embedded outer ICC record. ExifTool checks the outer metadata and Pillow checks the PNG samples. |
| `dib-gray-progressive.jpg` | Pillow 13.0.0 encoded a 17×9 grayscale raster with three constant column groups and verified every decoded sample. The test wraps the payload as BI_JPEG. |
| `ico-rle8-and-mask.ico`, `ico-rgb10a2.ico` | Synthetic ICOs with explicit AND-mask rows. Pillow verified the equivalent RLE8 XOR bitmap and ImageMagick verified the RGB10A2 XOR samples. Tests check the complete icon and mask. |
| `pam-wide-sequence.pam` | Two binary PAM frames, one with 257-channel tuples. Netpbm 11.16.9 reads all 1,029 wire codes. |
| `pfm-{big,little}-scale2.pfm` | Netpbm 11.16.9 `pamtopfm` emits both byte orders, and `pfmtopam` verifies the grayscale samples with scale magnitude 2. |
| `tga-interleave2-raw.tga`, `tga-interleave4-rle.tga`, `tga-indexed16.tga` | Synthetic uneven scanline groups and 16-bit palette indices with a nonzero base. Deark and ImageMagick verify the display-order samples. |
| `tga-metadata.tga`, `tga-associated.tga` | Synthetic TGA 2.0 extension with auxiliary records or premultiplied alpha and explicit gamma. Deark reports the records. FFmpeg verifies the stored samples. |
| `hdr-legacy-repeat.hdr`, `hdr-xyze-p3.hdr` | Two legacy repeat digits and a synthetic Radiance conversion with a known P3 source frame. Radiance 6.0.4 checks the legacy samples. Independent matrix evaluation checks the corrected XYZ samples. |
| `qoi-opcodes-{0,1}.qoi` | Hand-authored RGB, RGBA, INDEX, DIFF, LUMA and RUN chunks. The upstream QOI reference at `ffb2d2cb` decodes both transfer flags to the same RGBA bytes. |
