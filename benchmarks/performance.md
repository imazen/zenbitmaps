# Bitmap conformance performance

Measured 2026-12-15 on an Intel Core Ultra 7 265K with 30 GiB RAM and Linux
7.0.0-44-generic. Rust 1.99.1 (58cf8f9c3), Cargo release defaults, crate features
`all,zencodec,std`, and zenbench 0.1.12. The benchmark pinned its timed thread to
P-core CPU 1. CPUs 2–3 hosted the resource observer. Peak process RSS was
194 MiB, including the resident input fixtures.

Before and after implementations ran interleaved in the same release
binary. Published 0.2.0 (`58021c3586a3b19b6a55f45ed33990a355754d9f`) was a
third arm for native PFM decode and HDR encode. Inputs were seeded xorshift32
RGB8 and RGBF32 fixtures. PFM used both byte orders with scale magnitude 0.75.
Timings include allocating the returned buffers. Setup compared decoded
pixels, typed descriptions and claims, and emitted RGBE payloads byte-for-byte.
The benchmark used three processes and 15 paired rounds per group. Foreign CPU
activity flagged 269 of 945 rounds, so the timings are exploratory means.

| Operation | 257×129, before → after | 1921×1080, before → after |
| --- | ---: | ---: |
| Native PFM little endian | 91.51 → 14.35 µs | 5.99 → 2.39 ms |
| Native PFM big endian | 97.40 → 22.30 µs | 6.02 → 2.72 ms |
| Typed PFM little endian | 96.69 → 14.62 µs | 15.94 → 6.38 ms |
| Typed farbfeld decode | 13.46 → 8.60 µs | 2.39 → 1.39 ms |
| Typed BMP decode | 15.59 → 6.18 µs | 1.16 → 0.50 ms |
| Typed QOI decode | 44.12 → 35.70 µs | 2.97 → 2.36 ms |
| HDR RLE decode | 82.80 → 64.37 µs | 6.39 → 5.51 ms |
| HDR float encode | 287.02 → 192.19 µs | 18.26 → 12.49 ms |
| HDR linear RGB8 encode | 548.57 → 190.57 µs | 34.63 → 12.22 ms |
| HDR sRGB8 encode | 261.01 → 236.78 µs | 16.81 → 15.28 ms |

Flat HDR decode, 32769×16, went from 550 to 509 µs. At 1921×1080, published
0.2.0 took 6.03 and 6.04 ms for native PFM little and big endian respectively,
18.11 ms for HDR float encode, and 12.08 ms for HDR linear RGB8 encode.

Disassembly showed packed SSE multiplication in both PFM byte-order loops.
The byte-swapped path also emitted packed shuffles. RGBE decode uses fixed
four-byte input and twelve-byte output chunks, with packed arithmetic for
channels within a pixel. A preliminary implementation using exponent branches
took 2.86 ms for flat HDR decode. The retained scale table computes subnormal
scales for exponents 1 through 9. A separate exact regression compares all 256
exponents in flat and RLE scanlines against the Radiance midpoint formula.
[Radiance picture file format](https://radsite.lbl.gov/radiance/refer/Notes/picture_format.html)

## HDR planar scanline throughput

Same machine and release profile. Each encode used one P-core and returned
an allocated bitstream. The inputs were identical 1921×1080 rasters per group:
a smooth stepped gradient, a photo crop, and seeded RGB noise. Float input
was the linearized version of each RGB8 raster.

| Input | HDR before → after |
| --- | ---: |
| RGB8 gradient | 6.84 → 2.87 ms |
| RGB8 photo | 11.67 → 6.15 ms |
| RGB8 noise | 15.33 → 6.04 ms |
| RGBF32 gradient | 7.14 → 6.14 ms |
| RGBF32 photo | 12.79 → 10.19 ms |
| RGBF32 noise | 16.52 → 10.02 ms |

HDR bitstreams matched the baseline on all six inputs. FFmpeg also produced
identical decoded float rasters from the two HDR photo outputs.

HDR now writes planar scanlines directly, scans eight possible run positions at
a time, and bulk copies literal packets. The RGB8 conversion table is reused
across strips. Below 128 pixels, direct conversion avoids setup cost. The
uniform sRGB8 cases went from 124 to 127 ns at 1×1, from 252 to 255 ns at 7×7,
and from 13.56 to 4.95 µs at 64×64.

The full-size means are exploratory. Zenbench flagged host activity in 114 of
450 paired rounds across three processes. Peak benchmark RSS was 197 MiB.

## HDR row conversion and repeated scanlines

Same host and release profile, single P-core, with features
`hdr,zencodec,simd,std`. The paired comparison reused the photo, noise, and
gradient inputs above. A 32769×64 noise input exercised flat RGBE output.

| Input | HDR before → after with SIMD | HDR before → after without SIMD |
| --- | ---: | ---: |
| sRGB8 photo | 6.20 → 4.41 ms | 6.19 → 5.66 ms |
| sRGB8 noise | 5.99 → 4.18 ms | 5.99 → 5.38 ms |
| sRGB8 gradient | 2.84 → 0.32 ms | 2.89 → 0.49 ms |
| Linear RGB8 photo | 5.76 → 4.04 ms | 5.74 → 5.31 ms |
| RGBF32 photo | 9.60 → 7.74 ms | 9.47 → 9.10 ms |
| RGBF32 noise | 9.42 → 7.50 ms | 9.34 → 8.86 ms |
| RGBF32 gradient | 6.14 → 1.26 ms | 6.57 → 1.94 ms |
| Flat sRGB8 noise | 3.07 → 1.00 ms | 3.53 → 3.50 ms |

The x86-64 V3 build emitted packed variable shifts and byte shuffles for RGB8
and packed float arithmetic for RGBF32. A three-byte prefix check avoids a
full equal-prefix scan before a literal packet. Adjacent identical rows reuse
their encoded bytes within a call. The gradient repeated 939 of 1080 rows
and the photo repeated zero. Every timed fixture matched its prior HDR file
byte-for-byte. FFmpeg also matched the independently decoded photo raster.

The SIMD timings are means across three processes and 15 paired rounds per
group. Zenbench flagged one of 585 rounds, so the results remain exploratory.
Peak benchmark RSS was 126 MiB. The scalar comparison used 20 paired rounds
in one process.

## Packed PNM, farbfeld, BMP, TGA, and QOI

Same host and release profile, with one P-core and features
`bmp,tga,qoi,zencodec,simd,std`. The paired comparison used the 1921×1080 photo
crop above and channel or depth variants derived from it. Timed calls
include allocating the returned file or pixel buffer.

| Operation | Before → after with SIMD | Before → after without codec SIMD |
| --- | ---: | ---: |
| PPM RGB16 encode | 2.95 → 1.26 ms | 2.94 → 1.31 ms |
| PPM RGB16 decode | 14.21 → 1.35 ms | 14.20 → 1.33 ms |
| Farbfeld RGB8 encode | 3.89 → 1.85 ms | 3.76 → 1.80 ms |
| BMP RGBA8 encode | 5.80 → 0.49 ms | 5.75 → 0.76 ms |
| BMP RGBA8 decode | 2.56 → 0.50 ms | 2.58 → 0.78 ms |
| BMP native BGRA8 decode | 2.04 → 0.46 ms | 2.06 → 0.46 ms |
| TGA RGB8 decode | 0.92 → 0.83 ms | 0.92 → 0.83 ms |
| TGA RGBA8 decode | 0.89 → 0.48 ms | 1.11 → 0.76 ms |
| TGA Gray8 decode | 2.29 → 0.08 ms | 2.25 → 0.08 ms |
| Typed QOI encode, gray in RGB8 | 6.74 → 5.27 ms | 6.46 → 5.16 ms |

Packed PPM with `MAXVAL 65535` needs only byte-order reordering. BMP and
TGA decode complete rows into display order and fuse channel swaps into the
write. QOI accepts packed RGB8 directly, avoiding a compaction pass when the
codec requires all three channels. Typed QOI photo encode measured
5.48 → 5.46 ms. PFM decode measured 2.14 → 2.14 ms for little-endian input and
2.45 → 2.46 ms for big-endian input.

Every timed file or pixel buffer matched its baseline bytes. FFmpeg and
ImageMagick independently reproduced the expected samples for ten generated
files. The BMP interoperability check compared RGB channels. The codec tests
also compare the stored alpha and exercise partial-pixel recovery.

The SIMD means use three processes and 16 paired rounds per group. Zenbench
flagged 70 of 912 rounds for resource observations, so the means are
exploratory. Peak benchmark RSS was 232 MiB. The scalar comparison used 18
paired rounds in one process.

## 0.3.0 comparison with 0.2.0

The [release snapshot](baseline.csv) compares the two versions in the same
binary on one Ryzen 9 7900X core. It covers encode and decode for each of the
six bitmap codecs on a synthetic 1023×512 image. Each codec decoded identical
sample bytes. Radiance added the explicit primaries header and kept the same
encoded scanlines.

The snapshot is exploratory. Zenbench rejected the confirmation run because
of incomplete or noisy resource observations. In the exploratory run, TGA
decode took 218 µs versus 256 µs, and zero-copy PNM decode took about 42 ns
versus 37 ns.
