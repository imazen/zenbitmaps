//! ICO container walker.
//!
//! Walks the 6-byte ICONDIR header, the 16-byte ICONDIRENTRY table, and each
//! entry's payload. The entry selected by [`crate::ico::IcoEntrySelection`] is
//! marked [`Disposition::ImageData`] (or [`Disposition::Malformed`] if its
//! range or payload is invalid); all other entries are marked
//! [`Disposition::Skipped`].

use alloc::format;
use alloc::vec::Vec;
use core::ops::Range;
use zencodec::ImageFormat;
use zencodec::inventory::{Disposition, Inventory, Part, PartKind, PartTag};

use super::{Res, clip, fill_top_level_holes, malformed_rest, trailer, u16_le, u32_le};
use crate::ico::{Ico, IcoEntrySelection};

struct PayloadEntry {
    index: u16,
    range: Range<u64>,
    is_png: bool,
    truncated: bool,
}

pub(crate) fn walk(
    data: &[u8],
    selection: IcoEntrySelection,
    control: &super::WalkControl<'_>,
) -> Res<Inventory> {
    let len = data.len() as u64;
    let mut inv = Inventory::new(ImageFormat::Ico, len);
    if data.is_empty() {
        return Ok(inv);
    }
    if len < 4 || data[..4] != [0, 0, 1, 0] {
        malformed_rest(
            &mut inv,
            None,
            0,
            len,
            "not an ICO (missing 00 00 01 00 header)",
        )?;
        return Ok(inv);
    }
    if len < 6 {
        inv.push(
            None,
            Part::new(
                PartKind::Header,
                PartTag::None,
                0..len,
                Disposition::Structure,
            )
            .with_detail("truncated ICO header"),
        )?;
        return Ok(inv);
    }
    let count = u16_le(data, 4).unwrap_or(0);
    let hdr = inv.push(
        None,
        Part::new(
            PartKind::Header,
            PartTag::Name("icondir".into()),
            0..6,
            Disposition::Structure,
        ),
    )?;
    inv.push(
        Some(hdr),
        Part::new(
            PartKind::Field,
            PartTag::Name("reserved-type".into()),
            0..4,
            Disposition::Structure,
        ),
    )?;
    inv.push(
        Some(hdr),
        Part::new(
            PartKind::Field,
            PartTag::Name("count".into()),
            4..6,
            Disposition::Structure,
        ),
    )?;

    if count == 0 {
        malformed_rest(&mut inv, None, 6, len, "empty ICO directory")?;
        return Ok(inv);
    }
    let dir_bytes = u64::from(count) * 16;
    let dir_end = 6 + dir_bytes;
    if dir_end > len {
        malformed_rest(&mut inv, None, 6, len, "truncated ICO directory")?;
        return Ok(inv);
    }

    let selected = Ico::parse(data)
        .ok()
        .and_then(|ico| ico.select(selection).ok());

    let dir_id = inv.push(
        None,
        Part::new(
            PartKind::Block,
            PartTag::Name("directory".into()),
            6..dir_end,
            Disposition::Structure,
        )
        .with_detail(format!("{count} icon entries")),
    )?;

    let mut selected_payload: Option<PayloadEntry> = None;
    let mut other_payloads: Vec<PayloadEntry> = Vec::new();
    for i in 0..count {
        if i % 64 == 0 && !control.check() {
            return Ok(inv);
        }
        let off = 6 + u64::from(i) * 16;
        let is_selected = selected == Some(i);
        inv.push(
            Some(dir_id),
            Part::new(
                PartKind::Field,
                PartTag::Name(format!("entry-{i}").into()),
                off..off + 16,
                Disposition::Structure,
            )
            .with_detail(if is_selected {
                "selected icon entry"
            } else {
                "unselected icon entry"
            }),
        )?;

        let payload_len = u64::from(u32_le(data, off + 8).unwrap_or(0));
        let payload_off = u64::from(u32_le(data, off + 12).unwrap_or(0));
        if payload_len == 0 || payload_off < dir_end {
            continue;
        }
        let Some(range) = clip(payload_off, payload_len, len) else {
            continue;
        };
        let truncated = payload_off.saturating_add(payload_len) > len;
        let is_png = data
            .get(range.start as usize..range.start as usize + 8)
            .is_some_and(|sig| sig == b"\x89PNG\r\n\x1a\n");
        let entry = PayloadEntry {
            index: i,
            range,
            is_png,
            truncated,
        };
        if is_selected {
            selected_payload = Some(entry);
        } else {
            other_payloads.push(entry);
        }
    }

    // Reconcile physical payload ranges in O(N log N):
    // 1. Always claim the selected entry first so aliased/overlapping directory
    //    entries cannot suppress the active payload as Skipped.
    // 2. Sort remaining entries by (start, index) and sweep linearly with a
    //    running cursor + check against the single selected range.
    let mut body_end = dir_end;
    let selected_range = if let Some(sel) = selected_payload {
        let kind_name = if sel.is_png { "png-entry" } else { "dib-entry" };
        let (disp, detail) = if sel.truncated {
            (
                Disposition::Malformed,
                format!("selected {kind_name} #{} is truncated", sel.index),
            )
        } else {
            (
                Disposition::ImageData,
                format!("selected {kind_name} #{}", sel.index),
            )
        };
        let r = sel.range.clone();
        body_end = body_end.max(r.end);
        inv.push(
            None,
            Part::new(
                PartKind::Block,
                PartTag::Name(format!("{kind_name}-{}", sel.index).into()),
                sel.range,
                disp,
            )
            .with_detail(detail),
        )?;
        Some(r)
    } else {
        None
    };

    other_payloads.sort_unstable_by_key(|p| (p.range.start, p.index));
    let mut prev_end = dir_end;
    for (n, entry) in other_payloads.into_iter().enumerate() {
        if n % 64 == 0 && !control.check() {
            return Ok(inv);
        }
        if entry.range.start < prev_end {
            continue;
        }
        if let Some(ref sel) = selected_range
            && !(entry.range.end <= sel.start || entry.range.start >= sel.end)
        {
            continue;
        }
        prev_end = entry.range.end;
        body_end = body_end.max(entry.range.end);
        let kind_name = if entry.is_png {
            "png-entry"
        } else {
            "dib-entry"
        };
        inv.push(
            None,
            Part::new(
                PartKind::Block,
                PartTag::Name(format!("{kind_name}-{}", entry.index).into()),
                entry.range,
                Disposition::Skipped,
            )
            .with_detail(format!("unselected {kind_name} #{}", entry.index)),
        )?;
    }

    fill_top_level_holes(&mut inv, 0..body_end, |_| {
        (
            Disposition::Skipped,
            Some("padding between ICO payloads".into()),
        )
    })?;
    trailer(&mut inv, body_end, None)?;
    Ok(inv)
}
