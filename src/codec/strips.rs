//! Incremental (sans-I/O) decoding shared by the raw bitmap formats.
//!
//! A [`StripFormat`] says where a file's rows are and how to decode a run of
//! them directly into the sink's pixel buffer (zero intermediate strip
//! allocation and zero redundant copies); [`StripDecoder`] runs zencodec's
//! `step` protocol over it. Three body shapes cover all formats:
//!
//! - [`Body::Rows`]: fixed-size rows (PNM binary, PFM, farbfeld, uncompressed
//!   BMP, uncompressed TGA). Binary P5/P6/P7 U8 maxval=255 sets
//!   `borrowed_passthrough: true` and delivers borrowed slices straight via
//!   `sink.push_rows` (0 allocations, 0 copies into forwarding sinks). All
//!   other fixed-row formats decode directly into `sink.provide_next_buffer`.
//!   Top-down files are read forward with `AtLeast` one row; bottom-up files
//!   (PFM, bottom-up BMP, bottom-up TGA) are read as exact `Range`s from the
//!   end, so a random-access source never holds more than one strip.
//! - [`Body::VarRows`]: variable-length rows with a bounded worst case (HDR
//!   scanlines, top-down RLE TGA). The decoder asks for one worst-case row and
//!   decodes every guaranteed row straight into `sink.provide_next_buffer`.
//! - [`Body::Whole`]: formats whose rows cannot be located or decoded without
//!   the rest of the file (ASCII PNM, BMP RLE/Permissive, bottom-up RLE TGA).

use enough::Stop;
use whereat::At;
use zencodec::decode::{
    BatchMeta, DecodeRowSink, Event, IncrementalDecode, Input, InputRequest, MetadataUpdate,
    OutputInfo, Progress, RowStrip, StepError,
};
use zencodec::{CodecError, ImageInfo};
use zenpixels::{PixelBuf, PixelFormat, PixelView, PixelViewMut};

use super::decode_selection::{DecodeRowConversion, decode_rows};
use crate::Limits;
use crate::error::BitmapError;

/// Output bytes per strip handed to the sink, at most (a single row is
/// always allowed).
const STRIP_TARGET_BYTES: usize = 256 * 1024;

/// Where a file's pixel rows are.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Body {
    /// Fixed-size rows starting at `data_offset`.
    #[cfg_attr(
        not(any(
            feature = "pnm",
            feature = "farbfeld",
            feature = "bmp",
            feature = "tga"
        )),
        allow(dead_code)
    )]
    Rows {
        data_offset: u64,
        row_bytes: usize,
        /// The file stores the last row first.
        bottom_up: bool,
        /// When true (top-down binary P5/P6/P7 U8 maxval=255), file bytes
        /// already match the emitted `PixelFormat` and are pushed straight to
        /// `sink.push_rows` without borrowing a mutable buffer or copying.
        borrowed_passthrough: bool,
    },
    /// Variable-length rows starting at `data_offset`, none longer than
    /// `worst_row_bytes`.
    #[cfg_attr(not(any(feature = "hdr", feature = "tga")), allow(dead_code))]
    VarRows {
        data_offset: u64,
        worst_row_bytes: usize,
    },
    /// Decoded by the one-shot path from the complete file.
    #[cfg_attr(
        not(any(
            feature = "pnm",
            feature = "bmp",
            feature = "tga",
            feature = "hdr",
            feature = "ico"
        )),
        allow(dead_code)
    )]
    Whole,
}

/// A parsed header.
pub(crate) struct Geometry {
    pub width: u32,
    pub height: u32,
    /// Native format of decoded rows (unused for [`Body::Whole`]).
    pub format: PixelFormat,
    pub info: ImageInfo,
    pub body: Body,
}

struct BothStops<'a>(&'a dyn Stop, &'a dyn Stop);

impl Stop for BothStops<'_> {
    fn check(&self) -> Result<(), enough::StopReason> {
        self.0.check()?;
        self.1.check()
    }
}

/// One raw bitmap format, as the strip decoder sees it.
pub(crate) trait StripFormat: Send + 'static {
    /// Parse the header from the first bytes of the file, running the same
    /// validation and limit checks the one-shot decoder runs before it
    /// reads pixels. `Ok(None)` means `prefix` is too short to decide and
    /// more bytes may follow (`at_end` is false).
    fn geometry(
        &mut self,
        prefix: &[u8],
        at_end: bool,
        total_len: Option<u64>,
        stop: &dyn Stop,
    ) -> crate::Result<Option<Geometry>>;

    /// Decode `n` rows directly into `dst` (display order, arbitrary stride).
    ///
    /// - [`Body::Rows`]: `src` holds exact `n * row_bytes` in file order.
    ///   Returns `src.len()`.
    /// - [`Body::VarRows`]: `src` starts at the current position and holds at
    ///   least `n` worst-case rows (or all remaining bytes at EOF). Returns
    ///   the exact number of input bytes consumed.
    fn decode_rows_into(
        &mut self,
        src: &[u8],
        n: u32,
        dst: &mut PixelViewMut<'_>,
        stop: &dyn Stop,
    ) -> crate::Result<usize>;

    /// [`Body::Whole`]: decode the complete file through the one-shot path.
    fn decode_whole(
        &mut self,
        file: &[u8],
        stop: &dyn Stop,
    ) -> Result<zencodec::decode::DecodeOutput, At<CodecError>> {
        let _ = (file, stop);
        Err(BitmapError::InvalidData("format has no whole-file decode".into()).into())
    }

    /// True when the decoder conceptually requires EOF before emitting rows
    /// (for example TGA 2.0 footer inspection), even if it streams rows directly
    /// when the full buffer is already available at the first step.
    fn requires_eof_before_rows(&self) -> bool {
        false
    }
}

type StepResult = Result<Progress, StepError<At<CodecError>>>;

/// A pulse that stops inside native decoding has tripped exactly as at the
/// step boundary: report `Cancelled` with its reason, not a codec failure.
fn codec(e: impl Into<At<CodecError>>) -> StepError<At<CodecError>> {
    let e = e.into();
    match e.error().category() {
        zencodec::ErrorCategory::Stopped(reason) => StepError::Cancelled(reason),
        _ => StepError::Codec(e),
    }
}

fn bitmap(e: At<BitmapError>) -> StepError<At<CodecError>> {
    match e.error() {
        BitmapError::Cancelled(reason) => StepError::Cancelled(*reason),
        _ => StepError::Codec(CodecError::of(e)),
    }
}

/// The incremental decoder for a [`StripFormat`].
pub(crate) struct StripDecoder<F> {
    format: F,
    geometry: Option<Geometry>,
    /// Native row format, before applying any requested layout.
    descriptor: Option<PixelFormat>,
    preferred: alloc::vec::Vec<PixelFormat>,
    limits: Option<Limits>,
    conversion: Option<DecodeRowConversion>,
    began: bool,
    next_row: u32,
    /// Absolute offset of the next byte (sequential bodies).
    pos: u64,
    rows_per_strip: u32,
    /// A whole-file decode waiting to be handed to the sink.
    whole: Option<PixelBuf>,
    header_want: usize,
    need: [InputRequest; 1],
    done: Option<OutputInfo>,
    failed: bool,
    pulse: zencodec::SharedPulse,
    max_input_bytes: Option<u64>,
}

impl<F: StripFormat> StripDecoder<F> {
    pub(crate) fn new(
        format: F,
        pulse: zencodec::SharedPulse,
        max_input_bytes: Option<u64>,
        preferred: &[PixelFormat],
        limits: Option<Limits>,
    ) -> Self {
        Self {
            format,
            geometry: None,
            descriptor: None,
            preferred: preferred.to_vec(),
            conversion: None,
            limits,
            began: false,
            next_row: 0,
            pos: 0,
            rows_per_strip: 1,
            whole: None,
            header_want: 512,
            need: [InputRequest::at_least(0, 512)],
            done: None,
            failed: false,
            pulse,
            max_input_bytes,
        }
    }

    fn need(&mut self, request: InputRequest) -> StepResult {
        self.need = [request];
        Ok(Progress::need(0))
    }

    fn check_input_limit(&self, end: Option<u64>) -> Result<(), StepError<At<CodecError>>> {
        if let (Some(max), Some(end)) = (self.max_input_bytes, end)
            && end > max
        {
            return Err(codec(BitmapError::LimitExceeded(alloc::format!(
                "input size {end} exceeds limit {max}"
            ))));
        }
        Ok(())
    }

    fn begin(
        &mut self,
        sink: &mut dyn DecodeRowSink,
        width: u32,
        height: u32,
        desc: PixelFormat,
    ) -> Result<(), StepError<At<CodecError>>> {
        self.conversion =
            DecodeRowConversion::new(&desc, &self.preferred, width, height, self.limits.as_ref())
                .map_err(StepError::Codec)?;
        let output = self
            .conversion
            .as_ref()
            .map_or(&desc, DecodeRowConversion::format);
        sink.begin(width, height, output.clone())
            .map_err(StepError::Sink)?;
        let sink_cap = sink.max_buffer_rows().get();
        self.rows_per_strip = rows_per_strip(width, height, &desc)
            .min(rows_per_strip(width, height, output))
            .min(sink_cap)
            .max(1);
        self.descriptor = Some(desc);
        self.began = true;
        Ok(())
    }

    fn finish(&mut self, sink: &mut dyn DecodeRowSink) -> StepResult {
        sink.finish().map_err(StepError::Sink)?;
        let g = self.geometry.as_ref().expect("header parsed");
        let desc = self.output_pixel_format().expect("began");
        let info = OutputInfo::full_decode(g.width, g.height, desc).with_alpha(g.info.has_alpha);
        self.done = Some(info.clone());
        Ok(Progress::new(0, Event::Done(info)))
    }

    fn step_header(
        &mut self,
        input: Input<'_>,
        sink: &mut dyn DecodeRowSink,
        stop: &dyn Stop,
    ) -> StepResult {
        let here: &[u8] = if input.offset == 0 { input.bytes } else { &[] };
        let at_end = input.offset == 0 && input.reaches_end() || input.total_len == Some(0);
        let Some(g) = self
            .format
            .geometry(here, at_end, input.total_len, stop)
            .map_err(bitmap)?
        else {
            if at_end {
                return Err(codec(BitmapError::UnexpectedEof));
            }
            let want = self.header_want.max(here.len() + 1);
            self.header_want = want.saturating_mul(2);
            return self.need(InputRequest::at_least(0, want));
        };
        let consumed = match g.body {
            Body::Rows { data_offset, .. } | Body::VarRows { data_offset, .. } => {
                self.begin(sink, g.width, g.height, g.format.clone())?;
                self.pos = data_offset;
                data_offset as usize
            }
            // The whole file is decoded later, from offset 0.
            Body::Whole => 0,
        };
        self.geometry = Some(g);
        Ok(Progress::new(
            consumed,
            Event::Metadata(MetadataUpdate::HeaderReady),
        ))
    }

    fn step_inner(
        &mut self,
        input: Input<'_>,
        sink: &mut dyn DecodeRowSink,
        pulse: &dyn zencodec::Pulse,
    ) -> StepResult {
        pulse.check()?;
        self.pulse.check()?;
        self.check_input_limit(Some(input.total_len.unwrap_or_else(|| input.end())))?;
        let Some(g) = self.geometry.as_ref() else {
            let job_pulse = self.pulse.clone();
            return self.step_header(input, sink, &BothStops(&job_pulse, pulse));
        };
        let (width, height, body) = (g.width, g.height, g.body);
        let remaining = height - self.next_row;

        if let Some(buf) = self.whole.take() {
            let y = self.next_row;
            let n = remaining
                .min(self.rows_per_strip)
                .min(sink.max_buffer_rows().get());
            let all = buf.as_view();
            let sub = all.sub_rows(y, n).map_err(|e| {
                codec(BitmapError::InvalidData(
                    alloc::string::ToString::to_string(&e),
                ))
            })?;
            let pushed = match &mut self.conversion {
                Some(conversion) => conversion.push(sink, y, sub, (&self.pulse, pulse)),
                None => sink
                    .push_rows(BatchMeta::final_rows(y), sub)
                    .map_err(StepError::Sink),
            };
            self.whole = Some(buf);
            pushed?;
            self.next_row += n;
            if self.next_row == height {
                self.whole = None;
            }
            return Ok(Progress::new(
                0,
                Event::Rows {
                    meta: BatchMeta::final_rows(y),
                    rows: n,
                },
            ));
        }
        // A whole-file body whose header never probed has no height yet:
        // decode it before deciding it is done.
        if remaining == 0 && self.began {
            return self.finish(sink);
        }

        match body {
            Body::Rows {
                data_offset,
                row_bytes,
                bottom_up: false,
                borrowed_passthrough,
            } => {
                let off = data_offset + self.next_row as u64 * row_bytes as u64;
                let here: &[u8] = if input.offset == off {
                    input.bytes
                } else {
                    &[]
                };
                let at_end = input.offset == off && input.reaches_end()
                    || input.total_len.is_some_and(|t| t <= off);
                let max_rows = self.rows_per_strip.min(sink.max_buffer_rows().get());
                let n = (here.len() / row_bytes)
                    .min(remaining as usize)
                    .min(max_rows as usize) as u32;
                if n == 0 {
                    if at_end {
                        return Err(codec(BitmapError::UnexpectedEof));
                    }
                    return self.need(InputRequest::at_least(off, row_bytes));
                }
                let used = n as usize * row_bytes;
                self.check_input_limit(Some(off + used as u64))?;
                let y = self.next_row;
                let desc = self.descriptor.as_ref().expect("set with geometry");
                if borrowed_passthrough {
                    // Zero-copy delivery straight into the sink (0 allocs, 0 copies
                    // for forwarding sinks such as EncoderSink).
                    let view =
                        PixelView::new(&here[..used], width, n, row_bytes, desc).map_err(|e| {
                            codec(BitmapError::InvalidData(
                                alloc::string::ToString::to_string(&e),
                            ))
                        })?;
                    if let Some(conversion) = &mut self.conversion {
                        conversion.push(sink, y, view, (&self.pulse, pulse))?;
                    } else {
                        sink.push_rows(BatchMeta::final_rows(y), view)
                            .map_err(StepError::Sink)?;
                    }
                } else {
                    decode_rows(
                        self.conversion.as_mut(),
                        sink,
                        RowStrip::new(y, width, n),
                        desc,
                        (&self.pulse, pulse),
                        |dst| {
                            self.format
                                .decode_rows_into(&here[..used], n, dst, pulse)
                                .map_err(bitmap)
                        },
                    )?;
                }
                self.next_row += n;
                Ok(Progress::new(
                    used,
                    Event::Rows {
                        meta: BatchMeta::final_rows(y),
                        rows: n,
                    },
                ))
            }
            Body::Rows {
                data_offset,
                row_bytes,
                bottom_up: true,
                borrowed_passthrough: _,
            } => {
                // Display rows y..y+n are file rows height-y-n..height-y.
                let max_rows = self.rows_per_strip.min(sink.max_buffer_rows().get());
                let n = remaining.min(max_rows);
                let first_file_row = height - self.next_row - n;
                let off = data_offset + first_file_row as u64 * row_bytes as u64;
                let len = n as usize * row_bytes;
                if input.total_len.is_some_and(|t| t < off + len as u64) {
                    return Err(codec(BitmapError::UnexpectedEof));
                }
                if input.offset != off || input.bytes.len() < len {
                    return self.need(InputRequest::range(off, len as u64));
                }
                self.check_input_limit(Some(off + len as u64))?;
                let y = self.next_row;
                let desc = self.descriptor.as_ref().expect("set with geometry");
                {
                    decode_rows(
                        self.conversion.as_mut(),
                        sink,
                        RowStrip::new(y, width, n),
                        desc,
                        (&self.pulse, pulse),
                        |dst| {
                            self.format
                                .decode_rows_into(&input.bytes[..len], n, dst, pulse)
                                .map_err(bitmap)
                        },
                    )?;
                }
                self.next_row += n;
                Ok(Progress::new(
                    len,
                    Event::Rows {
                        meta: BatchMeta::final_rows(y),
                        rows: n,
                    },
                ))
            }
            Body::VarRows {
                worst_row_bytes, ..
            } => {
                let off = self.pos;
                let here: &[u8] = if input.offset == off {
                    input.bytes
                } else {
                    &[]
                };
                let at_end = input.offset == off && input.reaches_end()
                    || input.total_len.is_some_and(|t| t <= off);
                let max_rows = self.rows_per_strip.min(sink.max_buffer_rows().get());
                let guaranteed = if at_end {
                    remaining
                } else {
                    (here.len() / worst_row_bytes).min(remaining as usize) as u32
                };
                let n = guaranteed.min(max_rows);
                if n == 0 {
                    return self.need(InputRequest::at_least(off, worst_row_bytes));
                }
                let y = self.next_row;
                let desc = self.descriptor.as_ref().expect("set with geometry");
                let used = {
                    decode_rows(
                        self.conversion.as_mut(),
                        sink,
                        RowStrip::new(y, width, n),
                        desc,
                        (&self.pulse, pulse),
                        |dst| {
                            self.format
                                .decode_rows_into(here, n, dst, pulse)
                                .map_err(bitmap)
                        },
                    )?
                };
                self.check_input_limit(Some(off + used as u64))?;
                self.next_row += n;
                self.pos += used as u64;
                Ok(Progress::new(
                    used,
                    Event::Rows {
                        meta: BatchMeta::final_rows(y),
                        rows: n,
                    },
                ))
            }
            Body::Whole => {
                if !(input.offset == 0 && input.reaches_end()) {
                    // Ask for everything: the total when known, otherwise a
                    // prefix that keeps doubling, which a stream serves by
                    // reading on until it ends.
                    let want = match input.total_len {
                        Some(total) => total as usize,
                        None => {
                            let held = if input.offset == 0 {
                                input.bytes.len()
                            } else {
                                0
                            };
                            held.saturating_mul(2).max(held + 64 * 1024)
                        }
                    };
                    return self.need(InputRequest::at_least(0, want));
                }
                let out = self
                    .format
                    .decode_whole(input.bytes, &BothStops(&self.pulse, pulse))
                    .map_err(codec)?;
                let (buf, details) = out.into_parts();
                let s = buf.as_view();
                let (w, h, desc) = (s.width(), s.height(), s.format().clone());
                if width != 0 && (w, h) != (width, height) {
                    return Err(codec(BitmapError::InvalidData(alloc::format!(
                        "header said {width}x{height}, decode produced {w}x{h}"
                    ))));
                }
                let update = if let Some(g) = self.geometry.as_mut() {
                    let color_ready = g.info.source_color.icc_profile
                        != details.info.source_color.icc_profile
                        || g.info.source_color.cicp != details.info.source_color.cicp;
                    (g.width, g.height) = (w, h);
                    g.info = details.info;
                    if color_ready {
                        MetadataUpdate::ColorReady
                    } else {
                        MetadataUpdate::Updated
                    }
                } else {
                    MetadataUpdate::Updated
                };
                self.begin(sink, w, h, desc)?;
                self.whole = Some(buf);
                Ok(Progress::new(input.bytes.len(), Event::Metadata(update)))
            }
        }
    }
}

impl<F: StripFormat> IncrementalDecode for StripDecoder<F> {
    type Error = At<CodecError>;

    fn step(
        &mut self,
        input: Input<'_>,
        sink: &mut dyn DecodeRowSink,
        pulse: Option<&dyn zencodec::Pulse>,
    ) -> StepResult {
        if let Some(done) = &self.done {
            return Ok(Progress::new(0, Event::Done(done.clone())));
        }
        if self.failed {
            return Err(StepError::Finished);
        }
        let r = self.step_inner(input, sink, pulse.unwrap_or(&zencodec::NoPulse));
        self.failed = r.is_err();
        r
    }

    fn requested(&self) -> &[InputRequest] {
        &self.need
    }

    fn info(&self) -> Option<&ImageInfo> {
        self.geometry.as_ref().map(|g| &g.info)
    }

    fn output_pixel_format(&self) -> Option<PixelFormat> {
        self.conversion
            .as_ref()
            .map(|c| c.format().clone())
            .or_else(|| self.descriptor.clone())
    }

    fn access_pattern(&self) -> zencodec::source::AccessPattern {
        match self.geometry.as_ref().map(|g| g.body) {
            Some(Body::Rows {
                bottom_up: true, ..
            }) => zencodec::source::AccessPattern::RandomAccess,
            _ => zencodec::source::AccessPattern::Sequential,
        }
    }

    fn streams_before_eof(&self) -> Option<bool> {
        self.geometry.as_ref().map(|g| {
            if self.format.requires_eof_before_rows() {
                return false;
            }
            match g.body {
                Body::Rows {
                    bottom_up: false, ..
                }
                | Body::VarRows { .. } => true,
                Body::Rows {
                    bottom_up: true, ..
                }
                | Body::Whole => false,
            }
        })
    }
}

/// Drive any concrete [`IncrementalDecode`] directly over an in-memory slice
/// into `sink` without boxing or full-frame materialization.
///
/// Used by every `DecodeJob::push_decoder` in `zenbitmaps` so `push_decoder`
/// achieves the exact same O(strip) streaming memory and zero-copy passthrough
/// as `dyn_incremental_decoder`.
pub(crate) fn drive_incremental_to_sink<D>(
    mut dec: D,
    data: &[u8],
    sink: &mut dyn DecodeRowSink,
) -> Result<OutputInfo, At<CodecError>>
where
    D: IncrementalDecode<Error = At<CodecError>>,
{
    let total = data.len() as u64;
    let mut at = 0usize;
    loop {
        let input = Input::new(at as u64, &data[at..]).with_total_len(total);
        let p = dec.step(input, sink, None).map_err(|err| match err {
            StepError::Codec(e) => e,
            StepError::Sink(e) => super::wrap_sink_error(e),
            StepError::Cancelled(reason) => BitmapError::from(reason).into(),
            StepError::Finished => {
                BitmapError::InvalidData("incremental decoder stepped after completion".into())
                    .into()
            }
            StepError::Control(e) => {
                BitmapError::InvalidData(alloc::string::ToString::to_string(&e)).into()
            }
            _ => BitmapError::InvalidData("incremental decode failed".into()).into(),
        })?;
        at = at.saturating_add(p.consumed).min(data.len());
        match p.event {
            Event::Done(info) => return Ok(info),
            Event::Need => {
                let req = dec.requested().first().copied().ok_or_else(|| {
                    At::<CodecError>::from(BitmapError::InvalidData(
                        "incremental decoder returned Need with empty requests".into(),
                    ))
                })?;
                if let Some(off) = req.offset() {
                    if off > total {
                        return Err(BitmapError::UnexpectedEof.into());
                    }
                    at = (off as usize).min(data.len());
                }
            }
            _ => {}
        }
    }
}

/// Strip height: as many rows as fit [`STRIP_TARGET_BYTES`] of output.
fn rows_per_strip(width: u32, height: u32, desc: &PixelFormat) -> u32 {
    let row = (width as usize)
        .saturating_mul(desc.layout().bytes_per_pixel())
        .max(1);
    ((STRIP_TARGET_BYTES / row).max(1) as u32).min(height.max(1))
}
