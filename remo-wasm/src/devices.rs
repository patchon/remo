//! A camera, a microphone and USB devices of the person's computer, between
//! core's hubs and the page (`docs/design/2026-12-03-camera-microphone-and-usb.md`;
//! the page's side of the contract is `static/devices.mjs`), and the printer
//! whose jobs come here (`docs/design/2026-12-27-printing-to-this-computer.md`),
//! and the folder shared there (`docs/design/2026-12-28-a-folder-of-this-computers.md`).
//!
//! What a device carries is the person's (CLAUDE.md, Devices from this
//! computer): a camera sample, a microphone packet, a USB transfer, a
//! printed document and a folder's names and files cross here as values the
//! page owns, never into a log line, and every type here that holds such
//! bytes prints their length in `Debug`.

use js_sys::{Array, Object, Uint8Array};
use remo_core::protocol::drive::{DriveAsk, DriveEntry, DriveEvent, DriveFailure};
use remo_core::protocol::rdpeai::{MicEvent, MicFormat};
use remo_core::protocol::rdpecam::{CameraEvent, CameraId, MediaType, VideoFormat};
use remo_core::protocol::rdpepc::{JobFailure, PrinterEvent};
use remo_core::protocol::rdpeusb::{UsbDeviceInfo, UsbEvent, UsbId, UsbOp, UsbStatus};
use wasm_bindgen::JsValue;

use crate::deliver::set;

/// What the session tells the page of the devices, for `onCamera`,
/// `onMicrophone`, `onUsb`, `onPrinter` and `onDrive`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeviceReport {
    /// What the camera channels said.
    Camera(CameraEvent),
    /// Core refused a camera the page shared, with its reason.
    CameraRefused {
        /// The camera.
        camera: CameraId,
        /// Core's words.
        reason: String,
    },
    /// What the audio input channel said.
    Microphone(MicEvent),
    /// What the USB channels said.
    Usb(UsbEvent),
    /// Core refused a USB device the page shared, with its reason.
    UsbRefused {
        /// The device.
        device: UsbId,
        /// Core's words.
        reason: String,
    },
    /// What the printer brought.
    Printer(PrinterEvent),
    /// Core refused the printer the page shared, with its reason.
    PrinterRefused {
        /// Core's words.
        reason: String,
    },
    /// What the shared folder brought.
    Drive {
        /// The page's id for it.
        drive: u32,
        /// What.
        event: DriveEvent,
    },
    /// Core refused the folder the page shared, with its reason.
    DriveRefused {
        /// The page's id for it.
        drive: u32,
        /// Core's words.
        reason: String,
    },
}

/// The page's answer to something the server asked of the shared folder, on
/// the input queue. Its `Debug` names sizes and counts, as core's types do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DriveAnswer {
    /// What a path names.
    Found(DriveEntry),
    /// What is in a folder.
    Listed(Vec<DriveEntry>),
    /// A file's bytes.
    Read(DeviceBytes),
    /// Why there is none.
    Failed(DriveFailure),
}

/// Why the page has no answer, the contract's spelling.
pub fn drive_failure_of(name: &str) -> Option<DriveFailure> {
    match name {
        "not-found" => Some(DriveFailure::NotFound),
        "no-folder" => Some(DriveFailure::NoFolder),
        "denied" => Some(DriveFailure::Denied),
        "changed" => Some(DriveFailure::Changed),
        _ => None,
    }
}

/// A file or folder as the page has it: its size and the time it was last
/// changed are JavaScript numbers, a file's `size` and `lastModified`. A
/// number that is no size or time is 0.
pub fn drive_entry(name: String, folder: bool, size: f64, modified: f64) -> DriveEntry {
    // `as` saturates a float out of range and takes NaN as 0.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (size, modified) = (size as u64, modified as i64);
    DriveEntry {
        name,
        folder,
        size,
        modified,
    }
}

/// A folder's list as the page hands it over, a column of each kind; `None`
/// when they are not of one length.
pub fn drive_entries(
    names: Vec<String>,
    folders: &[u8],
    sizes: &[f64],
    modified: &[f64],
) -> Option<Vec<DriveEntry>> {
    if [folders.len(), sizes.len(), modified.len()] != [names.len(); 3] {
        return None;
    }
    let rest = folders.iter().zip(sizes).zip(modified);
    let entries = names.into_iter().zip(rest);
    Some(
        entries
            .map(|(name, ((folder, size), modified))| {
                drive_entry(name, *folder != 0, *size, *modified)
            })
            .collect(),
    )
}

/// A device's bytes on the input queue: a camera sample or a microphone
/// packet, printed by its length alone.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceBytes(pub Vec<u8>);

impl std::fmt::Debug for DeviceBytes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} bytes", self.0.len())
    }
}

/// A USB device the page shares, on the input queue: its descriptors are
/// printed by their lengths (`UsbDeviceInfo`'s `Debug`).
#[derive(Clone, Debug)]
pub struct UsbAdd(pub UsbDeviceInfo);

impl PartialEq for UsbAdd {
    fn eq(&self, other: &Self) -> bool {
        let (a, b) = (&self.0, &other.0);
        a.device_descriptor == b.device_descriptor
            && a.configurations == b.configurations
            && a.product == b.product
            && a.manufacturer == b.manufacturer
            && a.serial == b.serial
            && a.high_speed == b.high_speed
    }
}

impl Eq for UsbAdd {}

/// The page's name for a video format, the contract's spelling.
pub fn format_name(format: VideoFormat) -> &'static str {
    match format {
        VideoFormat::H264 => "h264",
        VideoFormat::Mjpg => "mjpg",
        VideoFormat::Yuy2 => "yuy2",
        VideoFormat::Nv12 => "nv12",
        VideoFormat::I420 => "i420",
        VideoFormat::Rgb24 => "rgb24",
        VideoFormat::Rgb32 => "rgb32",
    }
}

/// The video format the page names, if it is one.
pub fn format_of(name: &str) -> Option<VideoFormat> {
    [
        VideoFormat::H264,
        VideoFormat::Mjpg,
        VideoFormat::Yuy2,
        VideoFormat::Nv12,
        VideoFormat::I420,
        VideoFormat::Rgb24,
        VideoFormat::Rgb32,
    ]
    .into_iter()
    .find(|f| format_name(*f) == name)
}

/// MS-RDPECAM's `DecodingRequired` (0x01), for a compressed format the server
/// decodes: H.264 and Motion JPEG. The raw formats go as they are.
pub fn media_flags(format: VideoFormat) -> u8 {
    match format {
        VideoFormat::H264 | VideoFormat::Mjpg => 0x01,
        _ => 0x00,
    }
}

/// The USB status the page names, if it is one (WebUSB's
/// `USBTransferStatus`, and the page's own `'error'` and `'cancelled'`).
pub fn status_of(name: &str) -> Option<UsbStatus> {
    match name {
        "ok" => Some(UsbStatus::Ok),
        "stall" => Some(UsbStatus::Stall),
        "babble" => Some(UsbStatus::Babble),
        "error" => Some(UsbStatus::Error),
        "cancelled" => Some(UsbStatus::Cancelled),
        _ => None,
    }
}

/// An operation's `kind`, the contract's spelling.
pub fn op_kind(op: &UsbOp) -> &'static str {
    match op {
        UsbOp::SelectConfiguration { .. } => "select-configuration",
        UsbOp::SelectInterface { .. } => "select-interface",
        UsbOp::ControlIn { .. } => "control-in",
        UsbOp::ControlOut { .. } => "control-out",
        UsbOp::TransferIn { .. } => "transfer-in",
        UsbOp::TransferOut { .. } => "transfer-out",
        UsbOp::IsochIn { .. } => "isoch-in",
        UsbOp::IsochOut { .. } => "isoch-out",
        UsbOp::ClearHalt { .. } => "clear-halt",
        UsbOp::Reset => "reset",
    }
}

/// A report's `kind`, the contract's spelling, and which callback takes it.
pub fn report_kind(report: &DeviceReport) -> (Callback, &'static str) {
    match report {
        DeviceReport::Camera(event) => (
            Callback::Camera,
            match event {
                CameraEvent::Ready => "ready",
                CameraEvent::Gone => "gone",
                CameraEvent::Activated { .. } => "activated",
                CameraEvent::Started { .. } => "started",
                CameraEvent::SampleWanted { .. } => "sample",
                CameraEvent::Stopped { .. } => "stopped",
                CameraEvent::Deactivated { .. } => "deactivated",
            },
        ),
        DeviceReport::CameraRefused { .. } => (Callback::Camera, "refused"),
        DeviceReport::Microphone(event) => (
            Callback::Microphone,
            match event {
                MicEvent::Ready => "ready",
                MicEvent::Open { .. } => "open",
                MicEvent::FormatChanged { .. } => "format",
                MicEvent::Closed => "closed",
            },
        ),
        DeviceReport::Usb(event) => (
            Callback::Usb,
            match event {
                UsbEvent::Ready => "ready",
                UsbEvent::Gone => "gone",
                UsbEvent::Added { .. } => "added",
                UsbEvent::Request { .. } => "request",
                UsbEvent::Cancel { .. } => "cancel",
                UsbEvent::Retracted { .. } => "retracted",
            },
        ),
        DeviceReport::UsbRefused { .. } => (Callback::Usb, "refused"),
        DeviceReport::Printer(event) => (
            Callback::Printer,
            match event {
                PrinterEvent::Accepted => "accepted",
                PrinterEvent::Refused { .. } => "refused",
                PrinterEvent::Started { .. } => "started",
                PrinterEvent::Data { .. } => "data",
                PrinterEvent::Ended { .. } => "ended",
                PrinterEvent::Failed { .. } => "failed",
                PrinterEvent::TooManyJobs => "too-many",
            },
        ),
        DeviceReport::PrinterRefused { .. } => (Callback::Printer, "refused"),
        DeviceReport::Drive { event, .. } => (
            Callback::Drive,
            match event {
                DriveEvent::Accepted => "accepted",
                DriveEvent::Refused { .. } => "refused",
                DriveEvent::Ask { what, .. } => match what {
                    DriveAsk::Find { .. } => "find",
                    DriveAsk::List { .. } => "list",
                    DriveAsk::Read { .. } => "read",
                },
                DriveEvent::Closed { .. } => "closed",
            },
        ),
        DeviceReport::DriveRefused { .. } => (Callback::Drive, "refused"),
    }
}

/// Why a print job came to nothing, the contract's spelling.
pub fn job_failure(why: JobFailure) -> &'static str {
    match why {
        JobFailure::TooLarge => "too-large",
        JobFailure::Removed => "removed",
        JobFailure::Lost => "lost",
    }
}

/// Which of the page's five callbacks a report goes to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Callback {
    /// `onCamera`.
    Camera,
    /// `onMicrophone`.
    Microphone,
    /// `onUsb`.
    Usb,
    /// `onPrinter`.
    Printer,
    /// `onDrive`.
    Drive,
}

/// The page's device callbacks, each present when `connect` asked for its
/// device.
pub struct DeviceCallbacks<'a> {
    /// `onCamera`.
    pub camera: Option<&'a js_sys::Function>,
    /// `onMicrophone`.
    pub microphone: Option<&'a js_sys::Function>,
    /// `onUsb`.
    pub usb: Option<&'a js_sys::Function>,
    /// `onPrinter`.
    pub printer: Option<&'a js_sys::Function>,
    /// `onDrive`.
    pub drive: Option<&'a js_sys::Function>,
}

/// Hand one report to its callback as the contract's object. A report for a
/// device the page did not ask for has no callback and goes nowhere, with a
/// `debug` line: core does not open such a channel, so it is never sent.
pub fn deliver_device(callbacks: &DeviceCallbacks<'_>, report: &DeviceReport) {
    let (callback, kind) = report_kind(report);
    let target = match callback {
        Callback::Camera => callbacks.camera,
        Callback::Microphone => callbacks.microphone,
        Callback::Usb => callbacks.usb,
        Callback::Printer => callbacks.printer,
        Callback::Drive => callbacks.drive,
    };
    let Some(target) = target else {
        log::debug!("device report {kind} for a device the page did not ask for, dropped");
        return;
    };
    let event = Object::new();
    set(&event, "kind", &JsValue::from_str(kind));
    match report {
        DeviceReport::Camera(event_) => camera_fields(&event, event_),
        DeviceReport::CameraRefused { camera, reason } => {
            set(&event, "camera", &JsValue::from(*camera));
            set(&event, "reason", &JsValue::from_str(reason));
        }
        DeviceReport::Microphone(event_) => microphone_fields(&event, event_),
        DeviceReport::Usb(event_) => usb_fields(&event, event_),
        DeviceReport::UsbRefused { device, reason } => {
            set(&event, "device", &JsValue::from(*device));
            set(&event, "reason", &JsValue::from_str(reason));
        }
        DeviceReport::Printer(event_) => printer_fields(&event, event_),
        DeviceReport::PrinterRefused { reason } => {
            set(&event, "reason", &JsValue::from_str(reason));
        }
        DeviceReport::Drive {
            drive,
            event: event_,
        } => {
            set(&event, "drive", &JsValue::from(*drive));
            drive_fields(&event, event_);
        }
        DeviceReport::DriveRefused { drive, reason } => {
            set(&event, "drive", &JsValue::from(*drive));
            set(&event, "reason", &JsValue::from_str(reason));
        }
    }
    if let Err(e) = target.call1(&JsValue::NULL, &event) {
        log::warn!("the page's device callback threw for {kind}: {e:?}");
    }
}

/// A refusal's NTSTATUS, for Logs: the page has words of its own.
fn refused_with(status: u32) -> String {
    format!("the server refused it with status 0x{status:08x}")
}

/// A question's number and what it asks, a path as an array of its names.
/// An offset is a JavaScript number, exact to 2^53 as a file's `size` is.
fn drive_fields(event: &Object, drive_event: &DriveEvent) {
    match drive_event {
        DriveEvent::Accepted => {}
        DriveEvent::Refused { status } => {
            set(event, "reason", &JsValue::from_str(&refused_with(*status)));
        }
        DriveEvent::Closed { file } => set(event, "file", &JsValue::from(*file)),
        DriveEvent::Ask { ask, what } => {
            set(event, "ask", &JsValue::from(*ask));
            match what {
                DriveAsk::Find { file, path } => {
                    set(event, "file", &JsValue::from(*file));
                    let names: Array = path.names().iter().map(|n| JsValue::from_str(n)).collect();
                    set(event, "path", &names.into());
                }
                DriveAsk::List { file } => set(event, "file", &JsValue::from(*file)),
                DriveAsk::Read {
                    file,
                    offset,
                    length,
                } => {
                    set(event, "file", &JsValue::from(*file));
                    #[allow(clippy::cast_precision_loss)] // The page's file sizes are numbers.
                    set(event, "offset", &JsValue::from(*offset as f64));
                    set(event, "length", &JsValue::from(*length));
                }
            }
        }
    }
}

/// A job's number, and its bytes as a `Uint8Array` the page owns.
fn printer_fields(event: &Object, printer_event: &PrinterEvent) {
    match printer_event {
        PrinterEvent::Accepted | PrinterEvent::TooManyJobs => {}
        PrinterEvent::Refused { status } => {
            set(event, "reason", &JsValue::from_str(&refused_with(*status)));
        }
        PrinterEvent::Started { job } | PrinterEvent::Ended { job } => {
            set(event, "job", &JsValue::from(*job));
        }
        PrinterEvent::Data { job, bytes } => {
            set(event, "job", &JsValue::from(*job));
            set(event, "bytes", &Uint8Array::from(bytes.as_slice()).into());
        }
        PrinterEvent::Failed { job, why } => {
            set(event, "job", &JsValue::from(*job));
            set(event, "why", &JsValue::from_str(job_failure(*why)));
        }
    }
}

fn camera_fields(event: &Object, camera_event: &CameraEvent) {
    match camera_event {
        CameraEvent::Ready | CameraEvent::Gone => {}
        CameraEvent::Activated { camera }
        | CameraEvent::Stopped { camera }
        | CameraEvent::Deactivated { camera } => {
            set(event, "camera", &JsValue::from(*camera));
        }
        CameraEvent::SampleWanted { camera, stream } => {
            set(event, "camera", &JsValue::from(*camera));
            set(event, "stream", &JsValue::from(*stream));
        }
        CameraEvent::Started {
            camera,
            stream,
            media_type,
        } => {
            set(event, "camera", &JsValue::from(*camera));
            set(event, "stream", &JsValue::from(*stream));
            set(event, "mediaType", &media_type_object(media_type).into());
        }
    }
}

fn media_type_object(media_type: &MediaType) -> Object {
    let o = Object::new();
    set(
        &o,
        "format",
        &JsValue::from_str(format_name(media_type.format)),
    );
    set(&o, "width", &JsValue::from(media_type.width));
    set(&o, "height", &JsValue::from(media_type.height));
    set(
        &o,
        "fpsNumerator",
        &JsValue::from(media_type.frame_rate_numerator),
    );
    set(
        &o,
        "fpsDenominator",
        &JsValue::from(media_type.frame_rate_denominator),
    );
    o
}

fn microphone_fields(event: &Object, mic_event: &MicEvent) {
    match mic_event {
        MicEvent::Ready | MicEvent::Closed => {}
        MicEvent::Open {
            format,
            frames_per_packet,
        } => {
            set(event, "format", &mic_format_object(format).into());
            set(event, "framesPerPacket", &JsValue::from(*frames_per_packet));
        }
        MicEvent::FormatChanged { format } => {
            set(event, "format", &mic_format_object(format).into());
        }
    }
}

fn mic_format_object(format: &MicFormat) -> Object {
    let o = Object::new();
    set(&o, "tag", &JsValue::from(format.tag));
    set(&o, "channels", &JsValue::from(format.channels));
    set(&o, "sampleRate", &JsValue::from(format.samples_per_sec));
    set(&o, "bitsPerSample", &JsValue::from(format.bits_per_sample));
    set(&o, "blockAlign", &JsValue::from(format.block_align));
    o
}

fn usb_fields(event: &Object, usb_event: &UsbEvent) {
    match usb_event {
        UsbEvent::Ready | UsbEvent::Gone => {}
        UsbEvent::Added { device } | UsbEvent::Retracted { device } => {
            set(event, "device", &JsValue::from(*device));
        }
        UsbEvent::Cancel { device, request } => {
            set(event, "device", &JsValue::from(*device));
            set(event, "request", &JsValue::from(*request));
        }
        UsbEvent::Request {
            device,
            request,
            op,
        } => {
            set(event, "device", &JsValue::from(*device));
            set(event, "request", &JsValue::from(*request));
            set(event, "op", &op_object(op).into());
        }
    }
}

/// An operation as the contract spells it. Its bytes go as a fresh
/// `Uint8Array` on the JS heap, never a view of wasm memory.
fn op_object(op: &UsbOp) -> Object {
    let o = Object::new();
    set(&o, "kind", &JsValue::from_str(op_kind(op)));
    let packets = |lengths: &[u32]| {
        let a = Array::new();
        for length in lengths {
            a.push(&JsValue::from(*length));
        }
        a
    };
    match op {
        UsbOp::SelectConfiguration { value } => set(&o, "value", &JsValue::from(*value)),
        UsbOp::SelectInterface {
            interface,
            alternate,
        } => {
            set(&o, "interface", &JsValue::from(*interface));
            set(&o, "alternate", &JsValue::from(*alternate));
        }
        UsbOp::ControlIn { setup, length } => {
            set(&o, "setup", &Uint8Array::from(&setup[..]).into());
            set(&o, "length", &JsValue::from(*length));
        }
        UsbOp::ControlOut { setup, data } => {
            set(&o, "setup", &Uint8Array::from(&setup[..]).into());
            set(&o, "data", &Uint8Array::from(data.as_slice()).into());
        }
        UsbOp::TransferIn { endpoint, length } => {
            set(&o, "endpoint", &JsValue::from(*endpoint));
            set(&o, "length", &JsValue::from(*length));
        }
        UsbOp::TransferOut { endpoint, data } => {
            set(&o, "endpoint", &JsValue::from(*endpoint));
            set(&o, "data", &Uint8Array::from(data.as_slice()).into());
        }
        UsbOp::IsochIn {
            endpoint,
            packets: lengths,
        } => {
            set(&o, "endpoint", &JsValue::from(*endpoint));
            set(&o, "packets", &packets(lengths).into());
        }
        UsbOp::IsochOut {
            endpoint,
            data,
            packets: lengths,
        } => {
            set(&o, "endpoint", &JsValue::from(*endpoint));
            set(&o, "data", &Uint8Array::from(data.as_slice()).into());
            set(&o, "packets", &packets(lengths).into());
        }
        UsbOp::ClearHalt { endpoint } => set(&o, "endpoint", &JsValue::from(*endpoint)),
        UsbOp::Reset => {}
    }
    o
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_video_format_has_a_name_that_reads_back() {
        for format in [
            VideoFormat::H264,
            VideoFormat::Mjpg,
            VideoFormat::Yuy2,
            VideoFormat::Nv12,
            VideoFormat::I420,
            VideoFormat::Rgb24,
            VideoFormat::Rgb32,
        ] {
            assert_eq!(format_of(format_name(format)), Some(format));
        }
        assert_eq!(format_of("H264"), None);
        assert_eq!(format_of(""), None);
    }

    /// The server decodes what is compressed; a raw format goes as it is.
    #[test]
    fn only_the_compressed_formats_ask_the_server_to_decode() {
        assert_eq!(media_flags(VideoFormat::H264), 0x01);
        assert_eq!(media_flags(VideoFormat::Mjpg), 0x01);
        assert_eq!(media_flags(VideoFormat::Nv12), 0x00);
    }

    #[test]
    fn the_statuses_are_the_contracts_and_nothing_else() {
        assert_eq!(status_of("ok"), Some(UsbStatus::Ok));
        assert_eq!(status_of("stall"), Some(UsbStatus::Stall));
        assert_eq!(status_of("babble"), Some(UsbStatus::Babble));
        assert_eq!(status_of("error"), Some(UsbStatus::Error));
        assert_eq!(status_of("cancelled"), Some(UsbStatus::Cancelled));
        assert_eq!(status_of("canceled"), None);
    }

    #[test]
    fn each_report_goes_to_its_own_callback_under_the_contracts_kind() {
        let cases = [
            (
                DeviceReport::Camera(CameraEvent::Ready),
                Callback::Camera,
                "ready",
            ),
            (
                DeviceReport::Camera(CameraEvent::SampleWanted {
                    camera: 1,
                    stream: 0,
                }),
                Callback::Camera,
                "sample",
            ),
            (
                DeviceReport::CameraRefused {
                    camera: 1,
                    reason: String::new(),
                },
                Callback::Camera,
                "refused",
            ),
            (
                DeviceReport::Microphone(MicEvent::Closed),
                Callback::Microphone,
                "closed",
            ),
            (
                DeviceReport::Usb(UsbEvent::Request {
                    device: 2,
                    request: 7,
                    op: UsbOp::Reset,
                }),
                Callback::Usb,
                "request",
            ),
            (
                DeviceReport::UsbRefused {
                    device: 2,
                    reason: String::new(),
                },
                Callback::Usb,
                "refused",
            ),
            (
                DeviceReport::Printer(PrinterEvent::Accepted),
                Callback::Printer,
                "accepted",
            ),
            (
                DeviceReport::Printer(PrinterEvent::Refused {
                    status: 0xC000_00BB,
                }),
                Callback::Printer,
                "refused",
            ),
            (
                DeviceReport::PrinterRefused {
                    reason: String::new(),
                },
                Callback::Printer,
                "refused",
            ),
            (
                DeviceReport::Printer(PrinterEvent::Started { job: 1 }),
                Callback::Printer,
                "started",
            ),
            (
                DeviceReport::Printer(PrinterEvent::Data {
                    job: 1,
                    bytes: b"hunter2".to_vec().into(),
                }),
                Callback::Printer,
                "data",
            ),
            (
                DeviceReport::Printer(PrinterEvent::Ended { job: 1 }),
                Callback::Printer,
                "ended",
            ),
            (
                DeviceReport::Printer(PrinterEvent::Failed {
                    job: 1,
                    why: JobFailure::Lost,
                }),
                Callback::Printer,
                "failed",
            ),
            (
                DeviceReport::Printer(PrinterEvent::TooManyJobs),
                Callback::Printer,
                "too-many",
            ),
        ];
        for (report, callback, kind) in cases {
            assert_eq!(report_kind(&report), (callback, kind));
        }
    }

    #[test]
    fn a_failed_job_says_why_in_the_contracts_words() {
        assert_eq!(job_failure(JobFailure::TooLarge), "too-large");
        assert_eq!(job_failure(JobFailure::Removed), "removed");
        assert_eq!(job_failure(JobFailure::Lost), "lost");
    }

    /// The privacy rule: a report of a printed document prints its length
    /// alone, however it is printed.
    #[test]
    fn a_printed_documents_report_prints_its_length_alone() {
        let report = DeviceReport::Printer(PrinterEvent::Data {
            job: 1,
            bytes: b"hunter2".to_vec().into(),
        });
        for printed in [format!("{report:?}"), format!("{report:#?}")] {
            assert!(printed.contains("7 bytes"), "{printed}");
            assert!(!printed.contains("hunter2"), "{printed}");
            assert!(!printed.contains("104"), "{printed}");
        }
    }

    /// The privacy rule: a device's bytes on the input queue print their
    /// length alone.
    #[test]
    fn device_bytes_print_their_length_alone() {
        let printed = format!("{:?}", DeviceBytes(vec![0x5a; 3]));
        assert_eq!(printed, "3 bytes");
        assert!(!format!("{:?}", DeviceBytes(b"secret".to_vec())).contains("115"));
    }
}
