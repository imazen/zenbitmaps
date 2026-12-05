// The bitmap adapters have one bitstream configuration for a given image and
// job. Their limits only gate admission. zencodec's default parameter resolver
// checks unsupported effort, alpha quality and foreign custom params, and
// reports adjustments for ignored hints.
macro_rules! fixed_bitmap_operating_point {
    ($fingerprint:literal, $label:literal, $decode_cost:literal) => {
        fn try_with_decode_complexity(
            mut self,
            tier: zencodec::encode::DecodeComplexity,
        ) -> Result<Self, zencodec::encode::DecodeComplexityError> {
            if !self.supported_decode_complexities()[0].matches(tier) {
                return Err(zencodec::encode::DecodeComplexityError::Unsupported);
            }
            self.decode_complexity = Some(tier);
            Ok(self)
        }

        fn decode_complexity(&self) -> Option<zencodec::encode::DecodeComplexity> {
            self.decode_complexity
        }

        fn supported_decode_complexities(
            &self,
        ) -> alloc::borrow::Cow<'static, [zencodec::encode::DecodeComplexityOption]> {
            use zencodec::encode::{DecodeComplexity, DecodeComplexityOption, DecodeComplexitySet};

            // Coarse single-core estimates relative to baseline JPEG = 1.0.
            static OPTIONS: [DecodeComplexityOption; 1] =
                [
                    DecodeComplexityOption::new(DecodeComplexity::Fastest, $label)
                        .with_aliases(DecodeComplexitySet::ALL)
                        .with_decode_cost($decode_cost),
                ];
            alloc::borrow::Cow::Borrowed(&OPTIONS)
        }

        fn try_resolve_operating_point(
            &self,
            _image: &zencodec::estimate::ImageCharacteristics,
        ) -> Result<zencodec::encode::OperatingPoint, zencodec::encode::EncodeParamsError> {
            let options = self.supported_decode_complexities();
            let option = &options[0];
            // The format tag uniquely identifies the sole resolved bitstream
            // configuration. All requested tiers select this same setting.
            let mut point = zencodec::encode::OperatingPoint::new(option.tier())
                .with_resolved_fingerprint(u64::from_be_bytes(*$fingerprint))
                .with_decode_cost($decode_cost)
                .with_relative_file_size(1.0);
            if let Some(tier) = self.decode_complexity() {
                point = point.with_requested_decode_complexity(tier);
            }
            if let Some(fidelity) = self.resolved_target_fidelity() {
                point = point.with_effective_fidelity(fidelity);
            }
            Ok(point)
        }
    };
}

pub(super) use fixed_bitmap_operating_point;
