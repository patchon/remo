//! A printer in the remote session whose jobs come here (MS-RDPEPC, over
//! device redirection, `protocol::rdpdr`;
//! docs/design/2026-12-27-printing-to-this-computer.md).
//!
//! The client names the printer driver and the server looks for one of that
//! name among its own (2.2.2.1), so the name chooses what a job is made of:
//! [`DRIVER`] is on Windows already and writes PDF. A job is a Create, its
//! Writes and a Close, each answered at once; core keeps no document, it
//! hands the bytes on as they come.
//!
//! What is printed is the person's, as the clipboard is: a line, an error
//! and a `Debug` name counts, sizes and outcomes, never bytes.

/// The driver announced, spelled as Windows lists it: some releases find it
/// by "an exact string comparison" (MS-RDPEPC product note <1>).
pub const DRIVER: &str = "Microsoft Print To PDF";

/// The most one job may hold. This client's own number.
pub const MAX_JOB_BYTES: u64 = 128 * 1024 * 1024;

/// The most jobs open at a time. This client's own number.
pub const MAX_OPEN_JOBS: usize = 4;

/// The longest printer name announced, in UTF-16 units. This client's own
/// number.
pub const MAX_NAME_UNITS: usize = 128;

const RDPDR_DTYP_PRINT: u32 = 0x0000_0004;

pub(crate) const STATUS_SUCCESS: u32 = 0x0000_0000;
pub(crate) const STATUS_UNSUCCESSFUL: u32 = 0xC000_0001;
pub(crate) const STATUS_INVALID_HANDLE: u32 = 0xC000_0008;
pub(crate) const STATUS_NOT_SUPPORTED: u32 = 0xC000_00BB;

const IRP_MJ_CREATE: u32 = 0x0000_0000;
const IRP_MJ_CLOSE: u32 = 0x0000_0002;
const IRP_MJ_WRITE: u32 = 0x0000_0004;

/// Part of a printed document. Its `Debug` prints its length alone.
///
/// ```
/// use remo_core::protocol::rdpepc::PrintData;
///
/// let data = PrintData::from(b"hunter2".to_vec());
/// assert_eq!(format!("{data:?}"), "PrintData(7 bytes)");
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct PrintData(Vec<u8>);

impl PrintData {
    /// The bytes themselves.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }
}

impl From<Vec<u8>> for PrintData {
    fn from(bytes: Vec<u8>) -> Self {
        PrintData(bytes)
    }
}

impl std::fmt::Debug for PrintData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "PrintData({} bytes)", self.0.len())
    }
}

/// Why a job came to nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobFailure {
    /// It went past [`MAX_JOB_BYTES`].
    TooLarge,
    /// The printer was taken away while it printed.
    Removed,
    /// Part of it was lost on its way, or the server started device
    /// redirection over.
    Lost,
}

/// What the printer brought. A job's id is its own for the session.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PrinterEvent {
    /// The server took the printer: it is in the session.
    Accepted,
    /// The server refused it, with its NTSTATUS (MS-RDPEFS 2.2.2.1).
    Refused {
        /// The status, as MS-ERREF 2.3 lists them.
        status: u32,
    },
    /// A job began.
    Started {
        /// The job.
        job: u32,
    },
    /// The next part of a job.
    Data {
        /// The job.
        job: u32,
        /// Its bytes.
        bytes: PrintData,
    },
    /// A job is whole.
    Ended {
        /// The job.
        job: u32,
    },
    /// A job is over with nothing to show for it: what came is to be
    /// dropped.
    Failed {
        /// The job.
        job: u32,
        /// Why.
        why: JobFailure,
    },
    /// A job was refused at its start, [`MAX_OPEN_JOBS`] being open.
    TooManyJobs,
}

/// A Device I/O Request's header (MS-RDPEFS 2.2.1.4), its component and
/// packet id read already, and what follows it.
#[derive(Clone, Copy)]
pub(crate) struct IoRequest<'a> {
    pub(crate) file: u32,
    pub(crate) major: u32,
    pub(crate) body: &'a [u8],
}

/// A completion's IoStatus and what follows it (MS-RDPEFS 2.2.1.5).
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Completion {
    pub(crate) status: u32,
    pub(crate) tail: Vec<u8>,
}

impl Completion {
    /// A refusal: its status, and four bytes for the field each kind of
    /// response begins with (a FileId, a Length), which then says nothing.
    pub(crate) fn refused(status: u32) -> Self {
        Completion {
            status,
            tail: vec![0; 4],
        }
    }
}

/// A length for the wire. What is counted here is built from bounded names
/// or came in a message of bounded size, so it always fits.
fn length(bytes: &[u8]) -> u32 {
    u32::try_from(bytes.len()).unwrap_or(u32::MAX)
}

/// The printer this client shares.
#[derive(Debug)]
pub(crate) struct Printer {
    id: u32,
    name: String,
    jobs: Vec<Job>,
    next_job: u32,
}

#[derive(Debug)]
struct Job {
    id: u32,
    bytes: u64,
    /// Refused part-way: its writes are refused until its Close.
    failed: bool,
}

impl Printer {
    /// A printer under `id`, called `name` in the session: control
    /// characters left out and cut to [`MAX_NAME_UNITS`]. `next_job` is the
    /// first job's id, so that a printer shared again gives no id twice.
    pub(crate) fn new(id: u32, name: &str, next_job: u32) -> Self {
        let mut units = 0;
        let name = name
            .chars()
            .filter(|c| !c.is_control())
            .take_while(|c| {
                units += c.len_utf16();
                units <= MAX_NAME_UNITS
            })
            .collect();
        Printer {
            id,
            name,
            jobs: Vec::new(),
            next_job: next_job.max(1),
        }
    }

    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    pub(crate) fn next_job(&self) -> u32 {
        self.next_job
    }

    /// Its DEVICE_ANNOUNCE (MS-RDPEPC 2.2.2.1): the names in Unicode, no
    /// Plug and Play name, no cached configuration, and no flag, so no XPS.
    pub(crate) fn announce(&self) -> Vec<u8> {
        let text = |t: &str| -> Vec<u8> {
            t.encode_utf16()
                .chain(std::iter::once(0))
                .flat_map(u16::to_le_bytes)
                .collect()
        };
        let (driver, name) = (text(DRIVER), text(&self.name));
        let mut data = Vec::new();
        // Flags, CodePage, PnPNameLen, DriverNameLen, PrintNameLen,
        // CachedFieldsLen.
        for field in [0, 0, 0, length(&driver), length(&name), 0] {
            data.extend_from_slice(&field.to_le_bytes());
        }
        data.extend_from_slice(&driver);
        data.extend_from_slice(&name);

        let mut out = RDPDR_DTYP_PRINT.to_le_bytes().to_vec();
        out.extend_from_slice(&self.id.to_le_bytes());
        // PreferredDosName: "PRN" and digits, in eight bytes.
        let mut dos_name = [0u8; 8];
        let port = format!("PRN{}", self.id % 10_000);
        for (to, from) in dos_name.iter_mut().zip(port.bytes()) {
            *to = from;
        }
        out.extend_from_slice(&dos_name);
        out.extend_from_slice(&length(&data).to_le_bytes());
        out.extend_from_slice(&data);
        out
    }

    /// Answer one request, and say what it brought.
    pub(crate) fn answer(&mut self, request: IoRequest<'_>) -> (Completion, Option<PrinterEvent>) {
        match request.major {
            IRP_MJ_CREATE => self.create(),
            IRP_MJ_WRITE => self.write(request.file, request.body),
            IRP_MJ_CLOSE => self.close(request.file),
            _ => (Completion::refused(STATUS_NOT_SUPPORTED), None),
        }
    }

    fn create(&mut self) -> (Completion, Option<PrinterEvent>) {
        if self.jobs.len() >= MAX_OPEN_JOBS {
            return (
                Completion::refused(STATUS_UNSUCCESSFUL),
                Some(PrinterEvent::TooManyJobs),
            );
        }
        let job = self.next_job;
        self.next_job = job.checked_add(1).unwrap_or(1);
        self.jobs.push(Job {
            id: job,
            bytes: 0,
            failed: false,
        });
        // FileId, and Information, which says nothing of a printer
        // (MS-RDPEFS 2.2.1.5.1).
        let mut tail = job.to_le_bytes().to_vec();
        tail.push(0);
        (
            Completion {
                status: STATUS_SUCCESS,
                tail,
            },
            Some(PrinterEvent::Started { job }),
        )
    }

    fn write(&mut self, file: u32, body: &[u8]) -> (Completion, Option<PrinterEvent>) {
        let Some(job) = self.jobs.iter_mut().find(|job| job.id == file) else {
            return (Completion::refused(STATUS_INVALID_HANDLE), None);
        };
        let refused = Completion::refused(STATUS_UNSUCCESSFUL);
        if job.failed {
            return (refused, None);
        }
        let mut fail = |why| {
            job.failed = true;
            Some(PrinterEvent::Failed { job: file, why })
        };
        // Length, then 28 bytes to be ignored: the Offset, which a printer
        // has no use for (MS-RDPEPC 2.2.2.9), and Padding.
        let Some((head, data)) = body.split_first_chunk::<32>() else {
            return (refused, fail(JobFailure::Lost));
        };
        let announced = u32::from_le_bytes([head[0], head[1], head[2], head[3]]);
        if length(data) != announced {
            return (refused, fail(JobFailure::Lost));
        }
        let total = job.bytes + u64::from(announced);
        if total > MAX_JOB_BYTES {
            return (refused, fail(JobFailure::TooLarge));
        }
        job.bytes = total;
        let mut tail = announced.to_le_bytes().to_vec();
        tail.push(0);
        (
            Completion {
                status: STATUS_SUCCESS,
                tail,
            },
            Some(PrinterEvent::Data {
                job: file,
                bytes: data.to_vec().into(),
            }),
        )
    }

    fn close(&mut self, file: u32) -> (Completion, Option<PrinterEvent>) {
        let Some(at) = self.jobs.iter().position(|job| job.id == file) else {
            return (Completion::refused(STATUS_INVALID_HANDLE), None);
        };
        let job = self.jobs.remove(at);
        (
            Completion {
                status: STATUS_SUCCESS,
                tail: vec![0; 5],
            },
            (!job.failed).then_some(PrinterEvent::Ended { job: file }),
        )
    }

    /// End every open job as `why`.
    pub(crate) fn fail_jobs(&mut self, why: JobFailure) -> Vec<PrinterEvent> {
        self.jobs
            .drain(..)
            .filter(|job| !job.failed)
            .map(|job| PrinterEvent::Failed { job: job.id, why })
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn request(file: u32, major: u32, body: &[u8]) -> IoRequest<'_> {
        IoRequest { file, major, body }
    }

    /// A write's body (MS-RDPEFS 2.2.1.4.4): Length, Offset, 20 bytes of
    /// padding, the data.
    fn write(data: &[u8]) -> Vec<u8> {
        let mut body = u32::try_from(data.len()).unwrap().to_le_bytes().to_vec();
        // An offset that says nothing true: "MUST be ignored on receipt".
        body.extend_from_slice(&[0xAA; 28]);
        body.extend_from_slice(data);
        body
    }

    fn started(printer: &mut Printer) -> u32 {
        let (reply, event) = printer.answer(request(0, IRP_MJ_CREATE, &[0; 32]));
        assert_eq!(reply.status, STATUS_SUCCESS);
        let Some(PrinterEvent::Started { job }) = event else {
            panic!("no job started: {event:?}");
        };
        // FileId, then Information (MS-RDPEFS 2.2.1.5.1).
        assert_eq!(reply.tail, [&job.to_le_bytes()[..], &[0]].concat());
        job
    }

    /// Laid out as MS-RDPEPC 4.1.1's first device is, with this client's
    /// names and no flag.
    #[test]
    fn the_announcement_is_the_specifications_layout() {
        let mut expected = vec![
            0x04, 0, 0, 0, // RDPDR_DTYP_PRINT
            0x02, 0, 0, 0, // DeviceId
            b'P', b'R', b'N', b'2', 0, 0, 0, 0, // PreferredDosName
            0x50, 0, 0, 0, // DeviceDataLength: 24 + 46 + 10
            0, 0, 0, 0, // Flags
            0, 0, 0, 0, // CodePage
            0, 0, 0, 0, // PnPNameLen
            46, 0, 0, 0, // DriverNameLen, its terminator counted
            10, 0, 0, 0, // PrintNameLen
            0, 0, 0, 0, // CachedFieldsLen
        ];
        for text in ["Microsoft Print To PDF\0", "remo\0"] {
            expected.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        }
        assert_eq!(Printer::new(2, "remo", 1).announce(), expected);
    }

    #[test]
    fn a_name_is_cut_and_carries_no_control_character() {
        assert_eq!(Printer::new(1, "a\0b\nc", 1).name, "abc");
        let long = "\u{1F5A8}".repeat(MAX_NAME_UNITS);
        let name = Printer::new(1, &long, 1).name;
        assert_eq!(name.encode_utf16().count(), MAX_NAME_UNITS);
    }

    #[test]
    fn a_job_is_its_writes_in_order_between_a_create_and_a_close() {
        let mut printer = Printer::new(1, "remo", 7);
        let job = started(&mut printer);
        assert_eq!(job, 7);
        for part in [&b"%PDF"[..], b"-1.7"] {
            let (reply, event) = printer.answer(request(job, IRP_MJ_WRITE, &write(part)));
            assert_eq!(reply.status, STATUS_SUCCESS);
            // Length, then a byte of padding (MS-RDPEPC 4.1.12).
            assert_eq!(reply.tail, [4, 0, 0, 0, 0]);
            assert_eq!(
                event,
                Some(PrinterEvent::Data {
                    job,
                    bytes: part.to_vec().into()
                })
            );
        }
        let (reply, event) = printer.answer(request(job, IRP_MJ_CLOSE, &[0; 32]));
        assert_eq!(
            reply,
            Completion {
                status: STATUS_SUCCESS,
                tail: vec![0; 5]
            }
        );
        assert_eq!(event, Some(PrinterEvent::Ended { job }));
        assert_eq!(started(&mut printer), 8, "an id is given once");
    }

    #[test]
    fn a_job_past_the_limit_fails_once_and_is_refused_to_its_close() {
        let mut printer = Printer::new(1, "remo", 1);
        let job = started(&mut printer);
        printer.jobs[0].bytes = MAX_JOB_BYTES - 1;
        let (reply, event) = printer.answer(request(job, IRP_MJ_WRITE, &write(b"a")));
        assert_eq!(reply.status, STATUS_SUCCESS, "the limit itself fits");
        assert!(matches!(event, Some(PrinterEvent::Data { .. })));
        let (reply, event) = printer.answer(request(job, IRP_MJ_WRITE, &write(b"b")));
        assert_eq!(reply.status, STATUS_UNSUCCESSFUL);
        assert_eq!(
            event,
            Some(PrinterEvent::Failed {
                job,
                why: JobFailure::TooLarge
            })
        );
        let (reply, event) = printer.answer(request(job, IRP_MJ_WRITE, &write(b"c")));
        assert_eq!((reply.status, event), (STATUS_UNSUCCESSFUL, None));
        let (reply, event) = printer.answer(request(job, IRP_MJ_CLOSE, &[]));
        assert_eq!((reply.status, event), (STATUS_SUCCESS, None));
    }

    #[test]
    fn one_job_more_than_the_limit_is_refused_until_one_closes() {
        let mut printer = Printer::new(1, "remo", 1);
        let first = started(&mut printer);
        for _ in 1..MAX_OPEN_JOBS {
            started(&mut printer);
        }
        let (reply, event) = printer.answer(request(0, IRP_MJ_CREATE, &[]));
        assert_eq!(reply.status, STATUS_UNSUCCESSFUL);
        assert_eq!(event, Some(PrinterEvent::TooManyJobs));
        printer.answer(request(first, IRP_MJ_CLOSE, &[]));
        started(&mut printer);
    }

    /// A write whose Length is not what it carries is refused, and its job
    /// is no longer a whole document.
    #[test]
    fn a_write_cut_short_or_lying_about_its_length_fails_its_job() {
        let mut short = write(b"abcd");
        short.pop();
        for body in [short, vec![4, 0, 0], Vec::new()] {
            let mut printer = Printer::new(1, "remo", 1);
            let job = started(&mut printer);
            let (reply, event) = printer.answer(request(job, IRP_MJ_WRITE, &body));
            assert_eq!(reply.status, STATUS_UNSUCCESSFUL);
            assert_eq!(
                event,
                Some(PrinterEvent::Failed {
                    job,
                    why: JobFailure::Lost
                })
            );
        }
    }

    #[test]
    fn what_no_printer_takes_is_answered_with_a_failure() {
        let mut printer = Printer::new(1, "remo", 1);
        for major in [IRP_MJ_WRITE, IRP_MJ_CLOSE] {
            let (reply, event) = printer.answer(request(9, major, &write(b"x")));
            assert_eq!((reply.status, event), (STATUS_INVALID_HANDLE, None));
        }
        let (reply, event) = printer.answer(request(0, 0x0E, &[]));
        assert_eq!((reply.status, event), (STATUS_NOT_SUPPORTED, None));
    }

    #[test]
    fn a_printer_taken_away_ends_its_open_jobs() {
        let mut printer = Printer::new(1, "remo", 1);
        let job = started(&mut printer);
        assert_eq!(
            printer.fail_jobs(JobFailure::Removed),
            [PrinterEvent::Failed {
                job,
                why: JobFailure::Removed
            }]
        );
        assert!(printer.fail_jobs(JobFailure::Removed).is_empty());
    }

    proptest! {
        /// Any requests at all: each is answered, no job hands on more than
        /// the bytes of its writes, and never more jobs than the limit.
        #[test]
        fn any_requests_are_answered_within_the_limits(
            requests in proptest::collection::vec(
                (0u32..6, 0u32..6, proptest::collection::vec(any::<u8>(), 0..64)), 0..64)
        ) {
            let mut printer = Printer::new(1, "remo", 1);
            for (file, major, body) in requests {
                let (reply, event) = printer.answer(request(file, major, &body));
                prop_assert!(reply.tail.len() >= 4);
                if let Some(PrinterEvent::Data { bytes, .. }) = event {
                    prop_assert!(bytes.as_slice().len() + 32 <= body.len());
                }
                prop_assert!(printer.jobs.len() <= MAX_OPEN_JOBS);
            }
        }
    }
}
