//! Focused regressions for the zencodec-native `zenbitmaps` API:
//! - BMP `BI_PNG` / `BI_JPEG` probe, output_info, decode, push/incremental, and inventory
//! - ICO single-image zencodec pair, entry selection, `IcoCollectionConfig` lazy `ReadAt`
//!   access, foreign handle rejection, `UnsupportedChildren`, and inventory
//! - PNM `AlphaPolicy::Discard`, `GrayPolicy::WeightedLuma`, MAXVAL, transfer, BGR/BGRA/BGRX,
//!   and `PnmVariant::Pfm` parity across direct, one-shot, and row APIs + zero-copy decode
//! - TGA 2.0 extension color default, incremental EOF contract, and TGA 2.0 encoder options
//! - QOI strict default, explicit permissive opt-in, contradictory policy rejection, and BGR/linear
//! - Farbfeld, BMP, and HDR adapter option parity across direct, one-shot, and row APIs
//! - Canonical packed byte-slice encode contract across all 7 formats

#![forbid(unsafe_code)]
#![allow(unused_imports)]
#![cfg(any(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
    feature = "ico",
))]

use enough::{Stop, StopReason, Unstoppable};
use zenpixels::{PixelFormat, PixelView};

#[allow(dead_code)]
fn bitmap_err(err: &zenbitmaps::At<zenbitmaps::CodecError>) -> Option<&zenbitmaps::BitmapError> {
    use zenbitmaps::zencodec::CodecErrorExt as _;
    err.find_cause::<zenbitmaps::BitmapError>()
}

#[cfg(feature = "pnm")]
#[allow(dead_code)]
fn encode_pnm(
    view: PixelView<'_>,
    cfg: &zenbitmaps::PnmEncoderConfig,
    _stop: impl Stop,
) -> Result<Vec<u8>, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::EncoderConfig as _;
    Ok(cfg.clone().encode(view)?.into_vec())
}

#[cfg(feature = "farbfeld")]
#[allow(dead_code)]
fn encode_farbfeld(
    view: PixelView<'_>,
    cfg: &zenbitmaps::FarbfeldEncoderConfig,
    _stop: impl Stop,
) -> Result<Vec<u8>, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::EncoderConfig as _;
    Ok(cfg.clone().encode(view)?.into_vec())
}

#[cfg(feature = "farbfeld")]
#[allow(dead_code)]
fn decode_farbfeld(
    data: &[u8],
    cfg: &zenbitmaps::FarbfeldDecoderConfig,
    _stop: impl Stop,
) -> Result<zenpixels::PixelBuf, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::DecoderConfig as _;
    Ok(cfg.clone().decode(data)?.into_buffer())
}

#[cfg(feature = "bmp")]
#[allow(dead_code)]
fn encode_bmp(
    view: PixelView<'_>,
    cfg: &zenbitmaps::BmpEncoderConfig,
    _stop: impl Stop,
) -> Result<Vec<u8>, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::EncoderConfig as _;
    Ok(cfg.clone().encode(view)?.into_vec())
}

#[cfg(feature = "bmp")]
#[allow(dead_code)]
fn decode_bmp(
    data: &[u8],
    cfg: &zenbitmaps::BmpDecoderConfig,
    _stop: impl Stop,
) -> Result<zenpixels::PixelBuf, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::DecoderConfig as _;
    Ok(cfg.clone().decode(data)?.into_buffer())
}

#[cfg(feature = "qoi")]
#[allow(dead_code)]
fn encode_qoi(
    view: PixelView<'_>,
    cfg: &zenbitmaps::QoiEncoderConfig,
    _stop: impl Stop,
) -> Result<Vec<u8>, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::EncoderConfig as _;
    Ok(cfg.clone().encode(view)?.into_vec())
}

#[cfg(feature = "qoi")]
#[allow(dead_code)]
fn decode_qoi(
    data: &[u8],
    cfg: &zenbitmaps::QoiDecoderConfig,
    _stop: impl Stop,
) -> Result<zenpixels::PixelBuf, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::DecoderConfig as _;
    Ok(cfg.clone().decode(data)?.into_buffer())
}

#[cfg(feature = "tga")]
#[allow(dead_code)]
fn encode_tga(
    view: PixelView<'_>,
    cfg: &zenbitmaps::TgaEncoderConfig,
    _stop: impl Stop,
) -> Result<Vec<u8>, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::EncoderConfig as _;
    Ok(cfg.clone().encode(view)?.into_vec())
}

#[cfg(feature = "tga")]
#[allow(dead_code)]
fn decode_tga(
    data: &[u8],
    cfg: &zenbitmaps::TgaDecoderConfig,
    _stop: impl Stop,
) -> Result<zenpixels::PixelBuf, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::DecoderConfig as _;
    Ok(cfg.clone().decode(data)?.into_buffer())
}

#[cfg(feature = "hdr")]
#[allow(dead_code)]
fn encode_hdr(
    view: PixelView<'_>,
    cfg: &zenbitmaps::HdrEncoderConfig,
    _stop: impl Stop,
) -> Result<Vec<u8>, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::EncoderConfig as _;
    Ok(cfg.clone().encode(view)?.into_vec())
}

#[cfg(feature = "hdr")]
#[allow(dead_code)]
fn decode_hdr(
    data: &[u8],
    cfg: &zenbitmaps::HdrDecoderConfig,
    _stop: impl Stop,
) -> Result<zenpixels::PixelBuf, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::DecoderConfig as _;
    Ok(cfg.clone().decode(data)?.into_buffer())
}

#[cfg(feature = "ico")]
#[allow(dead_code)]
fn encode_ico(
    view: PixelView<'_>,
    cfg: &zenbitmaps::IcoEncoderConfig,
    _stop: impl Stop,
) -> Result<Vec<u8>, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::EncoderConfig as _;
    Ok(cfg.clone().encode(view)?.into_vec())
}

#[cfg(feature = "ico")]
#[allow(dead_code)]
fn decode_ico(
    data: &[u8],
    cfg: &zenbitmaps::IcoDecoderConfig,
    _stop: impl Stop,
) -> Result<zenpixels::PixelBuf, zenbitmaps::At<zenbitmaps::CodecError>> {
    use zenbitmaps::DecoderConfig as _;
    Ok(cfg.clone().decode(data)?.into_buffer())
}

#[allow(dead_code)]
struct AlreadyStopped;
impl Stop for AlreadyStopped {
    fn check(&self) -> Result<(), StopReason> {
        Err(StopReason::Cancelled)
    }
}

#[allow(dead_code)]
fn assert_row_parity<E>(cfg: E, view: PixelView<'_>, expected: &[u8], label: &str)
where
    E: zencodec::encode::EncoderConfig + Clone,
    <E::Job as zencodec::encode::EncodeJob>::Enc: zencodec::encode::Encoder,
    <E::Job as zencodec::encode::EncodeJob>::RowEnc: zencodec::encode::RowEncoder,
{
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, RowEncoder};

    let one_shot = cfg
        .clone()
        .job()
        .encoder()
        .unwrap_or_else(|e| panic!("{label}: encoder() failed: {e}"))
        .encode(view.clone())
        .unwrap_or_else(|e| panic!("{label}: encode() failed: {e}"));
    assert_eq!(
        one_shot.data(),
        expected,
        "{label}: zencodec one-shot differs from direct helper"
    );

    let decl = EncodeDeclaration::new(view.width(), view.height(), view.format().clone());
    let mut row_enc = cfg
        .job()
        .row_encoder(&decl)
        .unwrap_or_else(|e| panic!("{label}: row_encoder() failed: {e}"));
    let mut streamed = Vec::new();
    let drain = |enc: &mut <E::Job as EncodeJob>::RowEnc, out: &mut Vec<u8>| {
        let pending = enc.pending_output();
        if !pending.is_empty() {
            out.extend_from_slice(pending);
            let n = pending.len();
            enc.consume_output(n);
        }
    };
    drain(&mut row_enc, &mut streamed);
    for y in 0..view.height() {
        let row_bytes = view.row(y);
        let row_view =
            PixelView::new(row_bytes, view.width(), 1, row_bytes.len(), view.format()).unwrap();
        row_enc
            .push_rows(row_view)
            .unwrap_or_else(|e| panic!("{label}: push_rows(row {y}) failed: {e}"));
        drain(&mut row_enc, &mut streamed);
    }
    let tail = row_enc
        .finish()
        .unwrap_or_else(|e| panic!("{label}: finish() failed: {e}"));
    streamed.extend_from_slice(tail.data());
    assert_eq!(
        streamed, expected,
        "{label}: zencodec RowEncoder differs from direct helper"
    );
}

// ══════════════════════════════════════════════════════════════════════
// Gap 1: BMP BI_PNG and BI_JPEG across probe, decode, streaming, inventory
// ══════════════════════════════════════════════════════════════════════

#[cfg(all(feature = "bmp", feature = "dib-png"))]
#[test]
fn bmp_bi_png_works_across_probe_decode_push_incremental_and_inventory() {
    use std::borrow::Cow;
    use zenbitmaps::{BmpDecoderConfig, bmp};
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
    use zencodec_io::{CollectSink, drive_from_slice};
    use zenpixels::ColorSpace;

    let file = include_bytes!("fixtures/variants/dib-png-padded-icc.bmp");
    let p3 = &include_bytes!("fixtures/bmp-v5-display-p3.bmp")[154..];

    let direct = decode_bmp(file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
    let probed_meta = bmp::probe(file).unwrap();
    assert_eq!((probed_meta.width, probed_meta.height), (16, 16));
    assert_eq!(&probed_meta.pixel_format, direct.format());

    let cfg = BmpDecoderConfig::new();
    let info = cfg.clone().job().probe(file).unwrap();
    assert_eq!((info.width, info.height), (16, 16));
    assert!(info.has_alpha);
    assert_eq!(info.source_color.icc_profile.as_deref(), Some(p3));

    let out_info = cfg.clone().job().output_info(file).unwrap();
    assert_eq!(&out_info.native_format, direct.format());

    let decoded = cfg
        .clone()
        .job()
        .decoder(Cow::Borrowed(file), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(decoded.pixel_format(), direct.format());
    assert_eq!(
        decoded.pixels().as_contiguous_bytes().unwrap(),
        direct.as_view().as_contiguous_bytes().unwrap()
    );
    let ColorSpace::Icc { profile, .. } = decoded.pixel_format().color() else {
        panic!("expected Display P3 ICC profile on BI_PNG decode");
    };
    assert_eq!(profile.as_ref(), p3);

    let mut push_sink = CollectSink::new();
    let pushed = cfg
        .clone()
        .job()
        .push_decoder(Cow::Borrowed(file), &mut push_sink, &[])
        .unwrap();
    assert_eq!(&pushed.native_format, direct.format());
    assert_eq!(
        push_sink.bytes(),
        direct.as_view().as_contiguous_bytes().unwrap()
    );

    for chunk in [17usize, 128, file.len()] {
        let mut inc = cfg.clone().job().dyn_incremental_decoder(&[]).unwrap();
        let mut inc_sink = CollectSink::new();
        let (inc_info, _) = drive_from_slice(&mut *inc, file, &mut inc_sink, None, chunk).unwrap();
        assert_eq!(&inc_info.native_format, direct.format());
        assert_eq!(
            inc_sink.bytes(),
            direct.as_view().as_contiguous_bytes().unwrap()
        );
        assert_eq!(
            inc.info().unwrap().source_color.icc_profile.as_deref(),
            Some(p3)
        );
    }

    // Limits enforcement on BI_PNG zencodec paths.
    let tight = zencodec::ResourceLimits::none().with_max_width(8);
    assert!(cfg.clone().job().with_limits(tight).probe(file).is_err());
    assert!(
        cfg.clone()
            .job()
            .with_limits(tight)
            .output_info(file)
            .is_err()
    );
    assert!(
        cfg.clone()
            .job()
            .with_limits(tight)
            .decoder(Cow::Borrowed(file), &[])
            .and_then(|d| d.decode())
            .is_err()
    );

    #[cfg(feature = "inventory")]
    {
        use zencodec::inventory::{Disposition, MetadataKind};
        let inv = cfg.clone().job().inventory(file).unwrap();
        inv.validate().unwrap();
        assert!(
            inv.parts()
                .iter()
                .any(|p| p.disposition() == Disposition::ImageData)
        );
        assert!(
            inv.parts()
                .iter()
                .any(|p| p.disposition() == Disposition::Metadata(MetadataKind::Icc))
        );
        zencodec_testkit::check_inventory(cfg, file).unwrap();
    }
}

#[cfg(all(feature = "bmp", feature = "dib-jpeg"))]
#[test]
fn bmp_bi_jpeg_works_across_probe_decode_push_incremental_and_inventory() {
    use std::borrow::Cow;
    use zenbitmaps::{BmpDecoderConfig, bmp, dib};
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
    use zencodec_io::{CollectSink, drive_from_slice};

    let gray_jpg = include_bytes!("fixtures/variants/dib-gray-progressive.jpg");
    let gray_bmp = dib::wrap_bmp(dib::Compression::Jpeg, gray_jpg, None, None).unwrap();
    let p3_jpg = include_bytes!("fixtures/dib-pillow-display-p3.jpg");
    let p3_bmp = dib::wrap_bmp(dib::Compression::Jpeg, p3_jpg, None, None).unwrap();
    let p3_icc = &include_bytes!("fixtures/bmp-v5-display-p3.bmp")[154..];

    let xyb_jpg = zenjpeg::encoder::EncoderConfig::xyb(90, zenjpeg::encoder::XybSubsampling::Full)
        .encode_bytes(
            &[96, 136, 184].repeat(64),
            8,
            8,
            zenjpeg::encoder::PixelLayout::Rgb8Srgb,
        )
        .unwrap();
    let xyb_bmp = dib::wrap_bmp(dib::Compression::Jpeg, &xyb_jpg, None, None).unwrap();

    for (name, file, expected_icc) in [
        ("gray-progressive", gray_bmp.as_slice(), None),
        ("display-p3", p3_bmp.as_slice(), Some(p3_icc)),
        ("xyb-srgb", xyb_bmp.as_slice(), None),
    ] {
        let direct = decode_bmp(file, &BmpDecoderConfig::new(), Unstoppable).unwrap();
        let meta = bmp::probe(file).unwrap();
        assert_eq!(
            (meta.width, meta.height),
            (direct.width(), direct.height()),
            "{name}"
        );
        assert_eq!(&meta.pixel_format, direct.format(), "{name}");

        let cfg = BmpDecoderConfig::new();
        let info = cfg.clone().job().probe(file).unwrap();
        assert_eq!(
            (info.width, info.height),
            (direct.width(), direct.height()),
            "{name}"
        );
        assert_eq!(
            info.source_color.icc_profile.as_deref(),
            expected_icc,
            "{name}"
        );

        let out_info = cfg.clone().job().output_info(file).unwrap();
        assert_eq!(&out_info.native_format, direct.format(), "{name}");

        let decoded = cfg
            .clone()
            .job()
            .decoder(Cow::Borrowed(file), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(decoded.pixel_format(), direct.format(), "{name}");
        assert_eq!(
            decoded.pixels().as_contiguous_bytes().unwrap(),
            direct.as_view().as_contiguous_bytes().unwrap(),
            "{name}"
        );

        let mut push_sink = CollectSink::new();
        let pushed = cfg
            .clone()
            .job()
            .push_decoder(Cow::Borrowed(file), &mut push_sink, &[])
            .unwrap();
        assert_eq!(&pushed.native_format, direct.format(), "{name}");
        assert_eq!(
            push_sink.bytes(),
            direct.as_view().as_contiguous_bytes().unwrap(),
            "{name}"
        );

        let mut inc = cfg.clone().job().dyn_incremental_decoder(&[]).unwrap();
        let mut inc_sink = CollectSink::new();
        let (inc_info, _) = drive_from_slice(&mut *inc, file, &mut inc_sink, None, 23).unwrap();
        assert_eq!(&inc_info.native_format, direct.format(), "{name}");
        assert_eq!(
            inc_sink.bytes(),
            direct.as_view().as_contiguous_bytes().unwrap(),
            "{name}"
        );

        #[cfg(feature = "inventory")]
        {
            let inv = cfg.clone().job().inventory(file).unwrap();
            inv.validate().unwrap();
            zencodec_testkit::check_inventory(cfg, file).unwrap();
        }
    }
}

// ══════════════════════════════════════════════════════════════════════
// Gap 2: ICO zencodec pair, selection, collection (lazy ReadAt), inventory
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "ico")]
#[test]
fn ico_single_image_zencodec_pair_selection_and_inventory() {
    use std::borrow::Cow;
    use zenbitmaps::{
        IcoDecoderConfig, IcoEncoderConfig, IcoEntryFormat, IcoEntrySelection, ImageFormat, decode,
        detect_format, ico,
    };
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
    use zencodec_io::{CollectSink, drive_from_slice};

    let rgba_small = [
        17u8, 85, 201, 255, 75, 40, 200, 0, 0, 25, 40, 128, 255, 20, 40, 255,
    ];
    let view_small = PixelView::from_bytes(&rgba_small, 2, 2, PixelFormat::RGBA8_SRGB).unwrap();

    // Direct, one-shot, and row encoder parity for both PNG and Bitmap entry formats.
    for entry_fmt in [IcoEntryFormat::Png, IcoEntryFormat::Bitmap] {
        let cfg = IcoEncoderConfig::new().with_entry_format(entry_fmt);
        let direct = encode_ico(view_small.clone(), &cfg, Unstoppable).unwrap();
        assert_eq!(detect_format(&direct), Some(ImageFormat::Ico));
        assert_row_parity(
            cfg.clone(),
            view_small.clone(),
            &direct,
            &format!("ico {entry_fmt:?}"),
        );

        let decoded_auto = decode(&direct, None).unwrap();
        let decoded_ico = decode_ico(&direct, &IcoDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(
            decoded_auto.as_view().as_contiguous_bytes().unwrap(),
            rgba_small
        );
        assert_eq!(
            decoded_ico.as_view().as_contiguous_bytes().unwrap(),
            rgba_small
        );
    }

    // Multi-entry ICO with 4x1 PNG (entry 0) and 16x16 Display P3 PNG (entry 1).
    let p3_png = include_bytes!("fixtures/dib-pillow-display-p3.png");
    let p3_pixels = zenpng::decode(p3_png, &zenpng::PngDecodeConfig::strict(), &Unstoppable)
        .unwrap()
        .pixels;
    let tiny = PixelView::from_bytes(&rgba_small, 4, 1, PixelFormat::RGBA8_SRGB).unwrap();
    let multi = ico::encode(
        &[tiny, p3_pixels.as_view()],
        zencodec::SharedPulse::default(),
    )
    .unwrap();

    for (selection, exp_w, exp_h, exp_bytes) in [
        (
            IcoEntrySelection::Largest,
            16u32,
            16u32,
            p3_pixels.as_view().as_contiguous_bytes().unwrap(),
        ),
        (
            IcoEntrySelection::Index(0),
            4u32,
            1u32,
            rgba_small.as_slice(),
        ),
        (
            IcoEntrySelection::Index(1),
            16u32,
            16u32,
            p3_pixels.as_view().as_contiguous_bytes().unwrap(),
        ),
        (
            IcoEntrySelection::BestFit {
                width: 4,
                height: 1,
            },
            4u32,
            1u32,
            rgba_small.as_slice(),
        ),
        (
            IcoEntrySelection::BestFit {
                width: 16,
                height: 16,
            },
            16u32,
            16u32,
            p3_pixels.as_view().as_contiguous_bytes().unwrap(),
        ),
    ] {
        let cfg = IcoDecoderConfig::new().with_selection(selection);
        let direct = decode_ico(&multi, &cfg, Unstoppable).unwrap();
        assert_eq!((direct.width(), direct.height()), (exp_w, exp_h));
        assert_eq!(direct.as_view().as_contiguous_bytes().unwrap(), exp_bytes);

        let probed = cfg.clone().job().probe(&multi).unwrap();
        assert_eq!((probed.width, probed.height), (exp_w, exp_h));

        let out_info = cfg.clone().job().output_info(&multi).unwrap();
        assert_eq!(&out_info.native_format, direct.format());

        let one = cfg
            .clone()
            .job()
            .decoder(Cow::Borrowed(&multi), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(one.pixel_format(), direct.format());
        assert_eq!(one.pixels().as_contiguous_bytes().unwrap(), exp_bytes);

        let mut push_sink = CollectSink::new();
        let pushed = cfg
            .clone()
            .job()
            .push_decoder(Cow::Borrowed(&multi), &mut push_sink, &[])
            .unwrap();
        assert_eq!(&pushed.native_format, direct.format());
        assert_eq!(push_sink.bytes(), exp_bytes);

        let mut inc = cfg.clone().job().dyn_incremental_decoder(&[]).unwrap();
        let mut inc_sink = CollectSink::new();
        let (inc_info, _) = drive_from_slice(&mut *inc, &multi, &mut inc_sink, None, 19).unwrap();
        assert_eq!(&inc_info.native_format, direct.format());
        assert_eq!(inc_sink.bytes(), exp_bytes);
    }

    // Classic DIB + RLE8 + RGB10A2 ICO fixtures across probe/decode/incremental/inventory.
    for fixture in [
        &include_bytes!("fixtures/ico-pillow-bitmap.ico")[..],
        &include_bytes!("fixtures/variants/ico-rle8-and-mask.ico")[..],
        &include_bytes!("fixtures/variants/ico-rgb10a2.ico")[..],
    ] {
        let cfg = IcoDecoderConfig::new();
        let direct = decode_ico(fixture, &cfg, Unstoppable).unwrap();
        let mut inc = cfg.clone().job().dyn_incremental_decoder(&[]).unwrap();
        let mut sink = CollectSink::new();
        let (info, _) = drive_from_slice(&mut *inc, fixture, &mut sink, None, 13).unwrap();
        assert_eq!(&info.native_format, direct.format());
        assert_eq!(
            sink.bytes(),
            direct.as_view().as_contiguous_bytes().unwrap()
        );

        #[cfg(feature = "inventory")]
        {
            assert!(IcoDecoderConfig::capabilities().inventory());
            let inv = cfg.clone().job().inventory(fixture).unwrap();
            inv.validate().unwrap();
            zencodec_testkit::check_inventory(cfg, fixture).unwrap();
        }
    }
}

#[cfg(feature = "ico")]
#[test]
fn ico_collection_lazy_read_at_describe_decode_and_foreign_handle_rejection() {
    use std::cell::RefCell;
    use std::rc::Rc;
    use zenbitmaps::{IcoCollectionConfig, ico};
    use zencodec::collection::{Composition, ImageRequest, OpenRequest, SelectionError};
    use zencodec::operation::PolicySet;
    use zencodec::source::{ReadAt, ReadAtShim, SliceReadAt, SourceError};
    use zencodec::{CodecSet, ImageFormat, SharedPulse};

    struct CountingReadAt<'a> {
        inner: SliceReadAt<'a>,
        reads: Rc<RefCell<Vec<(u64, usize)>>>,
    }

    impl<'a> CountingReadAt<'a> {
        fn new(data: &'a [u8], reads: Rc<RefCell<Vec<(u64, usize)>>>) -> ReadAtShim<Self> {
            ReadAtShim(Self {
                inner: SliceReadAt::new(data),
                reads,
            })
        }
    }

    impl ReadAt for CountingReadAt<'_> {
        type Error = SourceError;
        fn len(&mut self) -> Result<u64, SourceError> {
            self.inner.len()
        }
        fn read_exact_at(&mut self, offset: u64, out: &mut [u8]) -> Result<(), SourceError> {
            self.inner.read_exact_at(offset, out)?;
            self.reads.borrow_mut().push((offset, out.len()));
            Ok(())
        }
        fn read_at(&mut self, offset: u64, out: &mut [u8]) -> Result<usize, SourceError> {
            let n = self.inner.read_at(offset, out)?;
            self.reads.borrow_mut().push((offset, n));
            Ok(n)
        }
    }

    let rgba_small = [
        17u8, 85, 201, 255, 75, 40, 200, 0, 0, 25, 40, 128, 255, 20, 40, 255,
    ];
    let p3_png = include_bytes!("fixtures/dib-pillow-display-p3.png");
    let p3_pixels = zenpng::decode(p3_png, &zenpng::PngDecodeConfig::strict(), &Unstoppable)
        .unwrap()
        .pixels;
    let tiny = PixelView::from_bytes(&rgba_small, 4, 1, PixelFormat::RGBA8_SRGB).unwrap();
    let multi = ico::encode(&[tiny, p3_pixels.as_view()], SharedPulse::default()).unwrap();
    let dir_end = 6u64 + 2 * 16;

    let set = CodecSet::new().with_collection(IcoCollectionConfig::new());

    let reads = Rc::new(RefCell::new(Vec::new()));
    let mut source = CountingReadAt::new(&multi, reads.clone());
    let mut col = set
        .open_collection(
            ImageFormat::Ico,
            &mut source,
            OpenRequest::new(Composition::Composited, 16),
            PolicySet::default(),
            SharedPulse::default(),
        )
        .unwrap();

    // Opening must only touch header + directory (lazy — no entry payloads read).
    assert!(
        reads
            .borrow()
            .iter()
            .all(|&(off, len)| off + len as u64 <= dir_end),
        "open_collection touched entry payloads: {:?}",
        reads.borrow()
    );

    // Discover all images via cursor.
    let mut cursor = col.images().unwrap();
    let mut ids = Vec::new();
    while let Some(id) = col.next(&mut cursor).unwrap() {
        ids.push(id);
    }
    assert_eq!(ids.len(), 2);

    // Describe both entries and check exact dimensions without decoding pixels.
    let d0 = col.describe(&ids[0]).unwrap();
    assert_eq!(d0.stored_size, (4, 1));
    let d1 = col.describe(&ids[1]).unwrap();
    assert_eq!(d1.stored_size, (16, 16));

    // Children must report UnsupportedChildren (walk the error source chain).
    let child_err = col.children(&ids[0]).err().expect("children must fail");
    let mut cur: Option<&dyn std::error::Error> = Some(child_err.error());
    let mut found_unsupported_children = false;
    while let Some(err) = cur {
        if err.downcast_ref::<SelectionError>() == Some(&SelectionError::UnsupportedChildren) {
            found_unsupported_children = true;
            break;
        }
        cur = err.source();
    }
    assert!(
        found_unsupported_children,
        "expected UnsupportedChildren in source chain, got {child_err:?}"
    );

    // Decode entry 1 and match pixel-for-pixel (including Display P3 ICC profile).
    let decoded = col
        .decode(&ids[1], &ImageRequest::new())
        .unwrap()
        .into_output();
    decoded
        .with_pixels(|view| {
            assert_eq!(view.format(), p3_pixels.format());
            assert_eq!(
                view.as_contiguous_bytes().unwrap(),
                p3_pixels.as_view().as_contiguous_bytes().unwrap()
            );
        })
        .unwrap();

    // Foreign ImageId & Cursor from a second collection instance must be rejected.
    let mut source2 = CountingReadAt::new(&multi, Rc::new(RefCell::new(Vec::new())));
    let mut col2 = set
        .open_collection(
            ImageFormat::Ico,
            &mut source2,
            OpenRequest::new(Composition::Composited, 16),
            PolicySet::default(),
            SharedPulse::default(),
        )
        .unwrap();
    let mut foreign_cursor = col2.images().unwrap();
    let foreign_id = col2.next(&mut foreign_cursor).unwrap().unwrap();
    assert!(col.describe(&foreign_id).is_err());
    assert!(col.decode(&foreign_id, &ImageRequest::new()).is_err());
    assert!(col.next(&mut foreign_cursor).is_err());

    // Limits enforcement via CodecSet::with_limits.
    let limited_set = CodecSet::new()
        .with_collection(IcoCollectionConfig::new())
        .with_limits(zencodec::ResourceLimits::none().with_max_width(8));
    let mut source3 = CountingReadAt::new(&multi, Rc::new(RefCell::new(Vec::new())));
    let mut limited = limited_set
        .open_collection(
            ImageFormat::Ico,
            &mut source3,
            OpenRequest::new(Composition::Composited, 16),
            PolicySet::default(),
            SharedPulse::default(),
        )
        .unwrap();
    let mut lcur = limited.images().unwrap();
    let lid0 = limited.next(&mut lcur).unwrap().unwrap();
    let lid1 = limited.next(&mut lcur).unwrap().unwrap();
    assert!(limited.decode(&lid0, &ImageRequest::new()).is_ok());
    assert!(limited.decode(&lid1, &ImageRequest::new()).is_err());
}

// ══════════════════════════════════════════════════════════════════════
// Gap 3: PNM options, BGR/BGRA/BGRX, PFM variant, and zero-copy decode
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "pnm")]
#[test]
fn pnm_options_and_layouts_agree_across_direct_one_shot_and_rows() {
    use core::num::NonZeroU16;
    use zenbitmaps::{
        PfmByteOrder, PfmOptions, PfmScaleConvention, PnmAlphaPolicy, PnmDecoderConfig,
        PnmEncoderConfig, PnmGrayPolicy, PnmIntegerOptions, PnmSamplePolicy, PnmTransfer,
        PnmVariant,
    };
    use zenpixels::Transfer;

    let rgba = [
        255u8, 0, 0, 13, 0, 255, 0, 200, 0, 0, 255, 50, 128, 64, 32, 0,
    ];
    let bgra = [
        0u8, 0, 255, 13, 0, 255, 0, 200, 255, 0, 0, 50, 32, 64, 128, 0,
    ];
    let bgr = [0u8, 0, 255, 0, 255, 0, 255, 0, 0, 32, 64, 128];
    let bgrx = [
        0u8, 0, 255, 99, 0, 255, 0, 77, 255, 0, 0, 55, 32, 64, 128, 11,
    ];
    let gray = [10u8, 80, 160, 240];

    let rgba_view = PixelView::from_bytes(&rgba, 2, 2, PixelFormat::RGBA8_SRGB).unwrap();
    let bgra_view = PixelView::from_bytes(&bgra, 2, 2, PixelFormat::BGRA8_SRGB).unwrap();
    let bgr_view = PixelView::from_bytes(&bgr, 2, 2, PixelFormat::BGR8_SRGB).unwrap();
    let bgrx_view = PixelView::from_bytes(&bgrx, 2, 2, PixelFormat::BGRX8_SRGB).unwrap();
    let gray_view = PixelView::from_bytes(&gray, 2, 2, PixelFormat::GRAY8_SRGB).unwrap();

    // Alpha discard -> P6 (RGBA8 & BGRA8)
    let discard_ppm = PnmEncoderConfig::new()
        .with_variant(PnmVariant::BinaryPpm)
        .with_integer_options(PnmIntegerOptions::new().with_alpha_policy(PnmAlphaPolicy::Discard));
    for (label, view) in [
        ("pnm discard rgba", &rgba_view),
        ("pnm discard bgra", &bgra_view),
    ] {
        let direct = encode_pnm(view.clone(), &discard_ppm, Unstoppable).unwrap();
        assert_row_parity(discard_ppm.clone(), view.clone(), &direct, label);
    }

    // WeightedLuma + AlphaDiscard -> P5 (RGBA8, BGRA8, BGR8, BGRX8)
    let luma_discard = PnmEncoderConfig::new()
        .with_variant(PnmVariant::BinaryPgm)
        .with_integer_options(
            PnmIntegerOptions::new()
                .with_gray_policy(PnmGrayPolicy::WeightedLuma)
                .with_alpha_policy(PnmAlphaPolicy::Discard),
        );
    for (label, view) in [
        ("pnm luma rgba", &rgba_view),
        ("pnm luma bgra", &bgra_view),
        ("pnm luma bgr", &bgr_view),
        ("pnm luma bgrx", &bgrx_view),
    ] {
        let direct = encode_pnm(view.clone(), &luma_discard, Unstoppable).unwrap();
        assert_row_parity(luma_discard.clone(), view.clone(), &direct, label);
    }

    // BGR8/BGRX8/Gray8 -> P6 without needing lossy alpha discard
    let p6 = PnmEncoderConfig::new().with_variant(PnmVariant::BinaryPpm);
    for (label, view) in [
        ("pnm p6 bgr", &bgr_view),
        ("pnm p6 bgrx", &bgrx_view),
        ("pnm p6 gray", &gray_view),
    ] {
        let direct = encode_pnm(view.clone(), &p6, Unstoppable).unwrap();
        assert_row_parity(p6.clone(), view.clone(), &direct, label);
    }

    // Custom MAXVAL + BT.709 transfer + PnmSamplePolicy::Round
    let bt709_fmt = PixelFormat::GRAY8_SRGB
        .with_transfer(Transfer::Bt709)
        .unwrap();
    let bt709_view = PixelView::from_bytes(&gray, 2, 2, bt709_fmt).unwrap();
    let scaled_cfg = PnmEncoderConfig::new()
        .with_variant(PnmVariant::BinaryPgm)
        .with_integer_options(
            PnmIntegerOptions::new()
                .with_maxval(NonZeroU16::new(15).unwrap())
                .with_sample_policy(PnmSamplePolicy::Round)
                .with_transfer(PnmTransfer::Bt709),
        );
    let direct_scaled = encode_pnm(bt709_view.clone(), &scaled_cfg, Unstoppable).unwrap();
    assert_row_parity(scaled_cfg, bt709_view, &direct_scaled, "pnm maxval15 bt709");

    // PnmVariant::Pfm explicitly selects float output and rejects integer views.
    let pfm_cfg = PnmEncoderConfig::new()
        .with_variant(PnmVariant::Pfm)
        .with_pfm_options(
            PfmOptions::new()
                .with_byte_order(PfmByteOrder::BigEndian)
                .with_scale_convention(PfmScaleConvention::Netpbm)
                .try_with_scale(2.0)
                .unwrap(),
        );
    let floats: Vec<u8> = [0.25f32, 0.5, 0.75, 1.0]
        .iter()
        .flat_map(|v| v.to_ne_bytes())
        .collect();
    let float_view = PixelView::from_bytes(&floats, 2, 2, PixelFormat::GRAYF32_LINEAR).unwrap();
    let direct_pfm = encode_pnm(float_view.clone(), &pfm_cfg, Unstoppable).unwrap();
    assert_row_parity(pfm_cfg.clone(), float_view, &direct_pfm, "pnm variant pfm");
    assert!(encode_pnm(gray_view.clone(), &pfm_cfg, Unstoppable).is_err());

    // Zero-copy pnm::decode_borrowed returns PixelCow::Borrowed pointing inside the input slice.
    let p6_bytes = PnmEncoderConfig::new()
        .encode_rgb8_srgb(&[1, 2, 3, 4, 5, 6], 2, 1, None)
        .unwrap();
    let cow = zenbitmaps::pnm::decode_borrowed(&p6_bytes, &PnmDecoderConfig::new(), None).unwrap();
    assert!(cow.is_borrowed(), "binary P6 maxval=255 must be zero-copy");
    let ptr = cow.as_view().row(0).as_ptr() as usize;
    let base = p6_bytes.as_ptr() as usize;
    assert!(
        ptr >= base && ptr + 6 <= base + p6_bytes.len(),
        "borrowed slice must point inside input buffer"
    );
}

// ══════════════════════════════════════════════════════════════════════
// Gap 4: TGA 2.0 extension default, EOF streaming contract, encoder options
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "tga")]
#[test]
fn tga_extension_default_eof_contract_and_encoder_options() {
    use std::borrow::Cow;
    use zenbitmaps::{TgaCompression, TgaDecoderConfig, TgaEncoderConfig, TgaOrigin, decode, tga};
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig, StreamingDecode};
    use zencodec_io::{CollectSink, drive_from_slice};
    use zenpixels::AlphaMode;

    // tga-associated.tga carries premultiplied alpha + gamma in its TGA 2.0 extension.
    let assoc = include_bytes!("fixtures/variants/tga-associated.tga");
    let d_auto = decode(assoc, None).unwrap();
    let d_direct = decode_tga(assoc, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(d_auto.format().alpha(), AlphaMode::Premultiplied);
    assert_eq!(d_direct.format().alpha(), AlphaMode::Premultiplied);
    assert_eq!(d_auto.format(), d_direct.format());

    // Default TgaDecoderConfig::new() has extension_color = true across all zencodec paths.
    let default_cfg = TgaDecoderConfig::new();
    assert!(default_cfg.extension_color());
    assert_eq!(
        default_cfg
            .clone()
            .job()
            .output_info(assoc)
            .unwrap()
            .native_format,
        *d_direct.format()
    );
    let one = default_cfg
        .clone()
        .job()
        .decoder(Cow::Borrowed(assoc), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(one.pixel_format(), d_direct.format());

    let mut pull = default_cfg
        .clone()
        .job()
        .streaming_decoder(Cow::Borrowed(assoc), &[])
        .unwrap();
    let (_, row) = pull.next_batch().unwrap().unwrap();
    assert_eq!(row.format(), d_direct.format());

    let mut push_sink = CollectSink::new();
    let pushed = default_cfg
        .clone()
        .job()
        .push_decoder(Cow::Borrowed(assoc), &mut push_sink, &[])
        .unwrap();
    assert_eq!(&pushed.native_format, d_direct.format());

    for chunk in [7usize, assoc.len(), assoc.len() * 2] {
        let mut inc = default_cfg
            .clone()
            .job()
            .dyn_incremental_decoder(&[])
            .unwrap();
        let mut sink = CollectSink::new();
        let (info, _) = drive_from_slice(&mut *inc, assoc, &mut sink, None, chunk).unwrap();
        assert_eq!(inc.streams_before_eof(), Some(false));
        assert_eq!(&info.native_format, d_direct.format());
        assert_eq!(sink.bytes(), d_direct.row(0));
    }

    // Opting out of extension_color restores TGA 1.0 interpretation and pre-EOF streaming.
    let no_ext = TgaDecoderConfig::new().with_extension_color(false);
    let d_v1 = decode_tga(assoc, &no_ext, Unstoppable).unwrap();
    assert_eq!(d_v1.format().alpha(), AlphaMode::Straight);

    // Top-down uncompressed TGA: streams_before_eof is false by default, true when opted out.
    let top_down_cfg = TgaEncoderConfig::new().with_origin(TgaOrigin::TopLeft);
    let td_bytes = top_down_cfg
        .encode_rgb8_srgb(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12], 2, 2, None)
        .unwrap();
    for (cfg, expect_streams) in [(TgaDecoderConfig::new(), false), (no_ext, true)] {
        for chunk in [5usize, td_bytes.len() * 2] {
            let mut inc = cfg.clone().job().dyn_incremental_decoder(&[]).unwrap();
            let mut sink = CollectSink::new();
            drive_from_slice(&mut *inc, &td_bytes, &mut sink, None, chunk).unwrap();
            assert_eq!(inc.streams_before_eof(), Some(expect_streams));
        }
    }

    // TGA 2.0 encoder options agree across direct, one-shot, and row encoder.
    let gamma_fmt = PixelFormat::new(
        zenpixels::SampleLayout::RGBA8,
        zenpixels::ColorSpace::rgb(
            zenpixels::Primaries::Unknown,
            zenpixels::Transfer::Gamma(zenpixels::Gamma::new(2.2).unwrap()),
            zenpixels::SignalRange::Full,
            AlphaMode::Premultiplied,
            None,
        ),
    )
    .unwrap();
    let premul_px = [12u8, 30, 80, 128, 0, 0, 0, 0, 9, 10, 11, 255, 4, 8, 12, 64];
    let premul_view = PixelView::from_bytes(&premul_px, 2, 2, gamma_fmt).unwrap();
    // TGA 1.0 default rejects premultiplied alpha.
    assert!(encode_tga(premul_view.clone(), &TgaEncoderConfig::new(), Unstoppable).is_err());
    // TGA 2.0 config accepts premultiplied alpha + gamma + aspect + author + RLE + origin.
    let v2_cfg = TgaEncoderConfig::new()
        .with_compression(TgaCompression::RunLength)
        .with_origin(TgaOrigin::TopRight)
        .with_extension(true)
        .with_gamma(22, 10)
        .with_pixel_aspect_ratio(4, 3)
        .with_author("Zen Test");
    let direct_v2 = encode_tga(premul_view.clone(), &v2_cfg, Unstoppable).unwrap();
    assert_row_parity(v2_cfg, premul_view, &direct_v2, "tga v2 options");
    let ext = tga::inspect_extension(&direct_v2).unwrap().unwrap();
    assert_eq!(ext.gamma(), Some((22, 10)));
    assert_eq!(ext.pixel_aspect_ratio(), Some((4, 3)));
    assert_eq!(ext.author(), b"Zen Test");
    assert_eq!(ext.attributes_type(), 4);
    let roundtrip = decode_tga(&direct_v2, &TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(roundtrip.format().alpha(), AlphaMode::Premultiplied);
    assert_eq!(
        roundtrip.as_view().as_contiguous_bytes().unwrap(),
        premul_px
    );
}

// ══════════════════════════════════════════════════════════════════════
// Gap 5: QOI strict default, permissive opt-in, contradictory policy, BGR/linear
// ══════════════════════════════════════════════════════════════════════

#[cfg(feature = "qoi")]
#[test]
fn qoi_strict_default_permissive_opt_in_and_bgr_linear_parity() {
    use std::borrow::Cow;
    use zenbitmaps::{QoiDecoderConfig, QoiEncoderConfig, decode};
    use zencodec::decode::{Decode, DecodeJob, DecodePolicy, DecoderConfig, StreamingDecode};
    use zencodec_io::{CollectSink, drive_from_slice};
    use zenpixels::Transfer;

    let valid = b"qoif\0\0\0\x01\0\0\0\x01\x03\0\xfe\x12\x34\x56\0\0\0\0\0\0\0\x01";
    let missing_marker = &valid[..valid.len() - 8];
    let partial_marker = &valid[..valid.len() - 1];
    let mut trailing = valid.to_vec();
    trailing.push(0x99);

    // All three non-strict inputs are rejected by default across every decode path.
    for bad in [missing_marker, partial_marker, trailing.as_slice()] {
        assert!(decode(bad, None).is_err());
        assert!(decode_qoi(bad, &QoiDecoderConfig::new(), Unstoppable).is_err());
        let job = || QoiDecoderConfig::new().job();
        assert!(
            job()
                .decoder(Cow::Borrowed(bad), &[])
                .unwrap()
                .decode()
                .is_err()
        );
        assert!(
            job()
                .streaming_decoder(Cow::Borrowed(bad), &[])
                .unwrap()
                .next_batch()
                .is_err()
        );
        let mut push_sink = CollectSink::new();
        assert!(
            job()
                .push_decoder(Cow::Borrowed(bad), &mut push_sink, &[])
                .is_err()
        );
        let mut inc = job().dyn_incremental_decoder(&[]).unwrap();
        assert!(drive_from_slice(&mut *inc, bad, &mut CollectSink::new(), None, 3).is_err());

        // Accepted when opting out via config or permissive strict(false) DecodePolicy.
        let perm_cfg = QoiDecoderConfig::new().with_strict(false);
        assert_eq!(
            decode_qoi(bad, &perm_cfg, Unstoppable)
                .unwrap()
                .as_view()
                .row(0),
            &[0x12, 0x34, 0x56]
        );
        for policy in [
            DecodePolicy::none().with_strict(false),
            DecodePolicy::none()
                .with_strict(false)
                .with_allow_truncated(false),
        ] {
            let job = QoiDecoderConfig::new()
                .job()
                .try_with_policy(policy)
                .unwrap();
            let decoded = job
                .decoder(Cow::Borrowed(bad), &[])
                .unwrap()
                .decode()
                .unwrap();
            assert_eq!(decoded.pixels().row(0), &[0x12, 0x34, 0x56]);
        }

        // Strict streaming pull decode latches failure and never returns clean Ok(None) afterward.
        let mut pull = QoiDecoderConfig::new()
            .job()
            .streaming_decoder(Cow::Borrowed(bad), &[])
            .unwrap();
        assert!(pull.next_batch().is_err());
        assert!(
            pull.next_batch().is_err(),
            "QoiStreamingDecoder must remain failed after a trailer error"
        );
    }

    // Truncated-raster recovery is unsupported by QOI and must be rejected explicitly.
    for bad_policy in [
        DecodePolicy::none().with_allow_truncated(true),
        DecodePolicy::none()
            .with_strict(true)
            .with_allow_truncated(true),
        DecodePolicy::none()
            .with_strict(false)
            .with_allow_truncated(true),
    ] {
        assert_eq!(
            QoiDecoderConfig::new()
                .job()
                .try_with_policy(bad_policy)
                .err(),
            Some(zencodec::UnsupportedOperation::DecodePolicy)
        );
    }

    // BGR8, BGRX8, Linear BGR8, and Linear BGRX8 agree across direct, one-shot, and RowEncoder.
    let bgr = [30u8, 20, 10, 60, 50, 40, 90, 80, 70, 120, 110, 100];
    let bgrx = [
        30u8, 20, 10, 0x42, 60, 50, 40, 17, 90, 80, 70, 99, 120, 110, 100, 0x00,
    ];
    let linear_bgr = PixelFormat::BGR8_SRGB
        .with_transfer(Transfer::Linear)
        .unwrap();
    let linear_bgrx = PixelFormat::new(
        zenpixels::SampleLayout::BGRX8,
        zenpixels::ColorSpace::rgb(
            zenpixels::Primaries::Bt709,
            Transfer::Linear,
            zenpixels::SignalRange::Full,
            zenpixels::AlphaMode::Undefined,
            None,
        ),
    )
    .unwrap();
    for (label, data, fmt, expect_linear) in [
        (
            "qoi bgr8 srgb",
            bgr.as_slice(),
            PixelFormat::BGR8_SRGB,
            false,
        ),
        (
            "qoi bgrx8 srgb",
            bgrx.as_slice(),
            PixelFormat::BGRX8_SRGB,
            false,
        ),
        ("qoi bgr8 linear", bgr.as_slice(), linear_bgr, true),
        ("qoi bgrx8 linear", bgrx.as_slice(), linear_bgrx, true),
    ] {
        let view = PixelView::from_bytes(data, 2, 2, fmt).unwrap();
        let cfg = QoiEncoderConfig::new();
        let direct = encode_qoi(view.clone(), &cfg, Unstoppable).unwrap();
        assert_eq!(
            direct[13],
            u8::from(expect_linear),
            "{label}: colorspace flag"
        );
        assert_row_parity(cfg, view, &direct, label);
        let decoded = decode_qoi(&direct, &QoiDecoderConfig::new(), Unstoppable).unwrap();
        assert_eq!(
            decoded.format().transfer(),
            Some(if expect_linear {
                Transfer::Linear
            } else {
                Transfer::Srgb
            }),
            "{label}: decoded transfer"
        );
        // Verify R/B channel swap and ignored nonzero padding byte.
        let bpp = decoded.format().layout().bytes_per_pixel();
        assert_eq!(&decoded.row(0)[..3], &[10, 20, 30], "{label}: pixel 0 RGB");
        if bpp == 4 {
            assert_eq!(decoded.row(0)[3], 255, "{label}: BGRX alpha must be opaque");
        }
    }
}

// ══════════════════════════════════════════════════════════════════════
// Gap 6: Farbfeld, BMP, HDR adapter option & format parity
// ══════════════════════════════════════════════════════════════════════

#[cfg(all(feature = "farbfeld", feature = "bmp", feature = "hdr"))]
#[test]
fn farbfeld_bmp_and_hdr_adapter_options_agree_across_all_paths() {
    use zenbitmaps::{
        BmpEncoderConfig, BmpGrayEncoding, FarbfeldEncoderConfig, HdrCompression, HdrEncoderConfig,
        HdrSamplePolicy,
    };
    use zenpixels::Transfer;

    // Farbfeld BGR8 / BGRA8 / BGRX8
    let bgr = [30u8, 20, 10, 60, 50, 40, 90, 80, 70, 120, 110, 100];
    let bgra = [
        30u8, 20, 10, 0, 60, 50, 40, 128, 90, 80, 70, 255, 120, 110, 100, 42,
    ];
    let bgrx = [
        30u8, 20, 10, 7, 60, 50, 40, 99, 90, 80, 70, 0, 120, 110, 100, 123,
    ];
    for (label, data, fmt) in [
        ("ff bgr8", bgr.as_slice(), PixelFormat::BGR8_SRGB),
        ("ff bgra8", bgra.as_slice(), PixelFormat::BGRA8_SRGB),
        ("ff bgrx8", bgrx.as_slice(), PixelFormat::BGRX8_SRGB),
    ] {
        let view = PixelView::from_bytes(data, 2, 2, fmt).unwrap();
        let cfg = FarbfeldEncoderConfig::new();
        let direct = encode_farbfeld(view.clone(), &cfg, Unstoppable).unwrap();
        assert_row_parity(cfg, view, &direct, label);
    }

    // BMP top-down, Gray8 (Palette & Implicit), pels_per_meter, BGRX8
    let gray = [4u8, 128, 255, 99, 16, 1];
    let gray_view = PixelView::from_bytes(&gray, 3, 2, PixelFormat::GRAY8_SRGB).unwrap();
    for gray_enc in [BmpGrayEncoding::Palette, BmpGrayEncoding::Implicit] {
        let cfg = BmpEncoderConfig::new()
            .with_top_down(true)
            .with_gray_encoding(gray_enc)
            .with_pels_per_meter(3780, 3780);
        let direct = encode_bmp(gray_view.clone(), &cfg, Unstoppable).unwrap();
        assert_row_parity(
            cfg,
            gray_view.clone(),
            &direct,
            &format!("bmp {gray_enc:?}"),
        );
    }
    let bgrx_view = PixelView::from_bytes(&bgrx, 2, 2, PixelFormat::BGRX8_SRGB).unwrap();
    let bmp_bgrx_cfg = BmpEncoderConfig::new().with_top_down(true);
    let direct_bgrx = encode_bmp(bgrx_view.clone(), &bmp_bgrx_cfg, Unstoppable).unwrap();
    assert_row_parity(bmp_bgrx_cfg, bgrx_view, &direct_bgrx, "bmp bgrx8 top-down");

    // HDR options (Flat/RLE, column_major, reverse_x/y, exposure, color_correction, view, aspect)
    // and linear RGB8.
    let floats: Vec<u8> = (0..18)
        .flat_map(|i| [0.25 + i as f32 * 0.125, 0.5, 1.0].map(f32::to_ne_bytes))
        .flatten()
        .collect();
    let hdr_view = PixelView::from_bytes(&floats, 9, 2, PixelFormat::RGBF32_LINEAR).unwrap();
    let hdr_cfg = HdrEncoderConfig::new()
        .with_sample_policy(HdrSamplePolicy::Quantize)
        .with_compression(HdrCompression::Flat)
        .with_column_major(true)
        .with_reverse_x(true)
        .with_reverse_y(true)
        .with_exposure(2.0)
        .with_color_correction([0.5, 1.0, 2.0])
        .with_pixel_aspect_ratio(1.25)
        .with_view("-vtv -vh 60 -vv 40");
    let direct_hdr = encode_hdr(hdr_view.clone(), &hdr_cfg, Unstoppable).unwrap();
    assert_row_parity(hdr_cfg, hdr_view, &direct_hdr, "hdr configured options");

    let linear_rgb8 = PixelFormat::RGB8_SRGB
        .with_transfer(Transfer::Linear)
        .unwrap();
    let lin_view = PixelView::from_bytes(&bgr, 2, 2, linear_rgb8).unwrap();
    let hdr_lin_cfg = HdrEncoderConfig::new().with_sample_policy(HdrSamplePolicy::Quantize);
    let direct_lin = encode_hdr(lin_view.clone(), &hdr_lin_cfg, Unstoppable).unwrap();
    assert_row_parity(hdr_lin_cfg, lin_view, &direct_lin, "hdr linear rgb8");
}

// ══════════════════════════════════════════════════════════════════════
// Canonical packed byte-slice encode contract across ALL 7 formats
// ══════════════════════════════════════════════════════════════════════

#[cfg(all(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
    feature = "ico"
))]
#[test]
fn canonical_packed_byte_slice_encode_contract_all_seven_formats() {
    use zenbitmaps::*;
    use zencodec::encode::{EncodeJob, EncoderConfig};

    let rgb8 = [255u8, 0, 128, 10, 20, 30, 40, 50, 60, 70, 80, 90];
    let rgba8 = [
        255u8, 0, 128, 255, 10, 20, 30, 128, 40, 50, 60, 0, 70, 80, 90, 200,
    ];
    let gray8 = [0u8, 64, 192, 255];
    let rgba16_words: [u16; 16] = [
        0, 1000, 65535, 65535, 100, 200, 300, 32768, 10, 20, 30, 0, 900, 800, 700, 65535,
    ];
    let rgba16_bytes: Vec<u8> = rgba16_words.iter().flat_map(|v| v.to_ne_bytes()).collect();
    let rgbf32_words: [f32; 12] = [
        0.5, 0.25, 0.125, 1.0, 2.0, 4.0, 0.0, 0.0, 0.0, 8.0, 4.0, 2.0,
    ];
    let rgbf32_bytes: Vec<u8> = rgbf32_words.iter().flat_map(|v| v.to_ne_bytes()).collect();

    macro_rules! check_byte_slice {
        (
            $name:literal,
            $cfg:expr,
            $direct_view_fn:path,
            $method:ident,
            $bytes:expr,
            $w:expr,
            $h:expr,
            $fmt:expr,
            $align:expr
        ) => {{
            let cfg = $cfg;
            let bytes: &[u8] = $bytes;
            let (w, h) = ($w, $h);
            let view = PixelView::from_bytes(bytes, w, h, $fmt).unwrap();
            let expected = $direct_view_fn(view, &cfg, Unstoppable).unwrap();

            // 1. Valid direct config byte-slice matches PixelView byte-for-byte.
            let got_cfg = cfg.$method(bytes, w, h, None).unwrap();
            assert_eq!(got_cfg, expected, "{}: config byte-slice mismatch", $name);

            // 2. Valid zencodec Encoder byte-slice matches PixelView byte-for-byte.
            let got_enc = cfg
                .clone()
                .job()
                .encoder()
                .unwrap()
                .$method(bytes, w, h)
                .unwrap();
            assert_eq!(
                got_enc.data(),
                expected.as_slice(),
                "{}: zencodec Encoder byte-slice mismatch",
                $name
            );

            // 3. Zero dimensions rejected.
            assert!(
                matches!(
                    cfg.$method(&[], 0, h, None).unwrap_err().error(),
                    BitmapError::Unrepresentable(_)
                ),
                "{}: zero width must fail",
                $name
            );
            assert!(
                matches!(
                    cfg.$method(&[], w, 0, None).unwrap_err().error(),
                    BitmapError::Unrepresentable(_)
                ),
                "{}: zero height must fail",
                $name
            );

            // 4. Huge / overflowing dimensions rejected cleanly.
            assert!(
                matches!(
                    cfg.$method(bytes, u32::MAX, u32::MAX, None)
                        .unwrap_err()
                        .error(),
                    BitmapError::DimensionsTooLarge { .. } | BitmapError::BufferTooSmall { .. }
                ),
                "{}: huge/overflowing dimensions must fail",
                $name
            );

            // 5. Short slice rejected with BufferTooSmall.
            assert!(
                matches!(
                    cfg.$method(&bytes[..bytes.len() - 1], w, h, None)
                        .unwrap_err()
                        .error(),
                    BitmapError::BufferTooSmall { .. }
                ),
                "{}: short slice must fail",
                $name
            );

            // 6. Over-long slice with trailing bytes rejected with Unrepresentable.
            let mut over = bytes.to_vec();
            over.extend_from_slice(&[0u8; 4]);
            assert!(
                matches!(
                    cfg.$method(&over, w, h, None).unwrap_err().error(),
                    BitmapError::Unrepresentable(_)
                ),
                "{}: trailing bytes must fail",
                $name
            );
            assert!(
                cfg.clone()
                    .job()
                    .encoder()
                    .unwrap()
                    .$method(&over, w, h)
                    .is_err(),
                "{}: Encoder trailing bytes must fail",
                $name
            );

            // 7. Alignment check for >1-byte sample types (u16 / f32).
            let align: usize = $align;
            if align > 1 {
                let mut padded = vec![0u8; bytes.len() + align];
                let base = padded.as_ptr() as usize;
                let off = if (base + 1) % align != 0 { 1 } else { 2 };
                padded[off..off + bytes.len()].copy_from_slice(bytes);
                let unaligned = &padded[off..off + bytes.len()];
                assert_ne!(unaligned.as_ptr() as usize % align, 0);
                assert!(
                    matches!(
                        cfg.$method(unaligned, w, h, None).unwrap_err().error(),
                        BitmapError::Unrepresentable(_)
                    ),
                    "{}: misaligned slice must fail",
                    $name
                );
            }

            // 8. Cancellation and job max_output_bytes enforced.
            assert!(matches!(
                cfg.$method(bytes, w, h, Some(&AlreadyStopped))
                    .unwrap_err()
                    .error(),
                BitmapError::Cancelled(_)
            ));
            let capped = zencodec::ResourceLimits::none().with_max_output(1);
            assert!(
                cfg.clone()
                    .job()
                    .with_limits(capped)
                    .encoder()
                    .unwrap()
                    .$method(bytes, w, h)
                    .is_err(),
                "{}: max_output_bytes must be enforced",
                $name
            );
        }};
    }

    check_byte_slice!(
        "pnm rgb8",
        PnmEncoderConfig::new(),
        encode_pnm,
        encode_rgb8_srgb,
        &rgb8,
        2,
        2,
        PixelFormat::RGB8_SRGB,
        1
    );
    check_byte_slice!(
        "pnm rgba8",
        PnmEncoderConfig::new(),
        encode_pnm,
        encode_rgba8_srgb,
        &rgba8,
        2,
        2,
        PixelFormat::RGBA8_SRGB,
        1
    );
    check_byte_slice!(
        "pnm gray8",
        PnmEncoderConfig::new(),
        encode_pnm,
        encode_gray8_srgb,
        &gray8,
        2,
        2,
        PixelFormat::GRAY8_SRGB,
        1
    );
    check_byte_slice!(
        "farbfeld rgba8",
        FarbfeldEncoderConfig::new(),
        encode_farbfeld,
        encode_rgba8_srgb,
        &rgba8,
        2,
        2,
        PixelFormat::RGBA8_SRGB,
        1
    );
    check_byte_slice!(
        "farbfeld rgba16",
        FarbfeldEncoderConfig::new(),
        encode_farbfeld,
        encode_rgba16_ne_srgb,
        &rgba16_bytes,
        2,
        2,
        PixelFormat::RGBA16_SRGB,
        2
    );
    check_byte_slice!(
        "bmp rgb8 top-down",
        BmpEncoderConfig::new().with_top_down(true),
        encode_bmp,
        encode_rgb8_srgb,
        &rgb8,
        2,
        2,
        PixelFormat::RGB8_SRGB,
        1
    );
    check_byte_slice!(
        "bmp rgba8",
        BmpEncoderConfig::new(),
        encode_bmp,
        encode_rgba8_srgb,
        &rgba8,
        2,
        2,
        PixelFormat::RGBA8_SRGB,
        1
    );
    check_byte_slice!(
        "qoi rgb8",
        QoiEncoderConfig::new(),
        encode_qoi,
        encode_rgb8_srgb,
        &rgb8,
        2,
        2,
        PixelFormat::RGB8_SRGB,
        1
    );
    check_byte_slice!(
        "qoi rgba8",
        QoiEncoderConfig::new(),
        encode_qoi,
        encode_rgba8_srgb,
        &rgba8,
        2,
        2,
        PixelFormat::RGBA8_SRGB,
        1
    );
    check_byte_slice!(
        "tga rgb8 rle",
        TgaEncoderConfig::new().with_compression(TgaCompression::RunLength),
        encode_tga,
        encode_rgb8_srgb,
        &rgb8,
        2,
        2,
        PixelFormat::RGB8_SRGB,
        1
    );
    check_byte_slice!(
        "tga rgba8",
        TgaEncoderConfig::new(),
        encode_tga,
        encode_rgba8_srgb,
        &rgba8,
        2,
        2,
        PixelFormat::RGBA8_SRGB,
        1
    );
    check_byte_slice!(
        "hdr rgbf32 quantize",
        HdrEncoderConfig::new().with_sample_policy(HdrSamplePolicy::Quantize),
        encode_hdr,
        encode_rgbf32_ne_linear,
        &rgbf32_bytes,
        2,
        2,
        PixelFormat::RGBF32_LINEAR,
        4
    );
    check_byte_slice!(
        "ico rgba8 png",
        IcoEncoderConfig::new().with_entry_format(IcoEntryFormat::Png),
        encode_ico,
        encode_rgba8_srgb,
        &rgba8,
        2,
        2,
        PixelFormat::RGBA8_SRGB,
        1
    );
    check_byte_slice!(
        "ico rgba8 bitmap",
        IcoEncoderConfig::new().with_entry_format(IcoEntryFormat::Bitmap),
        encode_ico,
        encode_rgba8_srgb,
        &rgba8,
        2,
        2,
        PixelFormat::RGBA8_SRGB,
        1
    );
}

// ══════════════════════════════════════════════════════════════════════
// Sol review blocker regressions & edge-case coverage
// ══════════════════════════════════════════════════════════════════════

#[cfg(all(feature = "bmp", feature = "dib-png", feature = "ico"))]
#[test]
fn embedded_display_p3_cicp_png_reports_p3_in_bmp_and_ico_image_info() {
    use std::borrow::Cow;
    use zenbitmaps::{BmpDecoderConfig, IcoDecoderConfig, IcoEncoderConfig, dib};
    use zencodec::Cicp;
    use zencodec::color::ColorAuthority;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
    use zencodec_io::{CollectSink, drive_from_slice};
    use zenpixels::{AlphaMode, ColorSpace, Primaries, SampleLayout, SignalRange, Transfer};

    let p3_rgba = PixelFormat::new(
        SampleLayout::RGBA8,
        ColorSpace::rgb(
            Primaries::DisplayP3,
            Transfer::Srgb,
            SignalRange::Full,
            AlphaMode::Straight,
            None,
        ),
    )
    .unwrap();
    let sample = [200u8, 50, 25, 128];
    let view = PixelView::from_bytes(&sample, 1, 1, p3_rgba.clone()).unwrap();

    // Encode a Display P3 CICP PNG directly via zenpng, wrap as BI_PNG, and also encode as ICO PNG.
    let png = {
        use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};
        zenpng::PngEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view.clone())
            .unwrap()
            .into_vec()
    };
    let bi_png = dib::wrap_bmp(dib::Compression::Png, &png, None, None).unwrap();
    let ico_png = encode_ico(view, &IcoEncoderConfig::new(), Unstoppable).unwrap();

    // 1. BI_PNG probe, output_info, decode, and incremental metadata must report Display P3 CICP.
    let bmp_probe = BmpDecoderConfig::new().job().probe(&bi_png).unwrap();
    assert_eq!(bmp_probe.source_color.cicp, Some(Cicp::DISPLAY_P3));
    assert_eq!(bmp_probe.source_color.color_authority, ColorAuthority::Cicp);

    let bmp_out_info = BmpDecoderConfig::new().job().output_info(&bi_png).unwrap();
    assert_eq!(bmp_out_info.native_format.color(), p3_rgba.color());

    let bmp_dec = BmpDecoderConfig::new()
        .job()
        .decoder(Cow::Borrowed(&bi_png), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(bmp_dec.info().source_color.cicp, Some(Cicp::DISPLAY_P3));
    assert_eq!(bmp_dec.pixel_format().color(), p3_rgba.color());

    let mut bmp_inc = BmpDecoderConfig::new()
        .job()
        .dyn_incremental_decoder(&[])
        .unwrap();
    let mut sink = CollectSink::new();
    let (bmp_inc_info, _) = drive_from_slice(&mut *bmp_inc, &bi_png, &mut sink, None, 13).unwrap();
    assert_eq!(bmp_inc_info.native_format.color(), p3_rgba.color());
    assert_eq!(sink.pixel_format().unwrap().color(), p3_rgba.color());

    #[cfg(feature = "convert")]
    {
        let bgra = p3_rgba
            .with_layout_adapting_alpha(SampleLayout::BGRA8, AlphaMode::Opaque)
            .unwrap();
        let preferred = core::slice::from_ref(&bgra);
        let whole = BmpDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(&bi_png), preferred)
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(whole.pixel_format(), &bgra);
        assert_eq!(whole.pixels().row(0), &[25, 50, 200, 128]);
        let mut decoder = BmpDecoderConfig::new()
            .job()
            .dyn_incremental_decoder(preferred)
            .unwrap();
        let mut converted = CollectSink::new();
        let (info, _) = drive_from_slice(&mut *decoder, &bi_png, &mut converted, None, 1).unwrap();
        assert_eq!(info.native_format, bgra);
        assert_eq!(converted.pixel_format(), Some(bgra.clone()));
        assert_eq!(converted.bytes(), whole.pixels().row(0));

        // Layout-only templates: rank-0 native RGBA8 must beat rank-1 BGRA8.
        let keep_native = BmpDecoderConfig::new()
            .job()
            .decoder(
                Cow::Borrowed(&bi_png),
                &[PixelFormat::RGBA8_SRGB, PixelFormat::BGRA8_SRGB],
            )
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(keep_native.pixel_format(), &p3_rgba);
        assert_eq!(keep_native.pixels().row(0), &[200, 50, 25, 128]);

        // Layout-only rank-0 BGRA8 template still wins and preserves Display P3.
        let rank0_bgra = BmpDecoderConfig::new()
            .job()
            .decoder(
                Cow::Borrowed(&bi_png),
                &[PixelFormat::BGRA8_SRGB, PixelFormat::RGBA8_SRGB],
            )
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(rank0_bgra.pixel_format(), &bgra);
        assert_eq!(rank0_bgra.pixels().row(0), &[25, 50, 200, 128]);

        // An exact color match at lower rank still overrides a layout-only native match.
        let exact_lower = BmpDecoderConfig::new()
            .job()
            .decoder(
                Cow::Borrowed(&bi_png),
                &[PixelFormat::RGBA8_SRGB, bgra.clone()],
            )
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(exact_lower.pixel_format(), &bgra);
        assert_eq!(exact_lower.pixels().row(0), &[25, 50, 200, 128]);
    }

    // 2. ICO PNG probe, output_info, decode, and incremental metadata must report Display P3 CICP.
    let ico_probe = IcoDecoderConfig::new().job().probe(&ico_png).unwrap();
    assert_eq!(ico_probe.source_color.cicp, Some(Cicp::DISPLAY_P3));
    assert_eq!(ico_probe.source_color.color_authority, ColorAuthority::Cicp);

    let ico_out_info = IcoDecoderConfig::new().job().output_info(&ico_png).unwrap();
    assert_eq!(ico_out_info.native_format.color(), p3_rgba.color());

    let ico_dec = IcoDecoderConfig::new()
        .job()
        .decoder(Cow::Borrowed(&ico_png), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(ico_dec.info().source_color.cicp, Some(Cicp::DISPLAY_P3));
    assert_eq!(ico_dec.pixel_format().color(), p3_rgba.color());

    let mut ico_inc = IcoDecoderConfig::new()
        .job()
        .dyn_incremental_decoder(&[])
        .unwrap();
    let mut ico_sink = CollectSink::new();
    let (ico_inc_info, _) =
        drive_from_slice(&mut *ico_inc, &ico_png, &mut ico_sink, None, 11).unwrap();
    assert_eq!(ico_inc_info.native_format.color(), p3_rgba.color());
    assert_eq!(ico_sink.pixel_format().unwrap().color(), p3_rgba.color());
}

#[cfg(all(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
    feature = "ico"
))]
#[test]
fn encode_max_memory_bytes_enforced_across_all_seven_formats() {
    use zenbitmaps::*;
    use zencodec::ResourceLimits;
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig};

    let tiny = Limits {
        max_memory_bytes: Some(1),
        ..Default::default()
    };
    let tiny_rl = ResourceLimits::none().with_max_memory(1);
    let rgba = [10u8, 20, 30, 255];
    let rgb = [10u8, 20, 30];
    let hdr_px: [f32; 3] = [0.5, 0.25, 0.125];
    let hdr_bytes: &[u8] = bytemuck::cast_slice(&hdr_px);

    let rgba_view = PixelView::from_bytes(&rgba, 1, 1, PixelFormat::RGBA8_SRGB).unwrap();
    let rgb_view = PixelView::from_bytes(&rgb, 1, 1, PixelFormat::RGB8_SRGB).unwrap();
    let hdr_view = PixelView::from_bytes(hdr_bytes, 1, 1, PixelFormat::RGBF32_LINEAR).unwrap();

    macro_rules! check_mem_cap {
        ($label:expr, $cfg:expr, $direct:ident, $method:ident, $bytes:expr, $view:expr) => {{
            let cfg_tiny = $cfg.clone().with_limits(tiny.clone());
            let err = $direct($view.clone(), &cfg_tiny, Unstoppable).unwrap_err();
            assert!(
                matches!(bitmap_err(&err), Some(BitmapError::LimitExceeded(_))),
                "{}: direct encode must enforce max_memory_bytes",
                $label
            );
            assert!(
                matches!(
                    cfg_tiny.$method($bytes, 1, 1, None).unwrap_err().error(),
                    BitmapError::LimitExceeded(_)
                ),
                "{}: byte-slice encode must enforce max_memory_bytes",
                $label
            );
            assert!(
                $cfg.clone()
                    .job()
                    .with_limits(tiny_rl)
                    .encoder()
                    .unwrap()
                    .encode($view.clone())
                    .is_err(),
                "{}: zencodec one-shot encode must enforce max_memory_bytes",
                $label
            );
            let decl = EncodeDeclaration::new(1, 1, $view.format().clone());
            assert!(
                $cfg.clone()
                    .job()
                    .with_limits(tiny_rl)
                    .row_encoder(&decl)
                    .is_err(),
                "{}: zencodec row_encoder must enforce max_memory_bytes",
                $label
            );
        }};
    }

    check_mem_cap!(
        "farbfeld",
        FarbfeldEncoderConfig::new(),
        encode_farbfeld,
        encode_rgba8_srgb,
        &rgba,
        rgba_view
    );
    check_mem_cap!(
        "bmp",
        BmpEncoderConfig::new(),
        encode_bmp,
        encode_rgb8_srgb,
        &rgb,
        rgb_view
    );
    check_mem_cap!(
        "pnm",
        PnmEncoderConfig::new(),
        encode_pnm,
        encode_rgb8_srgb,
        &rgb,
        rgb_view
    );
    check_mem_cap!(
        "qoi",
        QoiEncoderConfig::new(),
        encode_qoi,
        encode_rgb8_srgb,
        &rgb,
        rgb_view
    );
    check_mem_cap!(
        "tga",
        TgaEncoderConfig::new(),
        encode_tga,
        encode_rgb8_srgb,
        &rgb,
        rgb_view
    );
    check_mem_cap!(
        "hdr",
        HdrEncoderConfig::new().with_sample_policy(HdrSamplePolicy::Quantize),
        encode_hdr,
        encode_rgbf32_ne_linear,
        hdr_bytes,
        hdr_view
    );
    check_mem_cap!(
        "ico-png",
        IcoEncoderConfig::new(),
        encode_ico,
        encode_rgba8_srgb,
        &rgba,
        rgba_view
    );
    check_mem_cap!(
        "ico-bitmap",
        IcoEncoderConfig::new().with_entry_format(IcoEntryFormat::Bitmap),
        encode_ico,
        encode_rgba8_srgb,
        &rgba,
        rgba_view
    );
}

#[cfg(feature = "ico")]
#[test]
fn ico_collection_memory_accounting_alias_inventory_and_srgb_metadata_conflict() {
    use std::borrow::Cow;
    use zenbitmaps::{
        IcoCollectionConfig, IcoDecoderConfig, IcoEncoderConfig, IcoEntryFormat, IcoEntrySelection,
        Limits, ico,
    };
    use zencodec::collection::{CollectionFactory, Composition, ImageRequest, OpenRequest};
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig};
    use zencodec::operation::PolicySet;
    use zencodec::source::{ReadAt, ReadAtShim, SliceReadAt, SourceError};
    use zencodec::{
        Cicp, CodecErrorExt, CodecSet, ImageFormat, Metadata, MetadataPolicy, ResourceLimits,
        SharedPulse, UnsupportedOperation,
    };
    use zenpixels::{AlphaMode, ColorSpace, Primaries, SampleLayout, SignalRange, Transfer};

    // 1. Classic 1x1 RGBA8 ICO with 4-byte cap fails BOTH output_info and decode consistently.
    let px = [10u8, 20, 30, 255];
    let view = PixelView::from_bytes(&px, 1, 1, PixelFormat::RGBA8_SRGB).unwrap();
    let classic = encode_ico(
        view.clone(),
        &IcoEncoderConfig::new().with_entry_format(IcoEntryFormat::Bitmap),
        Unstoppable,
    )
    .unwrap();
    let tiny = ResourceLimits::none().with_max_memory(4);
    assert!(
        IcoDecoderConfig::new()
            .job()
            .with_limits(tiny)
            .output_info(&classic)
            .is_err(),
        "output_info must reject 1x1 classic ICO under 4-byte memory cap"
    );
    assert!(
        IcoDecoderConfig::new()
            .job()
            .with_limits(tiny)
            .decoder(Cow::Borrowed(&classic), &[])
            .and_then(|d| d.decode())
            .is_err(),
        "decode must reject 1x1 classic ICO under 4-byte memory cap"
    );

    // 2. IcoCollectionConfig open enforces max_memory_bytes before allocating directory.
    let set = CodecSet::new().with_collection(IcoCollectionConfig::new().with_limits(Limits {
        max_memory_bytes: Some(4),
        ..Default::default()
    }));
    let mut mem_src = ReadAtShim(SliceReadAt::new(&classic));
    assert!(
        set.open_collection(
            ImageFormat::Ico,
            &mut mem_src,
            OpenRequest::new(Composition::Composited, 16),
            PolicySet::default(),
            SharedPulse::default(),
        )
        .is_err(),
        "IcoCollectionConfig::open must fail under 4-byte cap"
    );

    // Non-slice ReadAt reader must charge live directory + payload buffer alongside nested decode.
    struct NonSliceReader<'a>(SliceReadAt<'a>);
    impl ReadAt for NonSliceReader<'_> {
        type Error = SourceError;
        fn len(&mut self) -> Result<u64, SourceError> {
            self.0.len()
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<usize, SourceError> {
            self.0.read_at(offset, buf)
        }
        fn read_exact_at(&mut self, offset: u64, buf: &mut [u8]) -> Result<(), SourceError> {
            self.0.read_exact_at(offset, buf)
        }
    }
    // Budget large enough for directory + payload alone (64 bytes for 1-entry 1x1 classic ICO),
    // but NOT enough for live directory + live payload + nested BMP wrapper + decoded raster.
    let payload_len = u32::from_le_bytes(classic[14..18].try_into().unwrap()) as u64;
    let tight_non_slice = payload_len + 64;
    let set_ns = CodecSet::new().with_collection(IcoCollectionConfig::new().with_limits(Limits {
        max_memory_bytes: Some(tight_non_slice),
        ..Default::default()
    }));
    let mut ns_src = ReadAtShim(NonSliceReader(SliceReadAt::new(&classic)));
    let mut col = set_ns
        .open_collection(
            ImageFormat::Ico,
            &mut ns_src,
            OpenRequest::new(Composition::Composited, 16),
            PolicySet::default(),
            SharedPulse::default(),
        )
        .unwrap();
    let mut cur = col.images().unwrap();
    let id = col.next(&mut cur).unwrap().unwrap();
    assert!(
        col.decode(&id, &ImageRequest::new()).is_err(),
        "non-slice collection decode must charge payload buffer alongside nested decode"
    );

    // 3. Aliased ICO entries: Index(1) sharing entry 0's PNG payload must be ImageData, not Skipped.
    #[cfg(feature = "inventory")]
    {
        use zencodec::inventory::Disposition;
        let single_png = encode_ico(view.clone(), &IcoEncoderConfig::new(), Unstoppable).unwrap();
        let entry0 = &single_png[6..22];
        let payload = &single_png[22..];
        let mut aliased = Vec::new();
        aliased.extend_from_slice(&[0, 0, 1, 0, 2, 0]);
        // Two directory entries both pointing to the exact same shifted PNG payload offset (6 + 32 = 38).
        for _ in 0..2 {
            let mut e = [0u8; 16];
            e.copy_from_slice(entry0);
            e[12..16].copy_from_slice(&38u32.to_le_bytes());
            aliased.extend_from_slice(&e);
        }
        aliased.extend_from_slice(payload);
        let inv = IcoDecoderConfig::new()
            .with_selection(IcoEntrySelection::Index(1))
            .job()
            .inventory(&aliased)
            .unwrap();
        inv.validate().unwrap();
        let img_parts: Vec<_> = inv
            .parts()
            .iter()
            .filter(|p| p.disposition() == Disposition::ImageData)
            .collect();
        assert_eq!(
            img_parts.len(),
            1,
            "selected aliased entry #1 must be marked ImageData, not suppressed as Skipped: {inv}"
        );
        assert_eq!(img_parts[0].range(), 38..aliased.len() as u64);
    }

    // 4. ICO required sRGB metadata under PreserveExact must reject Display P3 RGBA8.
    let p3_rgba = PixelFormat::new(
        SampleLayout::RGBA8,
        ColorSpace::rgb(
            Primaries::DisplayP3,
            Transfer::Srgb,
            SignalRange::Full,
            AlphaMode::Straight,
            None,
        ),
    )
    .unwrap();
    let p3_view = PixelView::from_bytes(&px, 1, 1, p3_rgba.clone()).unwrap();
    let srgb_meta = Metadata::none().with_cicp(Cicp::SRGB);

    let mut job = IcoEncoderConfig::new().job();
    job.try_set_metadata_policy(srgb_meta.clone(), MetadataPolicy::PreserveExact)
        .unwrap();
    let decl_p3 = EncodeDeclaration::new(1, 1, p3_rgba);
    let plan_err = job.plan_encode(&decl_p3).unwrap_err();
    assert_eq!(
        plan_err
            .downcast_ref::<zenbitmaps::At<zencodec::CodecError>>()
            .and_then(|e| e.unsupported_operation()),
        Some(&UnsupportedOperation::MetadataRetention)
    );
    let enc_err = job.encoder().unwrap().encode(p3_view).unwrap_err();
    assert_eq!(
        enc_err.unsupported_operation(),
        Some(&UnsupportedOperation::MetadataRetention)
    );

    // Matching sRGB RGBA8 succeeds with the exact same metadata requirement.
    let mut ok_job = IcoEncoderConfig::new().job();
    ok_job
        .try_set_metadata_policy(srgb_meta, MetadataPolicy::PreserveExact)
        .unwrap();
    let ok_out = ok_job.encoder().unwrap().encode(view.clone()).unwrap();
    let ok_dec = IcoDecoderConfig::new()
        .job()
        .decoder(Cow::Borrowed(ok_out.data()), &[])
        .unwrap()
        .decode()
        .unwrap();
    assert_eq!(ok_dec.pixels().row(0), &px);

    // 5. ico::encode_entries rejects opaque-tagged RGBA8 with alpha=0.
    let opaque_bad_fmt = PixelFormat::new(
        SampleLayout::RGBA8,
        ColorSpace::rgb(
            Primaries::Bt709,
            Transfer::Srgb,
            SignalRange::Full,
            AlphaMode::Opaque,
            None,
        ),
    )
    .unwrap();
    let bad_px = [255u8, 0, 0, 0];
    let bad_view = PixelView::from_bytes(&bad_px, 1, 1, opaque_bad_fmt).unwrap();
    assert!(
        ico::encode_entries(&[ico::IcoEntry::Png(bad_view)], SharedPulse::default()).is_err(),
        "ico::encode_entries must validate opaque-tagged alpha"
    );
}

#[cfg(feature = "tga")]
#[test]
fn tga_argb1555_opaque_validation_indexed_palette_and_gamma_narrow_range() {
    use zenbitmaps::{TgaEncoderConfig, TgaInterleave, TgaWriteOptions, tga};
    use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig};
    use zenpixels::{
        AlphaMode, BitPacking, ChannelOrder, ColorSpace, Gamma, Primaries, SampleLayout,
        SampleType, SignalRange, Transfer,
    };

    // 1. ARGB1555 with AlphaMode::Opaque: 0xFC00 (alpha bit 15 = 1, red = 31) is valid opaque red;
    //    0x7C00 (alpha bit 15 = 0) must be rejected.
    let argb1555_layout = SampleLayout::new(SampleType::U16, ChannelOrder::Rgba)
        .try_with_packing(BitPacking::Bitfields {
            bits: [5, 5, 5, 1],
            shifts: [10, 5, 0, 15],
        })
        .unwrap();
    let argb1555_opaque = PixelFormat::new(
        argb1555_layout,
        ColorSpace::rgb(
            Primaries::Bt709,
            Transfer::Srgb,
            SignalRange::Full,
            AlphaMode::Opaque,
            None,
        ),
    )
    .unwrap();
    let opaque_red = 0xFC00u16.to_ne_bytes();
    let transp_red = 0x7C00u16.to_ne_bytes();
    let ok_view = PixelView::from_bytes(&opaque_red, 1, 1, argb1555_opaque.clone()).unwrap();
    let bad_view = PixelView::from_bytes(&transp_red, 1, 1, argb1555_opaque).unwrap();

    let encoded = encode_tga(ok_view, &TgaEncoderConfig::new(), Unstoppable)
        .expect("opaque ARGB1555 0xFC00 must succeed");
    let decoded = decode_tga(&encoded, &zenbitmaps::TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(decoded.row(0)[3], 255);
    assert!(
        encode_tga(bad_view, &TgaEncoderConfig::new(), Unstoppable).is_err(),
        "transparent ARGB1555 0x7C00 tagged Opaque must fail"
    );

    // 2. Indexed TGA rejects an opaque-tagged RGBA8 palette with alpha=0, accepts alpha=255.
    let idx_layout = SampleLayout::new(SampleType::U8, ChannelOrder::Generic(1));
    let idx_fmt = PixelFormat::new(idx_layout, ColorSpace::untagged(1, AlphaMode::None)).unwrap();
    let indices = [0u8];
    let idx_view = PixelView::from_bytes(&indices, 1, 1, idx_fmt).unwrap();
    let pal_opaque_fmt = PixelFormat::new(
        SampleLayout::RGBA8,
        ColorSpace::rgb(
            Primaries::Bt709,
            Transfer::Srgb,
            SignalRange::Full,
            AlphaMode::Opaque,
            None,
        ),
    )
    .unwrap();
    let bad_pal = [255u8, 0, 0, 0];
    let good_pal = [255u8, 0, 0, 255];
    let bad_pal_view = PixelView::from_bytes(&bad_pal, 1, 1, pal_opaque_fmt.clone()).unwrap();
    let good_pal_view = PixelView::from_bytes(&good_pal, 1, 1, pal_opaque_fmt).unwrap();
    assert!(
        tga::encode_indexed(
            idx_view.clone(),
            bad_pal_view,
            0,
            TgaWriteOptions::new(),
            None
        )
        .is_err(),
        "indexed TGA must reject opaque-tagged palette containing alpha=0"
    );
    let ok_idx =
        tga::encode_indexed(idx_view, good_pal_view, 0, TgaWriteOptions::new(), None).unwrap();
    let ok_idx_dec =
        decode_tga(&ok_idx, &zenbitmaps::TgaDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(ok_idx_dec.row(0), &[255, 0, 0, 255]);

    // 3. Gamma-tagged TGA rejects SignalRange::Narrow instead of silently relabeling to Full.
    let narrow_linear = PixelFormat::new(
        SampleLayout::RGB8,
        ColorSpace::rgb(
            Primaries::Unknown,
            Transfer::Linear,
            SignalRange::Narrow,
            AlphaMode::None,
            None,
        ),
    )
    .unwrap();
    let px = [17u8, 18, 19];
    let narrow_view = PixelView::from_bytes(&px, 1, 1, narrow_linear).unwrap();
    assert!(
        encode_tga(
            narrow_view,
            &TgaEncoderConfig::new().with_gamma(1, 1),
            Unstoppable
        )
        .is_err(),
        "gamma-tagged TGA must reject SignalRange::Narrow"
    );

    // 4. Invalid interleave + TGA 2.0 footer fails upfront during plan_encode.
    let bad_cfg = TgaEncoderConfig::new()
        .with_interleave(TgaInterleave::TwoWay)
        .with_extension(true);
    let decl = EncodeDeclaration::new(2, 2, PixelFormat::RGB8_SRGB);
    assert!(
        bad_cfg.job().plan_encode(&decl).is_err(),
        "invalid interleave + TGA 2.0 extension must fail at plan_encode"
    );

    // Positive gamma 2.2 check to confirm full-range custom gamma still succeeds.
    let full_g22 = PixelFormat::new(
        SampleLayout::RGB8,
        ColorSpace::rgb(
            Primaries::Unknown,
            Transfer::Gamma(Gamma::new(2.2).unwrap()),
            SignalRange::Full,
            AlphaMode::None,
            None,
        ),
    )
    .unwrap();
    let g22_view = PixelView::from_bytes(&px, 1, 1, full_g22).unwrap();
    assert!(
        encode_tga(
            g22_view,
            &TgaEncoderConfig::new().with_gamma(22, 10),
            Unstoppable
        )
        .is_ok()
    );
}

#[cfg(all(feature = "hdr", feature = "pnm"))]
#[test]
fn hdr_exact_serialized_decimals_and_buffered_row_orientation_checks() {
    use zenbitmaps::{
        BitmapError, HdrDecoderConfig, HdrEncoderConfig, HdrSamplePolicy, PnmEncoderConfig,
    };
    use zencodec::encode::{EncodeDeclaration, EncodeJob, EncoderConfig, RowEncoder};

    // 1. Radiance Exact rejects 1-ULP shift caused by f32->decimal->f64 header parsing.
    let v = f32::from_bits(0x43faf9ff);
    let samples = [v, v, v];
    let view = PixelView::from_samples(&samples, 1, 1, PixelFormat::RGBF32_LINEAR).unwrap();
    let exp_cfg = HdrEncoderConfig::new().with_exposure(0.002);
    let err = encode_hdr(view.clone(), &exp_cfg, Unstoppable).unwrap_err();
    assert!(matches!(
        bitmap_err(&err),
        Some(BitmapError::Unrepresentable(_))
    ));
    let corr_cfg = HdrEncoderConfig::new().with_color_correction([0.002, 0.002, 0.002]);
    let err = encode_hdr(view.clone(), &corr_cfg, Unstoppable).unwrap_err();
    assert!(matches!(
        bitmap_err(&err),
        Some(BitmapError::Unrepresentable(_))
    ));
    let quantized = encode_hdr(
        view,
        &exp_cfg
            .clone()
            .with_sample_policy(HdrSamplePolicy::Quantize),
        Unstoppable,
    )
    .unwrap();
    let decoded = decode_hdr(&quantized, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    let expected = [f32::from_bits(0x43fafa00); 3];
    assert_eq!(
        decoded.row(0),
        expected.map(f32::to_ne_bytes).as_flattened()
    );
    let exact_view = PixelView::from_samples(&expected, 1, 1, PixelFormat::RGBF32_LINEAR).unwrap();
    let exact_file = encode_hdr(exact_view, &exp_cfg, Unstoppable).unwrap();
    let exact_decoded = decode_hdr(&exact_file, &HdrDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(
        exact_decoded.row(0),
        expected.map(f32::to_ne_bytes).as_flattened()
    );

    // 2. Buffered PFM RowEncoder rejects pending orientation and latches failed state.
    let pfm_samples = [0.25f32, 0.75];
    let pfm_oriented = PixelView::from_samples(&pfm_samples, 2, 1, PixelFormat::GRAYF32_LINEAR)
        .unwrap()
        .with_orientation(zenpixels::Orientation::Rotate180);
    let pfm_decl = EncodeDeclaration::new(2, 1, PixelFormat::GRAYF32_LINEAR);
    let mut pfm_row = PnmEncoderConfig::new()
        .job()
        .row_encoder(&pfm_decl)
        .unwrap();
    assert!(pfm_row.push_rows(pfm_oriented).is_err());
    assert!(pfm_row.finish().is_err());

    // 3. Buffered HDR RowEncoder (non-default option path) rejects pending orientation and latches failed.
    let hdr_oriented = PixelView::from_samples(&expected, 1, 1, PixelFormat::RGBF32_LINEAR)
        .unwrap()
        .with_orientation(zenpixels::Orientation::Rotate90);
    let hdr_decl = EncodeDeclaration::new(1, 1, PixelFormat::RGBF32_LINEAR);
    let mut hdr_row = HdrEncoderConfig::new()
        .with_reverse_y(true)
        .with_sample_policy(HdrSamplePolicy::Quantize)
        .job()
        .row_encoder(&hdr_decl)
        .unwrap();
    assert!(hdr_row.push_rows(hdr_oriented).is_err());
    assert!(hdr_row.finish().is_err());
}

#[cfg(all(
    feature = "pnm",
    feature = "farbfeld",
    feature = "bmp",
    feature = "dib-png",
    feature = "qoi",
    feature = "tga",
    feature = "hdr",
    feature = "ico"
))]
#[test]
fn config_getters_defaults_ico_collection_errors_and_embedded_png_probe_variants() {
    use std::borrow::Cow;
    use zenbitmaps::*;
    use zencodec::collection::{
        CollectionFactory, Composition, ImageRequest, OpenRequest, RegionRequest,
    };
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
    use zencodec::encode::{EncodeJob, Encoder, EncoderConfig};
    use zencodec::operation::PolicySet;
    use zencodec::source::{ReadAtShim, SliceReadAt};
    use zencodec::{CodecSet, ImageFormat, SharedPulse};
    use zencodec_io::{CollectSink, drive_from_slice};

    // Exercise Default + getters across all 7 config pairs + IcoCollectionConfig.
    let lim = Limits {
        max_width: Some(512),
        max_height: Some(512),
        max_pixels: Some(262_144),
        max_memory_bytes: Some(16 * 1024 * 1024),
    };
    assert_eq!(PnmEncoderConfig::default().limits(), None);
    assert_eq!(
        PnmEncoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert_eq!(PnmDecoderConfig::default().limits(), None);
    assert_eq!(
        PnmDecoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert_eq!(FarbfeldEncoderConfig::default().limits(), None);
    assert_eq!(
        FarbfeldEncoderConfig::new()
            .with_limits(lim.clone())
            .limits(),
        Some(&lim)
    );
    assert_eq!(FarbfeldDecoderConfig::default().limits(), None);
    assert_eq!(
        FarbfeldDecoderConfig::new()
            .with_limits(lim.clone())
            .limits(),
        Some(&lim)
    );
    assert_eq!(BmpEncoderConfig::default().limits(), None);
    assert_eq!(
        BmpEncoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert_eq!(BmpDecoderConfig::default().limits(), None);
    assert_eq!(
        BmpDecoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert_eq!(QoiEncoderConfig::default().limits(), None);
    assert_eq!(
        QoiEncoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert!(QoiDecoderConfig::default().strict());
    assert_eq!(
        QoiDecoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert_eq!(TgaEncoderConfig::default().limits(), None);
    assert_eq!(
        TgaEncoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert!(TgaDecoderConfig::default().extension_color());
    assert_eq!(
        TgaDecoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    let hdr_enc = HdrEncoderConfig::default()
        .with_view("-vtv")
        .with_pixel_aspect_ratio(1.25)
        .with_exposure(0.5)
        .with_color_correction([1.0, 1.1, 0.9])
        .with_column_major(true)
        .with_reverse_x(true)
        .with_reverse_y(true)
        .with_compression(HdrCompression::Flat)
        .with_sample_policy(HdrSamplePolicy::Quantize)
        .with_limits(lim.clone());
    assert_eq!(hdr_enc.view(), Some("-vtv"));
    assert_eq!(hdr_enc.pixel_aspect_ratio(), Some(1.25));
    assert_eq!(hdr_enc.exposure(), 0.5);
    assert_eq!(hdr_enc.color_correction(), [1.0, 1.1, 0.9]);
    assert!(hdr_enc.column_major());
    assert!(hdr_enc.reverse_x());
    assert!(hdr_enc.reverse_y());
    assert_eq!(hdr_enc.compression(), HdrCompression::Flat);
    assert_eq!(hdr_enc.sample_policy(), HdrSamplePolicy::Quantize);
    assert_eq!(hdr_enc.limits(), Some(&lim));
    assert_eq!(HdrDecoderConfig::default().limits(), None);
    assert_eq!(
        HdrDecoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert_eq!(
        IcoEncoderConfig::default().entry_format(),
        IcoEntryFormat::Png
    );
    assert_eq!(
        IcoEncoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert_eq!(
        IcoDecoderConfig::default().selection(),
        IcoEntrySelection::Largest
    );
    assert_eq!(
        IcoDecoderConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );
    assert_eq!(IcoCollectionConfig::default().limits(), None);
    assert_eq!(
        IcoCollectionConfig::new().with_limits(lim.clone()).limits(),
        Some(&lim)
    );

    // Exercise ICO zencodec capabilities, push_decoder, BestFit fallback, and collection region error.
    assert_eq!(IcoEncoderConfig::format(), ImageFormat::Ico);
    assert_eq!(IcoDecoderConfig::formats(), &[ImageFormat::Ico]);
    assert!(!IcoEncoderConfig::supported_pixel_formats().is_empty());
    assert!(!IcoDecoderConfig::supported_pixel_formats().is_empty());
    assert!(IcoDecoderConfig::capabilities().enforces_max_input_bytes());

    let rgba4 = [
        255u8, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 9, 8, 7, 128,
    ];
    let v2 = PixelView::from_bytes(&rgba4, 2, 2, PixelFormat::RGBA8_SRGB).unwrap();
    let v1 = PixelView::from_bytes(&rgba4[..4], 1, 1, PixelFormat::RGBA8_SRGB).unwrap();
    let multi = ico::encode(&[v1.clone(), v2.clone()], SharedPulse::default()).unwrap();

    // BestFit fallback (target 64x64 exceeds all entries -> picks largest 2x2).
    let best_fallback = decode_ico(
        &multi,
        &IcoDecoderConfig::new().with_selection(IcoEntrySelection::BestFit {
            width: 64,
            height: 64,
        }),
        Unstoppable,
    )
    .unwrap();
    assert_eq!((best_fallback.width(), best_fallback.height()), (2, 2));

    // ICO push_decoder + streaming_decoder parity.
    let mut push_sink = CollectSink::new();
    IcoDecoderConfig::new()
        .job()
        .push_decoder(Cow::Borrowed(&multi), &mut push_sink, &[])
        .unwrap();
    assert_eq!(push_sink.as_pixel_view().unwrap().row(0), v2.row(0));

    let mut inc = IcoDecoderConfig::new()
        .job()
        .dyn_incremental_decoder(&[])
        .unwrap();
    let mut inc_sink = CollectSink::new();
    drive_from_slice(&mut *inc, &multi, &mut inc_sink, None, 17).unwrap();
    assert_eq!(inc_sink.as_pixel_view().unwrap().row(0), v2.row(0));

    // Collection UnsupportedRegion check.
    let set = CodecSet::new().with_collection(IcoCollectionConfig::new());
    let mut src = ReadAtShim(SliceReadAt::new(&multi));
    let mut col = set
        .open_collection(
            ImageFormat::Ico,
            &mut src,
            OpenRequest::new(Composition::Composited, 16),
            PolicySet::default(),
            SharedPulse::default(),
        )
        .unwrap();
    let mut cur = col.images().unwrap();
    let id = col.next(&mut cur).unwrap().unwrap();
    let mut req = ImageRequest::new();
    req.region = RegionRequest::Stored(zencodec::collection::PixelRect {
        x: 0,
        y: 0,
        width: 1,
        height: 1,
    });
    assert!(col.decode(&id, &req).is_err());

    // Embedded BI_PNG probe coverage across Gray8, Gray16, GrayA8, and RGB16 PNGs.
    let gray8_px = [10u8, 200];
    let gray16_px: [u16; 2] = [1000, 60000];
    let graya8_px = [40u8, 128, 220, 255];
    let graya8_expanded = [40u8, 40, 40, 128, 220, 220, 220, 255];
    let rgb16_px: [u16; 6] = [100, 2000, 30000, 40000, 50000, 65535];
    for (label, view, expected_depth, expected_alpha, expected_row) in [
        (
            "gray8",
            PixelView::from_bytes(&gray8_px, 2, 1, PixelFormat::GRAY8_SRGB).unwrap(),
            8u8,
            false,
            gray8_px.as_slice(),
        ),
        (
            "gray16",
            PixelView::from_samples(&gray16_px, 2, 1, PixelFormat::GRAY16_SRGB).unwrap(),
            16u8,
            false,
            bytemuck::cast_slice(&gray16_px),
        ),
        (
            "graya8",
            PixelView::from_bytes(&graya8_px, 2, 1, PixelFormat::GRAYA8_SRGB).unwrap(),
            8u8,
            true,
            graya8_expanded.as_slice(),
        ),
        (
            "rgb16",
            PixelView::from_samples(&rgb16_px, 2, 1, PixelFormat::RGB16_SRGB).unwrap(),
            16u8,
            false,
            bytemuck::cast_slice(&rgb16_px),
        ),
    ] {
        let png = zenpng::PngEncoderConfig::new()
            .job()
            .encoder()
            .unwrap()
            .encode(view.clone())
            .unwrap()
            .into_vec();
        let bi_png = dib::wrap_bmp(dib::Compression::Png, &png, None, None).unwrap();
        let info = BmpDecoderConfig::new().job().probe(&bi_png).unwrap();
        assert_eq!(
            info.source_color.bit_depth,
            Some(expected_depth),
            "{label}: bit_depth"
        );
        assert_eq!(info.has_alpha, expected_alpha, "{label}: has_alpha");
        let dec = BmpDecoderConfig::new()
            .job()
            .decoder(Cow::Borrowed(&bi_png), &[])
            .unwrap()
            .decode()
            .unwrap();
        assert_eq!(dec.pixels().row(0), expected_row, "{label}: decoded pixels");
    }
}

#[cfg(all(feature = "farbfeld", feature = "ico"))]
#[test]
fn u16_and_u32_bitfield_opaque_validation_and_ico_trait_contract() {
    use zenbitmaps::{
        FarbfeldEncoderConfig, IcoCollectionConfig, IcoDecoderConfig, IcoEncoderConfig,
        IcoEntryFormat, ico,
    };
    use zencodec::collection::{CollectionFactory, CollectionOpenContext, Composition};
    use zencodec::decode::{DecodePolicy, DecoderConfig};
    use zencodec::encode::{DecodeComplexity, EncoderConfig, Fidelity};
    use zencodec::estimate::{ComputeEnvironment, ImageCharacteristics};
    use zencodec::source::{ReadAtShim, SliceReadAt};
    use zencodec::{ImageFormat, ResourceLimits, SharedPulse};
    use zenpixels::{
        AlphaMode, BitPacking, ChannelOrder, ColorSpace, Primaries, SampleLayout, SampleType,
        SignalRange, Transfer,
    };

    // 1. U16 RGBA16 AlphaMode::Opaque: alpha=65535 passes, alpha=65534 fails.
    let rgba16_opaque = PixelFormat::new(
        SampleLayout::RGBA16,
        ColorSpace::rgb(
            Primaries::Bt709,
            Transfer::Srgb,
            SignalRange::Full,
            AlphaMode::Opaque,
            None,
        ),
    )
    .unwrap();
    let ok16: [u16; 4] = [1000, 2000, 3000, u16::MAX];
    let bad16: [u16; 4] = [1000, 2000, 3000, u16::MAX - 1];
    let ff = encode_farbfeld(
        PixelView::from_samples(&ok16, 1, 1, rgba16_opaque.clone()).unwrap(),
        &FarbfeldEncoderConfig::new(),
        Unstoppable,
    )
    .expect("opaque RGBA16 with alpha=65535 must succeed");
    let ff_dec =
        decode_farbfeld(&ff, &zenbitmaps::FarbfeldDecoderConfig::new(), Unstoppable).unwrap();
    assert_eq!(ff_dec.row(0), bytemuck::cast_slice(&ok16));
    assert!(
        encode_farbfeld(
            PixelView::from_samples(&bad16, 1, 1, rgba16_opaque).unwrap(),
            &FarbfeldEncoderConfig::new(),
            Unstoppable,
        )
        .is_err(),
        "opaque RGBA16 with alpha=65534 must fail"
    );

    // 2. ico::encode_entries validates AlphaMode::Opaque on PNG/Bitmap entries before writing.
    let rgba8_opaque = PixelFormat::new(
        SampleLayout::RGBA8,
        ColorSpace::rgb(
            Primaries::Bt709,
            Transfer::Srgb,
            SignalRange::Full,
            AlphaMode::Opaque,
            None,
        ),
    )
    .unwrap();
    let ok_rgba = [10u8, 20, 30, 255];
    let bad_rgba = [10u8, 20, 30, 0];
    assert!(
        ico::encode_entries(
            &[ico::IcoEntry::Png(
                PixelView::from_bytes(&ok_rgba, 1, 1, rgba8_opaque.clone()).unwrap(),
            )],
            SharedPulse::default(),
        )
        .is_ok(),
        "opaque RGBA8 ICO PNG with alpha=255 must succeed"
    );
    assert!(
        ico::encode_entries(
            &[ico::IcoEntry::Png(
                PixelView::from_bytes(&bad_rgba, 1, 1, rgba8_opaque).unwrap(),
            )],
            SharedPulse::default(),
        )
        .is_err(),
        "opaque RGBA8 ICO PNG with alpha=0 must fail"
    );

    // 3. IcoEncoderConfig + IcoDecoderConfig zencodec trait metadata & operating points.
    let chars = ImageCharacteristics::new(32, 32, PixelFormat::RGBA8_SRGB);
    let env = ComputeEnvironment::default();
    for entry_fmt in [IcoEntryFormat::Png, IcoEntryFormat::Bitmap] {
        let cfg = IcoEncoderConfig::new()
            .with_entry_format(entry_fmt)
            .with_fidelity(Fidelity::Lossless)
            .try_with_decode_complexity(DecodeComplexity::Fastest)
            .unwrap();
        assert_eq!(cfg.resolved_target_fidelity(), Some(Fidelity::Lossless));
        assert_eq!(cfg.decode_complexity(), Some(DecodeComplexity::Fastest));
        assert!(!cfg.supported_decode_complexities().is_empty());
        let op = cfg.try_resolve_operating_point(&chars).unwrap();
        assert_eq!(op.effective_fidelity(), Some(Fidelity::Lossless));
        let est = cfg.estimate_encode_resources(&chars, &env);
        assert!(est.peak_memory_bytes_est().unwrap() > 0);
    }
    assert!(!IcoEncoderConfig::supported_pixel_formats().is_empty());
    assert!(IcoEncoderConfig::capabilities().lossless());
    assert!(!IcoDecoderConfig::supported_pixel_formats().is_empty());
    assert!(IcoDecoderConfig::capabilities().enforces_max_memory());

    // 4. IcoCollectionConfig rejects unsupported composition, policy, and limits cleanly.
    let px = [1u8, 2, 3, 255];
    let sample_ico = encode_ico(
        PixelView::from_bytes(&px, 1, 1, PixelFormat::RGBA8_SRGB).unwrap(),
        &IcoEncoderConfig::new(),
        Unstoppable,
    )
    .unwrap();
    let factory = IcoCollectionConfig::new();

    let mut s1 = ReadAtShim(SliceReadAt::new(&sample_ico));
    assert!(
        factory
            .open_with(
                &mut s1,
                CollectionOpenContext::new(
                    ImageFormat::Ico,
                    Composition::Uncomposited,
                    SharedPulse::default(),
                ),
            )
            .is_err()
    );
    let mut s2 = ReadAtShim(SliceReadAt::new(&sample_ico));
    let mut ctx2 = CollectionOpenContext::new(
        ImageFormat::Ico,
        Composition::Composited,
        SharedPulse::default(),
    );
    ctx2.policy = Some(DecodePolicy::permissive());
    assert!(factory.open_with(&mut s2, ctx2).is_err());

    let mut s3 = ReadAtShim(SliceReadAt::new(&sample_ico));
    let mut bad_limits = ResourceLimits::none();
    bad_limits.max_frames = Some(1);
    let mut ctx3 = CollectionOpenContext::new(
        ImageFormat::Ico,
        Composition::Composited,
        SharedPulse::default(),
    );
    ctx3.limits = Some(bad_limits);
    assert!(factory.open_with(&mut s3, ctx3).is_err());
}

#[cfg(all(feature = "farbfeld", feature = "qoi", feature = "ico"))]
#[test]
fn memory_admission_streaming_qoi_capacity_ico_simultaneous_and_profiled_preflight() {
    use std::borrow::Cow;
    use zenbitmaps::{
        FarbfeldEncoderConfig, IcoDecoderConfig, IcoEncoderConfig, IcoEntryFormat, Limits,
        QoiEncoderConfig,
    };
    use zencodec::ResourceLimits;
    use zencodec::decode::{Decode, DecodeJob, DecoderConfig};
    use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};
    use zenpixels::{AlphaMode, ColorSpace, PixelFormat, PixelView, SampleLayout};

    // 1. 1x2 RGBA8 farbfeld row encoder with 24-byte cap:
    //    - Leaving output pending and pushing row 1 MUST fail (cannot grow past 24 B to 32 B).
    //    - Draining after row 0 keeps live memory <= 24 B and succeeds with exact 32-byte file.
    let decl_ff = EncodeDeclaration::new(1, 2, PixelFormat::RGBA8_SRGB);
    let r0 = [10u8, 20, 30, 255];
    let r1 = [40u8, 50, 60, 255];
    let mut ff_undrained = FarbfeldEncoderConfig::new()
        .job()
        .with_limits(ResourceLimits::none().with_max_memory(24))
        .row_encoder(&decl_ff)
        .unwrap();
    ff_undrained
        .push_rows(PixelView::from_bytes(&r0, 1, 1, PixelFormat::RGBA8_SRGB).unwrap())
        .unwrap();
    assert_eq!(ff_undrained.pending_output().len(), 24);
    assert!(
        ff_undrained
            .push_rows(PixelView::from_bytes(&r1, 1, 1, PixelFormat::RGBA8_SRGB).unwrap())
            .is_err(),
        "undrained 1x2 farbfeld row encoder must reject second row under 24-byte cap"
    );

    let mut ff_drained = FarbfeldEncoderConfig::new()
        .job()
        .with_limits(ResourceLimits::none().with_max_memory(24))
        .row_encoder(&decl_ff)
        .unwrap();
    let mut streamed = Vec::new();
    ff_drained
        .push_rows(PixelView::from_bytes(&r0, 1, 1, PixelFormat::RGBA8_SRGB).unwrap())
        .unwrap();
    ff_drained.take_output(&mut streamed);
    assert_eq!(streamed.len(), 24);
    ff_drained
        .push_rows(PixelView::from_bytes(&r1, 1, 1, PixelFormat::RGBA8_SRGB).unwrap())
        .unwrap();
    let tail = ff_drained.finish().unwrap();
    streamed.extend_from_slice(tail.data());
    let expected_ff = encode_farbfeld(
        PixelView::from_bytes(
            &[10, 20, 30, 255, 40, 50, 60, 255],
            1,
            2,
            PixelFormat::RGBA8_SRGB,
        )
        .unwrap(),
        &FarbfeldEncoderConfig::new(),
        Unstoppable,
    )
    .unwrap();
    assert_eq!(streamed, expected_ff);

    // 2. QOI capacity-bounded allocation:
    //    - 1x1 black RGB encodes to 23 bytes: cap=22 fails; cap=23 succeeds with capacity <= 23.
    //    - 1x1 non-black RGB encodes to 26 bytes: cap=23 fails cleanly without allocating 26 bytes.
    let black = [0u8, 0, 0];
    let noisy = [100u8, 150, 200];
    let black_view = PixelView::from_bytes(&black, 1, 1, PixelFormat::RGB8_SRGB).unwrap();
    let noisy_view = PixelView::from_bytes(&noisy, 1, 1, PixelFormat::RGB8_SRGB).unwrap();
    let qoi_cap22 = QoiEncoderConfig::new().with_limits(Limits {
        max_memory_bytes: Some(22),
        ..Default::default()
    });
    let qoi_cap23 = QoiEncoderConfig::new().with_limits(Limits {
        max_memory_bytes: Some(23),
        ..Default::default()
    });
    assert!(encode_qoi(black_view.clone(), &qoi_cap22, Unstoppable).is_err());
    let qoi_direct = encode_qoi(black_view.clone(), &qoi_cap23, Unstoppable).unwrap();
    assert_eq!(qoi_direct.len(), 23);
    assert!(
        qoi_direct.capacity() <= 23,
        "QOI direct allocation capacity {} exceeded 23-byte cap",
        qoi_direct.capacity()
    );
    let qoi_one_shot = qoi_cap23
        .clone()
        .job()
        .encoder()
        .unwrap()
        .encode(black_view)
        .unwrap()
        .into_vec();
    assert_eq!(qoi_one_shot.len(), 23);
    assert!(
        qoi_one_shot.capacity() <= 23,
        "QOI one-shot allocation capacity {} exceeded 23-byte cap",
        qoi_one_shot.capacity()
    );
    assert!(
        encode_qoi(noisy_view.clone(), &qoi_cap23, Unstoppable).is_err(),
        "26-byte QOI must fail under 23-byte cap"
    );
    assert!(
        qoi_cap23
            .job()
            .encoder()
            .unwrap()
            .encode(noisy_view)
            .is_err(),
        "26-byte QOI one-shot must fail under 23-byte cap"
    );

    // 3. 1x1 classic ICO simultaneous DIB + file peak:
    //    48-byte DIB (58-byte initial BMP buffer) + 70-byte ICO file coexist (peak 128 B).
    //    70-byte cap MUST fail across direct, one-shot, and row encoder; 128-byte cap succeeds.
    let rgba = [10u8, 20, 30, 255];
    let rgba_view = PixelView::from_bytes(&rgba, 1, 1, PixelFormat::RGBA8_SRGB).unwrap();
    let ico_cap70 = IcoEncoderConfig::new()
        .with_entry_format(IcoEntryFormat::Bitmap)
        .with_limits(Limits {
            max_memory_bytes: Some(70),
            ..Default::default()
        });
    assert!(encode_ico(rgba_view.clone(), &ico_cap70, Unstoppable).is_err());
    assert!(
        ico_cap70
            .clone()
            .job()
            .encoder()
            .unwrap()
            .encode(rgba_view.clone())
            .is_err()
    );
    let ico_decl = EncodeDeclaration::new(1, 1, PixelFormat::RGBA8_SRGB);
    assert!(ico_cap70.job().row_encoder(&ico_decl).is_err());

    let ico_cap128 = IcoEncoderConfig::new()
        .with_entry_format(IcoEntryFormat::Bitmap)
        .with_limits(Limits {
            max_memory_bytes: Some(128),
            ..Default::default()
        });
    let ico_ok = encode_ico(rgba_view.clone(), &ico_cap128, Unstoppable).unwrap();
    assert_eq!(ico_ok.len(), 70);
    assert_eq!(
        ico_cap128
            .job()
            .encoder()
            .unwrap()
            .encode(rgba_view)
            .unwrap()
            .data(),
        ico_ok.as_slice()
    );

    // 4. Classic ICO preflight (`output_info`) vs `decode` with 584-byte Display P3 ICC profile:
    //    wrapper (726 B) + profile (584 B) + raster (4 B) = 1314 B peak.
    //    Caps 730 and 1313 MUST fail BOTH output_info and decode; cap 1314 MUST pass BOTH.
    let p3_png = include_bytes!("fixtures/dib-pillow-display-p3.png");
    let p3_decoded = zenpng::decode(p3_png, &zenpng::PngDecodeConfig::strict(), &Unstoppable)
        .unwrap()
        .pixels;
    let (p3_icc, p3_intent) = match p3_decoded.format().color() {
        ColorSpace::Icc {
            profile, intent, ..
        } => (profile.clone(), *intent),
        other => panic!("expected Display P3 ICC fixture, got {other:?}"),
    };
    let p3_fmt = PixelFormat::new(
        SampleLayout::RGBA8,
        ColorSpace::icc(p3_icc.clone(), 3, AlphaMode::Straight, p3_intent),
    )
    .unwrap();
    let p3_ico = encode_ico(
        PixelView::from_bytes(&[200, 50, 25, 255], 1, 1, p3_fmt).unwrap(),
        &IcoEncoderConfig::new().with_entry_format(IcoEntryFormat::Bitmap),
        Unstoppable,
    )
    .unwrap();
    let expected_peak = (14 + 124 + 4 + p3_icc.len()) + p3_icc.len() + 4;
    for cap in [730u64, expected_peak as u64 - 1] {
        let rl = ResourceLimits::none().with_max_memory(cap);
        assert!(
            IcoDecoderConfig::new()
                .job()
                .with_limits(rl)
                .output_info(&p3_ico)
                .is_err(),
            "profiled classic ICO output_info must fail at cap={cap} (peak={expected_peak})"
        );
        assert!(
            IcoDecoderConfig::new()
                .job()
                .with_limits(rl)
                .decoder(Cow::Borrowed(&p3_ico), &[])
                .and_then(|d| d.decode())
                .is_err(),
            "profiled classic ICO decode must fail at cap={cap} (peak={expected_peak})"
        );
    }
    let exact_rl = ResourceLimits::none().with_max_memory(expected_peak as u64);
    assert!(
        IcoDecoderConfig::new()
            .job()
            .with_limits(exact_rl)
            .output_info(&p3_ico)
            .is_ok(),
        "profiled classic ICO output_info must succeed at exact peak={expected_peak}"
    );
    assert!(
        IcoDecoderConfig::new()
            .job()
            .with_limits(exact_rl)
            .decoder(Cow::Borrowed(&p3_ico), &[])
            .and_then(|d| d.decode())
            .is_ok(),
        "profiled classic ICO decode must succeed at exact peak={expected_peak}"
    );

    // 5. QOI row encoder under tight 25-byte cap never allocates 64 KiB upfront.
    let qoi_decl = EncodeDeclaration::new(1, 1, PixelFormat::RGB8_SRGB);
    assert!(
        QoiEncoderConfig::new()
            .job()
            .with_limits(ResourceLimits::none().with_max_memory(24))
            .row_encoder(&qoi_decl)
            .is_err()
    );
    let mut qoi_row = QoiEncoderConfig::new()
        .job()
        .with_limits(ResourceLimits::none().with_max_memory(25))
        .row_encoder(&qoi_decl)
        .unwrap();
    qoi_row
        .push_rows(PixelView::from_bytes(&black, 1, 1, PixelFormat::RGB8_SRGB).unwrap())
        .unwrap();
    let out = qoi_row.finish().unwrap().into_vec();
    assert_eq!(out.len(), 23);
    assert!(
        out.capacity() <= 25,
        "QOI row encoder capacity {} exceeded cap 25",
        out.capacity()
    );

    // 6. Plain PGM variable RowStream bounds capacity strictly within max_memory_bytes:
    //    1x1 Plain PGM of value 255 is 15 bytes ("P2\n1 1\n255\n" + "255\n").
    #[cfg(feature = "pnm")]
    {
        use zenbitmaps::{PnmEncoderConfig, PnmVariant};
        let pgm_decl = EncodeDeclaration::new(1, 1, PixelFormat::GRAY8_SRGB);
        let px_255 = [255u8];
        let view_255 = PixelView::from_bytes(&px_255, 1, 1, PixelFormat::GRAY8_SRGB).unwrap();

        let mut pgm_too_small = PnmEncoderConfig::new()
            .with_variant(PnmVariant::PlainPgm)
            .job()
            .with_limits(ResourceLimits::none().with_max_memory(14))
            .row_encoder(&pgm_decl)
            .unwrap();
        assert!(
            pgm_too_small.push_rows(view_255.clone()).is_err(),
            "1x1 Plain PGM (15 B) must fail under 14-byte cap"
        );

        let mut pgm_exact = PnmEncoderConfig::new()
            .with_variant(PnmVariant::PlainPgm)
            .job()
            .with_limits(ResourceLimits::none().with_max_memory(15))
            .row_encoder(&pgm_decl)
            .unwrap();
        pgm_exact.push_rows(view_255).unwrap();
        let pgm_out = pgm_exact.finish().unwrap().into_vec();
        assert_eq!(pgm_out.as_slice(), b"P2\n1 1\n255\n255\n");
        assert!(
            pgm_out.capacity() <= 15,
            "Plain PGM row stream capacity {} exceeded 15-byte cap",
            pgm_out.capacity()
        );
    }

    // 7. Variable HDR RLE RowStream bounds output capacity + scratch strictly within cap.
    #[cfg(feature = "hdr")]
    {
        use zenbitmaps::{HdrEncoderConfig, HdrSamplePolicy};
        let hdr_decl = EncodeDeclaration::new(8, 1, PixelFormat::RGB8_SRGB);
        let hdr_px = [128u8; 8 * 3];
        let hdr_view = PixelView::from_bytes(&hdr_px, 8, 1, PixelFormat::RGB8_SRGB).unwrap();
        let hdr_cfg = HdrEncoderConfig::new().with_sample_policy(HdrSamplePolicy::Quantize);
        let mut ref_enc = hdr_cfg.clone().job().row_encoder(&hdr_decl).unwrap();
        ref_enc.push_rows(hdr_view.clone()).unwrap();
        let expected_hdr = ref_enc.finish().unwrap().into_vec();
        // 8x1 scratch = 8*4 = 32 bytes (width*height = 8 < 128 -> no RGB8 LUT).
        let hdr_peak = expected_hdr.len() + 32;

        let mut hdr_under = hdr_cfg
            .clone()
            .job()
            .with_limits(ResourceLimits::none().with_max_memory(hdr_peak as u64 - 1))
            .row_encoder(&hdr_decl)
            .unwrap();
        assert!(
            hdr_under.push_rows(hdr_view.clone()).is_err(),
            "8x1 RLE HDR row stream must reject cap = peak - 1 ({})",
            hdr_peak - 1
        );

        let mut hdr_exact = hdr_cfg
            .job()
            .with_limits(ResourceLimits::none().with_max_memory(hdr_peak as u64))
            .row_encoder(&hdr_decl)
            .unwrap();
        hdr_exact.push_rows(hdr_view).unwrap();
        let hdr_out = hdr_exact.finish().unwrap().into_vec();
        assert_eq!(hdr_out, expected_hdr);
        assert!(
            hdr_out.capacity() + 32 <= hdr_peak,
            "HDR row stream capacity {} + 32 exceeded peak cap {hdr_peak}",
            hdr_out.capacity()
        );

        // 8. Direct and one-shot whole-image HDR (1x1 linear RGB float [0.5, 0.25, 0.125],
        //    Quantize: 99 B header + 4 B flat RGBE = 103 B output + 4 B scratch = 107 B peak).
        let hdr1_px: [f32; 3] = [0.5, 0.25, 0.125];
        let hdr1_view =
            PixelView::from_samples(&hdr1_px, 1, 1, PixelFormat::RGBF32_LINEAR).unwrap();
        let hdr1_cap103 = HdrEncoderConfig::new()
            .with_sample_policy(HdrSamplePolicy::Quantize)
            .with_limits(Limits {
                max_memory_bytes: Some(103),
                ..Default::default()
            });
        assert!(
            encode_hdr(hdr1_view.clone(), &hdr1_cap103, Unstoppable).is_err(),
            "1x1 HDR direct encode must reject 103-byte cap (needs 103 B output + 4 B scratch)"
        );
        assert!(
            hdr1_cap103
                .job()
                .encoder()
                .unwrap()
                .encode(hdr1_view.clone())
                .is_err(),
            "1x1 HDR generic one-shot must reject 103-byte cap"
        );
        let hdr1_cap107 = HdrEncoderConfig::new()
            .with_sample_policy(HdrSamplePolicy::Quantize)
            .with_limits(Limits {
                max_memory_bytes: Some(107),
                ..Default::default()
            });
        let hdr1_direct = encode_hdr(hdr1_view.clone(), &hdr1_cap107, Unstoppable).unwrap();
        assert_eq!(hdr1_direct.len(), 103);
        assert_eq!(hdr1_direct.capacity(), 103);
        let hdr1_one_shot = hdr1_cap107
            .job()
            .encoder()
            .unwrap()
            .encode(hdr1_view)
            .unwrap()
            .into_vec();
        assert_eq!(hdr1_one_shot, hdr1_direct);
        assert_eq!(hdr1_one_shot.capacity(), 103);
    }
}

// ══════════════════════════════════════════════════════════════════════
// Opt-in `convert` feature: exact native errors vs lossless auto-convert
// and explicit lossy opt-in via `zenpixels-convert`
// ══════════════════════════════════════════════════════════════════════

#[cfg(all(
    not(feature = "convert"),
    feature = "bmp",
    feature = "qoi",
    feature = "farbfeld",
    feature = "hdr",
    feature = "ico"
))]
#[test]
fn convert_disabled_errors_list_native_formats_and_opt_in_guidance() {
    use zenbitmaps::{
        BitmapError, BmpEncoderConfig, EncoderConfig as _, FarbfeldEncoderConfig, HdrEncoderConfig,
        HdrSamplePolicy, IcoEncoderConfig, QoiEncoderConfig,
    };
    use zencodec::UnsupportedOperation;

    let gray8 = [128u8];
    let graya8 = [128u8, 200];
    let rgb8 = [10u8, 20, 30];
    let rgb16 = [1000u16, 2000, 3000];

    let cases: [(&str, Result<zenbitmaps::EncodeOutput, _>); 5] = [
        (
            "qoi gray8",
            QoiEncoderConfig::new()
                .encode(PixelView::from_bytes(&gray8, 1, 1, PixelFormat::GRAY8_SRGB).unwrap()),
        ),
        (
            "bmp graya8",
            BmpEncoderConfig::new()
                .encode(PixelView::from_bytes(&graya8, 1, 1, PixelFormat::GRAYA8_SRGB).unwrap()),
        ),
        (
            "ico rgb8",
            IcoEncoderConfig::new()
                .encode(PixelView::from_bytes(&rgb8, 1, 1, PixelFormat::RGB8_SRGB).unwrap()),
        ),
        (
            "hdr gray8",
            HdrEncoderConfig::new()
                .with_sample_policy(HdrSamplePolicy::Quantize)
                .encode(PixelView::from_bytes(&gray8, 1, 1, PixelFormat::GRAY8_SRGB).unwrap()),
        ),
        (
            "farbfeld rgb16",
            FarbfeldEncoderConfig::new()
                .encode(PixelView::from_samples(&rgb16, 1, 1, PixelFormat::RGB16_SRGB).unwrap()),
        ),
    ];

    for (label, res) in cases {
        let err = res.expect_err(&format!("{label}: must fail without `convert` feature"));
        assert!(
            matches!(
                bitmap_err(&err),
                Some(BitmapError::UnsupportedOperation(
                    UnsupportedOperation::PixelFormat
                ))
            ),
            "{label}: expected UnsupportedOperation::PixelFormat, got {err:?}"
        );
        let msg = err.to_string();
        assert!(
            msg.contains("accepted native formats:"),
            "{label}: error should list accepted native formats, got: {msg}"
        );
        assert!(
            msg.contains("convert"),
            "{label}: error should mention the `convert` feature, got: {msg}"
        );
        assert!(
            msg.contains("ConvertPolicy::permissive()"),
            "{label}: error should mention `ConvertPolicy::permissive()` for lossy opt-in, got: {msg}"
        );
    }
}

#[cfg(all(
    feature = "convert",
    feature = "bmp",
    feature = "qoi",
    feature = "farbfeld",
    feature = "hdr",
    feature = "ico"
))]
#[test]
fn convert_enabled_adapts_lossless_and_rejects_lossy_with_opt_in_guidance() {
    use zenbitmaps::{
        BitmapError, BmpDecoderConfig, BmpEncoderConfig, DecoderConfig as _, EncodeJob as _,
        Encoder as _, EncoderConfig as _, FarbfeldDecoderConfig, FarbfeldEncoderConfig,
        HdrEncoderConfig, HdrSamplePolicy, IcoDecoderConfig, IcoEncoderConfig, QoiDecoderConfig,
        QoiEncoderConfig, ResourceLimits,
    };
    use zencodec::UnsupportedOperation;
    use zenpixels_convert::{ConvertPolicy, PixelConvertExt as _};

    // 1. Lossless auto-conversion succeeds across codecs and preserves exact values.
    let gray8 = [77u8, 200];
    let qoi = QoiEncoderConfig::new()
        .encode(PixelView::from_bytes(&gray8, 2, 1, PixelFormat::GRAY8_SRGB).unwrap())
        .expect("GRAY8 -> QOI RGB8 is lossless under `convert`");
    let qoi_dec = QoiDecoderConfig::new().decode(qoi.data()).unwrap();
    assert_eq!(qoi_dec.pixel_format(), &PixelFormat::RGB8_SRGB);
    assert_eq!(qoi_dec.pixels().row(0), &[77, 77, 77, 200, 200, 200]);

    let graya8 = [55u8, 128, 210, 0];
    let bmp = BmpEncoderConfig::new()
        .encode(PixelView::from_bytes(&graya8, 2, 1, PixelFormat::GRAYA8_SRGB).unwrap())
        .expect("GRAYA8 -> BMP RGBA8 is lossless under `convert`");
    let bmp_dec = BmpDecoderConfig::new().decode(bmp.data()).unwrap();
    assert_eq!(bmp_dec.pixel_format(), &PixelFormat::RGBA8_SRGB);
    assert_eq!(
        bmp_dec.pixels().row(0),
        &[55, 55, 55, 128, 210, 210, 210, 0]
    );

    let rgb8 = [10u8, 20, 30, 40, 50, 60];
    let ico = IcoEncoderConfig::new()
        .encode(PixelView::from_bytes(&rgb8, 2, 1, PixelFormat::RGB8_SRGB).unwrap())
        .expect("RGB8 -> ICO RGBA8 is lossless under `convert`");
    let ico_dec = IcoDecoderConfig::new().decode(ico.data()).unwrap();
    assert_eq!(ico_dec.pixel_format(), &PixelFormat::RGBA8_SRGB);
    assert_eq!(ico_dec.pixels().row(0), &[10, 20, 30, 255, 40, 50, 60, 255]);

    let rgb16: [u16; 3] = [1000, 20000, 65000];
    let ff = FarbfeldEncoderConfig::new()
        .encode(PixelView::from_samples(&rgb16, 1, 1, PixelFormat::RGB16_SRGB).unwrap())
        .expect("RGB16 -> Farbfeld RGBA16 is lossless under `convert`");
    let ff_dec = FarbfeldDecoderConfig::new().decode(ff.data()).unwrap();
    assert_eq!(ff_dec.pixel_format(), &PixelFormat::RGBA16_SRGB);
    assert_eq!(
        ff_dec.pixels().row(0),
        bytemuck::cast_slice(&[1000u16, 20000, 65000, 65535])
    );

    // Lossless conversion still enforces max_memory_bytes before allocating the staging buffer.
    let big_gray = vec![42u8; 64 * 64];
    assert!(
        QoiEncoderConfig::new()
            .job()
            .with_limits(ResourceLimits::none().with_max_memory(100))
            .encoder()
            .unwrap()
            .encode(PixelView::from_bytes(&big_gray, 64, 64, PixelFormat::GRAY8_SRGB).unwrap())
            .is_err(),
        "lossless encode conversion must respect max_memory_bytes"
    );

    // 2. Lossy conversions are STILL rejected even with `convert` enabled,
    //    and the error points callers to explicit `ConvertPolicy::permissive()`.
    let rgba16: [u16; 4] = [1000, 20000, 65000, 32768];
    let rgba16_view = PixelView::from_samples(&rgba16, 1, 1, PixelFormat::RGBA16_SRGB).unwrap();
    let rgbf32: [f32; 3] = [0.5, 0.25, 0.125];
    let rgbf32_view = PixelView::from_samples(&rgbf32, 1, 1, PixelFormat::RGBF32_LINEAR).unwrap();
    let rgba8_translucent = [10u8, 20, 30, 128];
    let rgba8_view =
        PixelView::from_bytes(&rgba8_translucent, 1, 1, PixelFormat::RGBA8_SRGB).unwrap();

    for (label, res) in [
        (
            "bmp rgba16",
            BmpEncoderConfig::new().encode(rgba16_view.clone()),
        ),
        (
            "qoi rgba16",
            QoiEncoderConfig::new().encode(rgba16_view.clone()),
        ),
        ("qoi rgbf32", QoiEncoderConfig::new().encode(rgbf32_view)),
        (
            "hdr translucent rgba8",
            HdrEncoderConfig::new()
                .with_sample_policy(HdrSamplePolicy::Quantize)
                .encode(rgba8_view),
        ),
    ] {
        let err = res.expect_err(&format!(
            "{label}: lossy encode must still fail under `convert`"
        ));
        assert!(
            matches!(
                bitmap_err(&err),
                Some(BitmapError::UnsupportedOperation(
                    UnsupportedOperation::PixelFormat
                ))
            ),
            "{label}: expected UnsupportedOperation::PixelFormat, got {err:?}"
        );
        let msg = err.to_string();
        assert!(
            msg.contains("ConvertPolicy::permissive()"),
            "{label}: lossy error should point to `ConvertPolicy::permissive()`, got: {msg}"
        );
    }

    // 3. Explicit lossy opt-in via `zenpixels-convert` (`ConvertPolicy::permissive()`) works end-to-end.
    let converted = rgba16_view
        .convert_to(&PixelFormat::RGB8_SRGB, &ConvertPolicy::permissive())
        .expect("explicit permissive conversion from RGBA16 -> RGB8");
    let bmp_lossy = BmpEncoderConfig::new()
        .encode(converted.as_view())
        .expect("encoding explicitly converted RGB8 BMP must succeed");
    let bmp_lossy_dec = BmpDecoderConfig::new().decode(bmp_lossy.data()).unwrap();
    assert_eq!(bmp_lossy_dec.pixel_format(), &PixelFormat::RGB8_SRGB);
}
