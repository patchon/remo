//! The clipboard's file list (MS-RDPECLIP 2.2.5.2.3): the Packed File List a
//! copy of files is described by, under the registered name
//! `FileGroupDescriptorW`, read from a server and built for an offer
//! (`docs/design/2026-10-22-files-through-the-clipboard.md`).
//!
//! The one parser and the one builder of a descriptor. Names are validated
//! here, once, for every frontend (decision 3): a path is handed on as its
//! parts, never as a string a frontend would have to split itself. Nothing
//! here logs or prints a name: the types print counts and sizes.

use super::ClipboardControls;
use std::fmt;

/// The most entries a file list may hold, either way: a server list past it
/// is [`NotCopied::TooManyFiles`](super::NotCopied::TooManyFiles), an offer of more
/// [`ClipboardOffer::TooLarge`](super::ClipboardOffer::TooLarge). This
/// client's number (decision 4): the largest list it allows, 4 + 1024 × 592
/// bytes, fits [`MAX_CLIPRDR_MESSAGE_LEN`](super::MAX_CLIPRDR_MESSAGE_LEN).
pub const MAX_CLIPBOARD_FILES: usize = 1024;

/// A File Descriptor's size (2.2.5.2.3.1): flags, 32 reserved, attributes,
/// 16 reserved, the write time, two size halves and a 520-byte name.
pub(crate) const DESCRIPTOR_LEN: usize = 592;
/// The name field: 260 UTF-16 units, the last a NUL.
const NAME_LEN: usize = 520;
/// The most UTF-16 units a name may hold before its NUL.
pub(crate) const MAX_NAME_UNITS: usize = 259;

/// `flags`: the `fileAttributes` field is valid (2.2.5.2.3.1).
const FD_ATTRIBUTES: u32 = 0x0000_0004;
/// `flags`: the `lastWriteTime` field is valid.
const FD_WRITESTIME: u32 = 0x0000_0020;
/// `flags`: the two size fields are valid.
const FD_FILESIZE: u32 = 0x0000_0040;
/// `flags`: a progress indicator should be shown while copying.
const FD_SHOWPROGRESSUI: u32 = 0x0000_4000;
/// `fileAttributes`: a directory.
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;
/// `fileAttributes`: a file with no other attribute, valid only alone.
const FILE_ATTRIBUTE_NORMAL: u32 = 0x0000_0080;

/// Offsets within a descriptor.
const AT_FLAGS: usize = 0;
const AT_ATTRIBUTES: usize = 36;
const AT_WRITE_TIME: usize = 56;
const AT_SIZE_HIGH: usize = 64;
const AT_SIZE_LOW: usize = 68;
const AT_NAME: usize = 72;

/// One file or directory of a file list, as a frontend sees it and offers
/// it.
///
/// `path` is the entry's name relative to the copy, split on the `\` the
/// wire carries (a file in a copied folder is `["folder", "a.txt"]`), every
/// part non-empty, not `.` or `..`, and free of control characters, `/` and
/// NUL: a parse refuses a list with any other part, and
/// [`ClipboardFileOffer::new`] refuses to build one. `size` is the file's
/// size when the descriptor says it (`FD_FILESIZE`), `modified` its last
/// write time as the wire carries it (100 ns units since 1601,
/// `FD_WRITESTIME`), and `directory` whether it is one.
///
/// `Debug` prints the number of parts, the size and the kind, never a name.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardFile {
    /// The name's parts, outermost first.
    pub path: Vec<String>,
    /// The size in bytes, when known.
    pub size: Option<u64>,
    /// Whether the entry is a directory.
    pub directory: bool,
    /// The last write time in 100 ns units since 1601-01-01, when known.
    pub modified: Option<u64>,
}

impl fmt::Debug for ClipboardFile {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ClipboardFile({} parts, {}, {})",
            self.path.len(),
            match self.size {
                Some(bytes) => format!("{bytes} bytes"),
                None => "size unknown".to_string(),
            },
            if self.directory { "directory" } else { "file" }
        )
    }
}

/// A file list as a remote copy delivered it
/// ([`ClipboardEvent::RemoteFiles`](super::ClipboardEvent::RemoteFiles)):
/// every entry valid by [`ClipboardFile`]'s rule, at most
/// [`MAX_CLIPBOARD_FILES`] of them. `Debug` prints the count and the bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardFileList(Vec<ClipboardFile>);

impl ClipboardFileList {
    /// The entries, in the list's order: the index a File Contents Request
    /// names is the position here.
    pub fn files(&self) -> &[ClipboardFile] {
        &self.0
    }

    /// How many entries.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are none. A parsed list can be (cItems 0), and the
    /// handler then delivers nothing, never an empty list.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The sizes added up, of the entries whose size is known.
    pub fn total_bytes(&self) -> u64 {
        total_bytes(&self.0)
    }
}

impl fmt::Debug for ClipboardFileList {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ClipboardFileList({} entries, {} bytes)",
            self.0.len(),
            self.total_bytes()
        )
    }
}

/// Files a frontend offers the remote: built only well formed
/// ([`new`](Self::new)), so the list that goes on the wire is always one
/// this client would accept back. `Debug` prints the count and the bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardFileOffer(Vec<ClipboardFile>);

impl ClipboardFileOffer {
    /// The offer of `files`, or `None` when it is empty or past
    /// [`MAX_CLIPBOARD_FILES`], a path is invalid or longer than 259 UTF-16
    /// units with its separators, a file has no size or one past
    /// `u32::MAX` (this client does not advertise huge-file support), or a
    /// directory has a size other than 0 or none.
    pub fn new(files: Vec<ClipboardFile>) -> Option<Self> {
        if files.is_empty() || files.len() > MAX_CLIPBOARD_FILES {
            return None;
        }
        let ok = files.iter().all(|file| {
            valid_parts(&file.path)
                && path_units(&file.path) <= MAX_NAME_UNITS
                && match (file.directory, file.size) {
                    (false, Some(size)) => u32::try_from(size).is_ok(),
                    (false, None) => false,
                    (true, size) => size.is_none_or(|size| size == 0),
                }
        });
        ok.then_some(ClipboardFileOffer(files))
    }

    /// The entries, in the order the list names them.
    pub fn files(&self) -> &[ClipboardFile] {
        &self.0
    }

    /// How many entries.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are none, which an offer never has.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// The sizes added up.
    pub fn total_bytes(&self) -> u64 {
        total_bytes(&self.0)
    }

    /// The Packed File List (2.2.5.2.3) this offer answers a Format Data
    /// Request with.
    pub(crate) fn packed(&self) -> Vec<u8> {
        build_file_list(&self.0)
    }
}

/// The list the other side receives from an offer: its packed bytes read
/// back through the one parser, so a frontend can hold, in a test, a list
/// core would have delivered. An offer and the parser share one name rule
/// (`valid_parts`), so the read fails only if the builder and the parser
/// drift apart, and `every_offer_round_trips` below fails first: the empty
/// list is a fallback no valid offer reaches, not a way to hide that drift
/// (audit 2026-10-22, REF-002).
impl From<ClipboardFileOffer> for ClipboardFileList {
    fn from(offer: ClipboardFileOffer) -> Self {
        parse_file_list(&offer.packed()).unwrap_or_else(|_| ClipboardFileList(Vec::new()))
    }
}

impl fmt::Debug for ClipboardFileOffer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "ClipboardFileOffer({} entries, {} bytes)",
            self.0.len(),
            self.total_bytes()
        )
    }
}

fn total_bytes(files: &[ClipboardFile]) -> u64 {
    files
        .iter()
        .filter_map(|file| file.size)
        .fold(0u64, u64::saturating_add)
}

/// Why a server's Packed File List is not delivered. Every variant names a
/// number, never a name or a byte.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileListError {
    /// The data is not `4 + 592 × cItems` bytes.
    Length { bytes: usize },
    /// `cItems` is past [`MAX_CLIPBOARD_FILES`].
    TooMany { count: usize },
    /// The entry at `index` has a name this client refuses: no NUL within
    /// 260 units, not UTF-16, or a part that is empty, `.`, `..`, or holds a
    /// control character or `/`.
    BadName { index: usize },
}

impl fmt::Display for FileListError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FileListError::Length { bytes } => {
                write!(f, "file list of {bytes} bytes is not 4 + 592 × cItems")
            }
            FileListError::TooMany { count } => {
                write!(
                    f,
                    "file list of {count} entries is past {MAX_CLIPBOARD_FILES}"
                )
            }
            FileListError::BadName { index } => {
                write!(f, "file list entry {index} has a name this client refuses")
            }
        }
    }
}

/// A Packed File List (2.2.5.2.3) as a server sent it, read whole: every
/// descriptor's flags, attributes, time, size and name, the name validated
/// into its parts. Untrusted bytes: nothing here indexes without checking,
/// and the only allocation is the parts of names that pass.
pub(crate) fn parse_file_list(data: &[u8]) -> Result<ClipboardFileList, FileListError> {
    let Some((count, rest)) = data.split_first_chunk::<4>() else {
        return Err(FileListError::Length { bytes: data.len() });
    };
    let count = u32::from_le_bytes(*count) as usize;
    if count > MAX_CLIPBOARD_FILES {
        return Err(FileListError::TooMany { count });
    }
    if rest.len() != count * DESCRIPTOR_LEN {
        return Err(FileListError::Length { bytes: data.len() });
    }
    let mut files = Vec::with_capacity(count);
    for (index, descriptor) in rest.as_chunks::<DESCRIPTOR_LEN>().0.iter().enumerate() {
        let u32_at = |at: usize| {
            descriptor
                .get(at..at + 4)
                .and_then(|b| b.first_chunk::<4>())
                .map(|b| u32::from_le_bytes(*b))
                .unwrap_or(0)
        };
        let flags = u32_at(AT_FLAGS);
        let attributes = u32_at(AT_ATTRIBUTES);
        let write_time = descriptor
            .get(AT_WRITE_TIME..AT_WRITE_TIME + 8)
            .and_then(|b| b.first_chunk::<8>())
            .map(|b| u64::from_le_bytes(*b))
            .unwrap_or(0);
        let size = (u64::from(u32_at(AT_SIZE_HIGH)) << 32) | u64::from(u32_at(AT_SIZE_LOW));
        let name = descriptor
            .get(AT_NAME..AT_NAME + NAME_LEN)
            .and_then(parse_name)
            .ok_or(FileListError::BadName { index })?;
        let directory = flags & FD_ATTRIBUTES != 0 && attributes & FILE_ATTRIBUTE_DIRECTORY != 0;
        files.push(ClipboardFile {
            path: name,
            // A directory's size is 0, as an offer of one must be
            // (`ClipboardFileOffer::new`): one listed with more counted
            // toward the list's bytes and the page's cap, though nothing is
            // fetched for it (audit 2026-10-22).
            size: (flags & FD_FILESIZE != 0).then_some(if directory { 0 } else { size }),
            directory,
            modified: (flags & FD_WRITESTIME != 0).then_some(write_time),
        });
    }
    Ok(ClipboardFileList(files))
}

/// A descriptor's name field as its parts, or `None` for one this client
/// refuses (decision 3).
fn parse_name(field: &[u8]) -> Option<Vec<String>> {
    let units: Vec<u16> = field
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&unit| u16::from_le_bytes(unit))
        .collect();
    let end = units.iter().position(|&unit| unit == 0)?;
    let name = String::from_utf16(&units[..end]).ok()?;
    let parts: Vec<String> = name.split('\\').map(str::to_string).collect();
    valid_parts(&parts).then_some(parts)
}

/// Decision 3's rule, one copy: every part non-empty, not `.` or `..`, with
/// no control character (Unicode Cc), no `/` and no `\` (a part never holds
/// the separator it was split on), and none of UAX #9's explicit formatting
/// characters, as `strip-bidi` names them for text: an override shows
/// `invoice\u{202E}fdp.exe` as `invoiceexe.pdf` where the person decides by
/// the name (audit 2026-10-22). The implicit marks stay.
pub(crate) fn valid_parts(parts: &[String]) -> bool {
    !parts.is_empty()
        && parts.iter().all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part.chars().all(|c| {
                    !c.is_control()
                        && !ClipboardControls::StripBidi.removes(c)
                        && c != '/'
                        && c != '\\'
                })
        })
}

/// The UTF-16 units a path takes on the wire: its parts and a `\` between
/// each two.
pub(crate) fn path_units(parts: &[String]) -> usize {
    parts
        .iter()
        .map(|part| part.encode_utf16().count())
        .sum::<usize>()
        + parts.len().saturating_sub(1)
}

/// The Packed File List (2.2.5.2.3) of `files`, each a descriptor with
/// `FD_SHOWPROGRESSUI` and `FD_ATTRIBUTES` (a directory, or a normal file),
/// `FD_FILESIZE` where the size is known and `FD_WRITESTIME` where the time
/// is, and the parts joined by `\`, NUL-padded to 520 bytes. For an offer
/// `new` admitted, so every name fits.
pub(crate) fn build_file_list(files: &[ClipboardFile]) -> Vec<u8> {
    let mut body = Vec::with_capacity(4 + files.len() * DESCRIPTOR_LEN);
    body.extend_from_slice(&(u32::try_from(files.len()).unwrap_or(u32::MAX)).to_le_bytes());
    for file in files {
        let mut descriptor = [0u8; DESCRIPTOR_LEN];
        let mut flags = FD_SHOWPROGRESSUI | FD_ATTRIBUTES;
        let attributes = if file.directory {
            FILE_ATTRIBUTE_DIRECTORY
        } else {
            FILE_ATTRIBUTE_NORMAL
        };
        if file.size.is_some() {
            flags |= FD_FILESIZE;
        }
        if file.modified.is_some() {
            flags |= FD_WRITESTIME;
        }
        let size = file.size.unwrap_or(0);
        // The two halves of a u64, each within a u32 by construction.
        let high = u32::try_from(size >> 32).unwrap_or(u32::MAX);
        let low = u32::try_from(size & 0xFFFF_FFFF).unwrap_or(u32::MAX);
        descriptor[AT_FLAGS..AT_FLAGS + 4].copy_from_slice(&flags.to_le_bytes());
        descriptor[AT_ATTRIBUTES..AT_ATTRIBUTES + 4].copy_from_slice(&attributes.to_le_bytes());
        descriptor[AT_WRITE_TIME..AT_WRITE_TIME + 8]
            .copy_from_slice(&file.modified.unwrap_or(0).to_le_bytes());
        descriptor[AT_SIZE_HIGH..AT_SIZE_HIGH + 4].copy_from_slice(&high.to_le_bytes());
        descriptor[AT_SIZE_LOW..AT_SIZE_LOW + 4].copy_from_slice(&low.to_le_bytes());
        let name = file.path.join("\\");
        for (slot, unit) in descriptor[AT_NAME..AT_NAME + NAME_LEN]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .take(MAX_NAME_UNITS)
            .zip(name.encode_utf16())
        {
            slot.copy_from_slice(&unit.to_le_bytes());
        }
        body.extend_from_slice(&descriptor);
    }
    body
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// MS-RDPECLIP 4.5.4's two descriptors, built from the fields the dump
    /// annotates: `File1.txt` of 44 bytes and `File2.txt` of 10, both with
    /// flags 0x4064 (attributes, write time, size, progress UI), attribute
    /// 0x20 (archive) and write time 0x01CA55F32C305D08, every other byte 0.
    /// The dump is a Format Data Response of dataLen 0x4a4; this is its
    /// data, 1188 bytes.
    fn spec_4_5_4_data() -> Vec<u8> {
        let mut data = 2u32.to_le_bytes().to_vec();
        for (name, size) in [("File1.txt", 44u32), ("File2.txt", 10)] {
            let mut d = [0u8; DESCRIPTOR_LEN];
            d[0..4].copy_from_slice(&0x4064u32.to_le_bytes());
            d[36..40].copy_from_slice(&0x20u32.to_le_bytes());
            d[56..64].copy_from_slice(&0x01CA_55F3_2C30_5D08u64.to_le_bytes());
            d[68..72].copy_from_slice(&size.to_le_bytes());
            for (slot, unit) in d[72..]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(name.encode_utf16())
            {
                slot.copy_from_slice(&unit.to_le_bytes());
            }
            data.extend_from_slice(&d);
        }
        data
    }

    /// The bytes 4.5.4 prints at its first descriptor's start, `0x0c` to
    /// `0x5e` of the PDU, which is `0x04` to `0x56` of its data: the flags,
    /// the zeros, the attribute, the time, the size and the start of the
    /// name.
    #[test]
    fn the_specs_list_is_built_from_its_fields() {
        let data = spec_4_5_4_data();
        assert_eq!(data.len(), 4 + 2 * DESCRIPTOR_LEN);
        assert_eq!(&data[4..8], &[0x64, 0x40, 0x00, 0x00], "flags");
        assert_eq!(&data[40..44], &[0x20, 0x00, 0x00, 0x00], "fileAttributes");
        assert_eq!(
            &data[60..68],
            &[0x08, 0x5d, 0x30, 0x2c, 0xf3, 0x55, 0xca, 0x01],
            "lastWriteTime"
        );
        assert_eq!(
            &data[68..76],
            &[0, 0, 0, 0, 0x2c, 0, 0, 0],
            "size high, low"
        );
        assert_eq!(&data[76..86], b"F\0i\0l\0e\x001\0", "the name's start");
        // The second descriptor's flags at 0x25c of the PDU, 0x254 of the data,
        // and its size 10 at 0x2a0 of the PDU.
        assert_eq!(&data[0x254..0x258], &[0x64, 0x40, 0x00, 0x00]);
        assert_eq!(&data[0x298..0x29c], &[0x0a, 0, 0, 0]);
    }

    #[test]
    fn the_specs_list_is_read() {
        let list = parse_file_list(&spec_4_5_4_data()).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list.total_bytes(), 54);
        assert_eq!(
            list.files()[0],
            ClipboardFile {
                path: vec!["File1.txt".to_string()],
                size: Some(44),
                directory: false,
                modified: Some(0x01CA_55F3_2C30_5D08),
            }
        );
        assert_eq!(list.files()[1].path, vec!["File2.txt".to_string()]);
        assert_eq!(list.files()[1].size, Some(10));
        assert_eq!(
            format!("{list:?}"),
            "ClipboardFileList(2 entries, 54 bytes)"
        );
        assert_eq!(
            format!("{:?}", list.files()[0]),
            "ClipboardFile(1 parts, 44 bytes, file)"
        );
    }

    /// Built back from what was read, the list is the spec's but for the
    /// attribute: this client writes a normal file (0x80) where the dump's
    /// sender wrote archive (0x20), and nothing reads the attribute but the
    /// directory bit.
    #[test]
    fn the_specs_list_builds_back_but_for_the_attribute() {
        let data = spec_4_5_4_data();
        let list = parse_file_list(&data).unwrap();
        let mut expected = data;
        for at in [40, 40 + DESCRIPTOR_LEN] {
            expected[at..at + 4].copy_from_slice(&0x80u32.to_le_bytes());
        }
        assert_eq!(build_file_list(list.files()), expected);
    }

    #[test]
    fn a_descriptor_without_a_flag_leaves_its_field_unknown() {
        let mut data = spec_4_5_4_data();
        data.truncate(4 + DESCRIPTOR_LEN);
        data[0..4].copy_from_slice(&1u32.to_le_bytes());
        data[4..8].copy_from_slice(&0u32.to_le_bytes()); // no flags at all
        let list = parse_file_list(&data).unwrap();
        let file = &list.files()[0];
        assert_eq!(
            (file.size, file.modified, file.directory),
            (None, None, false)
        );
        assert_eq!(
            format!("{file:?}"),
            "ClipboardFile(1 parts, size unknown, file)"
        );
    }

    /// A directory's size is 0, as an offer of one must be (`new`'s rule):
    /// a server's list giving one more had it counted toward the list's
    /// bytes and the page's 256 MiB cap, though nothing is fetched for a
    /// directory (audit 2026-10-22).
    #[test]
    fn a_directory_listed_with_a_size_is_delivered_as_empty() {
        let folder = ClipboardFile {
            path: vec!["photos".to_string()],
            size: None,
            directory: true,
            modified: None,
        };
        let mut built = build_file_list(std::slice::from_ref(&folder));
        let flags = u32::from_le_bytes(built[4..8].try_into().unwrap()) | FD_FILESIZE;
        built[4..8].copy_from_slice(&flags.to_le_bytes());
        built[4 + AT_SIZE_LOW..4 + AT_SIZE_LOW + 4].copy_from_slice(&(300u32 << 20).to_le_bytes());
        let list = parse_file_list(&built).unwrap();
        assert_eq!(
            list.files(),
            &[ClipboardFile {
                size: Some(0),
                ..folder
            }]
        );
        assert_eq!(list.total_bytes(), 0);
    }

    #[test]
    fn a_directory_is_its_attribute_under_its_flag() {
        let folder = ClipboardFile {
            path: vec!["photos".to_string()],
            size: None,
            directory: true,
            modified: None,
        };
        let inside = ClipboardFile {
            path: vec!["photos".to_string(), "a.png".to_string()],
            size: Some(3),
            directory: false,
            modified: Some(7),
        };
        let built = build_file_list(&[folder.clone(), inside.clone()]);
        assert_eq!(&built[4 + 36..4 + 40], &0x10u32.to_le_bytes(), "directory");
        assert_eq!(
            &built[4..8],
            &(0x4004u32).to_le_bytes(),
            "attributes and progress, no size"
        );
        let list = parse_file_list(&built).unwrap();
        assert_eq!(list.files(), &[folder, inside]);
        // The name went out with the wire's separator.
        let name_at = 4 + DESCRIPTOR_LEN + AT_NAME;
        assert_eq!(
            &built[name_at..name_at + 24],
            b"p\0h\0o\0t\0o\0s\0\\\0a\0.\0p\0n\0g\0"
        );
    }

    #[test]
    fn a_list_of_the_wrong_length_or_count_is_refused_by_number() {
        let data = spec_4_5_4_data();
        assert_eq!(
            parse_file_list(&data[..data.len() - 1]),
            Err(FileListError::Length { bytes: 1187 })
        );
        assert_eq!(
            parse_file_list(&[]),
            Err(FileListError::Length { bytes: 0 })
        );
        assert_eq!(
            parse_file_list(&[1, 0, 0, 0]),
            Err(FileListError::Length { bytes: 4 })
        );
        let mut many = data;
        many[0..4].copy_from_slice(&1025u32.to_le_bytes());
        assert_eq!(
            parse_file_list(&many),
            Err(FileListError::TooMany { count: 1025 })
        );
        assert_eq!(
            FileListError::TooMany { count: 1025 }.to_string(),
            "file list of 1025 entries is past 1024"
        );
        // 1024 is admitted, by count; the length then decides.
        many[0..4].copy_from_slice(&1024u32.to_le_bytes());
        assert_eq!(
            parse_file_list(&many),
            Err(FileListError::Length { bytes: 1188 })
        );
        let empty = 0u32.to_le_bytes();
        assert_eq!(parse_file_list(&empty).unwrap().len(), 0);
    }

    /// Decision 3: a name that could leave the folder it is saved into, or
    /// carry a control character, refuses the whole list, by index.
    #[test]
    fn a_name_this_client_refuses_fails_the_list_by_index() {
        let with_name = |name: &str| {
            let mut data = spec_4_5_4_data();
            let at = 4 + DESCRIPTOR_LEN + AT_NAME;
            data[at..at + NAME_LEN].fill(0);
            for (slot, unit) in data[at..at + NAME_LEN]
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(name.encode_utf16())
            {
                slot.copy_from_slice(&unit.to_le_bytes());
            }
            data
        };
        for bad in [
            "..\\x.txt",
            "a\\..\\x.txt",
            "\\x.txt",
            "a\\\\b",
            ".",
            "a\\.",
            "",
            "a/b",
            "a\u{7}b",
            "a\u{85}b",
            "a\\",
            // UAX #9's explicit formatting characters: an override shows
            // `invoice\u{202E}fdp.exe` as `invoiceexe.pdf` in the popover,
            // where the person decides by the name (audit 2026-10-22).
            "invoice\u{202E}fdp.exe",
            "a\u{2066}b",
        ] {
            assert_eq!(
                parse_file_list(&with_name(bad)),
                Err(FileListError::BadName { index: 1 }),
                "{bad:?}"
            );
        }
        for good in [
            "x.txt",
            "a\\b\\c",
            "with space.txt",
            "..x",
            "x..",
            "ünïcode.txt",
            "a.b.c",
        ] {
            assert!(parse_file_list(&with_name(good)).is_ok(), "{good:?}");
        }
        // No NUL within the 260 units, or an unpaired surrogate: refused too.
        let mut data = spec_4_5_4_data();
        let at = 4 + AT_NAME;
        data[at..at + NAME_LEN].fill(b'a');
        assert_eq!(
            parse_file_list(&data),
            Err(FileListError::BadName { index: 0 })
        );
        let mut data = spec_4_5_4_data();
        data[at..at + 2].copy_from_slice(&0xD800u16.to_le_bytes());
        assert_eq!(
            parse_file_list(&data),
            Err(FileListError::BadName { index: 0 })
        );
        assert_eq!(
            FileListError::BadName { index: 0 }.to_string(),
            "file list entry 0 has a name this client refuses"
        );
    }

    fn file(path: &[&str], size: Option<u64>, directory: bool) -> ClipboardFile {
        ClipboardFile {
            path: path.iter().map(|p| p.to_string()).collect(),
            size,
            directory,
            modified: None,
        }
    }

    #[test]
    fn an_offer_is_built_only_well_formed() {
        assert!(ClipboardFileOffer::new(vec![]).is_none(), "empty");
        assert!(
            ClipboardFileOffer::new(vec![file(&["a"], Some(1), false); 1025]).is_none(),
            "too many"
        );
        assert!(ClipboardFileOffer::new(vec![file(&["a"], Some(1), false); 1024]).is_some());
        assert!(
            ClipboardFileOffer::new(vec![file(&["a"], None, false)]).is_none(),
            "a file needs a size"
        );
        assert!(
            ClipboardFileOffer::new(vec![file(&["a"], Some(1 << 32), false)]).is_none(),
            "no huge files"
        );
        assert!(
            ClipboardFileOffer::new(vec![file(&["a"], Some(u64::from(u32::MAX)), false)]).is_some()
        );
        assert!(
            ClipboardFileOffer::new(vec![file(&["d"], Some(5), true)]).is_none(),
            "a directory has no size"
        );
        assert!(ClipboardFileOffer::new(vec![file(&["d"], Some(0), true)]).is_some());
        assert!(ClipboardFileOffer::new(vec![file(&["d"], None, true)]).is_some());
        assert!(
            ClipboardFileOffer::new(vec![file(&["..", "x"], Some(1), false)]).is_none(),
            "a bad part"
        );
        assert!(ClipboardFileOffer::new(vec![file(&["a/b"], Some(1), false)]).is_none());
        assert!(
            ClipboardFileOffer::new(vec![file(&["a\\b"], Some(1), false)]).is_none(),
            "a separator in a part"
        );
        let long = "x".repeat(259);
        assert!(
            ClipboardFileOffer::new(vec![file(&[&long], Some(1), false)]).is_some(),
            "259 units fit"
        );
        let longer = "x".repeat(260);
        assert!(ClipboardFileOffer::new(vec![file(&[&longer], Some(1), false)]).is_none());
        let two = "x".repeat(129);
        assert!(
            ClipboardFileOffer::new(vec![file(&[&two, &two], Some(1), false)]).is_some(),
            "129 + 1 + 129 is 259"
        );
        let three = "x".repeat(130);
        assert!(
            ClipboardFileOffer::new(vec![file(&[&three, &two], Some(1), false)]).is_none(),
            "130 + 1 + 129 is 260"
        );
        // A NUL ends a name on the wire, so a part holding one is refused
        // before it could cut the name short.
        assert!(ClipboardFileOffer::new(vec![file(&["x\u{0}y"], Some(1), false)]).is_none());
        let offer = ClipboardFileOffer::new(vec![
            file(&["a"], Some(2), false),
            file(&["b"], Some(3), false),
        ])
        .unwrap();
        assert_eq!(
            format!("{offer:?}"),
            "ClipboardFileOffer(2 entries, 5 bytes)"
        );
        assert_eq!(offer.packed().len(), 4 + 2 * DESCRIPTOR_LEN);
        assert_eq!(
            parse_file_list(&offer.packed()).unwrap().files(),
            offer.files()
        );
    }

    /// A part this client writes, in any Unicode, which the builder carries
    /// back whole: no separator, control character, `/`, explicit bidi
    /// formatting character, or the two dots.
    fn arbitrary_part() -> impl Strategy<Value = String> {
        "[^\\\\/\\p{Cc}\u{202A}-\u{202E}\u{2066}-\u{2069}]{1,12}"
            .prop_filter("not a dot name", |p| p != "." && p != "..")
    }

    fn arbitrary_file() -> impl Strategy<Value = ClipboardFile> {
        (
            proptest::collection::vec(arbitrary_part(), 1..4),
            any::<bool>(),
            proptest::option::of(0u64..=u64::from(u32::MAX)),
            proptest::option::of(any::<u64>()),
        )
            .prop_map(|(path, directory, size, modified)| ClipboardFile {
                path,
                size: if directory {
                    size.map(|_| 0)
                } else {
                    size.or(Some(0))
                },
                directory,
                modified,
            })
    }

    proptest! {
        /// Untrusted bytes: a list from the server never panics the parser,
        /// and what comes out is bounded by what went in.
        #[test]
        fn parsing_arbitrary_bytes_never_panics_and_stays_bounded(
            data in proptest::collection::vec(any::<u8>(), 0..2048),
        ) {
            if let Ok(list) = parse_file_list(&data) {
                prop_assert_eq!(data.len(), 4 + list.len() * DESCRIPTOR_LEN);
                let parts: usize = list.files().iter().map(|f| f.path.iter().map(String::len).sum::<usize>()).sum();
                prop_assert!(parts <= 2 * data.len());
            }
        }

        /// The same over bytes shaped as descriptors, so the name walker and
        /// the flags are what is exercised.
        #[test]
        fn parsing_arbitrary_descriptors_never_panics(
            descriptors in proptest::collection::vec(proptest::collection::vec(any::<u8>(), DESCRIPTOR_LEN), 0..4),
        ) {
            let mut data = (descriptors.len() as u32).to_le_bytes().to_vec();
            for d in &descriptors { data.extend_from_slice(d); }
            let _ = parse_file_list(&data);
        }

        /// `parse(build(x)) == x` for every list an offer admits.
        #[test]
        fn every_offer_round_trips(files in proptest::collection::vec(arbitrary_file(), 1..6)) {
            let offer = ClipboardFileOffer::new(files.clone()).unwrap();
            let back = parse_file_list(&offer.packed()).unwrap();
            prop_assert_eq!(back.files(), files.as_slice());
        }
    }
}
