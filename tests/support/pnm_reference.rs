//! Shared Netpbm and PFM checks for the two public entry points.

use super::delivery::check_delivery;
use super::pnm_codec;
use pnm_codec::Unstoppable;
use zenpixels::PixelFormat;

macro_rules! pnm_fixture {
    ($name:literal) => {
        &include_bytes!(concat!("../fixtures/variants/", $name))[..]
    };
}

#[test]
fn scaled_pfm_netpbm_reference_files() {
    use pnm_codec::{
        DecoderConfig as _, EncoderConfig as _, PfmByteOrder, PfmOptions, PfmScaleConvention,
        PnmDecoderConfig, PnmEncoderConfig,
    };
    let expected = [0.125f32, 0.375, 0.625, 0.875].map(f32::to_ne_bytes);
    for (file, order) in [
        (pnm_fixture!("pfm-big-scale2.pfm"), PfmByteOrder::BigEndian),
        (
            pnm_fixture!("pfm-little-scale2.pfm"),
            PfmByteOrder::LittleEndian,
        ),
    ] {
        let convention = PfmScaleConvention::Netpbm;
        let dec_cfg = PnmDecoderConfig::new().with_pfm_scale_convention(convention);
        let image = dec_cfg.decode(file).unwrap();
        assert_eq!((image.width(), image.height()), (2, 2));
        assert_eq!(image.pixel_format(), &PixelFormat::GRAYF32_LINEAR);
        assert_eq!(
            image.pixels().as_contiguous_bytes().unwrap(),
            expected.as_flattened()
        );

        let options = PfmOptions::new()
            .with_byte_order(order)
            .with_scale_convention(convention)
            .try_with_scale(2.0)
            .unwrap();
        let enc_cfg = PnmEncoderConfig::new().with_pfm_options(options);
        let encoded = enc_cfg.encode(image.pixels()).unwrap();
        // PFM permits equivalent decimal spellings of the scale.
        assert_eq!(
            &encoded.data()[encoded.len() - 16..],
            &file[file.len() - 16..]
        );
        check_delivery(
            pnm_codec::PnmDecoderConfig::new().with_pfm_scale_convention(convention),
            file,
            image.pixels(),
        );
        #[cfg(feature = "inventory")]
        {
            use zencodec::decode::{DecodeJob, DecoderConfig};
            use zencodec::inventory::Disposition;

            let inventory = pnm_codec::PnmDecoderConfig::new()
                .job()
                .inventory(file)
                .unwrap();
            let pixels = inventory
                .parts()
                .iter()
                .find(|part| part.disposition() == Disposition::ImageData)
                .unwrap();
            assert_eq!(pixels.range(), (file.len() as u64 - 16)..file.len() as u64);
        }
    }
}

#[test]
fn pfm_refuses_a_scale_that_loses_a_sample() {
    use pnm_codec::{BitmapError, EncoderConfig as _, PfmOptions, PnmEncoderConfig};
    let format = PixelFormat::GRAYF32_LINEAR;
    let smallest = f32::from_bits(1).to_ne_bytes();
    let view = zenpixels::PixelView::from_bytes(&smallest, 1, 1, &format).unwrap();
    let half_on_wire = PfmOptions::default().try_with_scale(2.0).unwrap();
    let cfg = PnmEncoderConfig::new().with_pfm_options(half_on_wire);
    let err = cfg.encode(view).unwrap_err();
    assert!(matches!(
        err.error()
            .detail()
            .and_then(|d| d.downcast_ref::<BitmapError>()),
        Some(BitmapError::InvalidData(_))
    ));
    for scale in [0.0, f32::NAN, f32::INFINITY] {
        assert!(PfmOptions::new().try_with_scale(scale).is_err());
    }
}

#[test]
fn pam_reference_sequence_with_interleaved_and_wide_frames() {
    use pnm_codec::pnm::decode_pam_next_codes;
    let mut remaining = pnm_fixture!("pam-wide-sequence.pam");
    let (info, codes) = decode_pam_next_codes(&mut remaining, None, Unstoppable)
        .unwrap()
        .unwrap();
    assert_eq!(
        (info.width(), info.height(), info.depth(), info.maxval()),
        (2, 2, 257, 4095)
    );
    assert_eq!(info.tuple_type(), "SPECTRAL");
    assert_eq!((codes.width(), codes.height()), (514, 2));
    let words = codes
        .as_view()
        .as_contiguous_bytes()
        .unwrap()
        .as_chunks::<2>()
        .0;
    for (index, &word) in words.iter().enumerate() {
        assert_eq!(u16::from_ne_bytes(word), ((index * 253) % 4096) as u16);
    }
    let (info, codes) = decode_pam_next_codes(&mut remaining, None, Unstoppable)
        .unwrap()
        .unwrap();
    assert_eq!((info.width(), info.height(), info.depth()), (1, 1, 1));
    assert_eq!(codes.row(0), 0x1234u16.to_ne_bytes());
    assert!(
        decode_pam_next_codes(&mut remaining, None, Unstoppable)
            .unwrap()
            .is_none()
    );
}
