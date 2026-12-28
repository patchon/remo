//! A folder of this computer's on the remote desktop, read-only: a file
//! system device over device redirection (MS-RDPEFS 2.2.3, 3.2.5.2,
//! `protocol::rdpdr`; docs/design/2026-12-28-a-folder-of-this-computers.md).
//!
//! The server asks as a file system driver does: open a path, say what is
//! in it, read from it. What needs the folder itself, what a path names, a
//! folder's list and a file's bytes, core asks the frontend ([`DriveAsk`]);
//! everything else it answers from what it was told. Anything that would
//! change the folder it refuses with STATUS_ACCESS_DENIED: a frontend is
//! asked what the path names at most, and has no question that changes
//! something. The structures inside the answers are MS-FSCC's.
//!
//! **A read is answered whole or refused, never short** but at the file's
//! end: Windows' `copy` takes a short answer for the rest of the file, and
//! reports success over other contents (measured 2026-12-28, SC-46 of
//! docs/audit/2026-11-16-server-compatibility.md).
//!
//! What the folder holds is the person's, its names and paths too, as the
//! clipboard is: a line, an error and a `Debug` name counts, sizes and
//! statuses alone.

use crate::protocol::rdpdr::{
    length, Completion, IoRequest, IRP_MJ_CLOSE, IRP_MJ_CREATE, IRP_MJ_WRITE, STATUS_NOT_SUPPORTED,
    STATUS_NO_SUCH_DEVICE, STATUS_SUCCESS, STATUS_UNSUCCESSFUL,
};
use std::collections::{BTreeMap, VecDeque};
use std::fmt;

/// The most characters of a drive's name: PreferredDosName is eight bytes
/// with its terminator (MS-RDPEFS 2.2.1.3). A longer name would go in
/// DeviceData "as a null-terminated Unicode string" (2.2.3.1), which Windows
/// reads a byte a character (SC-47), so none is sent.
pub const MAX_DRIVE_NAME: usize = 7;

/// The most one read is answered with; one for more is refused. Windows 11
/// and Server 2025 ask for 1 MiB at most (measured 2026-12-28). This
/// client's own number.
pub const MAX_DRIVE_READ: u32 = 8 * 1024 * 1024;

/// The most bytes of reads asked for and not yet sent, over the drive; a
/// read past it is refused. This client's own number.
pub const MAX_DRIVE_BYTES_WAITING: usize = 32 * 1024 * 1024;

/// The most files and folders open at a time. This client's own number.
pub const MAX_OPEN_FILES: usize = 1024;

/// The most questions the frontend has at a time. This client's own number.
pub const MAX_ASKS: usize = 256;

/// The most entries of folders' lists held at a time, over the open ones.
/// This client's own number.
pub const MAX_LISTED: usize = 262_144;

/// The most change notifications held at a time (2.2.3.3.11). This client's
/// own number.
const MAX_CHANGES_HELD: usize = 1024;

/// The longest name Windows takes, in UTF-16 units (MS-FSCC 2.1.5).
const MAX_ENTRY_NAME: usize = 255;

const RDPDR_DTYP_FILESYSTEM: u32 = 0x0000_0008;

// NTSTATUS values, as MS-ERREF 2.3.1 has them.
const STATUS_NO_MORE_FILES: u32 = 0x8000_0006;
const STATUS_INVALID_PARAMETER: u32 = 0xC000_000D;
const STATUS_NO_SUCH_FILE: u32 = 0xC000_000F;
const STATUS_ACCESS_DENIED: u32 = 0xC000_0022;
const STATUS_OBJECT_NAME_INVALID: u32 = 0xC000_0033;
const STATUS_OBJECT_NAME_COLLISION: u32 = 0xC000_0035;
const STATUS_OBJECT_PATH_NOT_FOUND: u32 = 0xC000_003A;
const STATUS_FILE_INVALID: u32 = 0xC000_0098;
const STATUS_INSUFFICIENT_RESOURCES: u32 = 0xC000_009A;
const STATUS_FILE_IS_A_DIRECTORY: u32 = 0xC000_00BA;
const STATUS_NOT_A_DIRECTORY: u32 = 0xC000_0103;

// MajorFunction and MinorFunction (2.2.1.4), beside the printer's.
const IRP_MJ_READ: u32 = 0x0000_0003;
const IRP_MJ_QUERY_INFORMATION: u32 = 0x0000_0005;
const IRP_MJ_SET_INFORMATION: u32 = 0x0000_0006;
const IRP_MJ_QUERY_VOLUME_INFORMATION: u32 = 0x0000_000A;
const IRP_MJ_SET_VOLUME_INFORMATION: u32 = 0x0000_000B;
const IRP_MJ_DIRECTORY_CONTROL: u32 = 0x0000_000C;
const IRP_MJ_DEVICE_CONTROL: u32 = 0x0000_000E;
const IRP_MJ_LOCK_CONTROL: u32 = 0x0000_0011;
const IRP_MN_QUERY_DIRECTORY: u32 = 0x0000_0001;
const IRP_MN_NOTIFY_CHANGE_DIRECTORY: u32 = 0x0000_0002;

/// The DesiredAccess bits that would change something (MS-SMB2 2.2.13.1):
/// FILE_WRITE_DATA, FILE_APPEND_DATA, FILE_WRITE_EA, FILE_DELETE_CHILD,
/// FILE_WRITE_ATTRIBUTES, DELETE, WRITE_DAC, WRITE_OWNER, GENERIC_ALL and
/// GENERIC_WRITE.
const CHANGING_ACCESS: u32 = 0x500D_0156;

// CreateOptions (MS-SMB2 2.2.13).
const FILE_DIRECTORY_FILE: u32 = 0x0000_0001;
const FILE_NON_DIRECTORY_FILE: u32 = 0x0000_0040;
const FILE_DELETE_ON_CLOSE: u32 = 0x0000_1000;

// FileAttributes (MS-FSCC 2.6).
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

/// What the volume says of itself (MS-FSCC 2.5.1): names kept in their
/// case, in Unicode, and FILE_READ_ONLY_VOLUME.
const VOLUME_ATTRIBUTES: u32 = 0x0000_0002 | 0x0000_0004 | 0x0008_0000;

/// What a path of the server's names, a name a folder deep, from the shared
/// folder, which is the empty path. Each name is one Windows allows, so
/// none is `..` and none holds a separator. Its `Debug` prints how deep it
/// goes, never a name.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct DrivePath(Vec<String>);

impl DrivePath {
    /// The names, the outermost folder's first.
    #[must_use]
    pub fn names(&self) -> &[String] {
        &self.0
    }
}

impl fmt::Debug for DrivePath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DrivePath({} deep)", self.0.len())
    }
}

/// A file or a folder of the shared one. Its `Debug` leaves the name out.
#[derive(Clone, PartialEq, Eq)]
pub struct DriveEntry {
    /// Its name as the folder has it.
    pub name: String,
    /// Whether it is a folder.
    pub folder: bool,
    /// A file's size in bytes.
    pub size: u64,
    /// When it was last changed, in milliseconds since 1970 UTC, or 0.
    pub modified: i64,
}

impl fmt::Debug for DriveEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DriveEntry")
            .field("folder", &self.folder)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl DriveEntry {
    fn size(&self) -> u64 {
        if self.folder {
            0
        } else {
            self.size
        }
    }

    fn attributes(&self) -> u32 {
        if self.folder {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            FILE_ATTRIBUTE_NORMAL
        }
    }

    /// `modified` as a FILETIME (MS-DTYP 2.3.3): 100 ns since 1601.
    fn filetime(&self) -> u64 {
        const TO_1970_MS: i64 = 11_644_473_600_000;
        self.modified
            .checked_add(TO_1970_MS)
            .and_then(|ms| u64::try_from(ms).ok())
            .and_then(|ms| ms.checked_mul(10_000))
            .filter(|_| self.modified != 0)
            .unwrap_or(0)
    }
}

/// Why the frontend has no answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DriveFailure {
    /// Nothing of that name is in its folder.
    NotFound,
    /// The folder it would be in is not there.
    NoFolder,
    /// The browser may not read it.
    Denied,
    /// The file is no longer what it was when it was opened.
    Changed,
}

impl DriveFailure {
    fn status(self) -> u32 {
        match self {
            // Not STATUS_OBJECT_NAME_NOT_FOUND, which says it as well: xrdp
            // 0.10.1 looks a name up with a Create and takes this one alone
            // for a file that is not there, every other for an I/O error,
            // which kept a program there from being told it may not make one
            // (`devredir.c`; measured 2026-12-28). Windows reads the two
            // alike, as ERROR_FILE_NOT_FOUND.
            DriveFailure::NotFound => STATUS_NO_SUCH_FILE,
            DriveFailure::NoFolder => STATUS_OBJECT_PATH_NOT_FOUND,
            DriveFailure::Denied => STATUS_ACCESS_DENIED,
            DriveFailure::Changed => STATUS_FILE_INVALID,
        }
    }
}

/// What the server wants of the folder that core cannot say itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveAsk {
    /// What `path` names, in any case of its letters, as Windows compares
    /// names. What is found is `file` in every later question, until
    /// [`DriveEvent::Closed`]: the frontend keeps hold of that very file, so
    /// that every part read of it is of one version. Answered by
    /// [`RdpSession::drive_found`](crate::RdpSession::drive_found).
    Find {
        /// Its number from here on.
        file: u32,
        /// Where it is.
        path: DrivePath,
    },
    /// What is in the folder `file`. Answered by
    /// [`RdpSession::drive_listed`](crate::RdpSession::drive_listed).
    List {
        /// The folder.
        file: u32,
    },
    /// Exactly `length` bytes of `file` from `offset`, which its size as it
    /// was found holds. Answered by
    /// [`RdpSession::drive_read`](crate::RdpSession::drive_read).
    Read {
        /// The file.
        file: u32,
        /// Where they begin.
        offset: u64,
        /// How many, at most [`MAX_DRIVE_READ`].
        length: u32,
    },
}

/// What a shared folder brought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DriveEvent {
    /// The server took it: it is in the session.
    Accepted,
    /// The server refused it, with its NTSTATUS (MS-RDPEFS 2.2.2.1).
    Refused {
        /// The status, as MS-ERREF 2.3 lists them.
        status: u32,
    },
    /// The server waits for something of the folder. Every question is owed
    /// one answer, in any order: its own, or
    /// [`RdpSession::drive_failed`](crate::RdpSession::drive_failed).
    Ask {
        /// The question's number, which its answer names.
        ask: u32,
        /// The question.
        what: DriveAsk,
    },
    /// The server is done with `file`: the frontend lets go of it.
    Closed {
        /// The file or folder.
        file: u32,
    },
}

/// A completion and the request it completes.
pub(crate) type Completed = (u32, Completion);

/// What the drive answers a request or a frontend's word with.
#[derive(Debug, Default)]
pub(crate) struct Said {
    pub(crate) completed: Vec<Completed>,
    pub(crate) events: Vec<DriveEvent>,
}

impl Said {
    fn done(completion: u32, status: u32, tail: Vec<u8>) -> Self {
        Said {
            completed: vec![(completion, Completion { status, tail })],
            events: Vec::new(),
        }
    }

    /// A refusal. Every kind of answer has a length or an id and then a
    /// byte (2.2.1.5, 2.2.3.4), which then say nothing.
    fn refused(completion: u32, status: u32) -> Self {
        Said::done(completion, status, vec![0; 5])
    }

    /// Success with `buffer` behind its length.
    fn buffer(completion: u32, buffer: &[u8]) -> Self {
        let mut tail = Vec::with_capacity(4 + buffer.len());
        tail.extend_from_slice(&length(buffer).to_le_bytes());
        tail.extend_from_slice(buffer);
        Said::done(completion, STATUS_SUCCESS, tail)
    }

    fn event(mut self, event: DriveEvent) -> Self {
        self.events.push(event);
        self
    }
}

/// A file or folder the server has open.
#[derive(Debug)]
struct Open {
    path: DrivePath,
    entry: DriveEntry,
    /// What is left of the list its last initial query asked for.
    listed: Option<VecDeque<DriveEntry>>,
    /// The change notifications held until it is closed.
    changes: Vec<u32>,
}

/// A question the frontend has, and the request it is for.
#[derive(Debug)]
struct Asked {
    ask: u32,
    completion: u32,
    about: About,
}

#[derive(Debug)]
enum About {
    /// A Create of `path`, its disposition, options and whether its access
    /// would change something.
    Open {
        file: u32,
        path: DrivePath,
        disposition: u32,
        options: u32,
        changes: bool,
    },
    /// The one entry of `folder` an initial query named whole, found as
    /// `file`.
    Named { folder: u32, file: u32, class: u32 },
    /// The list of `folder`, for an initial query with a pattern.
    List {
        folder: u32,
        pattern: Pattern,
        class: u32,
    },
    /// A read of so many bytes.
    Read { length: u32 },
}

/// The folder this client shares.
#[derive(Debug)]
pub(crate) struct Drive {
    id: u32,
    name: String,
    open: BTreeMap<u32, Open>,
    asked: Vec<Asked>,
    next_file: u32,
    next_ask: u32,
    /// Bytes answered that have not left yet, as the session last said.
    unsent: usize,
}

impl Drive {
    /// A drive under `id`, called `name` in the session: its first
    /// [`MAX_DRIVE_NAME`] letters, digits, `-` and `_` of ASCII.
    pub(crate) fn new(id: u32, name: &str) -> Self {
        Drive {
            id,
            name: name
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
                .take(MAX_DRIVE_NAME)
                .collect(),
            open: BTreeMap::new(),
            asked: Vec::new(),
            next_file: 1,
            next_ask: 1,
            unsent: 0,
        }
    }

    pub(crate) fn id(&self) -> u32 {
        self.id
    }

    pub(crate) fn set_unsent(&mut self, bytes: usize) {
        self.unsent = bytes;
    }

    /// Its DEVICE_ANNOUNCE (MS-RDPEFS 2.2.1.3), the name in
    /// PreferredDosName and no DeviceData ([`MAX_DRIVE_NAME`]).
    pub(crate) fn announce(&self) -> Vec<u8> {
        let mut out = RDPDR_DTYP_FILESYSTEM.to_le_bytes().to_vec();
        out.extend_from_slice(&self.id.to_le_bytes());
        let mut dos_name = [0u8; 8];
        for (to, from) in dos_name.iter_mut().zip(self.name.bytes()) {
            *to = from;
        }
        out.extend_from_slice(&dos_name);
        out.extend_from_slice(&0u32.to_le_bytes()); // DeviceDataLength
        out
    }

    /// Everything open is closed and every request still waiting refused:
    /// the folder is taken back, or the server started over, which then
    /// waits for none of them. An answer to a question from before is
    /// nobody's.
    pub(crate) fn end(&mut self) -> Said {
        let mut said = Said::default();
        let mut refuse = |completion| {
            let refused = Said::refused(completion, STATUS_NO_SUCH_DEVICE);
            said.completed.extend(refused.completed);
        };
        let mut files = Vec::new();
        for asked in self.asked.drain(..) {
            refuse(asked.completion);
            if let About::Open { file, .. } | About::Named { file, .. } = asked.about {
                files.push(file);
            }
        }
        for (file, open) in std::mem::take(&mut self.open) {
            open.changes.into_iter().for_each(&mut refuse);
            files.push(file);
        }
        said.events = files
            .into_iter()
            .map(|file| DriveEvent::Closed { file })
            .collect();
        said
    }

    /// Answer a request, or ask the frontend what it needs.
    pub(crate) fn request(&mut self, completion: u32, request: IoRequest<'_>) -> Said {
        let IoRequest {
            file,
            major,
            minor,
            body,
        } = request;
        if major == IRP_MJ_CREATE {
            return self.create(completion, body);
        }
        // "If the request does not have the MajorFunction field set to
        // IRP_MJ_CREATE, and the FileId field does not contain a valid value
        // ... STATUS_UNSUCCESSFUL" (3.1.5.2).
        let Some(open) = self.open.get_mut(&file) else {
            return Said::refused(completion, STATUS_UNSUCCESSFUL);
        };
        match (major, minor) {
            (IRP_MJ_CLOSE, _) => self.close(file, completion),
            (IRP_MJ_READ, _) => self.read(file, completion, body),
            (IRP_MJ_QUERY_INFORMATION, _) => match file_information(&open.entry, u32_at(body, 0)) {
                Some(buffer) => Said::buffer(completion, &buffer),
                None => Said::refused(completion, STATUS_UNSUCCESSFUL),
            },
            (IRP_MJ_QUERY_VOLUME_INFORMATION, _) => {
                match volume_information(&self.name, u32_at(body, 0)) {
                    Some(buffer) => Said::buffer(completion, &buffer),
                    None => Said::refused(completion, STATUS_UNSUCCESSFUL),
                }
            }
            (IRP_MJ_DIRECTORY_CONTROL, IRP_MN_QUERY_DIRECTORY) => {
                self.query_directory(file, completion, body)
            }
            // Held until the folder is closed, when its answer "MUST be
            // empty" (2.2.3.4.11): a browser tells of no change.
            (IRP_MJ_DIRECTORY_CONTROL, IRP_MN_NOTIFY_CHANGE_DIRECTORY) => {
                if self.open.values().map(|o| o.changes.len()).sum::<usize>() >= MAX_CHANGES_HELD {
                    return Said::refused(completion, STATUS_INSUFFICIENT_RESOURCES);
                }
                if let Some(open) = self.open.get_mut(&file) {
                    open.changes.push(completion);
                }
                Said::default()
            }
            // Nobody can change the folder from there, so every lock holds.
            (IRP_MJ_LOCK_CONTROL, _) => Said::done(completion, STATUS_SUCCESS, vec![0; 5]),
            (IRP_MJ_DEVICE_CONTROL, _) => Said::refused(completion, STATUS_NOT_SUPPORTED),
            (IRP_MJ_WRITE | IRP_MJ_SET_INFORMATION | IRP_MJ_SET_VOLUME_INFORMATION, _) => {
                Said::refused(completion, STATUS_ACCESS_DENIED)
            }
            // "MajorFunction or MinorFunction fields that are not described
            // by this protocol" (3.1.5.2).
            _ => Said::refused(completion, STATUS_UNSUCCESSFUL),
        }
    }

    fn ask(&mut self, completion: u32, about: About, what: DriveAsk) -> Said {
        if self.asked.len() >= MAX_ASKS {
            return Said::refused(completion, STATUS_INSUFFICIENT_RESOURCES);
        }
        let ask = self.next_ask;
        self.next_ask = ask.checked_add(1).unwrap_or(1);
        self.asked.push(Asked {
            ask,
            completion,
            about,
        });
        Said::default().event(DriveEvent::Ask { ask, what })
    }

    /// The question `ask` was, taken off the list; `None` for one of a
    /// drive or a start before this.
    fn take(&mut self, ask: u32) -> Option<Asked> {
        let at = self.asked.iter().position(|asked| asked.ask == ask)?;
        Some(self.asked.swap_remove(at))
    }

    fn new_file(&mut self) -> u32 {
        let file = self.next_file;
        self.next_file = file.checked_add(1).unwrap_or(1);
        file
    }

    /// Server Create Drive Request (2.2.3.3.1, 2.2.1.4.1).
    fn create(&mut self, completion: u32, body: &[u8]) -> Said {
        let Some(path_bytes) = counted(body, 28, 32) else {
            return Said::refused(completion, STATUS_UNSUCCESSFUL);
        };
        let path = match parse_path(path_bytes) {
            Ok(path) => path,
            Err(status) => return Said::refused(completion, status),
        };
        let looking = |asked: &&Asked| matches!(asked.about, About::Open { .. });
        if self.open.len() + self.asked.iter().filter(looking).count() >= MAX_OPEN_FILES {
            return Said::refused(completion, STATUS_INSUFFICIENT_RESOURCES);
        }
        let (access, disposition, options) = (u32_at(body, 0), u32_at(body, 20), u32_at(body, 24));
        let file = self.new_file();
        let about = About::Open {
            file,
            path: path.clone(),
            disposition,
            options,
            changes: access & CHANGING_ACCESS != 0 || options & FILE_DELETE_ON_CLOSE != 0,
        };
        self.ask(completion, about, DriveAsk::Find { file, path })
    }

    /// What a path names, or why it names nothing.
    pub(crate) fn found(&mut self, ask: u32, found: Result<DriveEntry, DriveFailure>) -> Said {
        let Some(asked) = self.take(ask) else {
            return Said::default();
        };
        let completion = asked.completion;
        match asked.about {
            About::Open {
                file,
                path,
                disposition,
                options,
                changes,
            } => match opened(found, disposition, options, changes) {
                Ok(entry) => {
                    self.open.insert(
                        file,
                        Open {
                            path,
                            entry,
                            listed: None,
                            changes: Vec::new(),
                        },
                    );
                    let mut tail = file.to_le_bytes().to_vec();
                    // Information: FILE_OPENED for FILE_OPEN_IF, and 0 for
                    // every other disposition a file is opened with
                    // (2.2.3.4.1).
                    tail.push(u8::from(disposition == FILE_OPEN_IF));
                    Said::done(completion, STATUS_SUCCESS, tail)
                }
                Err(status) => Said::refused(completion, status).event(DriveEvent::Closed { file }),
            },
            About::Named {
                folder,
                file,
                class,
            } => {
                let found = found.ok().into_iter().collect();
                self.first_of(folder, completion, class, found)
                    .event(DriveEvent::Closed { file })
            }
            // Not a question a found file answers.
            About::List { .. } | About::Read { .. } => {
                Said::refused(completion, STATUS_UNSUCCESSFUL)
            }
        }
    }

    fn close(&mut self, file: u32, completion: u32) -> Said {
        let changes = self.open.remove(&file).map_or(Vec::new(), |o| o.changes);
        let mut said = Said::default();
        for held in changes {
            said.completed.extend(Said::buffer(held, &[]).completed);
        }
        let closed = Said::done(completion, STATUS_SUCCESS, vec![0; 5]);
        said.completed.extend(closed.completed);
        said.event(DriveEvent::Closed { file })
    }

    /// Server Drive Read Request (2.2.3.3.3, 2.2.1.4.3).
    fn read(&mut self, file: u32, completion: u32, body: &[u8]) -> Said {
        let Some(entry) = self.open.get(&file).map(|o| &o.entry) else {
            return Said::refused(completion, STATUS_UNSUCCESSFUL);
        };
        if entry.folder {
            return Said::refused(completion, STATUS_FILE_IS_A_DIRECTORY);
        }
        if body.len() < 12 {
            return Said::refused(completion, STATUS_UNSUCCESSFUL);
        }
        let (asked, offset) = (u32_at(body, 0), u64_at(body, 4));
        // Fewer than asked for only at the file's end.
        let left = entry.size().saturating_sub(offset);
        let length = u32::try_from(left).unwrap_or(u32::MAX).min(asked);
        if length == 0 {
            return Said::buffer(completion, &[]);
        }
        let waiting: usize = self
            .asked
            .iter()
            .map(|asked| match asked.about {
                About::Read { length } => length as usize,
                _ => 0,
            })
            .sum();
        if length > MAX_DRIVE_READ
            || waiting + self.unsent + length as usize > MAX_DRIVE_BYTES_WAITING
        {
            return Said::refused(completion, STATUS_INSUFFICIENT_RESOURCES);
        }
        let what = DriveAsk::Read {
            file,
            offset,
            length,
        };
        self.ask(completion, About::Read { length }, what)
    }

    /// The bytes a read asked for. Any other number of them is refused, as
    /// a file that changed.
    pub(crate) fn read_done(&mut self, ask: u32, bytes: &[u8]) -> Said {
        match self.take(ask) {
            None => Said::default(),
            Some(asked) => match asked.about {
                About::Read { length } if bytes.len() == length as usize => {
                    Said::buffer(asked.completion, bytes)
                }
                _ => Said::refused(asked.completion, STATUS_FILE_INVALID),
            },
        }
    }

    /// Why a question has no answer.
    pub(crate) fn failed(&mut self, ask: u32, why: DriveFailure) -> Said {
        let looked_up = |asked: &Asked| {
            asked.ask == ask && matches!(asked.about, About::Open { .. } | About::Named { .. })
        };
        if self.asked.iter().any(looked_up) {
            return self.found(ask, Err(why));
        }
        match self.take(ask) {
            None => Said::default(),
            Some(asked) => Said::refused(asked.completion, why.status()),
        }
    }

    /// Server Drive Query Directory Request (2.2.3.3.10): the next entry,
    /// or a new list and its first.
    fn query_directory(&mut self, file: u32, completion: u32, body: &[u8]) -> Said {
        let class = u32_at(body, 0);
        let Some(open) = self.open.get_mut(&file) else {
            return Said::refused(completion, STATUS_UNSUCCESSFUL);
        };
        if body.len() < 5 || !matches!(class, 1 | 2 | 3 | 12) {
            return Said::refused(completion, STATUS_UNSUCCESSFUL);
        }
        if body[4] == 0 {
            return next_entry(open, completion, class, STATUS_NO_MORE_FILES);
        }
        if !open.entry.folder {
            return Said::refused(completion, STATUS_INVALID_PARAMETER);
        }
        open.listed = None;
        let mut path = open.path.clone();
        let name = counted(body, 5, 32).and_then(text);
        let Some(name) = name
            .as_deref()
            .map(|n| n.rsplit(SEPARATORS).next().unwrap_or(""))
        else {
            return Said::refused(completion, STATUS_OBJECT_NAME_INVALID);
        };
        // A name without a wildcard is one entry, looked up without the
        // folder's whole list: how a program asks after a single file.
        if !name.is_empty() && !name.contains(['*', '?', '<', '>', '"']) {
            if !allowed(name) {
                return Said::refused(completion, STATUS_NO_SUCH_FILE);
            }
            path.0.push(name.to_owned());
            let found = self.new_file();
            let about = About::Named {
                folder: file,
                file: found,
                class,
            };
            return self.ask(completion, about, DriveAsk::Find { file: found, path });
        }
        let about = About::List {
            folder: file,
            pattern: Pattern::new(name),
            class,
        };
        self.ask(completion, about, DriveAsk::List { file })
    }

    /// What is in a folder.
    pub(crate) fn listed(&mut self, ask: u32, entries: Vec<DriveEntry>) -> Said {
        let Some(asked) = self.take(ask) else {
            return Said::default();
        };
        let completion = asked.completion;
        let About::List {
            folder,
            pattern,
            class,
        } = asked.about
        else {
            return Said::refused(completion, STATUS_UNSUCCESSFUL);
        };
        let held: usize = self
            .open
            .values()
            .filter_map(|open| open.listed.as_ref().map(VecDeque::len))
            .sum();
        if held + entries.len() > MAX_LISTED {
            return Said::refused(completion, STATUS_INSUFFICIENT_RESOURCES);
        }
        // A folder in the shared one has itself and its parent in its list,
        // as every folder of Windows' but a volume's outermost.
        let itself = self.open.get(&folder).filter(|o| !o.path.0.is_empty());
        let dots = itself.into_iter().flat_map(|open| {
            [".", ".."].map(|name| DriveEntry {
                name: name.to_owned(),
                ..open.entry.clone()
            })
        });
        let found = dots
            .chain(entries.into_iter().filter(|entry| allowed(&entry.name)))
            .filter(|entry| pattern.takes(&entry.name))
            .collect();
        self.first_of(folder, completion, class, found)
    }

    /// `found` as the list of `folder`, and its first entry the answer.
    fn first_of(
        &mut self,
        folder: u32,
        completion: u32,
        class: u32,
        found: VecDeque<DriveEntry>,
    ) -> Said {
        let Some(open) = self.open.get_mut(&folder) else {
            return Said::refused(completion, STATUS_UNSUCCESSFUL);
        };
        open.listed = Some(found);
        next_entry(open, completion, class, STATUS_NO_SUCH_FILE)
    }
}

/// CreateDisposition (MS-SMB2 2.2.13).
const FILE_OPEN: u32 = 1;
const FILE_CREATE: u32 = 2;
const FILE_OPEN_IF: u32 = 3;
const FILE_OVERWRITE: u32 = 4;
const FILE_OVERWRITE_IF: u32 = 5;

/// What a Create comes to in a folder nothing can be changed in: the entry
/// opened, or the status it is refused with.
fn opened(
    found: Result<DriveEntry, DriveFailure>,
    disposition: u32,
    options: u32,
    changes: bool,
) -> Result<DriveEntry, u32> {
    if disposition > FILE_OVERWRITE_IF {
        return Err(STATUS_INVALID_PARAMETER);
    }
    let entry = match found {
        Ok(entry) => entry,
        // Whatever would make it is refused.
        Err(DriveFailure::NotFound) if !matches!(disposition, FILE_OPEN | FILE_OVERWRITE) => {
            return Err(STATUS_ACCESS_DENIED)
        }
        Err(why) => return Err(why.status()),
    };
    match disposition {
        FILE_CREATE => Err(STATUS_OBJECT_NAME_COLLISION),
        FILE_OPEN | FILE_OPEN_IF => {
            if entry.folder && options & FILE_NON_DIRECTORY_FILE != 0 {
                Err(STATUS_FILE_IS_A_DIRECTORY)
            } else if !entry.folder && options & FILE_DIRECTORY_FILE != 0 {
                Err(STATUS_NOT_A_DIRECTORY)
            } else if changes {
                Err(STATUS_ACCESS_DENIED)
            } else {
                Ok(entry)
            }
        }
        _ => Err(STATUS_ACCESS_DENIED),
    }
}

/// The next entry of an open folder's list, `none` once there is none.
fn next_entry(open: &mut Open, completion: u32, class: u32, none: u32) -> Said {
    match open.listed.as_mut().and_then(VecDeque::pop_front) {
        Some(entry) => Said::buffer(completion, &directory_entry(&entry, class)),
        None => Said::refused(completion, none),
    }
}

/// The FileInformationClass structures a query of a file asks for
/// (2.2.3.3.8): FileBasicInformation and FileStandardInformation without
/// their Reserved fields, and FileAttributeTagInformation (MS-FSCC 2.4.7,
/// 2.4.45, 2.4.6).
fn file_information(entry: &DriveEntry, class: u32) -> Option<Vec<u8>> {
    let mut out = Vec::new();
    match class {
        4 => {
            for _ in 0..4 {
                out.extend_from_slice(&entry.filetime().to_le_bytes());
            }
            out.extend_from_slice(&entry.attributes().to_le_bytes());
        }
        5 => {
            out.extend_from_slice(&entry.size().to_le_bytes()); // AllocationSize
            out.extend_from_slice(&entry.size().to_le_bytes()); // EndOfFile
            out.extend_from_slice(&1u32.to_le_bytes()); // NumberOfLinks
            out.push(0); // DeletePending
            out.push(u8::from(entry.folder));
        }
        35 => {
            out.extend_from_slice(&entry.attributes().to_le_bytes());
            out.extend_from_slice(&0u32.to_le_bytes()); // ReparseTag
        }
        _ => return None,
    }
    Some(out)
}

/// The FsInformationClass structures a query of the volume asks for
/// (2.2.3.3.6; MS-FSCC 2.5.9 without its Reserved field, 2.5.8, 2.5.10,
/// 2.5.1, 2.5.4). A browser tells a page neither how large its disk is nor
/// how full, so the volume is said to be 1 TiB with nothing free: large
/// enough for any file on it, and full, which nothing can be written to.
fn volume_information(name: &str, class: u32) -> Option<Vec<u8>> {
    const UNITS: u64 = 1 << 28;
    const SECTORS_PER_UNIT: u32 = 8;
    const BYTES_PER_SECTOR: u32 = 512;
    let label = utf16(name);
    let mut out = Vec::new();
    match class {
        1 => {
            out.extend_from_slice(&0u64.to_le_bytes()); // VolumeCreationTime
            out.extend_from_slice(&0u32.to_le_bytes()); // VolumeSerialNumber
            out.extend_from_slice(&length(&label).to_le_bytes());
            out.push(0); // SupportsObjects
            out.extend_from_slice(&label);
        }
        3 | 7 => {
            out.extend_from_slice(&UNITS.to_le_bytes());
            out.extend_from_slice(&0u64.to_le_bytes()); // available
            if class == 7 {
                out.extend_from_slice(&0u64.to_le_bytes()); // actually available
            }
            out.extend_from_slice(&SECTORS_PER_UNIT.to_le_bytes());
            out.extend_from_slice(&BYTES_PER_SECTOR.to_le_bytes());
        }
        4 => {
            out.extend_from_slice(&7u32.to_le_bytes()); // FILE_DEVICE_DISK
            out.extend_from_slice(&2u32.to_le_bytes()); // FILE_READ_ONLY_DEVICE
        }
        5 => {
            let system = utf16("FAT32");
            out.extend_from_slice(&VOLUME_ATTRIBUTES.to_le_bytes());
            out.extend_from_slice(&255u32.to_le_bytes()); // longest name
            out.extend_from_slice(&length(&system).to_le_bytes());
            out.extend_from_slice(&system);
        }
        _ => return None,
    }
    Some(out)
}

/// One entry of a folder's list in the class asked for (2.2.3.3.10):
/// FileDirectoryInformation (1), FileFullDirectoryInformation (2),
/// FileBothDirectoryInformation (3) without its Reserved field, or
/// FileNamesInformation (12) (MS-FSCC 2.4.10, 2.4.14, 2.4.8, 2.4.33).
fn directory_entry(entry: &DriveEntry, class: u32) -> Vec<u8> {
    let name = utf16(&entry.name);
    let mut out = vec![0; 8]; // NextEntryOffset, FileIndex
    if class != 12 {
        for _ in 0..4 {
            out.extend_from_slice(&entry.filetime().to_le_bytes());
        }
        out.extend_from_slice(&entry.size().to_le_bytes()); // EndOfFile
        out.extend_from_slice(&entry.size().to_le_bytes()); // AllocationSize
        out.extend_from_slice(&entry.attributes().to_le_bytes());
    }
    out.extend_from_slice(&length(&name).to_le_bytes());
    if matches!(class, 2 | 3) {
        out.extend_from_slice(&0u32.to_le_bytes()); // EaSize
    }
    if class == 3 {
        out.extend_from_slice(&[0; 25]); // ShortNameLength, ShortName
    }
    out.extend_from_slice(&name);
    out
}

const SEPARATORS: [char; 2] = ['\\', '/'];

/// A Create's path (2.2.1.4.1), or the status it is refused with. The names
/// go by either separator: xrdp 0.10.1 writes `/` in some requests and `\`
/// in others (measured 2026-12-28).
fn parse_path(bytes: &[u8]) -> Result<DrivePath, u32> {
    let path = text(bytes).ok_or(STATUS_OBJECT_NAME_INVALID)?;
    let mut names = Vec::new();
    for name in path.split(SEPARATORS).filter(|n| !n.is_empty()) {
        // The device names 3.2.5.2.3 lists.
        if reserved(name) {
            return Err(STATUS_ACCESS_DENIED);
        }
        if !allowed(name) {
            return Err(STATUS_OBJECT_NAME_INVALID);
        }
        names.push(name.to_owned());
    }
    Ok(DrivePath(names))
}

/// The device names a Create "MUST be completed with STATUS_ACCESS_DENIED"
/// for (3.2.5.2.3), in any case.
fn reserved(name: &str) -> bool {
    let name = name.to_ascii_uppercase();
    if matches!(name.as_str(), "PRN" | "AUX" | "NUL" | "CON" | "CLOCK$") {
        return true;
    }
    let number = name
        .strip_prefix("LPT")
        .or_else(|| name.strip_prefix("COM"));
    number.is_some_and(|n| matches!(n.as_bytes(), [b'1'..=b'9']))
}

/// Whether Windows takes a file of this name (MS-FSCC 2.1.5, 2.1.5.1): a
/// file of this computer's that is called otherwise, as Linux and macOS let
/// it be, is left out of the folder's list, since nothing there could open
/// it. A name's trailing dots and spaces are taken off there, so such a
/// file could not be opened either.
fn allowed(name: &str) -> bool {
    !name.is_empty()
        && !name.ends_with(['.', ' '])
        && name.encode_utf16().count() <= MAX_ENTRY_NAME
        && !name
            .chars()
            .any(|c| c < ' ' || matches!(c, '"' | '*' | '/' | ':' | '<' | '>' | '?' | '\\' | '|'))
}

/// A search pattern (MS-FSCC 2.1.4.4): `*` and `?`, and the DOS wildcards
/// Windows writes them as, DOS_STAR `<`, DOS_QM `>` and DOS_DOT `"`.
/// Its `Debug` leaves it out.
struct Pattern(Vec<char>);

impl fmt::Debug for Pattern {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Pattern({} characters)", self.0.len())
    }
}

/// `text` as names are compared: each character's uppercase, where that is
/// one character.
fn folded(text: &str) -> Vec<char> {
    text.chars()
        .map(|c| {
            let mut upper = c.to_uppercase();
            match (upper.next(), upper.next()) {
                (Some(one), None) => one,
                _ => c,
            }
        })
        .collect()
}

impl Pattern {
    /// `""` is every name, as `*` is.
    fn new(pattern: &str) -> Self {
        let pattern = if pattern.is_empty() { "*" } else { pattern };
        Pattern(folded(pattern))
    }

    /// Whether the whole of `name` matches, in any case.
    fn takes(&self, name: &str) -> bool {
        let name = folded(name);
        let last_dot = name.iter().rposition(|c| *c == '.');
        // `reached[i]`: the pattern so far can have taken `name[..i]`.
        let mut reached = vec![false; name.len() + 1];
        reached[0] = true;
        for wild in &self.0 {
            let mut next = vec![false; name.len() + 1];
            for at in 0..=name.len() {
                if !reached[at] {
                    continue;
                }
                let here = name.get(at);
                match wild {
                    '*' => next[at..].fill(true),
                    // Any run of characters, up to the name's last dot and
                    // that dot, or to its end where it has none past here.
                    '<' => {
                        let end = last_dot
                            .filter(|dot| *dot >= at)
                            .map_or(name.len(), |d| d + 1);
                        next[at..=end].fill(true);
                    }
                    // One character, or none before a dot and at the end.
                    '>' => match here {
                        Some('.') | None => next[at] = true,
                        Some(_) => next[at + 1] = true,
                    },
                    // A dot, or nothing at the end.
                    '"' => match here {
                        Some('.') => next[at + 1] = true,
                        None => next[at] = true,
                        Some(_) => {}
                    },
                    '?' if here.is_some() => next[at + 1] = true,
                    c if here == Some(c) => next[at + 1] = true,
                    _ => {}
                }
            }
            reached = next;
        }
        reached[name.len()]
    }
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16().flat_map(u16::to_le_bytes).collect()
}

/// UTF-16 off the wire up to its terminator, or `None` where it is no text.
fn text(bytes: &[u8]) -> Option<String> {
    let (units, []) = bytes.as_chunks::<2>() else {
        return None;
    };
    let units: Vec<u16> = units
        .iter()
        .map(|unit| u16::from_le_bytes(*unit))
        .take_while(|unit| *unit != 0)
        .collect();
    String::from_utf16(&units).ok()
}

/// The bytes at `at` that the count at `count` announces.
fn counted(body: &[u8], count: usize, at: usize) -> Option<&[u8]> {
    let bytes = body.get(count..count + 4)?;
    let len = u32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]]);
    body.get(at..at.checked_add(usize::try_from(len).ok()?)?)
}

/// A field of a request, 0 where the request is too short for it, which no
/// class and no access is.
fn u32_at(body: &[u8], at: usize) -> u32 {
    body.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn u64_at(body: &[u8], at: usize) -> u64 {
    u64::from(u32_at(body, at)) | u64::from(u32_at(body, at + 4)) << 32
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    const READ_ATTRIBUTES: u32 = 0x0010_0080;

    fn file(name: &str, size: u64) -> DriveEntry {
        DriveEntry {
            name: name.to_owned(),
            folder: false,
            size,
            modified: 1_700_000_000_123,
        }
    }

    fn folder(name: &str) -> DriveEntry {
        DriveEntry {
            folder: true,
            size: 0,
            ..file(name, 0)
        }
    }

    fn wide(text: &str) -> Vec<u8> {
        text.encode_utf16()
            .chain(std::iter::once(0))
            .flat_map(u16::to_le_bytes)
            .collect()
    }

    /// A Device Create Request's body (2.2.1.4.1): DesiredAccess,
    /// AllocationSize, FileAttributes, SharedAccess, CreateDisposition,
    /// CreateOptions, PathLength and Path.
    fn create_body(path: &str, access: u32, disposition: u32, options: u32) -> Vec<u8> {
        let path = wide(path);
        let mut body = access.to_le_bytes().to_vec();
        body.extend_from_slice(&[0; 8]);
        for field in [0, 7, disposition, options, length(&path)] {
            body.extend_from_slice(&u32::to_le_bytes(field));
        }
        body.extend_from_slice(&path);
        body
    }

    fn send(drive: &mut Drive, file: u32, major: u32, minor: u32, body: &[u8]) -> Said {
        let request = IoRequest {
            file,
            major,
            minor,
            body,
        };
        drive.request(9, request)
    }

    /// The one question `said` puts to the frontend, nothing answered yet.
    fn asked(said: &Said) -> (u32, DriveAsk) {
        assert!(said.completed.is_empty(), "{said:?}");
        match said.events.as_slice() {
            [DriveEvent::Ask { ask, what }] => (*ask, what.clone()),
            other => panic!("{other:?}"),
        }
    }

    /// The one completion of request 9: its status and what follows.
    fn done(said: &Said) -> (u32, &[u8]) {
        match said.completed.as_slice() {
            [(9, completion)] => (completion.status, &completion.tail),
            other => panic!("{other:?}"),
        }
    }

    /// What follows a completion's length, which has to be its length.
    fn buffer(said: &Said) -> Vec<u8> {
        let (status, tail) = done(said);
        assert_eq!(status, STATUS_SUCCESS);
        let (len, rest) = tail.split_first_chunk::<4>().unwrap();
        assert_eq!(u32::from_le_bytes(*len) as usize, rest.len());
        rest.to_vec()
    }

    fn open_as(
        drive: &mut Drive,
        path: &str,
        how: (u32, u32, u32),
        found: Result<DriveEntry, DriveFailure>,
    ) -> Said {
        let said = send(
            drive,
            0,
            IRP_MJ_CREATE,
            0,
            &create_body(path, how.0, how.1, how.2),
        );
        let (ask, _) = asked(&said);
        drive.found(ask, found)
    }

    /// `entry` opened, and its FileId.
    fn open(drive: &mut Drive, path: &str, entry: DriveEntry) -> u32 {
        let said = open_as(drive, path, (READ_ATTRIBUTES, FILE_OPEN, 0), Ok(entry));
        let (status, tail) = done(&said);
        assert_eq!((status, tail.len(), tail[4]), (STATUS_SUCCESS, 5, 0));
        u32_at(tail, 0)
    }

    /// Length, Offset and Padding (2.2.1.4.3).
    fn read_body(length: u32, offset: u64) -> Vec<u8> {
        let mut body = length.to_le_bytes().to_vec();
        body.extend_from_slice(&offset.to_le_bytes());
        body.extend_from_slice(&[0; 20]);
        body
    }

    /// FsInformationClass, InitialQuery, PathLength, Padding and Path
    /// (2.2.3.3.10).
    fn directory_body(class: u32, initial: bool, path: &str) -> Vec<u8> {
        let path = if initial { wide(path) } else { Vec::new() };
        let mut body = class.to_le_bytes().to_vec();
        body.push(u8::from(initial));
        body.extend_from_slice(&length(&path).to_le_bytes());
        body.extend_from_slice(&[0; 23]);
        body.extend_from_slice(&path);
        body
    }

    #[test]
    fn a_folder_is_announced_under_a_short_name_and_nothing_more() {
        let announced = Drive::new(7, "Må bra: bilder 2026").announce();
        let mut expected = vec![8, 0, 0, 0, 7, 0, 0, 0];
        expected.extend_from_slice(b"Mbrabil\0");
        expected.extend_from_slice(&[0; 4]);
        assert_eq!(announced, expected);
    }

    #[test]
    fn a_path_is_looked_up_by_either_separator_and_opened() {
        let mut drive = Drive::new(7, "work");
        for path in ["\\Deep\\a b\\c.txt", "/Deep/a b/c.txt"] {
            let said = send(
                &mut drive,
                0,
                IRP_MJ_CREATE,
                0,
                &create_body(path, READ_ATTRIBUTES, FILE_OPEN, 0),
            );
            let (ask, what) = asked(&said);
            let DriveAsk::Find { file: id, path } = what else {
                panic!("{what:?}");
            };
            assert_eq!(path.names(), ["Deep", "a b", "c.txt"]);
            assert_eq!(format!("{path:?}"), "DrivePath(3 deep)");
            let said = drive.found(ask, Ok(file("c.txt", 5)));
            assert_eq!(done(&said).1[..4], id.to_le_bytes());
            // Answered once: a second word is nobody's.
            let again = drive.found(ask, Ok(file("c.txt", 5)));
            assert!(again.completed.is_empty() && again.events.is_empty());
        }
        // The folder itself.
        for path in ["\\", "", "/"] {
            let body = create_body(path, READ_ATTRIBUTES, FILE_OPEN, 0);
            let (_, what) = asked(&send(&mut drive, 0, IRP_MJ_CREATE, 0, &body));
            assert!(matches!(what, DriveAsk::Find { path, .. } if path.names().is_empty()));
        }
    }

    #[test]
    fn a_path_windows_would_not_have_never_reaches_the_frontend() {
        for (path, status) in [
            ("\\..\\secret", STATUS_OBJECT_NAME_INVALID),
            ("\\a\\.\\b", STATUS_OBJECT_NAME_INVALID),
            ("\\a:stream", STATUS_OBJECT_NAME_INVALID),
            ("\\a*", STATUS_OBJECT_NAME_INVALID),
            ("\\trailing ", STATUS_OBJECT_NAME_INVALID),
            // 3.2.5.2.3's device names.
            ("\\nul", STATUS_ACCESS_DENIED),
            ("\\a\\COM1", STATUS_ACCESS_DENIED),
            ("\\Lpt9", STATUS_ACCESS_DENIED),
            ("\\clock$", STATUS_ACCESS_DENIED),
        ] {
            let mut drive = Drive::new(7, "work");
            let body = create_body(path, READ_ATTRIBUTES, FILE_OPEN, 0);
            let said = send(&mut drive, 0, IRP_MJ_CREATE, 0, &body);
            assert_eq!(done(&said).0, status, "{path}");
            assert!(said.events.is_empty(), "{path}");
        }
        assert!(!reserved("COM0") && !reserved("COM10") && !reserved("console"));
    }

    #[test]
    fn whatever_would_change_the_folder_is_refused() {
        const GENERIC_WRITE: u32 = 0x4000_0000;
        const DELETE: u32 = 0x0001_0000;
        let there = || Ok(file("a", 1));
        let missing = || Err(DriveFailure::NotFound);
        for (how, found, status) in [
            ((GENERIC_WRITE, FILE_OPEN, 0), there(), STATUS_ACCESS_DENIED),
            ((DELETE, FILE_OPEN, 0), there(), STATUS_ACCESS_DENIED),
            (
                (READ_ATTRIBUTES, FILE_OPEN, FILE_DELETE_ON_CLOSE),
                there(),
                STATUS_ACCESS_DENIED,
            ),
            ((READ_ATTRIBUTES, 0, 0), there(), STATUS_ACCESS_DENIED),
            (
                (READ_ATTRIBUTES, FILE_OVERWRITE, 0),
                there(),
                STATUS_ACCESS_DENIED,
            ),
            (
                (READ_ATTRIBUTES, FILE_OVERWRITE_IF, 0),
                missing(),
                STATUS_ACCESS_DENIED,
            ),
            (
                (READ_ATTRIBUTES, FILE_CREATE, 0),
                missing(),
                STATUS_ACCESS_DENIED,
            ),
            (
                (READ_ATTRIBUTES, FILE_OPEN_IF, 0),
                missing(),
                STATUS_ACCESS_DENIED,
            ),
            (
                (READ_ATTRIBUTES, FILE_CREATE, 0),
                there(),
                STATUS_OBJECT_NAME_COLLISION,
            ),
            (
                (READ_ATTRIBUTES, FILE_OPEN, 0),
                missing(),
                STATUS_NO_SUCH_FILE,
            ),
            (
                (READ_ATTRIBUTES, FILE_OPEN, FILE_DIRECTORY_FILE),
                there(),
                STATUS_NOT_A_DIRECTORY,
            ),
            (
                (READ_ATTRIBUTES, FILE_OPEN, FILE_NON_DIRECTORY_FILE),
                Ok(folder("a")),
                STATUS_FILE_IS_A_DIRECTORY,
            ),
            ((READ_ATTRIBUTES, 6, 0), there(), STATUS_INVALID_PARAMETER),
        ] {
            let mut drive = Drive::new(7, "work");
            let said = open_as(&mut drive, "\\a", how, found);
            assert_eq!(done(&said).0, status, "{how:x?}");
            // The frontend is told to let go of what it found.
            assert_eq!(said.events, [DriveEvent::Closed { file: 1 }]);
            assert!(drive.open.is_empty());
        }
        let mut drive = Drive::new(7, "work");
        let id = open(&mut drive, "\\a", file("a", 1));
        for major in [
            IRP_MJ_WRITE,
            IRP_MJ_SET_INFORMATION,
            IRP_MJ_SET_VOLUME_INFORMATION,
        ] {
            let said = send(&mut drive, id, major, 0, &[0; 64]);
            assert_eq!(done(&said).0, STATUS_ACCESS_DENIED);
        }
    }

    #[test]
    fn a_read_is_whole_or_refused_and_shorter_only_at_the_files_end() {
        let mut drive = Drive::new(7, "work");
        let id = open(&mut drive, "\\a", file("a", 10));
        let said = send(&mut drive, id, IRP_MJ_READ, 0, &read_body(8, 4));
        let (ask, what) = asked(&said);
        let wanted = DriveAsk::Read {
            file: id,
            offset: 4,
            length: 6,
        };
        assert_eq!(what, wanted);
        assert_eq!(buffer(&drive.read_done(ask, b"456789")), b"456789");
        // Fewer or more than asked for: the file is not what it was.
        for bytes in [&b"4567"[..], b"", b"4567890"] {
            let (ask, _) = asked(&send(&mut drive, id, IRP_MJ_READ, 0, &read_body(8, 4)));
            let said = drive.read_done(ask, bytes);
            assert_eq!(done(&said), (STATUS_FILE_INVALID, &[0; 5][..]));
        }
        let (ask, _) = asked(&send(&mut drive, id, IRP_MJ_READ, 0, &read_body(8, 0)));
        let said = drive.failed(ask, DriveFailure::Changed);
        assert_eq!(done(&said).0, STATUS_FILE_INVALID);
        // At and past the end there is nothing, and nothing to ask.
        for offset in [10, 11, u64::MAX] {
            let said = send(&mut drive, id, IRP_MJ_READ, 0, &read_body(8, offset));
            assert_eq!(buffer(&said), b"");
        }
        let there = open(&mut drive, "\\f", folder("f"));
        let said = send(&mut drive, there, IRP_MJ_READ, 0, &read_body(8, 0));
        assert_eq!(done(&said).0, STATUS_FILE_IS_A_DIRECTORY);
    }

    #[test]
    fn what_a_server_may_wait_for_is_bounded() {
        let mut drive = Drive::new(7, "work");
        let id = open(&mut drive, "\\a", file("a", u64::MAX));
        let read =
            |drive: &mut Drive, length| send(drive, id, IRP_MJ_READ, 0, &read_body(length, 0));
        let refused = |said: &Said| done(said).0 == STATUS_INSUFFICIENT_RESOURCES;
        assert!(refused(&read(&mut drive, MAX_DRIVE_READ + 1)));
        drive.set_unsent(MAX_DRIVE_BYTES_WAITING - 2 * MAX_DRIVE_READ as usize);
        let first = asked(&read(&mut drive, MAX_DRIVE_READ)).0;
        asked(&read(&mut drive, MAX_DRIVE_READ));
        assert!(refused(&read(&mut drive, 1)));
        drive.failed(first, DriveFailure::Denied);
        asked(&read(&mut drive, 1));

        let mut drive = Drive::new(7, "work");
        for _ in 0..MAX_ASKS {
            asked(&send(
                &mut drive,
                0,
                IRP_MJ_CREATE,
                0,
                &create_body("\\a", 0, FILE_OPEN, 0),
            ));
        }
        let body = create_body("\\a", 0, FILE_OPEN, 0);
        assert!(refused(&send(&mut drive, 0, IRP_MJ_CREATE, 0, &body)));

        let mut drive = Drive::new(7, "work");
        for _ in 0..MAX_OPEN_FILES {
            open(&mut drive, "\\a", folder("a"));
        }
        assert!(refused(&send(&mut drive, 0, IRP_MJ_CREATE, 0, &body)));
        let list = |drive: &mut Drive, count| {
            let body = directory_body(3, true, "\\a\\*");
            let (ask, _) = asked(&send(drive, 1, IRP_MJ_DIRECTORY_CONTROL, 1, &body));
            drive.listed(ask, vec![file("x", 1); count])
        };
        assert!(refused(&list(&mut drive, MAX_LISTED + 1)));
        for held in 0..=MAX_CHANGES_HELD {
            let said = send(&mut drive, 1, IRP_MJ_DIRECTORY_CONTROL, 2, &[0; 32]);
            assert_eq!(said.completed.is_empty(), held < MAX_CHANGES_HELD);
        }
    }

    /// Every entry of the list of `path` in `class`, as the server walks it.
    fn walk(
        drive: &mut Drive,
        id: u32,
        class: u32,
        path: &str,
        entries: &[DriveEntry],
    ) -> Vec<Vec<u8>> {
        let body = directory_body(class, true, path);
        let (ask, what) = asked(&send(drive, id, IRP_MJ_DIRECTORY_CONTROL, 1, &body));
        assert_eq!(what, DriveAsk::List { file: id });
        let mut said = drive.listed(ask, entries.to_vec());
        let mut found = Vec::new();
        while done(&said).0 == STATUS_SUCCESS {
            found.push(buffer(&said));
            let next = directory_body(class, false, "");
            said = send(drive, id, IRP_MJ_DIRECTORY_CONTROL, 1, &next);
        }
        let none = if found.is_empty() {
            STATUS_NO_SUCH_FILE
        } else {
            STATUS_NO_MORE_FILES
        };
        assert_eq!(done(&said).0, none);
        found
    }

    /// The name at the end of a FileBothDirectoryInformation without its
    /// Reserved field, where its FileNameLength says.
    fn name_of(entry: &[u8]) -> String {
        let name = &entry[93..];
        assert_eq!(u32_at(entry, 60) as usize, name.len());
        text(name).unwrap()
    }

    #[test]
    fn a_folders_list_is_walked_an_entry_at_a_time() {
        let mut drive = Drive::new(7, "work");
        let top = open(&mut drive, "\\", folder(""));
        let entries = [file("Å 日本.txt", 3), folder("sub"), file("bad:name", 1)];
        let found = walk(&mut drive, top, 3, "\\*", &entries);
        // What Windows could not open by its name is left out, and the
        // outermost folder has no "." and "..".
        let names: Vec<_> = found.iter().map(|e| name_of(e)).collect();
        assert_eq!(names, ["Å 日本.txt", "sub"]);
        let first = &found[0];
        assert_eq!(first[..8], [0; 8]);
        // 2023-11-14 22:13:20.123 UTC as a FILETIME, four times over.
        for at in [8, 16, 24, 32] {
            assert_eq!(u64_at(first, at), 133_444_736_001_230_000);
        }
        assert_eq!((u64_at(first, 40), u64_at(first, 48)), (3, 3));
        assert_eq!(u32_at(first, 56), FILE_ATTRIBUTE_NORMAL);
        assert_eq!(u32_at(&found[1], 56), FILE_ATTRIBUTE_DIRECTORY);

        // The other classes: where the name begins in each.
        for (class, name_at) in [(1, 64), (2, 68), (12, 12)] {
            let found = walk(&mut drive, top, class, "\\*", &entries);
            assert_eq!(text(&found[1][name_at..]).unwrap(), "sub", "{class}");
        }
        let said = send(
            &mut drive,
            top,
            IRP_MJ_DIRECTORY_CONTROL,
            1,
            &directory_body(37, true, "\\*"),
        );
        assert_eq!(done(&said).0, STATUS_UNSUCCESSFUL);

        // A folder below has itself and its parent first.
        let sub = open(&mut drive, "\\sub", folder("sub"));
        let found = walk(&mut drive, sub, 3, "\\sub\\*", &entries[..1]);
        let names: Vec<_> = found.iter().map(|e| name_of(e)).collect();
        assert_eq!(names, [".", "..", "Å 日本.txt"]);
        assert!(walk(&mut drive, sub, 3, "\\sub\\*.png", &entries).is_empty());
    }

    /// A program that asks after one file by name is answered with that
    /// file, and the folder's list is not read for it.
    #[test]
    fn a_name_without_a_wildcard_is_looked_up_alone() {
        let mut drive = Drive::new(7, "work");
        let id = open(&mut drive, "\\sub", folder("sub"));
        let query = |drive: &mut Drive, path| {
            let body = directory_body(3, true, path);
            send(drive, id, IRP_MJ_DIRECTORY_CONTROL, 1, &body)
        };
        let (ask, what) = asked(&query(&mut drive, "\\sub\\HELLO.TXT"));
        let DriveAsk::Find { file: looked, path } = what else {
            panic!("{what:?}");
        };
        assert_eq!(path.names(), ["sub", "HELLO.TXT"]);
        let said = drive.found(ask, Ok(file("hello.txt", 4)));
        assert_eq!(name_of(&buffer(&said)), "hello.txt");
        assert_eq!(said.events, [DriveEvent::Closed { file: looked }]);
        let next = directory_body(3, false, "");
        let said = send(&mut drive, id, IRP_MJ_DIRECTORY_CONTROL, 1, &next);
        assert_eq!(done(&said).0, STATUS_NO_MORE_FILES);

        let (ask, _) = asked(&query(&mut drive, "\\sub\\none"));
        let said = drive.found(ask, Err(DriveFailure::NotFound));
        assert_eq!(done(&said).0, STATUS_NO_SUCH_FILE);
        // Neither is `..`, which would name what is not shared.
        assert_eq!(done(&query(&mut drive, "\\sub\\..")).0, STATUS_NO_SUCH_FILE);
    }

    #[test]
    fn patterns_match_as_windows_has_them() {
        for (pattern, takes, leaves) in [
            ("*", &["a", "a.b", ".x"][..], &[][..]),
            ("", &["a"], &[]),
            ("*.TXT", &["a.txt", "a.b.txt", ".txt"], &["a.txt2", "txt"]),
            ("a?c", &["abc", "A.C"], &["ac", "abbc"]),
            ("å*", &["Ål.pdf"], &["al.pdf"]),
            // DOS_STAR and DOS_DOT, as `*.` and `*.*` arrive.
            ("<", &["readme"], &["a.b"]),
            ("<\"*", &["readme", "a.b", "a.b.c"], &[]),
            // DOS_QM: `???.txt`.
            (">>>.txt", &["a.txt", "abc.txt"], &["abcd.txt"]),
        ] {
            let pattern = Pattern::new(pattern);
            for name in takes {
                assert!(pattern.takes(name), "{:?} {name}", pattern.0);
            }
            for name in leaves {
                assert!(!pattern.takes(name), "{:?} {name}", pattern.0);
            }
        }
    }

    #[test]
    fn a_file_and_the_volume_say_what_they_are() {
        let mut drive = Drive::new(7, "work");
        let id = open(&mut drive, "\\a", file("a", 0x1_0000_0002));
        let query =
            |drive: &mut Drive, major, class: u32| send(drive, id, major, 0, &class.to_le_bytes());
        let basic = buffer(&query(&mut drive, IRP_MJ_QUERY_INFORMATION, 4));
        assert_eq!(
            (basic.len(), u32_at(&basic, 32)),
            (36, FILE_ATTRIBUTE_NORMAL)
        );
        let standard = buffer(&query(&mut drive, IRP_MJ_QUERY_INFORMATION, 5));
        assert_eq!((standard.len(), u64_at(&standard, 8)), (22, 0x1_0000_0002));
        let tag = buffer(&query(&mut drive, IRP_MJ_QUERY_INFORMATION, 35));
        assert_eq!(tag, [0x80, 0, 0, 0, 0, 0, 0, 0]);
        // MS-FSCC's sizes less the Reserved fields: 17 and the label, 24, 8,
        // 12 and the name, 32.
        for (class, len) in [(1, 17 + 8), (3, 24), (4, 8), (5, 12 + 10), (7, 32)] {
            let volume = buffer(&query(&mut drive, IRP_MJ_QUERY_VOLUME_INFORMATION, class));
            assert_eq!(volume.len(), len, "{class}");
        }
        for (major, class) in [
            (IRP_MJ_QUERY_INFORMATION, 6),
            (IRP_MJ_QUERY_VOLUME_INFORMATION, 2),
        ] {
            assert_eq!(
                done(&query(&mut drive, major, class)).0,
                STATUS_UNSUCCESSFUL
            );
        }
        // A FileId of nothing open.
        let said = send(&mut drive, 99, IRP_MJ_QUERY_INFORMATION, 0, &[4, 0, 0, 0]);
        assert_eq!(done(&said).0, STATUS_UNSUCCESSFUL);
    }

    #[test]
    fn a_change_notification_waits_for_the_close() {
        let mut drive = Drive::new(7, "work");
        let id = open(&mut drive, "\\", folder(""));
        let notify = IoRequest {
            file: id,
            major: IRP_MJ_DIRECTORY_CONTROL,
            minor: IRP_MN_NOTIFY_CHANGE_DIRECTORY,
            body: &[0; 32],
        };
        assert!(drive.request(4, notify).completed.is_empty());
        let said = send(&mut drive, id, IRP_MJ_CLOSE, 0, &[0; 32]);
        let ids: Vec<_> = said
            .completed
            .iter()
            .map(|(id, c)| (*id, c.status, c.tail.len()))
            .collect();
        assert_eq!(ids, [(4, 0, 4), (9, 0, 5)]);
        assert_eq!(said.events, [DriveEvent::Closed { file: id }]);
    }

    #[test]
    fn a_folder_taken_back_refuses_what_waits_and_closes_what_is_open() {
        let mut drive = Drive::new(7, "work");
        let id = open(&mut drive, "\\a", file("a", 10));
        let read = asked(&send(&mut drive, id, IRP_MJ_READ, 0, &read_body(8, 0))).0;
        let body = create_body("\\b", 0, FILE_OPEN, 0);
        asked(&send(&mut drive, 0, IRP_MJ_CREATE, 0, &body));
        let said = drive.end();
        assert_eq!(said.completed.len(), 2);
        assert!(said
            .completed
            .iter()
            .all(|(_, c)| c.status == STATUS_NO_SUCH_DEVICE));
        assert_eq!(said.events.len(), 2);
        assert!(drive.read_done(read, &[0; 8]).completed.is_empty());
    }

    #[test]
    fn nothing_of_the_folder_is_printed() {
        let mut drive = Drive::new(7, "work");
        let id = open(&mut drive, "\\hunter2", folder("hunter2"));
        let body = directory_body(3, true, "\\hunter2\\hunter2*");
        let said = send(&mut drive, id, IRP_MJ_DIRECTORY_CONTROL, 1, &body);
        let printed = format!("{drive:?} {said:?}");
        let listed = drive.listed(asked(&said).0, vec![file("hunter2.txt", 1); 2]);
        let printed = format!("{printed} {drive:?} {:?}", listed.events);
        assert!(!printed.contains("hunter2"), "{printed}");
        assert!(!printed.contains("104"), "a byte's value: {printed}");
    }

    proptest! {
        /// Whatever a server asks, and whatever the frontend answers, every
        /// request is completed once: at once, when its question is
        /// answered, at its folder's close, or when the folder is taken
        /// back.
        #[test]
        fn every_request_is_completed_once(
            steps in proptest::collection::vec(
                (
                    prop_oneof![Just(0u32), 2u32..7, 10u32..18],
                    0u32..3,
                    0u32..6,
                    proptest::collection::vec(any::<u8>(), 0..80),
                    any::<bool>(),
                    0usize..4,
                ),
                0..40,
            ),
        ) {
            let mut drive = Drive::new(7, "work");
            let mut waiting: Vec<(u32, DriveAsk)> = Vec::new();
            let mut answered = std::collections::BTreeMap::<u32, u32>::new();
            let mut sent = 0u32;
            for (major, minor, file_id, body, shaped, answer) in steps {
                let body = match (shaped, major) {
                    (true, IRP_MJ_CREATE) => create_body("\\a\\b", READ_ATTRIBUTES, FILE_OPEN, 0),
                    (true, IRP_MJ_READ) => read_body(16, 0),
                    (true, IRP_MJ_DIRECTORY_CONTROL) => directory_body(3, answer > 0, "\\*"),
                    _ => body,
                };
                let request = IoRequest { file: file_id, major, minor, body: &body };
                let mut said = drive.request(sent, request);
                sent += 1;
                for _ in 0..answer {
                    for event in said.events.drain(..) {
                        if let DriveEvent::Ask { ask, what } = event {
                            waiting.push((ask, what));
                        }
                    }
                    let Some((ask, what)) = waiting.pop() else { break };
                    let more = match what {
                        DriveAsk::Find { .. } if answer == 3 => drive.found(ask, Ok(folder("b"))),
                        DriveAsk::Find { .. } => drive.found(ask, Ok(file("b", 64))),
                        DriveAsk::List { .. } => drive.listed(ask, vec![file("c", 1); 3]),
                        DriveAsk::Read { length, .. } => {
                            drive.read_done(ask, &vec![0; length as usize])
                        }
                    };
                    said.completed.extend(more.completed);
                    said.events.extend(more.events);
                }
                for event in said.events {
                    if let DriveEvent::Ask { ask, what } = event {
                        waiting.push((ask, what));
                    }
                }
                for (id, _) in said.completed {
                    *answered.entry(id).or_default() += 1;
                }
            }
            for (id, _) in drive.end().completed {
                *answered.entry(id).or_default() += 1;
            }
            prop_assert_eq!(answered.len(), sent as usize);
            prop_assert!(answered.values().all(|times| *times == 1));
        }

        /// A pattern of a name is that name's, and `*` every name's.
        #[test]
        fn a_name_matches_itself(name in "[a-zåäö.]{1,12}", pattern in "[ab.*?<>\"]{0,8}") {
            prop_assert!(Pattern::new(&name).takes(&name));
            prop_assert!(Pattern::new("*").takes(&name));
            // Any pattern ends, whatever it says.
            Pattern::new(&pattern).takes(&name);
        }
    }
}
