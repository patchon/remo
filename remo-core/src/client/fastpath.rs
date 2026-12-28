//! The fast-path updates a server sends outside the share control stream.
//!
//! `parse_fastpath_updates` walks the updates of one fast-path PDU and
//! reassembles the FIRST/NEXT/LAST fragment chains (MS-RDPBCGR 2.2.9.1.2.1)
//! within the maxRequestSize this client advertised, and
//! `parse_fastpath_update_payload` hands each finished payload to the parser
//! that owns it: `bitmap_update` for a bitmap update, `surface` for the
//! surface commands, `parse_pointer_update` and `parse_large_pointer_update`
//! here for a pointer shape.
//!
//! One PDU is one message for the bound on its lines (CLAUDE.md, Logging
//! conventions; BUG-006): its fpOutputUpdates (MS-RDPBCGR 2.2.9.1.2), a
//! LAST fragment's reassembled update of up to maxRequestSize included,
//! share the `UpdateBudget` the caller gives it and finishes after it.

use crate::bitmap::Bitmap;
use crate::client::bitmap_update::{parse_bitmap_update, UpdateBudget};
use crate::client::surface::parse_surface_commands;
use crate::client::PointerEvent;
use crate::core::io::{read_u16_le, read_u32_le, take};
use crate::core::lines::{log_per_message, PerMessage};
use crate::protocol::pdu::caps::MAX_REQUEST_SIZE;
use crate::protocol::pdu::PACKET_COMPRESSED;

/// Drawing orders, of which this client offers none (MS-RDPBCGR 2.2.7.1.3);
/// a session with one program has its windows told in them (MS-RDPERP
/// 2.2.1.3).
pub(crate) const FASTPATH_UPDATETYPE_ORDERS: u8 = 0x00;
pub(crate) const FASTPATH_UPDATETYPE_BITMAP: u8 = 0x01;
pub(crate) const FASTPATH_UPDATETYPE_SURFCMDS: u8 = 0x04;
pub(crate) const FASTPATH_UPDATETYPE_PTR_NULL: u8 = 0x05;
/// TS_FP_COLORPOINTERATTRIBUTE (MS-RDPBCGR 2.2.9.1.2.1.7): the 24 bpp
/// pointer `colorPointerFlag` (2.2.7.1.5) advertises, which this client
/// sets, so it is read rather than dropped (COR-009).
pub(crate) const FASTPATH_UPDATETYPE_COLOR: u8 = 0x09;
pub(crate) const FASTPATH_UPDATETYPE_CACHED: u8 = 0x0A;
pub(crate) const FASTPATH_UPDATETYPE_POINTER: u8 = 0x0B;
/// TS_FP_LARGEPOINTERATTRIBUTE (MS-RDPBCGR 2.2.9.1.2.1.11), a pointer
/// shape over 96 x 96 and up to 384 x 384.
pub(crate) const FASTPATH_UPDATETYPE_LARGE_POINTER: u8 = 0x0C;

/// What one fast-path PDU produced. A PDU may carry several updates, so
/// every pointer update is kept, in the order sent: a cached pointer may
/// name the slot an earlier update in the same PDU just filled (CL-3).
pub(super) struct FastPathUpdateResult {
    pub(super) bitmaps: Vec<Bitmap>,
    pub(super) frame_ids: Vec<u32>,
    pub(super) pointers: Vec<PointerEvent>,
    /// Each orders update's numberOrders and orderData (2.2.9.1.2.1.1's
    /// TS_FP_UPDATE_ORDERS, MS-RDPEGDI 2.2.2.2), read only by a session with
    /// one program.
    pub(super) orders: Vec<(u16, Vec<u8>)>,
}

/// The fragment chain being reassembled across fast-path PDUs (MS-RDPBCGR
/// 2.2.9.1.2.1, `fragmentation`): the update code its FIRST carried and the
/// bytes so far. With no chain open, a NEXT or LAST belongs to nothing and is
/// dropped, so a chain cut by the cap or begun before a FIRST is never parsed
/// from its middle (CL-11).
#[derive(Default)]
pub(crate) struct FragmentChain {
    code: Option<u8>,
    buf: Vec<u8>,
}

impl FragmentChain {
    /// Bytes buffered for the open chain.
    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.buf.len()
    }

    /// No bytes buffered.
    #[cfg(test)]
    pub(crate) fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    fn drop_chain(&mut self) {
        self.code = None;
        self.buf.clear();
    }
}

/// The fpOutputUpdates of one fast-path PDU (MS-RDPBCGR 2.2.9.1.2), each a
/// TS_FP_UPDATE (2.2.9.1.2.1), with `frag` the chain open across PDUs.
pub(crate) fn parse_fastpath_updates(
    data: &[u8],
    frag: &mut FragmentChain,
    budget: &mut UpdateBudget,
) -> FastPathUpdateResult {
    let mut result = FastPathUpdateResult {
        bitmaps: Vec::new(),
        frame_ids: Vec::new(),
        pointers: Vec::new(),
        orders: Vec::new(),
    };
    let mut pos = 0;

    while pos < data.len() {
        let header = data[pos];
        pos += 1;
        let update_code = header & 0x0F;
        let fragmentation = (header >> 4) & 0x03;
        let compression = (header >> 6) & 0x03;

        // compressionFlags is present only with
        // FASTPATH_OUTPUT_COMPRESSION_USED (0x2), MS-RDPBCGR 2.2.9.1.2.1.
        let mut compressed = false;
        if compression == 0x02 {
            let Some(&flags) = data.get(pos) else {
                break;
            };
            pos += 1;
            compressed = flags & PACKET_COMPRESSED != 0;
        }

        if pos + 2 > data.len() {
            break;
        }
        let size = u16::from_le_bytes([data[pos], data[pos + 1]]) as usize;
        pos += 2;

        if pos + size > data.len() {
            log::warn!(
                "[fastpath] update_code={} frag={} size={} exceeds remaining={}",
                update_code,
                fragmentation,
                size,
                data.len() - pos
            );
            break;
        }
        let update_data = &data[pos..pos + size];
        pos += size;
        if compressed {
            // This client offers no compression (no INFO_COMPRESSION), so a
            // compressed payload cannot be read; parsed as plain it would be
            // garbage. A fragment of a chain ends the chain: the LAST after
            // it would complete a message missing its middle (audit
            // 2026-10-22), and the chain's later fragments are then dropped
            // as belonging to none (CL-11).
            if fragmentation != 0x00 {
                frag.drop_chain();
            }
            log_per_message!(
                budget.lines(),
                Warn,
                "bulk-compressed update",
                "[fastpath] update_code=0x{update_code:02x} is bulk-compressed, which this client never offered, dropped"
            );
            continue;
        }

        // Per update, so `trace`: at `debug` it reached the card's Details,
        // one line a pointer change (Logging conventions).
        log::trace!(
            "[fastpath] update_code=0x{:02x} frag={} size={}",
            update_code,
            fragmentation,
            size
        );

        // The updates this client reads; any other is dropped unread, and
        // FASTPATH_UPDATETYPE_PTR_DEFAULT (0x06, MS-RDPBCGR 2.2.9.1.2.1.6)
        // on purpose: gnome-remote-desktop 51.0 sends it only for a cursor
        // bitmap over 384 px either way, past what RDP carries
        // (grd-rdp-cursor-renderer.c, `maybe_update_cursor` to
        // `maybe_reset_cursor_shape` to `reset_cursor_shape_fastpath`), and
        // mutter offers it cursors of 384 x 384 at most (meta-stream-source.c,
        // CURSOR_META_SIZE (384, 384)). Drawing a default cursor would take a
        // PointerEvent variant and a cursor of the page's for a case grd
        // does not reach (PROTO-012). grd sends every other shape as a New
        // or Large Pointer update and the Cached Pointer update naming it,
        // and a hidden cursor as PTR_NULL.
        if update_code != FASTPATH_UPDATETYPE_ORDERS
            && update_code != FASTPATH_UPDATETYPE_BITMAP
            && update_code != FASTPATH_UPDATETYPE_SURFCMDS
            && update_code != FASTPATH_UPDATETYPE_PTR_NULL
            && update_code != FASTPATH_UPDATETYPE_CACHED
            && update_code != FASTPATH_UPDATETYPE_COLOR
            && update_code != FASTPATH_UPDATETYPE_POINTER
            && update_code != FASTPATH_UPDATETYPE_LARGE_POINTER
        {
            continue;
        }

        // Fragment reassembly (MS-RDPBCGR 2.2.9.1.2.1)
        // frag: 0x00=SINGLE, 0x01=LAST, 0x02=FIRST, 0x03=NEXT
        if fragmentation == 0x00 {
            parse_fastpath_update_payload(update_code, update_data, &mut result, budget);
            continue;
        }
        if fragmentation == 0x02 {
            // FIRST: a chain still open is abandoned for the new one.
            frag.drop_chain();
            frag.code = Some(update_code);
        } else if frag.code != Some(update_code) {
            // NEXT or LAST with no chain of this code open: a LAST without
            // its FIRST, the rest of a chain dropped below, or one of
            // another code, which also ends whatever chain was open.
            log_per_message!(
                budget.lines(),
                Debug,
                "fragment with no chain open",
                "[fastpath] fragment of update_code=0x{update_code:02x} with no chain of that code open, dropped"
            );
            frag.drop_chain();
            continue;
        }
        // We advertised maxRequestSize as our reassembly buffer
        // (TS_MULTIFRAGMENTUPDATE_CAPABILITYSET); a server that exceeds it is
        // broken or hostile, so the chain is dropped rather than grown without
        // bound, and its remaining fragments with it.
        if frag.buf.len() + update_data.len() > MAX_REQUEST_SIZE as usize {
            log::warn!(
                "[fastpath] fragment chain exceeds maxRequestSize {} (buffered {} + {} bytes), dropped",
                MAX_REQUEST_SIZE,
                frag.buf.len(),
                update_data.len()
            );
            frag.drop_chain();
            continue;
        }
        frag.buf.extend_from_slice(update_data);
        if fragmentation == 0x01 {
            // LAST fragment: process reassembled data. The reassembled buffer
            // starts with the 2-byte updateType header from FIRST.
            let reassembled = std::mem::take(&mut frag.buf);
            frag.code = None;
            parse_fastpath_update_payload(update_code, &reassembled, &mut result, budget);
        }
    }

    result
}

fn parse_fastpath_update_payload(
    update_code: u8,
    payload: &[u8],
    result: &mut FastPathUpdateResult,
    budget: &mut UpdateBudget,
) {
    match update_code {
        FASTPATH_UPDATETYPE_ORDERS => {
            if let Some((number, data)) = payload.split_first_chunk::<2>() {
                result
                    .orders
                    .push((u16::from_le_bytes(*number), data.to_vec()));
            }
        }
        FASTPATH_UPDATETYPE_BITMAP => {
            let mut p = 2; // FastPathBitmapUpdateDataPDU header
            let mut rects = parse_bitmap_update(payload, &mut p, budget);
            result.bitmaps.append(&mut rects);
        }
        FASTPATH_UPDATETYPE_SURFCMDS => {
            let (mut rects, mut frame_ids) = parse_surface_commands(payload, budget);
            result.bitmaps.append(&mut rects);
            result.frame_ids.append(&mut frame_ids);
        }
        FASTPATH_UPDATETYPE_PTR_NULL => {
            result.pointers.push(PointerEvent::Hide);
        }
        FASTPATH_UPDATETYPE_CACHED => {
            if payload.len() >= 2 {
                let idx = u16::from_le_bytes([payload[0], payload[1]]);
                result.pointers.push(PointerEvent::Cached(idx));
            }
        }
        FASTPATH_UPDATETYPE_COLOR => {
            keep_drawable(
                parse_color_pointer_update(payload),
                &mut result.pointers,
                budget.lines(),
            );
        }
        FASTPATH_UPDATETYPE_POINTER => {
            keep_drawable(
                parse_pointer_update(payload),
                &mut result.pointers,
                budget.lines(),
            );
        }
        FASTPATH_UPDATETYPE_LARGE_POINTER => {
            keep_drawable(
                parse_large_pointer_update(payload),
                &mut result.pointers,
                budget.lines(),
            );
        }
        _ => {}
    }
}

/// A pointer shape the frontend can draw goes out; one it cannot is
/// dropped here, its warning one of the PDU's lines under their bound
/// (CLAUDE.md, Logging conventions), so `PointerEvent::to_rgba`, which a
/// frontend calls once an event, has nothing left to say. The previous
/// cursor stays, as it did when the frontend dropped it.
fn keep_drawable(
    pointer: Option<PointerEvent>,
    pointers: &mut Vec<PointerEvent>,
    lines: &mut PerMessage,
) {
    let Some(pointer) = pointer else {
        return;
    };
    match pointer.fault() {
        None => pointers.push(pointer),
        Some(fault) => fault.say(lines),
    }
}

/// The fields a New Pointer and a Large Pointer update begin with alike:
/// xorBpp, cacheIndex, hotSpot (a TS_POINT16, 2.2.9.1.1.4.1), width and
/// height, each a UINT16. Their mask lengths differ in width only.
struct PointerHead {
    xor_bpp: u16,
    idx: u16,
    hot_x: u16,
    hot_y: u16,
    width: u16,
    height: u16,
}

impl PointerHead {
    /// Its 12 bytes from `pos` on, which the caller has checked are there.
    fn read(data: &[u8], pos: &mut usize) -> Self {
        let xor_bpp = read_u16_le(data, pos);
        Self::read_at(xor_bpp, data, pos)
    }

    /// The 10 bytes after xorBpp from `pos` on, which the caller has checked
    /// are there, for a pointer whose depth is `xor_bpp`: the Color Pointer
    /// update carries no xorBpp field and is 24 bpp by definition
    /// (2.2.9.1.1.4.4).
    fn read_at(xor_bpp: u16, data: &[u8], pos: &mut usize) -> Self {
        PointerHead {
            xor_bpp,
            idx: read_u16_le(data, pos),
            hot_x: read_u16_le(data, pos),
            hot_y: read_u16_le(data, pos),
            width: read_u16_le(data, pos),
            height: read_u16_le(data, pos),
        }
    }

    /// The update, with the masks that end both kinds from `pos` on:
    /// xorMaskData then andMaskData, as long as lengthXorMask and
    /// lengthAndMask say (2.2.9.1.1.4.4, 2.2.9.1.2.1.11), and an optional
    /// pad byte, ignored. `None` when the masks run past `data`: each is
    /// taken by subtraction, so a length near `u32::MAX` cannot wrap
    /// `pos` on wasm32 (CH-2), and nothing is allocated before both are
    /// known to fit, so no copy outgrows the update.
    fn with_masks(
        self,
        data: &[u8],
        mut pos: usize,
        xor_len: usize,
        and_len: usize,
    ) -> Option<PointerEvent> {
        let xor_data = take(data, &mut pos, xor_len)?;
        let and_mask = take(data, &mut pos, and_len)?;
        Some(PointerEvent::Update {
            idx: self.idx,
            xor_bpp: self.xor_bpp,
            hot_x: self.hot_x,
            hot_y: self.hot_y,
            width: self.width,
            height: self.height,
            and_mask: and_mask.to_vec(),
            xor_data: xor_data.to_vec(),
        })
    }
}

/// A fast-path New Pointer update, TS_FP_POINTERATTRIBUTE (MS-RDPBCGR
/// 2.2.9.1.2.1.8, updateCode FASTPATH_UPDATETYPE_POINTER): xorBpp, then the
/// colour pointer of TS_COLORPOINTERATTRIBUTE (2.2.9.1.1.4.4), whose
/// lengthAndMask and lengthXorMask are UINT16. `None` for one too short or
/// whose lengths overrun it.
pub(super) fn parse_pointer_update(data: &[u8]) -> Option<PointerEvent> {
    // The head's 12 bytes, lengthAndMask and lengthXorMask.
    if data.len() < 16 {
        return None;
    }
    let mut pos = 0;
    let head = PointerHead::read(data, &mut pos);
    let and_len = usize::from(read_u16_le(data, &mut pos));
    let xor_len = usize::from(read_u16_le(data, &mut pos));
    head.with_masks(data, pos, xor_len, and_len)
}

/// A fast-path Color Pointer update, TS_FP_COLORPOINTERATTRIBUTE
/// (MS-RDPBCGR 2.2.9.1.2.1.7, updateCode FASTPATH_UPDATETYPE_COLOR): the
/// TS_COLORPOINTERATTRIBUTE (2.2.9.1.1.4.4) alone, a New Pointer update
/// without its xorBpp, 24 bpp by definition. `None` for one too short or
/// whose lengths overrun it.
pub(super) fn parse_color_pointer_update(data: &[u8]) -> Option<PointerEvent> {
    // The head's 10 bytes, lengthAndMask and lengthXorMask.
    if data.len() < 14 {
        return None;
    }
    let mut pos = 0;
    let head = PointerHead::read_at(24, data, &mut pos);
    let and_len = usize::from(read_u16_le(data, &mut pos));
    let xor_len = usize::from(read_u16_le(data, &mut pos));
    head.with_masks(data, pos, xor_len, and_len)
}

/// A fast-path Large Pointer update, TS_FP_LARGEPOINTERATTRIBUTE
/// (MS-RDPBCGR 2.2.9.1.2.1.11, updateCode FASTPATH_UPDATETYPE_LARGE_POINTER):
/// the New Pointer update's fields but with lengthAndMask and lengthXorMask
/// as UINT32, for a pointer of up to 384 x 384. grd sends one for every
/// cursor over 96 px either way, whatever the client's Large Pointer
/// Capability Set says (grd-rdp-cursor-renderer.c, `submit_cursor_fastpath`).
/// `None` for one too short or whose lengths overrun it.
pub(super) fn parse_large_pointer_update(data: &[u8]) -> Option<PointerEvent> {
    // The head's 12 bytes, lengthAndMask and lengthXorMask.
    if data.len() < 20 {
        return None;
    }
    let mut pos = 0;
    let head = PointerHead::read(data, &mut pos);
    let and_len = usize::try_from(read_u32_le(data, &mut pos)).ok()?;
    let xor_len = usize::try_from(read_u32_le(data, &mut pos)).ok()?;
    head.with_masks(data, pos, xor_len, and_len)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::client::bitmap_update::tests::{
        bitmap_update, padded_stream, rect, seq, small_rect, TWO_BY_TWO_32BPP,
    };
    use crate::client::bitmap_update::{BITMAP_COMPRESSION, NO_BITMAP_COMPRESSION_HDR};
    use crate::client::surface::tests::surface_bits;
    use crate::client::surface::CMDTYPE_SET_SURFACE_BITS;
    use crate::client::tests::u16s;
    use crate::protocol::pdu::UPDATETYPE_BITMAP;
    use proptest::prelude::*;

    /// A FastPath update (2.2.9.1.2.1): header byte, optional
    /// compressionFlags, size, data.
    pub(crate) fn fp_update(code: u8, frag: u8, compression: u8, data: &[u8]) -> Vec<u8> {
        let mut out = vec![(compression << 6) | (frag << 4) | code];
        if compression == 0x02 {
            out.push(0x00);
        }
        out.extend_from_slice(&(data.len() as u16).to_le_bytes());
        out.extend_from_slice(data);
        out
    }

    /// A TS_FP_LARGEPOINTERATTRIBUTE body (MS-RDPBCGR 2.2.9.1.2.1.11) as
    /// FreeRDP's `update_write_pointer_large` writes it for grd: xorBpp,
    /// cacheIndex, hotSpot, width and height (`head`, in that order), then
    /// lengthAndMask and lengthXorMask as UINT32, the XOR mask, the AND
    /// mask and the pad byte.
    pub(crate) fn large_pointer(head: [u16; 6], xor: &[u8], and: &[u8]) -> Vec<u8> {
        let mut out = u16s(&head);
        out.extend_from_slice(&(and.len() as u32).to_le_bytes());
        out.extend_from_slice(&(xor.len() as u32).to_le_bytes());
        out.extend_from_slice(xor);
        out.extend_from_slice(and);
        out.push(0); // pad
        out
    }

    /// `payload` as FreeRDP's `fastpath_send_update_pdu` sends it for grd:
    /// one update a PDU, SINGLE when it fits, else FIRST, NEXT and LAST
    /// fragments of FASTPATH_MAX_PACKET_SIZE (0x3FFF) less 20 bytes.
    fn as_freerdp_sends(code: u8, payload: &[u8]) -> Vec<Vec<u8>> {
        const MAX: usize = 0x3FFF - 20;
        let n = payload.len().div_ceil(MAX);
        payload
            .chunks(MAX)
            .enumerate()
            .map(|(i, chunk)| {
                let frag = match i {
                    _ if n == 1 => 0x00,
                    0 => 0x02,
                    _ if i == n - 1 => 0x01,
                    _ => 0x03,
                };
                fp_update(code, frag, 0, chunk)
            })
            .collect()
    }

    /// 32-bpp XOR data for a `width` x `height` pointer, no two
    /// neighbouring bytes alike, so a byte out of place shows.
    fn bgra(width: usize, height: usize) -> Vec<u8> {
        (0..width * height * 4).map(|i| (i % 251) as u8).collect()
    }

    fn fp_bitmap_update(rects: &[Vec<u8>]) -> Vec<u8> {
        let mut payload = u16s(&[UPDATETYPE_BITMAP]);
        payload.extend_from_slice(&bitmap_update(rects));
        fp_update(FASTPATH_UPDATETYPE_BITMAP, 0, 0, &payload)
    }

    /// BUG-010: every update of one fast-path PDU shares one budget, a
    /// bitmap update's rects and a SURFCMDS update's commands alike.
    #[test]
    fn the_updates_of_one_pdu_share_one_budget() {
        let empty = rect(
            4,
            4,
            32,
            BITMAP_COMPRESSION | NO_BITMAP_COMPRESSION_HDR,
            &[],
        );
        let mut pdu = fp_bitmap_update(&[empty.clone(), empty]);
        let nscodec = surface_bits(CMDTYPE_SET_SURFACE_BITS, 1, false, 4, 4, &[0; 20]);
        pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_SURFCMDS, 0, 0, &nscodec));
        let mut budget = UpdateBudget::with(2 * 4 * 4 * 4);
        let result = parse_fastpath_updates(&pdu, &mut FragmentChain::default(), &mut budget);
        assert_eq!(result.bitmaps.len(), 2);
        assert_eq!(budget.dropped(), 1);
    }

    /// BUG-006's leftover: one fast-path PDU (MS-RDPBCGR 2.2.9.1.2) is one
    /// message, every update of its fpOutputUpdates (2.2.9.1.2.1) in it, a
    /// LAST fragment's reassembled one of up to 4 MiB included, and it
    /// wrote a line for every rect, surface command and update it refused.
    #[test]
    fn one_fastpath_pdu_writes_at_most_sixteen_lines_of_a_kind() {
        use crate::client::bitmap_update::tests::{assert_bounded, refused_rects, Kind};
        use log::Level::{Debug, Warn};
        const EACH: usize = 40;
        crate::test_log::install();
        let (rects, kinds) = refused_rects(EACH);
        let mut pdu = fp_bitmap_update(&rects);
        // A SURFCMDS update's commands (2.2.9.1.2.1.10): NSCodec too short
        // for its header (MS-RDPNSC 2.2.2), a codec this client does not
        // decode, and raw pixels that do not fill their rect.
        let commands = [
            surface_bits(CMDTYPE_SET_SURFACE_BITS, 1, false, 1, 1, &[0; 4]),
            surface_bits(CMDTYPE_SET_SURFACE_BITS, 3, false, 1, 1, &[1, 2, 3, 4]),
            surface_bits(CMDTYPE_SET_SURFACE_BITS, 0, false, 2, 2, &[0; 15]),
        ]
        .concat()
        .repeat(EACH);
        pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_SURFCMDS, 0, 0, &commands));
        // Updates refused whole, each the PDU's own element.
        for _ in 0..EACH {
            let mut compressed = fp_update(FASTPATH_UPDATETYPE_PTR_NULL, 0, 0x02, &[]);
            compressed[1] = 0x21; // PACKET_COMPRESSED | PACKET_COMPR_TYPE_64K
            pdu.extend_from_slice(&compressed);
            pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x01, 0, &[0]));
            let mut overlong = rect(1, 1, 32, 0, &[]);
            overlong[16..18].copy_from_slice(&100u16.to_le_bytes()); // bitmapLength
            pdu.extend_from_slice(&fp_bitmap_update(&[overlong]));
            let mut cut = surface_bits(CMDTYPE_SET_SURFACE_BITS, 0, false, 1, 1, &[1, 2, 3, 4]);
            cut[18..22].copy_from_slice(&100u32.to_le_bytes()); // bitmapDataLength
            pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_SURFCMDS, 0, 0, &cut));
            let unknown = u16s(&[0x0007]); // no cmdType of 2.2.9.1.2.1.10.1
            pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_SURFCMDS, 0, 0, &unknown));
        }
        assert!(pdu.len() <= 16_383, "a PDU of the size 2.2.9.1.2 asks for");

        let mut budget = UpdateBudget::new();
        let result = parse_fastpath_updates(&pdu, &mut FragmentChain::default(), &mut budget);
        assert_eq!(
            result.bitmaps.len(),
            EACH,
            "a tile decoded so far is painted"
        );
        budget.finish();

        let [mut flip, too_large, undefined] = kinds;
        flip.sent += EACH; // the surface commands' raw pixels are flipped too
        let kind = |starts, target, level, name| Kind {
            starts,
            target,
            level,
            name,
            sent: EACH,
        };
        assert_bounded(&[
            flip,
            too_large,
            undefined,
            kind(
                "[nscodec] data too short: 4",
                "remo_core::client::nscodec",
                Warn,
                "NSCodec picture refused",
            ),
            kind(
                "[surface] unsupported codec_id=3",
                "remo_core::client::surface",
                Warn,
                "surface command of a codec not decoded",
            ),
            kind(
                "[fastpath] update_code=0x05 is bulk-compressed",
                "remo_core::client::fastpath",
                Warn,
                "bulk-compressed update",
            ),
            kind(
                "[fastpath] fragment of update_code=0x01 with no chain of that code open",
                "remo_core::client::fastpath",
                Debug,
                "fragment with no chain open",
            ),
            kind(
                "[bitmap] bitmap_len=100 exceeds remaining data",
                "remo_core::client::bitmap_update",
                Warn,
                "bitmap rect past its update",
            ),
            kind(
                "[surface] bitmap_len=100 exceeds remaining=4",
                "remo_core::client::surface",
                Warn,
                "surface command past its update",
            ),
            kind(
                "[surface] unknown command type=0x0007",
                "remo_core::client::surface",
                Warn,
                "unknown surface command",
            ),
        ]);
    }

    #[test]
    fn fastpath_bitmap_update_yields_the_rects() {
        let mut frag = FragmentChain::default();
        let pdu = fp_bitmap_update(&[
            rect(2, 2, 32, 0, &TWO_BY_TWO_32BPP),
            rect(1, 1, 32, 0, &[1, 2, 3, 4]),
        ]);
        let result = parse_fastpath_updates(&pdu, &mut frag, &mut UpdateBudget::new());
        assert_eq!(result.bitmaps.len(), 2);
        assert!(result.frame_ids.is_empty());
        assert!(result.pointers.is_empty());
        assert!(frag.is_empty());
    }

    /// "Both slow-path and fast-path utilize the same data format"
    /// (MS-RDPBCGR 2.2.9.1.2.1.2), so a fast-path uncompressed rect's rows
    /// are padded to four bytes as a slow-path one's are (2.2.9.1.1.3.1.2.2,
    /// BUG-052): here 3 pixels at 16 bpp, 6 bytes and 2 of padding a row.
    #[test]
    fn a_fastpath_bitmap_update_reads_uncompressed_rows_past_their_padding() {
        let (top, bottom) = (seq(7, 6), seq(1, 6));
        let stream = padded_stream(&[top.clone(), bottom.clone()], 0xEE);
        assert_eq!(stream.len(), 16);
        let pdu = fp_bitmap_update(&[rect(3, 2, 16, 0, &stream)]);
        let result = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        assert_eq!(result.bitmaps.len(), 1);
        assert_eq!(result.bitmaps[0].data, [top, bottom].concat());
    }

    #[test]
    fn fastpath_updates_are_parsed_back_to_back_with_a_compression_byte() {
        let rects = [rect(1, 1, 32, 0, &[1, 2, 3, 4])];
        let mut payload = u16s(&[UPDATETYPE_BITMAP]);
        payload.extend_from_slice(&bitmap_update(&rects));
        let mut pdu = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0, 0x02, &payload);
        pdu.extend_from_slice(&fp_update(0x02, 0, 0, &[1, 2, 3])); // PALETTE: skipped
        pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_PTR_NULL, 0, 0, &[]));
        let result = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        assert_eq!(result.bitmaps.len(), 1);
        assert!(matches!(result.pointers[..], [PointerEvent::Hide]));
    }

    /// CL-24 (inventory 2026-10-17): a payload bulk-compressed
    /// (PACKET_COMPRESSED in compressionFlags, MS-RDPBCGR 2.2.9.1.2.1) is
    /// dropped, never parsed as plain: this client offers no compression.
    #[test]
    fn a_compressed_fastpath_update_is_dropped() {
        let mut pdu = fp_update(FASTPATH_UPDATETYPE_PTR_NULL, 0, 0x02, &[]);
        pdu[1] = 0x21; // PACKET_COMPRESSED | PACKET_COMPR_TYPE_64K
        pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_CACHED, 0, 0x02, &[7, 0]));
        let result = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        assert!(matches!(result.pointers[..], [PointerEvent::Cached(7)]));
    }

    /// A compressed fragment of a chain ends the chain: the LAST after it
    /// would complete a message missing its middle, read as one update
    /// with rect headers taken from pixel bytes (found by two reviewers, audit
    /// 2026-10-22). The chain's plain fragments after it are dropped as
    /// belonging to no chain (CL-11).
    #[test]
    fn a_compressed_fragment_ends_its_chain() {
        let rects = [rect(2, 2, 32, 0, &TWO_BY_TWO_32BPP)];
        let mut payload = u16s(&[UPDATETYPE_BITMAP]);
        payload.extend_from_slice(&bitmap_update(&rects));
        let (a, rest) = payload.split_at(5);
        let (b, c) = rest.split_at(7);
        let mut frag = FragmentChain::default();
        let first = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x02, 0, a);
        parse_fastpath_updates(&first, &mut frag, &mut UpdateBudget::new());
        assert!(!frag.is_empty(), "the FIRST opens the chain");
        let mut next = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x03, 0x02, b);
        next[1] = 0x21; // PACKET_COMPRESSED | PACKET_COMPR_TYPE_64K
        parse_fastpath_updates(&next, &mut frag, &mut UpdateBudget::new());
        assert!(frag.is_empty(), "the compressed NEXT ends it");
        let last = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x01, 0, c);
        let r = parse_fastpath_updates(&last, &mut frag, &mut UpdateBudget::new());
        assert!(r.bitmaps.is_empty(), "the LAST belongs to no chain");
    }

    #[test]
    fn fastpath_fragments_are_reassembled_first_next_last() {
        let rects = [rect(2, 2, 32, 0, &TWO_BY_TWO_32BPP)];
        let mut payload = u16s(&[UPDATETYPE_BITMAP]);
        payload.extend_from_slice(&bitmap_update(&rects));
        let (a, rest) = payload.split_at(5);
        let (b, c) = rest.split_at(7);
        let mut frag = FragmentChain::default();

        let first = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x02, 0, a);
        let r = parse_fastpath_updates(&first, &mut frag, &mut UpdateBudget::new());
        assert!(r.bitmaps.is_empty());
        assert_eq!(frag.buf, a);

        let next = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x03, 0, b);
        let r = parse_fastpath_updates(&next, &mut frag, &mut UpdateBudget::new());
        assert!(r.bitmaps.is_empty());
        assert_eq!(frag.len(), a.len() + b.len());

        let last = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x01, 0, c);
        let r = parse_fastpath_updates(&last, &mut frag, &mut UpdateBudget::new());
        assert_eq!(r.bitmaps.len(), 1);
        // Flipped like any uncompressed rect (CH-40).
        assert_eq!(
            r.bitmaps[0].data,
            [9, 10, 11, 12, 13, 14, 15, 16, 1, 2, 3, 4, 5, 6, 7, 8]
        );
        assert!(frag.is_empty());
    }

    #[test]
    fn fastpath_reassembly_is_capped_at_the_advertised_max_request_size() {
        // TS_MULTIFRAGMENTUPDATE_CAPABILITYSET (MS-RDPBCGR 2.2.7.2.6): we
        // advertise maxRequestSize as the reassembly buffer, and a
        // reassembled update MUST NOT exceed it (2.2.9.1.2.1). A server
        // that keeps sending NEXT fragments must not grow the buffer past it.
        let cap = crate::protocol::pdu::caps::MAX_REQUEST_SIZE as usize;
        let chunk = vec![0x5A; 32 * 1024];
        let mut frag = FragmentChain::default();
        parse_fastpath_updates(
            &fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x02, 0, &chunk),
            &mut frag,
            &mut UpdateBudget::new(),
        );
        let next = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x03, 0, &chunk);
        for _ in 0..(cap / chunk.len() + 2) {
            parse_fastpath_updates(&next, &mut frag, &mut UpdateBudget::new());
            assert!(
                frag.len() <= cap,
                "reassembly buffer grew to {} bytes past maxRequestSize {cap}",
                frag.len()
            );
        }
        // The rest of the chain is dropped with it (CL-11).
        parse_fastpath_updates(
            &fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x01, 0, &chunk),
            &mut frag,
            &mut UpdateBudget::new(),
        );
        assert!(frag.is_empty());
    }

    /// CL-11 (inventory 2026-10-17): a NEXT or LAST is reassembled only into
    /// a chain whose FIRST was seen with the same update code. A LAST with no
    /// FIRST, one after a chain dropped over the cap, and one of another code
    /// used to be parsed from mid-chain bytes.
    #[test]
    fn a_chain_of_exactly_max_request_size_is_kept_and_one_byte_more_is_dropped() {
        // The cap is what the client advertised, so a chain of exactly that
        // many bytes is one the server was told it may send (cargo-mutants,
        // 2026-10-30: `>` read as `>=` lived). A fast-path update's size is
        // a u16, so the chain is built from 32 KiB fragments, of which the
        // cap holds exactly 126.
        let cap = crate::protocol::pdu::caps::MAX_REQUEST_SIZE as usize;
        let chunk = vec![0x5A; 32 * 1024];
        assert_eq!(cap % chunk.len(), 0);
        let mut frag = FragmentChain::default();
        parse_fastpath_updates(
            &fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x02, 0, &chunk),
            &mut frag,
            &mut UpdateBudget::new(),
        );
        let next = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x03, 0, &chunk);
        for _ in 1..cap / chunk.len() {
            parse_fastpath_updates(&next, &mut frag, &mut UpdateBudget::new());
        }
        assert_eq!(frag.len(), cap, "exactly the cap is kept");
        parse_fastpath_updates(
            &fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x03, 0, &[0x5A]),
            &mut frag,
            &mut UpdateBudget::new(),
        );
        assert!(frag.is_empty(), "one byte over the cap drops the chain");
    }

    #[test]
    fn a_pointer_update_of_exactly_its_head_parses_and_one_byte_short_does_not() {
        // The three parsers' shortest input: the head and two zero mask
        // lengths, an empty pointer the drawability check refuses later; one
        // byte less is no update (cargo-mutants, 2026-10-30: `<` read as
        // `<=` lived in two of them).
        assert!(parse_color_pointer_update(&[0u8; 14]).is_some());
        assert!(parse_color_pointer_update(&[0u8; 13]).is_none());
        assert!(parse_pointer_update(&[0u8; 16]).is_some());
        assert!(parse_pointer_update(&[0u8; 15]).is_none());
        assert!(parse_large_pointer_update(&[0u8; 20]).is_some());
        assert!(parse_large_pointer_update(&[0u8; 19]).is_none());
    }

    #[test]
    fn a_fragment_with_no_open_chain_of_its_code_is_discarded() {
        let rects = [rect(2, 2, 32, 0, &TWO_BY_TWO_32BPP)];
        let mut whole = u16s(&[UPDATETYPE_BITMAP]);
        whole.extend_from_slice(&bitmap_update(&rects));
        let last = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x01, 0, &whole);

        let mut frag = FragmentChain::default();
        assert!(
            parse_fastpath_updates(&last, &mut frag, &mut UpdateBudget::new())
                .bitmaps
                .is_empty()
        );
        assert!(frag.is_empty());

        let cap = crate::protocol::pdu::caps::MAX_REQUEST_SIZE as usize;
        let big = vec![0x5A; cap];
        parse_fastpath_updates(
            &fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x02, 0, &big[..cap / 2]),
            &mut frag,
            &mut UpdateBudget::new(),
        );
        parse_fastpath_updates(
            &fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x03, 0, &big),
            &mut frag,
            &mut UpdateBudget::new(),
        );
        assert!(frag.is_empty(), "the chain over the cap is dropped");
        assert!(
            parse_fastpath_updates(&last, &mut frag, &mut UpdateBudget::new())
                .bitmaps
                .is_empty()
        );

        let (a, b) = whole.split_at(5);
        parse_fastpath_updates(
            &fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x02, 0, a),
            &mut frag,
            &mut UpdateBudget::new(),
        );
        let other = fp_update(FASTPATH_UPDATETYPE_SURFCMDS, 0x01, 0, b);
        let r = parse_fastpath_updates(&other, &mut frag, &mut UpdateBudget::new());
        assert!(r.bitmaps.is_empty() && r.frame_ids.is_empty());
        assert!(frag.is_empty(), "a LAST of another code ends the chain");

        // and the ordinary chain still reassembles after all that
        parse_fastpath_updates(
            &fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x02, 0, a),
            &mut frag,
            &mut UpdateBudget::new(),
        );
        let r = parse_fastpath_updates(
            &fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x01, 0, b),
            &mut frag,
            &mut UpdateBudget::new(),
        );
        assert_eq!(r.bitmaps.len(), 1);
    }

    #[test]
    fn a_first_fragment_discards_a_stale_partial_chain() {
        let mut frag = FragmentChain {
            code: Some(FASTPATH_UPDATETYPE_BITMAP),
            buf: vec![0xAA; 10],
        };
        let first = fp_update(FASTPATH_UPDATETYPE_BITMAP, 0x02, 0, &[1, 2]);
        parse_fastpath_updates(&first, &mut frag, &mut UpdateBudget::new());
        assert_eq!(frag.buf, [1, 2]);
    }

    #[test]
    fn fastpath_updates_stop_at_a_truncated_header_or_overlong_size() {
        let mut frag = FragmentChain::default();
        // header only
        let r = parse_fastpath_updates(
            &[FASTPATH_UPDATETYPE_PTR_NULL],
            &mut frag,
            &mut UpdateBudget::new(),
        );
        assert!(r.pointers.is_empty());
        // compression flag announced, byte missing
        let r = parse_fastpath_updates(
            &[0x80 | FASTPATH_UPDATETYPE_PTR_NULL],
            &mut frag,
            &mut UpdateBudget::new(),
        );
        assert!(r.pointers.is_empty());
        // size field cut
        let r = parse_fastpath_updates(
            &[FASTPATH_UPDATETYPE_PTR_NULL, 0x00],
            &mut frag,
            &mut UpdateBudget::new(),
        );
        assert!(r.pointers.is_empty());
        // size exceeds the data: warned and dropped, nothing after it is read
        let mut pdu = fp_update(FASTPATH_UPDATETYPE_CACHED, 0, 0, &[7, 0]);
        pdu[1] = 0xFF;
        pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_PTR_NULL, 0, 0, &[]));
        let r = parse_fastpath_updates(&pdu, &mut frag, &mut UpdateBudget::new());
        assert!(r.pointers.is_empty());
        assert!(
            parse_fastpath_updates(&[], &mut frag, &mut UpdateBudget::new())
                .bitmaps
                .is_empty()
        );
    }

    /// CL-3: an update for a slot and a cached pointer naming another, in
    /// one PDU, both come out in the order sent.
    #[test]
    fn every_pointer_update_of_one_pdu_is_kept_in_order() {
        let mut ptr = u16s(&[32, 3, 1, 2, 1, 1, 0, 0]);
        ptr.truncate(16);
        let mut pdu = fp_update(FASTPATH_UPDATETYPE_POINTER, 0, 0, &ptr);
        pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_CACHED, 0, 0, &[5, 0]));
        let r = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        assert!(matches!(
            r.pointers[..],
            [PointerEvent::Update { idx: 3, .. }, PointerEvent::Cached(5)]
        ));
    }

    #[test]
    fn pointer_updates_map_to_pointer_events() {
        let pdu = fp_update(FASTPATH_UPDATETYPE_CACHED, 0, 0, &[7, 0]);
        let r = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        assert!(matches!(r.pointers[..], [PointerEvent::Cached(7)]));

        let pdu = fp_update(FASTPATH_UPDATETYPE_CACHED, 0, 0, &[7]);
        let r = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        assert!(r.pointers.is_empty());

        let mut ptr = u16s(&[32, 3, 1, 2, 2, 1, 4, 8]);
        ptr.extend_from_slice(&[0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7]); // xor
        ptr.extend_from_slice(&[0xB0, 0xB1, 0xB2, 0xB3]); // and mask
        let pdu = fp_update(FASTPATH_UPDATETYPE_POINTER, 0, 0, &ptr);
        let r = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        match r.pointers.into_iter().next() {
            Some(PointerEvent::Update {
                idx,
                xor_bpp,
                hot_x,
                hot_y,
                width,
                height,
                and_mask,
                xor_data,
            }) => {
                assert_eq!(
                    (idx, xor_bpp, hot_x, hot_y, width, height),
                    (3, 32, 1, 2, 2, 1)
                );
                assert_eq!(xor_data, [0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7]);
                assert_eq!(and_mask, [0xB0, 0xB1, 0xB2, 0xB3]);
            }
            _ => panic!("expected a pointer update"),
        }

        // A Color Pointer update is the same without xorBpp, 24 bpp by
        // definition (2.2.9.1.1.4.4); its 2 x 1 picture is 6 bytes padded to
        // the 8 of a 4-byte scan line (COR-009).
        let mut ptr = u16s(&[3, 1, 2, 2, 1, 4, 8]);
        ptr.extend_from_slice(&[0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7]); // xor
        ptr.extend_from_slice(&[0xB0, 0xB1, 0xB2, 0xB3]); // and mask
        let pdu = fp_update(FASTPATH_UPDATETYPE_COLOR, 0, 0, &ptr);
        let r = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        match r.pointers.into_iter().next() {
            Some(PointerEvent::Update {
                idx,
                xor_bpp,
                hot_x,
                hot_y,
                width,
                height,
                and_mask,
                xor_data,
            }) => {
                assert_eq!(
                    (idx, xor_bpp, hot_x, hot_y, width, height),
                    (3, 24, 1, 2, 2, 1)
                );
                assert_eq!(xor_data, [0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0xA6, 0xA7]);
                assert_eq!(and_mask, [0xB0, 0xB1, 0xB2, 0xB3]);
            }
            _ => panic!("expected a colour pointer update"),
        }
        let short = fp_update(FASTPATH_UPDATETYPE_COLOR, 0, 0, &u16s(&[3, 1, 2, 2, 1, 4]));
        let r = parse_fastpath_updates(
            &short,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        assert!(
            r.pointers.is_empty(),
            "a Color Pointer too short for its lengths is dropped"
        );

        // The masks come after the 16-byte header and must both fit.
        assert!(parse_pointer_update(&ptr[..15]).is_none());
        assert!(parse_pointer_update(&ptr[..ptr.len() - 1]).is_none());
        let short = u16s(&[32, 0, 0, 0, 1, 1, 0, 0]);
        assert!(matches!(
            parse_pointer_update(&short),
            Some(PointerEvent::Update { and_mask, xor_data, .. })
                if and_mask.is_empty() && xor_data.is_empty()
        ));
    }

    /// A New or Large Pointer update this client cannot draw is one of its
    /// PDU's elements (CLAUDE.md, Logging conventions; BUG-006): checked
    /// when the PDU is read and dropped there, its warning one of 16 of a
    /// kind. `PointerEvent::to_rgba`, which the wasm calls once an event,
    /// wrote one a pointer, so one 32,767-byte PDU of 19-byte updates
    /// wrote about 1,700. Here every pointer that comes out is converted,
    /// as the wasm's `deliver_pointer` does.
    #[test]
    fn one_pdu_of_undrawable_pointers_writes_at_most_sixteen_lines_of_a_kind() {
        use crate::client::bitmap_update::tests::{assert_bounded, Kind};
        use log::Level::Warn;
        const EACH: usize = 40;
        crate::test_log::install();
        let new_pointer = |head: [u16; 6]| {
            let mut body = u16s(&head);
            body.extend_from_slice(&[0; 4]); // no masks
            fp_update(FASTPATH_UPDATETYPE_POINTER, 0, 0, &body)
        };
        let mut pdu = Vec::new();
        for _ in 0..EACH {
            // A depth no frontend decodes (2.2.9.1.1.4.5 lets xorBpp be
            // any), past 384 x 384 as a New and as a Large Pointer update,
            // and no pixels at all, which says nothing.
            pdu.extend_from_slice(&new_pointer([8, 1, 0, 0, 1, 1]));
            pdu.extend_from_slice(&new_pointer([32, 2, 0, 0, 385, 1]));
            let large = large_pointer([32, 3, 0, 0, 1, 385], &[], &[]);
            pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_LARGE_POINTER, 0, 0, &large));
            pdu.extend_from_slice(&new_pointer([32, 4, 0, 0, 0, 1]));
        }
        let mut drawable = u16s(&[32, 5, 0, 0, 1, 1, 0, 4]);
        drawable.extend_from_slice(&[1, 2, 3, 255]);
        pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_POINTER, 0, 0, &drawable));
        assert!(pdu.len() <= 0x7FFF, "one fast-path PDU (2.2.9.1.2)");

        let mut budget = UpdateBudget::new();
        let result = parse_fastpath_updates(&pdu, &mut FragmentChain::default(), &mut budget);
        for pointer in &result.pointers {
            let _ = pointer.to_rgba();
        }
        budget.finish();

        let kind = |starts, name, sent| Kind {
            starts,
            target: "remo_core::client::event",
            level: Warn,
            name,
            sent,
        };
        assert_bounded(&[
            kind(
                "[pointer] unsupported xor_bpp=8",
                "pointer of a depth not drawn",
                EACH,
            ),
            kind("[pointer] dropping a ", "pointer too large", 2 * EACH),
        ]);
        assert!(
            matches!(result.pointers[..], [PointerEvent::Update { idx: 5, .. }]),
            "only the drawable pointer comes out"
        );
    }

    /// PROTO-012: grd sends a cursor wider or taller than 96 px as a Large
    /// Pointer update, 32 bpp with no AND mask, then names its slot in a
    /// Cached Pointer update (grd-rdp-cursor-renderer.c,
    /// `submit_cursor_fastpath` and `maybe_update_cursor`; it never reads
    /// the client's Large Pointer Capability Set). The update was dropped
    /// at the update-code filter, so the Cached found an empty slot, or a
    /// stale shape once grd's LRU reused the slot. 64 px at 200% is 128.
    #[test]
    fn a_large_pointer_and_the_cached_update_naming_it_come_out_in_order() {
        let xor = bgra(128, 128);
        let body = large_pointer([32, 7, 5, 9, 128, 128], &xor, &[]);
        let mut pdus = as_freerdp_sends(FASTPATH_UPDATETYPE_LARGE_POINTER, &body);
        assert_eq!(pdus.len(), 5, "FIRST, three NEXT and LAST");
        let cached = fp_update(FASTPATH_UPDATETYPE_CACHED, 0, 0, &[7, 0]);
        pdus.last_mut().unwrap().extend_from_slice(&cached);
        let mut frag = FragmentChain::default();
        let (last, chain) = pdus.split_last().unwrap();
        for pdu in chain {
            let r = parse_fastpath_updates(pdu, &mut frag, &mut UpdateBudget::new());
            assert!(r.pointers.is_empty());
        }
        let r = parse_fastpath_updates(last, &mut frag, &mut UpdateBudget::new());
        match &r.pointers[..] {
            [PointerEvent::Update {
                idx: 7,
                xor_bpp: 32,
                hot_x: 5,
                hot_y: 9,
                width: 128,
                height: 128,
                and_mask,
                xor_data,
            }, PointerEvent::Cached(7)] => {
                assert!(and_mask.is_empty());
                assert!(*xor_data == xor, "the XOR mask as sent");
            }
            other => panic!(
                "{} pointer events, not the update and its cached",
                other.len()
            ),
        }
        assert!(frag.is_empty());
    }

    /// The largest pointer MS-RDPBCGR allows, 384 x 384 (2.2.9.1.2.1.11),
    /// with an AND mask, in 38 fragments: reassembled whole within the
    /// maxRequestSize this client advertises (2.2.7.2.6), which 2.2.7.2.7
    /// asks to be at least 608,299 bytes for it.
    #[test]
    fn a_384_pointer_is_reassembled_from_its_fragments() {
        let xor = bgra(384, 384);
        let and: Vec<u8> = (0..384 * 48).map(|i| (i % 7) as u8).collect();
        let body = large_pointer([32, 19, 383, 0, 384, 384], &xor, &and);
        assert!(body.len() <= 608_299 && 608_299 <= MAX_REQUEST_SIZE as usize);
        let pdus = as_freerdp_sends(FASTPATH_UPDATETYPE_LARGE_POINTER, &body);
        assert_eq!(pdus.len(), 38);
        let mut frag = FragmentChain::default();
        let mut pointers = Vec::new();
        for pdu in &pdus {
            pointers
                .extend(parse_fastpath_updates(pdu, &mut frag, &mut UpdateBudget::new()).pointers);
        }
        match &pointers[..] {
            [PointerEvent::Update {
                idx: 19,
                hot_x: 383,
                width: 384,
                height: 384,
                and_mask,
                xor_data,
                ..
            }] => {
                assert!(*and_mask == and);
                assert!(*xor_data == xor);
            }
            other => panic!("{} pointer events, not the one update", other.len()),
        }
        assert!(frag.is_empty());
    }

    /// The masks must lie within the update; the pad byte after them is
    /// optional (2.2.9.1.2.1.11). Lengths are UINT32, so `pos + length`
    /// would wrap on wasm32 near their top (CH-2): a length of u32::MAX
    /// is refused, not wrapped.
    #[test]
    fn a_large_pointer_whose_masks_overrun_it_comes_to_nothing() {
        let body = large_pointer([32, 1, 0, 0, 2, 2], &[0xA5; 16], &[0x5A; 4]);
        for cut in 0..body.len() - 1 {
            assert!(
                parse_large_pointer_update(&body[..cut]).is_none(),
                "cut at {cut}"
            );
        }
        assert!(
            parse_large_pointer_update(&body[..body.len() - 1]).is_some(),
            "no pad byte"
        );
        for (at, field) in [(12, "lengthAndMask"), (16, "lengthXorMask")] {
            let mut long = body.clone();
            long[at..at + 4].copy_from_slice(&u32::MAX.to_le_bytes());
            assert!(parse_large_pointer_update(&long).is_none(), "{field}");
            long[at..at + 4].copy_from_slice(&(u32::MAX - 15).to_le_bytes());
            assert!(
                parse_large_pointer_update(&long).is_none(),
                "{field}, near the top"
            );
        }
        let mut both = body;
        both[12..20].copy_from_slice(&[0xFF; 8]);
        assert!(parse_large_pointer_update(&both).is_none());
        // Through the fast path: nothing of it comes out, and the PDU's
        // next update is still read.
        let mut pdu = fp_update(FASTPATH_UPDATETYPE_LARGE_POINTER, 0, 0, &both);
        pdu.extend_from_slice(&fp_update(FASTPATH_UPDATETYPE_CACHED, 0, 0, &[3, 0]));
        let r = parse_fastpath_updates(
            &pdu,
            &mut FragmentChain::default(),
            &mut UpdateBudget::new(),
        );
        assert!(matches!(r.pointers[..], [PointerEvent::Cached(3)]));
    }

    proptest! {
        #[test]
        fn fastpath_updates_never_panic_on_arbitrary_bytes(
            data in proptest::collection::vec(any::<u8>(), 0..256),
            frag in proptest::collection::vec(any::<u8>(), 0..32),
            code in any::<bool>(),
        ) {
            // Every update code, bitmaps included: CP-03 bounded
            // what a bitmap's dimensions reach, so nothing is remapped (CL-43).
            let mut frag = FragmentChain { code: code.then_some(FASTPATH_UPDATETYPE_BITMAP), buf: frag };
            parse_fastpath_updates(&data, &mut frag, &mut UpdateBudget::new());
            prop_assert!(frag.len() <= data.len() + 32);
        }

        #[test]
        fn a_fastpath_bitmap_update_truncated_anywhere_never_panics(
            rects in proptest::collection::vec(small_rect(), 1..3),
            cut in 0usize..400,
            size_delta in -2i32..3,
        ) {
            let mut pdu = fp_bitmap_update(&rects);
            let size = i32::from(u16::from_le_bytes([pdu[1], pdu[2]])) + size_delta;
            pdu[1..3].copy_from_slice(&(size.max(0) as u16).to_le_bytes());
            let cut = cut.min(pdu.len());
            let mut frag = FragmentChain::default();
            let r = parse_fastpath_updates(&pdu[..cut], &mut frag, &mut UpdateBudget::new());
            prop_assert!(r.bitmaps.len() <= rects.len());
            prop_assert!(frag.is_empty());
        }

        #[test]
        fn pointer_updates_never_panic(data in proptest::collection::vec(any::<u8>(), 0..80)) {
            match parse_pointer_update(&data) {
                Some(PointerEvent::Update { and_mask, xor_data, .. }) => {
                    prop_assert!(16 + and_mask.len() + xor_data.len() <= data.len());
                }
                Some(_) => prop_assert!(false, "only Update comes out of parse_pointer_update"),
                None => {
                    let too_short = data.len() < 16 || {
                        let m = u16::from_le_bytes([data[12], data[13]]) as usize;
                        let d = u16::from_le_bytes([data[14], data[15]]) as usize;
                        16 + m + d > data.len()
                    };
                    prop_assert!(too_short);
                }
            }
        }

        /// TS_FP_LARGEPOINTERATTRIBUTE's fixed 20 bytes, lengths small or
        /// anything up to u32::MAX, then whatever follows, cut anywhere:
        /// no panic, and the masks never claim more than the update holds.
        #[test]
        fn large_pointer_updates_never_panic(
            head in proptest::collection::vec(any::<u8>(), 12),
            and_len in prop_oneof![0u32..40, any::<u32>()],
            xor_len in prop_oneof![0u32..40, any::<u32>()],
            rest in proptest::collection::vec(any::<u8>(), 0..96),
            cut in any::<proptest::sample::Index>(),
        ) {
            let mut data = head;
            data.extend_from_slice(&and_len.to_le_bytes());
            data.extend_from_slice(&xor_len.to_le_bytes());
            data.extend_from_slice(&rest);
            let data = &data[..cut.index(data.len() + 1)];
            let fits = data.len() >= 20
                && 20 + u64::from(and_len) + u64::from(xor_len) <= data.len() as u64;
            match parse_large_pointer_update(data) {
                Some(PointerEvent::Update { and_mask, xor_data, .. }) => {
                    prop_assert!(fits);
                    prop_assert_eq!(and_mask.len() as u64, u64::from(and_len));
                    prop_assert_eq!(xor_data.len() as u64, u64::from(xor_len));
                }
                Some(_) => prop_assert!(false, "only Update comes out of a large pointer"),
                None => prop_assert!(!fits),
            }
        }

        /// What the builder writes, the parser reads back, pad byte or not.
        #[test]
        fn a_large_pointer_round_trips(
            head in any::<[u16; 6]>(),
            xor in proptest::collection::vec(any::<u8>(), 0..64),
            and in proptest::collection::vec(any::<u8>(), 0..16),
            pad in any::<bool>(),
        ) {
            let mut body = large_pointer(head, &xor, &and);
            if !pad {
                body.pop();
            }
            match parse_large_pointer_update(&body) {
                Some(PointerEvent::Update { xor_bpp, idx, hot_x, hot_y, width, height, and_mask, xor_data }) => {
                    prop_assert_eq!([xor_bpp, idx, hot_x, hot_y, width, height], head);
                    prop_assert_eq!(xor_data, xor);
                    prop_assert_eq!(and_mask, and);
                }
                _ => prop_assert!(false, "a large pointer as built is read back"),
            }
        }
    }
}
