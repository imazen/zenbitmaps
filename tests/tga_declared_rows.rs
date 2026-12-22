#![cfg(feature = "tga")]
#[path = "support/pixels.rs"]
mod pixel_fixtures;

use zenbitmaps::TgaEncoderConfig;
use zencodec::encode::{EncodeDeclaration, EncodeJob, Encoder, EncoderConfig, RowEncoder};
use zenpixels::{PixelFormat, PixelView, formats};

fn pixels() -> PixelView<'static> {
    PixelView::new(
        &[1, 2, 3, 4, 5, 6, 199, 199, 199, 7, 8, 9, 10, 11, 12],
        2,
        2,
        9,
        &formats::RGB8_SRGB,
    )
    .unwrap()
}

fn row_encoder(
    w: u32,
    h: u32,
) -> Result<zenbitmaps::TgaRowEncoder, whereat::At<zencodec::CodecError>> {
    let decl = EncodeDeclaration::new(w, h, PixelFormat::RGB8_SRGB);
    TgaEncoderConfig::new().job().row_encoder(&decl)
}

#[test]
fn declared_tga_rejects_incomplete_rows() {
    let mut e = row_encoder(2, 3).unwrap();
    e.push_rows(pixels()).unwrap();
    assert!(e.finish().is_err());
}

#[test]
fn declared_tga_checks_before_mutating_and_preserves_strided_samples() {
    let want = TgaEncoderConfig::new()
        .job()
        .encoder()
        .unwrap()
        .encode(pixels())
        .unwrap()
        .into_vec();
    assert!(row_encoder(65536, 1).is_err());
    let mut e = row_encoder(2, 2).unwrap();
    assert!(
        e.push_rows(PixelView::new(&[1, 2, 3], 1, 1, 3, &formats::RGB8_SRGB).unwrap())
            .is_err()
    );
    assert!(e.push_rows(pixels()).is_err());
    assert!(e.finish().is_err());
    let mut e = row_encoder(2, 2).unwrap();
    e.push_rows(pixels()).unwrap();
    assert_eq!(e.finish().unwrap().into_vec(), want);
    let mut e = row_encoder(2, 2).unwrap();
    e.push_rows(pixels()).unwrap();
    assert!(e.push_rows(pixels()).is_err());
    assert!(e.finish().is_err());
}

#[test]
fn declared_tga_runs_shared_conformance() {
    zencodec_testkit::check_streaming_output_honesty(
        TgaEncoderConfig::new(),
        zenbitmaps::TgaDecoderConfig::new(),
        &zencodec_testkit::TestImage::rgb8_gradient(5, 4),
    )
    .unwrap();
}

#[test]
fn row_boundaries_preserve_the_retained_pulse_reason() {
    use std::sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    };
    use zencodec::how_far::{Child, Execution, PhaseSpec, PlanError, Pulse, Report};
    struct Deadline(Arc<AtomicBool>);
    impl enough::Stop for Deadline {
        fn check(&self) -> Result<(), enough::StopReason> {
            if self.0.load(Ordering::Relaxed) {
                Err(enough::StopReason::TimedOut)
            } else {
                Ok(())
            }
        }
    }
    impl Report for Deadline {
        fn advance(&self, _: u64) {}
    }
    impl Pulse for Deadline {
        fn split(&self, _: Execution, _: &[PhaseSpec<'_>]) -> Result<Vec<Child<'_>>, PlanError> {
            Err(PlanError::Unsupported)
        }
    }
    let decl = EncodeDeclaration::new(2, 2, PixelFormat::RGB8_SRGB);
    for stage in 0..3 {
        let expired = Arc::new(AtomicBool::new(false));
        let job = TgaEncoderConfig::new()
            .job()
            .with_pulse(zencodec::SharedPulse::new(Deadline(expired.clone())));
        let err = match stage {
            0 => {
                expired.store(true, Ordering::Relaxed);
                job.row_encoder(&decl).err().unwrap()
            }
            1 => {
                let mut e = job.row_encoder(&decl).unwrap();
                expired.store(true, Ordering::Relaxed);
                e.push_rows(pixels()).unwrap_err()
            }
            _ => {
                let mut e = job.row_encoder(&decl).unwrap();
                e.push_rows(pixels()).unwrap();
                expired.store(true, Ordering::Relaxed);
                e.finish().unwrap_err()
            }
        };
        assert_eq!(
            err.error().category(),
            zencodec::ErrorCategory::Stopped(enough::StopReason::TimedOut)
        );
    }
}

#[cfg(feature = "convert")]
#[test]
fn declared_tga_compacts_gray_rgba_like_one_shot() {
    let data = [30, 30, 30, 0, 40, 40, 40, 40];
    let pixels = PixelView::new(&data, 2, 1, 8, &formats::RGBA8_SRGB).unwrap();
    let job = || TgaEncoderConfig::new().job();
    let direct = job().encoder().unwrap().encode(pixels.clone()).unwrap();
    let decl = EncodeDeclaration::new(2, 1, PixelFormat::RGBA8_SRGB);
    let mut rows = job().row_encoder(&decl).unwrap();
    rows.push_rows(pixels).unwrap();
    assert_eq!(direct.data()[16], 16);
    assert_eq!(rows.finish().unwrap().data(), direct.data());
}

#[cfg(feature = "inventory")]
#[test]
fn tga_inventory_accounts_for_gray_alpha_pairs() {
    use enough::Unstoppable;
    use zenbitmaps::TgaDecoderConfig;
    use zencodec::ResourceLimits;
    use zencodec::decode::{DecodeJob, DecoderConfig};

    let file = crate::pixel_fixtures::encode_tga(
        &[33, 19],
        1,
        1,
        zenpixels::SampleLayout::GRAYA8,
        Unstoppable,
    )
    .unwrap();
    let inventory = TgaDecoderConfig::new()
        .job()
        .with_limits(ResourceLimits::none().with_max_memory(1))
        .inventory(&file)
        .unwrap();
    assert!(inventory.parts().iter().any(|part| {
        part.detail()
            .is_some_and(|detail| detail.contains("output size 2 bytes exceeds memory limit 1"))
    }));
}
