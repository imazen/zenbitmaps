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
