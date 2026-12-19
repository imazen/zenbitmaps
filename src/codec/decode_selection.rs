//! Lossless layout preferences for native bitmap samples.
use enough::Stop;
use whereat::At;
use zencodec::CodecError;
use zencodec::decode::{BatchMeta, DecodeOutput, DecodeRowSink, RowStrip, StepError};
use zenpixels::{
    AlphaMode, ColorSpace, PixelBuf, PixelFormat, PixelView, PixelViewMut, SampleClaims,
};
use zenpixels_convert::{ConvertPolicy, RowPlan};

use super::buffer_err_to_bitmap;
use crate::{BitmapError, Limits};

const TARGETS: &[PixelFormat] = &[
    PixelFormat::RGB8_SRGB,
    PixelFormat::RGBA8_SRGB,
    PixelFormat::BGRA8_SRGB,
    PixelFormat::GRAY8_SRGB,
    PixelFormat::GRAYA8_SRGB,
    PixelFormat::RGB16_SRGB,
    PixelFormat::RGBA16_SRGB,
    PixelFormat::GRAY16_SRGB,
    crate::PixelLayout::GRAYA16_SRGB,
    PixelFormat::RGBF32_LINEAR,
    PixelFormat::RGBAF32_LINEAR,
    PixelFormat::GRAYF32_LINEAR,
];

fn plan(source: &PixelFormat, preferred: &[PixelFormat]) -> Option<RowPlan> {
    // Selection uses header facts so ordinary and incremental decode make the
    // same choice before any rows are available.
    let mut layout_fallback = None;
    for preference in preferred {
        if matches!(
            source.color(),
            ColorSpace::Icc { .. } | ColorSpace::Untagged { .. }
        ) && preference.color().clone().with_alpha(source.alpha()) != *source.color()
        {
            continue;
        }
        let selection = zencodec::decode::negotiate_pixel_format_from_source_with(
            source,
            core::slice::from_ref(preference),
            TARGETS,
            SampleClaims::NONE,
            zencodec::decode::DecodeNegotiationPolicy::LosslessOnly,
        );
        let Some(selection) = selection.filter(|choice| choice.matched_preference) else {
            continue;
        };
        if selection.spec.layout() == source.layout() {
            if preference.color().clone().with_alpha(source.alpha()) == *source.color() {
                return None;
            }
            continue;
        }
        if let Some(plan) = build_plan(source, selection.spec) {
            let destination = plan.destination_format();
            if preference.color().clone().with_alpha(destination.alpha()) == *destination.color() {
                return Some(plan);
            }
            // Layout-only preferences have historically retained source color.
            // Prefer an exact color match before using that compatibility path.
            if layout_fallback.is_none() {
                layout_fallback = Some(plan);
            }
        }
    }
    layout_fallback
}

fn build_plan(source: &PixelFormat, target: &PixelFormat) -> Option<RowPlan> {
    let destination = if source.order().is_gray_family() == target.order().is_gray_family() {
        source
            .with_layout_adapting_alpha(target.layout(), AlphaMode::Opaque)
            .ok()?
    } else {
        // Gray-to-RGB replication keeps the original transfer and range.
        let mut color = target
            .color()
            .clone()
            .with_transfer(source.transfer()?)
            .with_range(source.color().range()?);
        if target.order().has_alpha_slot() {
            let alpha = if source.order().has_alpha_slot() {
                source.alpha()
            } else {
                AlphaMode::Opaque
            };
            color = color.with_alpha(alpha);
        }
        PixelFormat::new(target.layout(), color).ok()?
    };
    RowPlan::build(source, destination, &ConvertPolicy::codec_fit(), None).ok()
}

fn check_memory(
    plan: &RowPlan,
    width: u32,
    height: u32,
    limits: Option<&Limits>,
) -> Result<(), At<CodecError>> {
    let per_pixel = plan.source_format().layout().bytes_per_pixel()
        + plan.destination_format().layout().bytes_per_pixel();
    let color_bytes = match plan.source_format().color() {
        ColorSpace::Icc { profile, .. } => profile.len(),
        _ => 0,
    };
    let bytes = (width as usize)
        .checked_mul(height as usize)
        .and_then(|pixels| pixels.checked_mul(per_pixel))
        .and_then(|pixels| pixels.checked_add(color_bytes))
        .ok_or(BitmapError::DimensionsTooLarge { width, height })?;
    crate::limits::check_output_size(bytes, limits).map_err(CodecError::of)
}

fn buffer<'a>(
    slot: &'a mut Option<PixelBuf>,
    width: u32,
    height: u32,
    format: &PixelFormat,
) -> Result<&'a mut PixelBuf, At<CodecError>> {
    if slot.as_ref().is_none_or(|buf| buf.height() < height) {
        *slot = Some(
            PixelBuf::new(width, height, format.clone())
                .map_err(buffer_err_to_bitmap)
                .map_err(CodecError::of)?,
        );
    }
    Ok(slot.as_mut().expect("buffer allocated"))
}

fn convert(
    plan: &RowPlan,
    source: &PixelView<'_>,
    destination: &mut PixelViewMut<'_>,
    stop: &dyn Stop,
    extra_stop: &dyn Stop,
) -> Result<(), At<CodecError>> {
    const PIXELS_PER_BATCH: usize = 4096;
    let width = source.width() as usize;
    let source_bpp = source.format().layout().bytes_per_pixel();
    let destination_bpp = destination.format().layout().bytes_per_pixel();
    for y in 0..source.height() {
        let src = source.row(y);
        let dst = destination.row_mut(y);
        for x in (0..width).step_by(PIXELS_PER_BATCH) {
            stop.check().map_err(BitmapError::from)?;
            extra_stop.check().map_err(BitmapError::from)?;
            let count = (width - x).min(PIXELS_PER_BATCH) as u32;
            plan.convert_row(
                &src[x * source_bpp..],
                &mut dst[x * destination_bpp..],
                count,
            )
            .map_err(|e| BitmapError::InvalidData(alloc::string::ToString::to_string(&e)))?;
        }
    }
    Ok(())
}

pub(super) fn negotiate_bitmap_output(
    output: DecodeOutput,
    preferred: &[PixelFormat],
    limits: Option<&Limits>,
    stop: &dyn Stop,
) -> Result<DecodeOutput, At<CodecError>> {
    let Some(plan) = plan(output.pixel_format(), preferred) else {
        return Ok(output);
    };
    let (source, details) = output.into_parts();
    let width = source.width();
    let height = source.height();
    check_memory(&plan, width, height, limits)?;
    stop.check().map_err(BitmapError::from)?;
    let mut target = PixelBuf::new(width, height, plan.destination_format().clone())
        .map_err(buffer_err_to_bitmap)
        .map_err(CodecError::of)?;
    convert(
        &plan,
        &source.as_view(),
        &mut target.as_view_mut(),
        stop,
        &enough::Unstoppable,
    )?;
    let mut claims = plan.output_claims();
    if source.format().layout().sample() == target.format().layout().sample() {
        claims.depth = source.attached_claims().depth.or(claims.depth);
    }
    target.assume_claims(claims);
    Ok(DecodeOutput::from_parts(target, details))
}

/// Scratch rasters for the negotiated row path. Native delivery still writes
/// directly into the sink and allocates neither scratch raster.
pub(super) struct DecodeRowConversion {
    plan: RowPlan,
    native: Option<PixelBuf>,
    converted: Option<PixelBuf>,
}

impl DecodeRowConversion {
    pub(super) fn new(
        source: &PixelFormat,
        preferred: &[PixelFormat],
        width: u32,
        height: u32,
        limits: Option<&Limits>,
    ) -> Result<Option<Self>, At<CodecError>> {
        let Some(plan) = plan(source, preferred) else {
            return Ok(None);
        };
        check_memory(&plan, width, height, limits)?;
        Ok(Some(Self {
            plan,
            native: None,
            converted: None,
        }))
    }

    pub(super) fn format(&self) -> &PixelFormat {
        self.plan.destination_format()
    }

    #[cfg(any(feature = "qoi", feature = "hdr", feature = "tga"))]
    pub(super) fn pull<'a>(
        &'a mut self,
        rows: PixelView<'_>,
        stop: &dyn Stop,
    ) -> Result<PixelView<'a>, At<CodecError>> {
        convert_to_buffer(
            &self.plan,
            &mut self.converted,
            rows,
            stop,
            &enough::Unstoppable,
        )
    }

    #[cfg_attr(
        not(any(
            feature = "pnm",
            feature = "farbfeld",
            feature = "bmp",
            feature = "tga",
            feature = "hdr"
        )),
        allow(dead_code)
    )]
    pub(super) fn push(
        &mut self,
        sink: &mut dyn DecodeRowSink,
        y: u32,
        rows: PixelView<'_>,
        stops: (&dyn Stop, &dyn Stop),
    ) -> Result<(), StepError<At<CodecError>>> {
        let rows = convert_to_buffer(&self.plan, &mut self.converted, rows, stops.0, stops.1)
            .map_err(StepError::Codec)?;
        sink.push_rows(BatchMeta::final_rows(y), rows)
            .map_err(StepError::Sink)
    }
}

fn convert_to_buffer<'a>(
    plan: &RowPlan,
    scratch: &'a mut Option<PixelBuf>,
    rows: PixelView<'_>,
    stop: &dyn Stop,
    extra_stop: &dyn Stop,
) -> Result<PixelView<'a>, At<CodecError>> {
    let target = buffer(
        scratch,
        rows.width(),
        rows.height(),
        plan.destination_format(),
    )?;
    let mut view = target.as_view_mut();
    convert(plan, &rows, &mut view, stop, extra_stop)?;
    target.assume_claims(plan.output_claims());
    target
        .as_view()
        .sub_rows(0, rows.height())
        .map_err(buffer_err_to_bitmap)
        .map_err(CodecError::of)
}

pub(super) fn decode_rows<T>(
    conversion: Option<&mut DecodeRowConversion>,
    sink: &mut dyn DecodeRowSink,
    strip: RowStrip,
    native_format: &PixelFormat,
    stops: (&dyn Stop, &dyn Stop),
    decode: impl FnOnce(&mut PixelViewMut<'_>) -> Result<T, StepError<At<CodecError>>>,
) -> Result<T, StepError<At<CodecError>>> {
    let Some(conversion) = conversion else {
        let mut dst = sink
            .provide_next_buffer(strip, native_format)
            .map_err(StepError::Sink)?;
        return decode(&mut dst);
    };
    let native = buffer(
        &mut conversion.native,
        strip.width,
        strip.height,
        native_format,
    )
    .map_err(StepError::Codec)?;
    let value = decode(&mut native.as_view_mut())?;
    let rows = native
        .as_view()
        .sub_rows(0, strip.height)
        .map_err(buffer_err_to_bitmap)
        .map_err(|e| StepError::Codec(CodecError::of(e)))?;
    let rows = convert_to_buffer(
        &conversion.plan,
        &mut conversion.converted,
        rows,
        stops.0,
        stops.1,
    )
    .map_err(StepError::Codec)?;
    sink.push_rows(BatchMeta::final_rows(strip.y), rows)
        .map_err(StepError::Sink)?;
    Ok(value)
}
