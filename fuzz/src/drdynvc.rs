//! The dynamic virtual channel multiplexer: `DrdynvcHandler::process`
//! (MS-RDPEDYC 2.2), the one reader of DVC headers, channel ids of every
//! width, DATA_FIRST/DATA reassembly with its caps, CREATE and CLOSE, and the
//! dispatch into the graphics, display control and audio channels behind
//! them, as inventory.md section 4's `fuzz_drdynvc` specifies it (added by the
//! audit of 2026-10-22: the specified target did not exist).
//!
//! The handler keeps its channels and fragments between PDUs, so the input
//! is a sequence of PDUs, each prefixed by a little-endian u16 length (the
//! last one taking whatever is left), the way `rdpsnd`'s is; the first
//! byte's low bit turns the audio channel on, which a session that asked for
//! no audio refuses, and its next three bits the camera, the microphone and
//! USB (docs/design/2026-12-03-camera-microphone-and-usb.md). With a device
//! on, the driver does what the page does: it shares a camera and a USB
//! device as soon as the server's channel takes one, answers every sample
//! the server asks for, sends a packet of silence when the microphone opens,
//! and completes every USB request, so the fuzzer reaches each hub's whole
//! state machine and not only its first message.

use remo_core::protocol::drdynvc::{DrdynvcHandler, DvcOutput};
use remo_core::protocol::rdpeai::MicEvent;
use remo_core::protocol::rdpecam::{CameraEvent, MediaType, VideoFormat};
use remo_core::protocol::rdpeusb::{UsbCompletion, UsbDeviceInfo, UsbEvent, UsbOp, UsbStatus};

/// The most bytes the driver reads back for a USB request, so a request for
/// 4 GB costs the run nothing.
const MAX_USB_READ: usize = 4096;

/// The largest single PDU an answer can be: an audio channel's Client Audio
/// Formats reply (32 formats of at most 18 + 65,535 bytes behind 24 bytes of
/// header and body, and the 8-byte Quality Mode PDU, as the `rdpsnd`
/// target's bound has it) inside a DYNVC_DATA header of at most 5 bytes.
const MAX_OUTGOING: usize = 5 + 4 + 20 + 32 * (18 + 65_535) + 8;

/// One input, one run of the target.
pub fn run(data: &[u8]) {
    crate::logging::all();
    let Some((&first, mut rest)) = data.split_first() else {
        return;
    };
    let mut handler = DrdynvcHandler::new();
    handler.set_audio(first & 1 != 0);
    let (camera, microphone, usb) = (first & 2 != 0, first & 4 != 0, first & 8 != 0);
    handler.set_devices(camera, microphone, usb);
    let mut page = Page::default();
    while !rest.is_empty() {
        let (pdu, next) = match rest.split_first_chunk::<2>() {
            Some((len, tail)) => {
                tail.split_at(usize::from(u16::from_le_bytes(*len)).min(tail.len()))
            }
            None => (rest, &[][..]),
        };
        rest = next;
        // A graphics channel's lost ZGFX stream ends a session (DEC-REQ-004,
        // audit 2026-10-22); the handler refuses that channel's later
        // payloads, and the rest of the input still reaches the others.
        let Ok(out) = handler.process(pdu) else {
            continue;
        };
        bounded(&out);
        page.answer(&mut handler, out);
        if camera && !page.camera_shared && handler.add_camera(1, "Camera", &[media()]).is_ok() {
            page.camera_shared = true;
        }
        if usb && !page.usb_shared && handler.usb_add(1, &usb_device()).is_ok() {
            page.usb_shared = true;
        }
    }
}

/// Every answer the handler made is one PDU within the bound.
fn bounded(out: &DvcOutput) {
    for answer in &out.outgoing {
        assert!(
            answer.len() <= MAX_OUTGOING,
            "an answer of {} bytes",
            answer.len()
        );
    }
}

/// What the page has shared.
#[derive(Default)]
struct Page {
    camera_shared: bool,
    usb_shared: bool,
}

impl Page {
    /// Answer what the handler asked of the page, as the page does, and
    /// what those answers ask in turn, to a bounded depth.
    fn answer(&mut self, handler: &mut DrdynvcHandler, out: DvcOutput) {
        let mut pending = vec![out];
        let mut rounds = 0;
        while let Some(out) = pending.pop() {
            rounds += 1;
            if rounds > 64 {
                return;
            }
            for event in &out.camera {
                if let CameraEvent::SampleWanted { camera, stream } = event {
                    let next = handler.camera_sample(*camera, *stream, &[0, 0, 0, 1, 0x65, 0x88]);
                    bounded(&next);
                    pending.push(next);
                }
            }
            for event in &out.microphone {
                if let MicEvent::Open {
                    format,
                    frames_per_packet,
                } = event
                {
                    let frame = usize::from(format.block_align.max(1));
                    let frames = usize::try_from(*frames_per_packet).unwrap_or(0).min(256);
                    let next = handler.microphone_data(&vec![0; frame * frames]);
                    bounded(&next);
                    pending.push(next);
                }
            }
            for event in &out.usb {
                if let UsbEvent::Request {
                    device,
                    request,
                    op,
                } = event
                {
                    let next = handler.usb_complete(*device, *request, &completion(op));
                    bounded(&next);
                    pending.push(next);
                }
            }
        }
    }
}

/// A completion that does what `op` asked, reading back at most
/// [`MAX_USB_READ`] bytes.
fn completion(op: &UsbOp) -> UsbCompletion {
    let read = |length: u32| vec![0x5a; usize::try_from(length).unwrap_or(0).min(MAX_USB_READ)];
    let (data, written, packets) = match op {
        UsbOp::ControlIn { length, .. } | UsbOp::TransferIn { length, .. } => {
            (read(*length), 0, Vec::new())
        }
        UsbOp::ControlOut { data, .. } | UsbOp::TransferOut { data, .. } => (
            Vec::new(),
            u32::try_from(data.len()).unwrap_or(u32::MAX),
            Vec::new(),
        ),
        UsbOp::IsochIn { packets, .. } => {
            let lengths: Vec<u32> = packets.iter().take(64).copied().collect();
            let total = lengths.iter().map(|l| u64::from(*l)).sum::<u64>();
            (
                read(u32::try_from(total).unwrap_or(u32::MAX)),
                0,
                lengths
                    .into_iter()
                    .map(|l| (UsbStatus::Ok, l.min(64)))
                    .collect(),
            )
        }
        UsbOp::IsochOut { data, packets, .. } => (
            Vec::new(),
            u32::try_from(data.len()).unwrap_or(u32::MAX),
            packets
                .iter()
                .take(64)
                .map(|l| (UsbStatus::Ok, *l))
                .collect(),
        ),
        _ => (Vec::new(), 0, Vec::new()),
    };
    UsbCompletion {
        status: UsbStatus::Ok,
        data,
        written,
        packets,
    }
}

/// The media type the driver's camera offers.
fn media() -> MediaType {
    MediaType {
        format: VideoFormat::H264,
        width: 640,
        height: 480,
        frame_rate_numerator: 30,
        frame_rate_denominator: 1,
        pixel_aspect_ratio_numerator: 1,
        pixel_aspect_ratio_denominator: 1,
        flags: 0x01,
    }
}

/// A vendor device with one interface of a bulk endpoint each way and an
/// interrupt endpoint in (USB 2.0 9.6), as the virtual test device has.
fn usb_device() -> UsbDeviceInfo {
    let device = vec![
        18, 1, 0x00, 0x02, 0, 0, 0, 64, 0x09, 0x12, 0x01, 0x00, 0x00, 0x01, 1, 2, 3, 1,
    ];
    let mut configuration = vec![9, 2, 39, 0, 1, 1, 0, 0x80, 50];
    configuration.extend_from_slice(&[9, 4, 0, 0, 3, 0xff, 0, 0, 0]);
    configuration.extend_from_slice(&[7, 5, 0x01, 2, 0x00, 0x02, 0]);
    configuration.extend_from_slice(&[7, 5, 0x81, 2, 0x00, 0x02, 0]);
    configuration.extend_from_slice(&[7, 5, 0x82, 3, 0x08, 0x00, 4]);
    UsbDeviceInfo {
        device_descriptor: device,
        configurations: vec![configuration],
        product: Some("remo test device".into()),
        manufacturer: Some("remo".into()),
        serial: Some("1".into()),
        high_speed: true,
    }
}
