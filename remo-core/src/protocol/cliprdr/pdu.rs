//! The clipboard's PDUs (MS-RDPECLIP 2.2): the one builder, and the one
//! parser, of each message this client sends or reads.
//!
//! Crate-private: nothing outside core names a PDU. Every builder is pinned
//! to the bytes of MS-RDPECLIP section 4's annotated dumps
//! ([`crate::testing`]) wherever section 4 has one, because FreeRDP's server
//! is stricter than the specification and ends its cliprdr thread for the
//! session, silently, on a PDU it cannot parse
//! (`channels/cliprdr/server/cliprdr_main.c`). Section 4 has no dump of a
//! short-name Format List or of a FAIL response; those are pinned to bytes
//! written from 2.2.3.1.1.1 and 2.2.1.
//!
//! A Format Data Response's data is a [`ClipboardBytes`], never a bare
//! `Vec<u8>`, so a `{:?}` of a PDU prints the length where the text would
//! be.

use super::EncodedFormat;
use crate::error::RdpError;
use std::fmt;

/// CLIPRDR_HEADER's msgType for the Monitor Ready PDU (MS-RDPECLIP 2.2.1).
const CB_MONITOR_READY: u16 = 0x0001;
/// msgType of the Format List PDU (2.2.1).
pub(crate) const CB_FORMAT_LIST: u16 = 0x0002;
/// msgType of the Format List Response PDU (2.2.1).
const CB_FORMAT_LIST_RESPONSE: u16 = 0x0003;
/// msgType of the Format Data Request PDU (2.2.1).
pub(crate) const CB_FORMAT_DATA_REQUEST: u16 = 0x0004;
/// msgType of the Format Data Response PDU (2.2.1).
pub(crate) const CB_FORMAT_DATA_RESPONSE: u16 = 0x0005;
/// msgType of the Clipboard Capabilities PDU (2.2.1).
pub(crate) const CB_CLIP_CAPS: u16 = 0x0007;
/// msgType of the File Contents Request PDU (2.2.1, 2.2.5.3).
pub(crate) const CB_FILECONTENTS_REQUEST: u16 = 0x0008;
/// msgType of the File Contents Response PDU (2.2.1, 2.2.5.4).
pub(crate) const CB_FILECONTENTS_RESPONSE: u16 = 0x0009;

/// msgFlags of a response whose request succeeded (2.2.1).
const CB_RESPONSE_OK: u16 = 0x0001;
/// msgFlags of a response whose request failed (2.2.1).
const CB_RESPONSE_FAIL: u16 = 0x0002;
/// msgFlags of a Format List whose short names are 8-bit, not UTF-16. 2.2.1
/// attaches it to the Format List Response; 2.2.3.1 puts it on the Format
/// List, which is where it is read.
const CB_ASCII_NAMES: u16 = 0x0004;

/// capabilitySetType of the General Capability Set (2.2.2.1.1).
const CB_CAPSTYPE_GENERAL: u16 = 0x0001;
/// The General Capability Set's lengthCapability: type, length, version and
/// flags. FreeRDP's server takes no other length from a client.
const GENERAL_CAPABILITY_LEN: u16 = 12;
/// The version this client writes (2.2.2.1.1.1), "for informational purposes"
/// only; 4.1.3's client and grd both send it.
const CB_CAPS_VERSION_2: u32 = 0x0000_0002;
/// generalFlags: the Long Format Name variant of the Format List is used when
/// both ends set it (2.2.2.1.1.1).
pub(crate) const CB_USE_LONG_FORMAT_NAMES: u32 = 0x0000_0002;
/// generalFlags: files cross as streams, through the File Contents PDUs
/// (2.2.2.1.1.1). Set by a login that shares files.
pub(crate) const CB_STREAM_FILECLIP_ENABLED: u32 = 0x0000_0004;
/// generalFlags: a file list carries no source paths (2.2.2.1.1.1): names
/// relative to the copy, which is what this client reads and writes.
pub(crate) const CB_FILECLIP_NO_FILE_PATHS: u32 = 0x0000_0008;
/// dwFlags of a File Contents Request for a file's size (2.2.5.3).
const FILECONTENTS_SIZE: u32 = 0x0000_0001;
/// dwFlags of a File Contents Request for a range of a file's bytes.
const FILECONTENTS_RANGE: u32 = 0x0000_0002;

/// CF_UNICODETEXT, Win32's standard clipboard format for UTF-16 text, the
/// one text format this client reads and offers.
pub(crate) const CF_UNICODETEXT: u32 = 13;
/// CF_DIB, Win32's standard clipboard format for a device-independent
/// bitmap: a BitmapInfoHeader and the bits ([MS-WMF] 2.2.2.9 without a file
/// header). MS-RDPECLIP names it (4.1.5's list carries it) but does not
/// define it; Win32's "Standard Clipboard Formats" do. Read, and offered.
pub(crate) const CF_DIB: u32 = 8;
/// CF_DIBV5, the same with a BitmapV5Header (MS-WMF 2.2.2.5), Win32's as
/// CF_DIB is, and in 4.1.5's list. Read, and offered with the alpha a
/// CF_DIB cannot carry (docs/design/2026-10-25-clipboard-image-formats.md,
/// 1).
pub(crate) const CF_DIBV5: u32 = 17;
/// The registered name gnome-remote-desktop gives PNG bytes, each way
/// (`GRD_CFSTR_MIME_PNG` in `grd-clipboard-rdp.c`), and the name this client
/// offers its PNG under for it. A named format's id is its sender's own
/// (MS-RDPECLIP 1.3.1.2, 2.2.3.1.1.1, 2.2.3.1.2.1).
pub(crate) const PNG_MIME_NAME: &str = "image/png";
/// The registered name Windows applications give PNG bytes. It has no
/// specification: it is what they register, inferred from FreeRDP's and
/// Windows applications' behaviour reported publicly, unmeasured here.
pub(crate) const PNG_NAME: &str = "PNG";
/// The id this client lists [`PNG_MIME_NAME`] under: the one grd uses for
/// the same name (`GRD_CF_PNG`), so a dump reads the same both ways. Win32
/// registers names in 0xC000 to 0xFFFF.
pub(crate) const PNG_MIME_ID: u32 = 0xD011;
/// The id this client lists [`PNG_NAME`] under, beside [`PNG_MIME_ID`].
pub(crate) const PNG_ID: u32 = 0xD020;
/// The registered names gnome-remote-desktop gives JPEG and GIF bytes
/// (`GRD_CFSTR_MIME_JPEG`, `GRD_CFSTR_MIME_GIF` in `grd-clipboard-rdp.c`),
/// each way, and the ones Windows applications register for the same bytes,
/// inferred as [`PNG_NAME`] is and unmeasured here
/// (docs/design/2026-10-25-clipboard-image-formats.md, 2).
pub(crate) const JPEG_MIME_NAME: &str = "image/jpeg";
pub(crate) const JPEG_NAME: &str = "JFIF";
pub(crate) const GIF_MIME_NAME: &str = "image/gif";
pub(crate) const GIF_NAME: &str = "GIF";
/// The ids this client lists a pasted JPEG's or GIF's names under: grd's
/// own for the mime names (`GRD_CF_JPEG`, `GRD_CF_GIF`), so a dump reads the
/// same both ways, and two beside [`PNG_ID`] for the Windows names
/// (docs/design/2026-10-25-clipboard-image-formats.md, 3).
pub(crate) const JPEG_MIME_ID: u32 = 0xD012;
pub(crate) const GIF_MIME_ID: u32 = 0xD013;
pub(crate) const JPEG_ID: u32 = 0xD021;
pub(crate) const GIF_ID: u32 = 0xD022;
/// The registered name of a Packed File List (2.2.5.2.3, 4.5.1), each way.
pub(crate) const FILE_LIST_NAME: &str = "FileGroupDescriptorW";
/// The id this client lists [`FILE_LIST_NAME`] under: grd's own for the
/// same name (spike of 2026-10-21), so a dump reads the same both ways.
pub(crate) const FILE_LIST_ID: u32 = 0xD014;

/// The size of CLIPRDR_HEADER, which starts every clipboard PDU (2.2.1).
pub(crate) const HEADER_LEN: usize = 8;
/// A Short Format Name's name block (2.2.3.1.1.1): 32 bytes, 16 UTF-16 units.
const SHORT_NAME_LEN: usize = 32;

/// Encoded clipboard text: a Format Data Response's requestedFormatData, and
/// the offer the handler keeps to answer the server's request with.
///
/// `Debug` prints `ClipboardBytes(<n> bytes)` and nothing else, so neither a
/// PDU's derived `Debug` nor a stray `{:?}` can print the text.
///
/// Public since images: a remote image's bytes reach the frontend as these
/// ([`ClipboardImage`](super::ClipboardImage)), so the type that cannot print
/// them is the one a frontend holds.
///
/// ```
/// use remo_core::protocol::cliprdr::ClipboardBytes;
///
/// let bytes = ClipboardBytes::from(b"hunter2".to_vec());
/// assert_eq!(format!("{bytes:?}"), "ClipboardBytes(7 bytes)");
/// assert_eq!(bytes.as_slice(), b"hunter2");
/// ```
#[derive(Clone, PartialEq, Eq)]
pub struct ClipboardBytes(Vec<u8>);

impl ClipboardBytes {
    /// The bytes themselves. The one way to borrow them, so that every
    /// place that reads clipboard contents says so.
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }

    /// How many bytes: what `Debug` prints.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are none.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl From<Vec<u8>> for ClipboardBytes {
    fn from(bytes: Vec<u8>) -> Self {
        ClipboardBytes(bytes)
    }
}

impl fmt::Debug for ClipboardBytes {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ClipboardBytes({} bytes)", self.0.len())
    }
}

/// One entry of a Format List: a Clipboard Format ID and its name, `""` for
/// the unnamed standard formats (2.2.3.1.1.1, 2.2.3.1.2.1). A format's name
/// is the application's label for a kind of data, never clipboard content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Format {
    pub(crate) id: u32,
    pub(crate) name: String,
}

/// How many of a received Format List's entries are kept, with their names:
/// what the handler's log lines name. A list can hold thousands, and a line
/// is for reading.
const LOGGED_FORMATS: usize = 16;

/// A server's Format List as this client keeps it: how many entries it has,
/// whether one is CF_UNICODETEXT, and the first [`LOGGED_FORMATS`], which is
/// all the handler's rules and log lines read.
///
/// Not the entries themselves, because the list is the one PDU whose parsed
/// form outgrows its bytes: a long-name entry can be six bytes on the wire,
/// an id and a lone NUL, where a [`Format`] in a `Vec` is about 32 and the
/// vector's growth, so a list at the reassembly cap parsed whole held about
/// 13 times the cap at once (`tests/cliprdr_allocs.rs`). MS-RDPECLIP 2.2.3.1
/// sets no limit on the entries, so this is a rule about what is kept, not a
/// refusal: a list of any length is walked whole.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ReceivedList {
    /// How many entries the list has, duplicates included (grd lists `1, 1,
    /// 13, 13` for Firefox, spike A).
    pub(crate) count: usize,
    /// Whether any entry is CF_UNICODETEXT.
    pub(crate) has_unicode_text: bool,
    /// The id of the first entry named [`PNG_MIME_NAME`] or [`PNG_NAME`],
    /// compared ASCII-case-insensitively (Win32's registered names are,
    /// inferred), wherever in the list it is: a named format is requested by
    /// the id its sender chose.
    pub(crate) png: Option<u32>,
    /// Whether any entry is [`CF_DIBV5`].
    pub(crate) dibv5: bool,
    /// Whether any entry is [`CF_DIB`].
    pub(crate) dib: bool,
    /// The id of the first entry named [`JPEG_MIME_NAME`] or [`JPEG_NAME`],
    /// compared as [`png`](Self::png)'s names are.
    pub(crate) jpeg: Option<u32>,
    /// The id of the first entry named [`GIF_MIME_NAME`] or [`GIF_NAME`],
    /// compared as [`png`](Self::png)'s names are.
    pub(crate) gif: Option<u32>,
    /// The id of the first entry named [`FILE_LIST_NAME`], compared as
    /// [`png`](Self::png)'s names are: a copy of files.
    pub(crate) files: Option<u32>,
    /// Whether any entry is none of the above: not CF_UNICODETEXT, CF_DIBV5
    /// or CF_DIB, and named none of the PNG, JPEG, GIF and file list names.
    pub(crate) other: bool,
    /// The first [`LOGGED_FORMATS`] entries, in the order listed.
    pub(crate) first: Vec<Format>,
}

/// What a File Contents Request asks of one entry of a file list (2.2.5.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileRequest {
    /// Its size, as a u64 (`FILECONTENTS_SIZE`).
    Size,
    /// Up to `len` bytes from `offset` (`FILECONTENTS_RANGE`).
    Range { offset: u64, len: u32 },
}

/// A Format List entry's name as it is on the wire, read only when it is
/// kept.
#[derive(Clone, Copy)]
enum RawName<'a> {
    /// A Long Format Name (2.2.3.1.2.1): the UTF-16LE units before its NUL.
    Long(&'a [u8]),
    /// A Short Format Name's 32-byte block (2.2.3.1.1.1), 8-bit when
    /// `ascii`.
    Short {
        block: &'a [u8; SHORT_NAME_LEN],
        ascii: bool,
    },
}

impl RawName<'_> {
    /// Whether the name is `name`, an ASCII name, ignoring ASCII case:
    /// compared on the wire form, so that no name past the sixteenth entry
    /// is decoded or kept to find one.
    fn is(self, name: &str) -> bool {
        let same =
            |unit: u16, c: u8| u8::try_from(unit).is_ok_and(|unit| unit.eq_ignore_ascii_case(&c));
        let name = name.as_bytes();
        match self {
            RawName::Long(units) => {
                let units = units.as_chunks::<2>().0;
                units.len() == name.len()
                    && units
                        .iter()
                        .zip(name)
                        .all(|(unit, &c)| same(u16::from_le_bytes(*unit), c))
            }
            // 8-bit names (CB_ASCII_NAMES), up to the first NUL or the
            // block's end.
            RawName::Short { block, ascii: true } => {
                let end = block.iter().position(|&b| b == 0).unwrap_or(SHORT_NAME_LEN);
                block
                    .get(..end)
                    .is_some_and(|got| got.eq_ignore_ascii_case(name))
            }
            RawName::Short {
                block,
                ascii: false,
            } => {
                let units: &[[u8; 2]] = block.as_chunks::<2>().0;
                let end = units
                    .iter()
                    .position(|unit| *unit == [0, 0])
                    .unwrap_or(units.len());
                units.get(..end).is_some_and(|got| {
                    got.len() == name.len()
                        && got
                            .iter()
                            .zip(name)
                            .all(|(unit, &c)| same(u16::from_le_bytes(*unit), c))
                })
            }
        }
    }

    fn decode(self) -> String {
        match self {
            RawName::Long(units) => {
                let units: Vec<u16> = units
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .map(|&unit| u16::from_le_bytes(unit))
                    .collect();
                String::from_utf16_lossy(&units)
            }
            RawName::Short { block, ascii } => short_name_of(block, ascii),
        }
    }
}

/// One entry of a Format List, its name not yet read.
#[derive(Clone, Copy)]
struct Entry<'a> {
    id: u32,
    name: RawName<'a>,
}

impl Entry<'_> {
    /// The entry with its name read.
    fn format(self) -> Format {
        Format {
            id: self.id,
            name: self.name.decode(),
        }
    }
}

/// The entries of a Format List's body (2.2.3.1), in whichever of its two
/// forms the capabilities agreed on: the one reader of an entry, which the
/// parse walks once. It stops at fewer than four bytes left, which start no
/// entry, as FreeRDP does (`cliprdr_read_format_list` in
/// `cliprdr_common.c`): some clients pad a list. An entry cut short is an
/// error, and the walk ends there.
///
/// Untrusted bytes: nothing here indexes or slices without checking first,
/// and nothing is allocated but the error's text.
struct FormatEntries<'a> {
    rest: &'a [u8],
    long_names: bool,
    ascii: bool,
    index: usize,
    failed: bool,
}

fn format_entries(body: &[u8], long_names: bool, ascii: bool) -> FormatEntries<'_> {
    FormatEntries {
        rest: body,
        long_names,
        ascii,
        index: 0,
        failed: false,
    }
}

impl<'a> Iterator for FormatEntries<'a> {
    type Item = Result<Entry<'a>, RdpError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed {
            return None;
        }
        let (id, after) = self.rest.split_first_chunk::<4>()?;
        let id = u32::from_le_bytes(*id);
        let read = if self.long_names {
            long_name(after).ok_or_else(|| {
                RdpError::Protocol(format!(
                    "cliprdr Format List entry {} has no NUL-terminated name in the {} bytes \
                     left",
                    self.index,
                    after.len()
                ))
            })
        } else {
            after
                .split_first_chunk::<SHORT_NAME_LEN>()
                .map(|(block, next)| {
                    let ascii = self.ascii;
                    (RawName::Short { block, ascii }, next)
                })
                .ok_or_else(|| {
                    RdpError::Protocol(format!(
                        "cliprdr short Format List entry {} has {} of its 36 bytes",
                        self.index,
                        4 + after.len()
                    ))
                })
        };
        match read {
            Ok((name, next)) => {
                self.rest = next;
                self.index += 1;
                Some(Ok(Entry { id, name }))
            }
            Err(err) => {
                self.failed = true;
                Some(Err(err))
            }
        }
    }
}

/// A clipboard PDU, as this client builds it, or, as [`ReceivedPdu`], as it
/// reads one. The two differ in the Format List alone: `List` is the entries
/// a list is built from, or what a parse keeps of a server's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Pdu<List = Vec<Format>> {
    /// Clipboard Capabilities (2.2.2.1) with one General Capability Set
    /// (2.2.2.1.1.1), version 2.
    Capabilities { general_flags: u32 },
    /// Monitor Ready (2.2.2.2): the server is ready for the client's
    /// capabilities and first Format List.
    MonitorReady,
    /// Format List (2.2.3.1), in whichever of its two forms the capabilities
    /// agreed on: the entries of one this client builds (the empty list and
    /// a one-entry offer), or what a parse keeps of a server's.
    FormatList(List),
    /// Format List Response (2.2.3.2).
    FormatListResponse { ok: bool },
    /// Format Data Request (2.2.5.1).
    FormatDataRequest { format_id: u32 },
    /// Format Data Response (2.2.5.2): the data with CB_RESPONSE_OK, or
    /// `None`, CB_RESPONSE_FAIL with no data (3.1.5.4.3).
    FormatDataResponse(Option<ClipboardBytes>),
    /// File Contents Request (2.2.5.3): `index` is the entry (`lindex`) of
    /// the file list the request names. A `clipDataId` read is kept and
    /// never acted on: this client advertises no locking.
    FileContentsRequest {
        stream_id: u32,
        index: i32,
        request: FileRequest,
        clip_data_id: Option<u32>,
    },
    /// File Contents Response (2.2.5.4): the data with CB_RESPONSE_OK (a
    /// u64 LE size, or a range's bytes, by the request it answers), or
    /// `None`, CB_RESPONSE_FAIL with no data (3.1.5.4.7).
    FileContentsResponse {
        stream_id: u32,
        data: Option<ClipboardBytes>,
    },
    /// A type this client does not act on, which 3.1.5.1 has ignored: the
    /// Temporary Directory, Lock and Unlock PDUs, and any type not in 2.2.1.
    Other { msg_type: u16 },
}

/// A clipboard PDU as [`ReceivedPdu::parse`] reads it, its Format List
/// being a [`ReceivedList`].
///
/// A type of its own, with no `build`, because what a parse keeps of a list
/// is not the list: past [`LOGGED_FORMATS`] entries, a list built back from
/// it would be a shorter list than the count and the CF_UNICODETEXT it
/// carries say, written without a sign. Only [`Pdu`], whose list is the
/// entries themselves, can be built.
pub(crate) type ReceivedPdu = Pdu<ReceivedList>;

impl Pdu {
    /// The PDU's bytes, CLIPRDR_HEADER first. `long_names` picks the Format
    /// List's form, and is whether both ends set CB_USE_LONG_FORMAT_NAMES
    /// (2.2.3.1); no other PDU depends on it.
    pub(crate) fn build(&self, long_names: bool) -> Vec<u8> {
        match self {
            Pdu::Capabilities { general_flags } => {
                let mut body = Vec::with_capacity(16);
                body.extend_from_slice(&1u16.to_le_bytes()); // cCapabilitiesSets
                body.extend_from_slice(&0u16.to_le_bytes()); // pad1
                body.extend_from_slice(&CB_CAPSTYPE_GENERAL.to_le_bytes());
                body.extend_from_slice(&GENERAL_CAPABILITY_LEN.to_le_bytes());
                body.extend_from_slice(&CB_CAPS_VERSION_2.to_le_bytes());
                body.extend_from_slice(&general_flags.to_le_bytes());
                with_header(CB_CLIP_CAPS, 0, &body)
            }
            Pdu::MonitorReady => with_header(CB_MONITOR_READY, 0, &[]),
            Pdu::FormatList(formats) => format_list(formats, long_names),
            Pdu::FormatListResponse { ok } => with_header(CB_FORMAT_LIST_RESPONSE, flags(*ok), &[]),
            Pdu::FormatDataRequest { format_id } => {
                with_header(CB_FORMAT_DATA_REQUEST, 0, &format_id.to_le_bytes())
            }
            Pdu::FormatDataResponse(Some(data)) => {
                with_header(CB_FORMAT_DATA_RESPONSE, CB_RESPONSE_OK, data.as_slice())
            }
            Pdu::FormatDataResponse(None) => {
                with_header(CB_FORMAT_DATA_RESPONSE, CB_RESPONSE_FAIL, &[])
            }
            Pdu::FileContentsRequest {
                stream_id,
                index,
                request,
                clip_data_id,
            } => {
                let mut body = Vec::with_capacity(28);
                body.extend_from_slice(&stream_id.to_le_bytes());
                body.extend_from_slice(&index.to_le_bytes());
                // 2.2.5.3: a size request asks for 8 bytes from position 0.
                let (flags, offset, len) = match request {
                    FileRequest::Size => (FILECONTENTS_SIZE, 0u64, 8u32),
                    FileRequest::Range { offset, len } => (FILECONTENTS_RANGE, *offset, *len),
                };
                body.extend_from_slice(&flags.to_le_bytes());
                // The two halves of the position, each within a u32.
                body.extend_from_slice(
                    &u32::try_from(offset & 0xFFFF_FFFF)
                        .unwrap_or(u32::MAX)
                        .to_le_bytes(),
                );
                body.extend_from_slice(
                    &u32::try_from(offset >> 32)
                        .unwrap_or(u32::MAX)
                        .to_le_bytes(),
                );
                body.extend_from_slice(&len.to_le_bytes());
                if let Some(id) = clip_data_id {
                    body.extend_from_slice(&id.to_le_bytes());
                }
                with_header(CB_FILECONTENTS_REQUEST, 0, &body)
            }
            Pdu::FileContentsResponse { stream_id, data } => {
                let mut body = Vec::with_capacity(4 + data.as_ref().map_or(0, ClipboardBytes::len));
                body.extend_from_slice(&stream_id.to_le_bytes());
                if let Some(data) = data {
                    body.extend_from_slice(data.as_slice());
                }
                with_header(CB_FILECONTENTS_RESPONSE, flags(data.is_some()), &body)
            }
            Pdu::Other { msg_type } => with_header(*msg_type, 0, &[]),
        }
    }
}

impl ReceivedPdu {
    /// Reads one reassembled clipboard message (3.1.5.1): CLIPRDR_HEADER,
    /// then the `dataLen` bytes it announces. Bytes past `dataLen` are
    /// ignored, since Windows Server 2003 to 2012 R2 append four that it does
    /// not count (product note <1>). `long_names` picks the Format List's
    /// form, as for [`Pdu::build`].
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] for a message shorter than its header or its
    /// `dataLen`, capabilities whose sets do not fit, a Format List entry cut
    /// short, and a Format Data Request with no format id. The error's text
    /// names the type, the flags and the lengths, never a byte of the
    /// message, since a Format Data Response's bytes are clipboard text.
    /// Untrusted bytes: nothing here indexes or slices without checking
    /// first.
    pub(crate) fn parse(message: Vec<u8>, long_names: bool) -> Result<Self, RdpError> {
        let (msg_type, msg_flags, body) = split_header(&message)?;
        match msg_type {
            CB_CLIP_CAPS => parse_capabilities(body),
            CB_MONITOR_READY => Ok(Pdu::MonitorReady),
            CB_FORMAT_LIST => {
                let ascii = msg_flags & CB_ASCII_NAMES != 0;
                parse_format_list(body, long_names, ascii).map(Pdu::FormatList)
            }
            CB_FORMAT_LIST_RESPONSE => Ok(Pdu::FormatListResponse {
                ok: succeeded(msg_flags),
            }),
            CB_FORMAT_DATA_REQUEST => match body.first_chunk::<4>() {
                Some(id) => Ok(Pdu::FormatDataRequest {
                    format_id: u32::from_le_bytes(*id),
                }),
                None => Err(RdpError::Protocol(format!(
                    "cliprdr Format Data Request of dataLen {} has no requestedFormatId",
                    body.len()
                ))),
            },
            // 3.1.5.4.3: a failure carries no data, and anything a server
            // sends with one is not the text.
            CB_FORMAT_DATA_RESPONSE => {
                let len = body.len();
                Ok(Pdu::FormatDataResponse(
                    succeeded(msg_flags).then(|| ClipboardBytes(data_in_place(message, len))),
                ))
            }
            CB_FILECONTENTS_REQUEST => parse_file_contents_request(body),
            // 3.1.5.4.7: a failure carries no data; the data's meaning is the
            // request's, which the handler knows by the stream id.
            CB_FILECONTENTS_RESPONSE => {
                let Some(id) = body.first_chunk::<4>() else {
                    return Err(RdpError::Protocol(format!(
                        "cliprdr File Contents Response of dataLen {} has no streamId",
                        body.len()
                    )));
                };
                let stream_id = u32::from_le_bytes(*id);
                let len = body.len();
                Ok(Pdu::FileContentsResponse {
                    stream_id,
                    data: succeeded(msg_flags).then(|| {
                        let mut data = data_in_place(message, len);
                        data.drain(..4);
                        ClipboardBytes(data)
                    }),
                })
            }
            msg_type => Ok(Pdu::Other { msg_type }),
        }
    }
}

fn flags(ok: bool) -> u16 {
    if ok {
        CB_RESPONSE_OK
    } else {
        CB_RESPONSE_FAIL
    }
}

/// A response succeeded when it says CB_RESPONSE_OK and not also
/// CB_RESPONSE_FAIL (2.2.1); one that says neither did not.
fn succeeded(msg_flags: u16) -> bool {
    msg_flags & CB_RESPONSE_OK != 0 && msg_flags & CB_RESPONSE_FAIL == 0
}

/// CLIPRDR_HEADER's msgType (2.2.1), which a message has as soon as it has
/// two bytes, whether or not the rest of it parses: what the handler goes by
/// to settle what a refused message was, and to tell an answer from the
/// rest.
pub(crate) fn msg_type(message: &[u8]) -> Option<u16> {
    message.first_chunk::<2>().map(|t| u16::from_le_bytes(*t))
}

/// The `len` bytes after `message`'s header, in `message`'s own buffer:
/// the data is the whole of a response at the cap, and a copy of it would
/// hold the cap twice while the text is decoded from it.
fn data_in_place(mut message: Vec<u8>, len: usize) -> Vec<u8> {
    message.truncate(HEADER_LEN.saturating_add(len));
    message.drain(..HEADER_LEN.min(message.len()));
    message
}

/// CLIPRDR_HEADER's three fields, and the `dataLen` bytes after it.
fn split_header(message: &[u8]) -> Result<(u16, u16, &[u8]), RdpError> {
    let (Some(msg_type), Some((header, rest))) =
        (msg_type(message), message.split_first_chunk::<HEADER_LEN>())
    else {
        return Err(RdpError::Protocol(format!(
            "cliprdr message of {} bytes is shorter than its {HEADER_LEN}-byte header",
            message.len()
        )));
    };
    let msg_flags = u16::from_le_bytes([header[2], header[3]]);
    let data_len = u32::from_le_bytes([header[4], header[5], header[6], header[7]]);
    // 3.1.5.1 would drop the connection over a dataLen that disagrees with
    // the data; the caller drops the message instead, since the session is
    // more than its clipboard.
    let body = usize::try_from(data_len)
        .ok()
        .and_then(|len| rest.get(..len))
        .ok_or_else(|| {
            RdpError::Protocol(format!(
                "cliprdr message type {msg_type:#06x} flags {msg_flags:#06x} announces \
                 dataLen {data_len} but carries {} bytes",
                rest.len()
            ))
        })?;
    Ok((msg_type, msg_flags, body))
}

/// File Contents Request (2.2.5.3): six u32 fields and an optional seventh.
/// Its two flags are never both set; a request with neither, or both, is an
/// error naming the flags. A size request's positions and count are read as
/// sent and not checked, since the answer is the size either way.
fn parse_file_contents_request(body: &[u8]) -> Result<ReceivedPdu, RdpError> {
    let Some((fields, rest)) = body.split_first_chunk::<24>() else {
        return Err(RdpError::Protocol(format!(
            "cliprdr File Contents Request of dataLen {} is shorter than its 24 bytes",
            body.len()
        )));
    };
    let at =
        |i: usize| u32::from_le_bytes([fields[i], fields[i + 1], fields[i + 2], fields[i + 3]]);
    let stream_id = at(0);
    let index = at(4).cast_signed();
    let flags = at(8);
    let offset = (u64::from(at(16)) << 32) | u64::from(at(12));
    let len = at(20);
    let request = match flags {
        FILECONTENTS_SIZE => FileRequest::Size,
        FILECONTENTS_RANGE => FileRequest::Range { offset, len },
        _ => {
            return Err(RdpError::Protocol(format!(
                "cliprdr File Contents Request streamId {stream_id} has dwFlags {flags:#010x}, \
                 not FILECONTENTS_SIZE or FILECONTENTS_RANGE"
            )));
        }
    };
    let clip_data_id = rest.first_chunk::<4>().map(|id| u32::from_le_bytes(*id));
    Ok(Pdu::FileContentsRequest {
        stream_id,
        index,
        request,
        clip_data_id,
    })
}

/// Clipboard Capabilities (2.2.2.1): the first General Capability Set's
/// generalFlags, or none, "the default set", without one (2.2.2.1.1.1).
fn parse_capabilities(body: &[u8]) -> Result<ReceivedPdu, RdpError> {
    let Some((head, mut sets)) = body.split_first_chunk::<4>() else {
        return Err(RdpError::Protocol(format!(
            "cliprdr capabilities of dataLen {} have no cCapabilitiesSets",
            body.len()
        )));
    };
    let count = u16::from_le_bytes([head[0], head[1]]);
    let mut general_flags = None;
    for index in 0..count {
        let Some(set_header) = sets.first_chunk::<4>() else {
            return Err(RdpError::Protocol(format!(
                "cliprdr capability set {index} of {count} runs past the PDU"
            )));
        };
        let set_type = u16::from_le_bytes([set_header[0], set_header[1]]);
        let length = usize::from(u16::from_le_bytes([set_header[2], set_header[3]]));
        // lengthCapability counts the set's own four header bytes, so a
        // smaller one would leave a walker that trusted it standing still.
        if length < 4 {
            return Err(RdpError::Protocol(format!(
                "cliprdr capability set {index} has lengthCapability {length}, shorter \
                 than its own header"
            )));
        }
        let (Some(set), Some(after)) = (sets.get(..length), sets.get(length..)) else {
            return Err(RdpError::Protocol(format!(
                "cliprdr capability set {index} of lengthCapability {length} runs past \
                 the {} bytes left",
                sets.len()
            )));
        };
        if set_type == CB_CAPSTYPE_GENERAL && general_flags.is_none() {
            let Some(flags) = set.get(8..12).and_then(|f| f.first_chunk::<4>()) else {
                return Err(RdpError::Protocol(format!(
                    "cliprdr General capability set of lengthCapability {length} has no \
                     generalFlags"
                )));
            };
            general_flags = Some(u32::from_le_bytes(*flags));
        }
        sets = after;
    }
    Ok(Pdu::Capabilities {
        general_flags: general_flags.unwrap_or(0),
    })
}

/// A server's Format List (2.2.3.1), in one pass of the entry walker: every
/// entry counted and looked at for the kinds [`ReceivedList`] names, and the
/// first [`LOGGED_FORMATS`] kept with their names. An entry cut short anywhere in
/// the list makes the whole list an error, as it did when every entry was
/// kept.
fn parse_format_list(body: &[u8], long_names: bool, ascii: bool) -> Result<ReceivedList, RdpError> {
    let mut list = ReceivedList {
        count: 0,
        has_unicode_text: false,
        png: None,
        dibv5: false,
        dib: false,
        jpeg: None,
        gif: None,
        files: None,
        other: false,
        first: Vec::new(),
    };
    for entry in format_entries(body, long_names, ascii) {
        let entry = entry?;
        list.count += 1;
        list.has_unicode_text |= entry.id == CF_UNICODETEXT;
        list.dibv5 |= entry.id == CF_DIBV5;
        list.dib |= entry.id == CF_DIB;
        if list.png.is_none() && (entry.name.is(PNG_MIME_NAME) || entry.name.is(PNG_NAME)) {
            list.png = Some(entry.id);
        }
        if list.jpeg.is_none() && (entry.name.is(JPEG_MIME_NAME) || entry.name.is(JPEG_NAME)) {
            list.jpeg = Some(entry.id);
        }
        if list.gif.is_none() && (entry.name.is(GIF_MIME_NAME) || entry.name.is(GIF_NAME)) {
            list.gif = Some(entry.id);
        }
        if list.files.is_none() && entry.name.is(FILE_LIST_NAME) {
            list.files = Some(entry.id);
        }
        // Looked for only until one is found, so a long list of other
        // formats compares no name past its first.
        if !list.other {
            list.other = ![CF_UNICODETEXT, CF_DIBV5, CF_DIB].contains(&entry.id)
                && ![
                    PNG_MIME_NAME,
                    PNG_NAME,
                    JPEG_MIME_NAME,
                    JPEG_NAME,
                    GIF_MIME_NAME,
                    GIF_NAME,
                    FILE_LIST_NAME,
                ]
                .into_iter()
                .any(|name| entry.name.is(name));
        }
        if list.first.len() < LOGGED_FORMATS {
            list.first.push(entry.format());
        }
    }
    Ok(list)
}

/// The one entry of a text offer, and of a clear: [`CF_UNICODETEXT`],
/// unnamed (MS-RDPECLIP 2.2.3.1.1.1 and 2.2.3.1.2.1 for a standard format).
pub(crate) fn text_offer_formats() -> Vec<Format> {
    vec![Format {
        id: CF_UNICODETEXT,
        name: String::new(),
    }]
}

/// The entries of an image offer, in this order: for an image pasted as a
/// JPEG or GIF, its own two names first, the mime name for grd and the
/// Windows name, since its bytes are what the application that copied it
/// had (docs/design/2026-10-25-clipboard-image-formats.md, 3); then
/// [`PNG_MIME_NAME`] for grd, [`PNG_NAME`] for Windows applications,
/// [`CF_DIBV5`] unnamed, the bitmap with the alpha, and [`CF_DIB`] unnamed,
/// which every server understands (docs/design/2026-10-17-clipboard-images.md,
/// D2; the 2026-10-25 design, 1). No TIFF: no browser decodes one.
pub(crate) fn image_offer_formats(original: Option<EncodedFormat>) -> Vec<Format> {
    let named = |id: u32, name: &str| Format {
        id,
        name: name.to_string(),
    };
    let mut formats = match original {
        Some(EncodedFormat::Jpeg) => vec![
            named(JPEG_MIME_ID, JPEG_MIME_NAME),
            named(JPEG_ID, JPEG_NAME),
        ],
        Some(EncodedFormat::Gif) => {
            vec![named(GIF_MIME_ID, GIF_MIME_NAME), named(GIF_ID, GIF_NAME)]
        }
        None => Vec::new(),
    };
    formats.extend([
        named(PNG_MIME_ID, PNG_MIME_NAME),
        named(PNG_ID, PNG_NAME),
        named(CF_DIBV5, ""),
        named(CF_DIB, ""),
    ]);
    formats
}

/// The one entry of a file offer: [`FILE_LIST_NAME`] under [`FILE_LIST_ID`]
/// (docs/design/2026-10-22-files-through-the-clipboard.md, 6).
pub(crate) fn file_offer_formats() -> Vec<Format> {
    vec![Format {
        id: FILE_LIST_ID,
        name: FILE_LIST_NAME.to_string(),
    }]
}

/// A Format List's body as this client writes one (2.2.3.1).
fn format_list(formats: &[Format], long_names: bool) -> Vec<u8> {
    let mut body = Vec::new();
    for format in formats {
        body.extend_from_slice(&format.id.to_le_bytes());
        if long_names {
            // 2.2.3.1.2.1: a NUL-terminated Unicode name, a single NUL for
            // an unnamed format.
            for unit in format.name.encode_utf16().chain(std::iter::once(0)) {
                body.extend_from_slice(&unit.to_le_bytes());
            }
        } else {
            body.extend_from_slice(&short_name(&format.name));
        }
    }
    // Names go as Unicode in both forms, so CB_ASCII_NAMES is never set
    // (3.1.5.2.1).
    with_header(CB_FORMAT_LIST, 0, &body)
}

/// A Long Format Name's name (2.2.3.1.2.1): its UTF-16LE units up to its
/// NUL, and what follows the NUL. `None` when no NUL ends it.
fn long_name(data: &[u8]) -> Option<(RawName<'_>, &[u8])> {
    let end = data
        .as_chunks::<2>()
        .0
        .iter()
        .position(|unit| *unit == [0, 0])?;
    let name = data.get(..2 * end)?;
    let next = data.get(2 * end + 2..)?;
    Some((RawName::Long(name), next))
}

/// A Short Format Name's name (2.2.3.1.1.1): up to its NUL or the block's
/// end, which a name of 16 UTF-16 characters fills with no NUL (Windows does,
/// FreeRDP's `cliprdr_read_format_list`). 8-bit names are read as Latin-1.
fn short_name_of(block: &[u8; SHORT_NAME_LEN], ascii: bool) -> String {
    if ascii {
        return block
            .iter()
            .take_while(|&&b| b != 0)
            .map(|&b| char::from(b))
            .collect();
    }
    let units: Vec<u16> = block
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&unit| u16::from_le_bytes(unit))
        .take_while(|&unit| unit != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

/// CLIPRDR_HEADER (2.2.1), then `body`, whose length is dataLen.
fn with_header(msg_type: u16, msg_flags: u16, body: &[u8]) -> Vec<u8> {
    // Every body this client builds is held to MAX_CLIPRDR_MESSAGE_LEN, far
    // inside a UINT32, but an image's, held to MAX_CLIPBOARD_IMAGE_BYTES; a
    // range answer is held to the request's length by `file_range`.
    let data_len = u32::try_from(body.len()).unwrap_or(u32::MAX);
    let mut pdu = Vec::with_capacity(HEADER_LEN + body.len());
    pdu.extend_from_slice(&msg_type.to_le_bytes());
    pdu.extend_from_slice(&msg_flags.to_le_bytes());
    pdu.extend_from_slice(&data_len.to_le_bytes());
    pdu.extend_from_slice(body);
    pdu
}

/// A Short Format Name's 32-byte block (2.2.3.1.1.1): "the null-terminated
/// name", as UTF-16LE, "truncated" when it does not fit, and zeros after it.
/// The NUL is kept, so a name is 15 units at most: Windows fills all 16 with
/// no NUL (FreeRDP's `cliprdr_read_format_list`), which the parser reads,
/// but the section asks for the terminator and nothing needs the 16th unit.
/// A surrogate pair is kept whole or left out.
fn short_name(name: &str) -> [u8; SHORT_NAME_LEN] {
    const ROOM: usize = SHORT_NAME_LEN - 2;
    let mut block = [0u8; SHORT_NAME_LEN];
    let mut at = 0;
    for c in name.chars() {
        let mut units = [0u16; 2];
        let encoded = c.encode_utf16(&mut units);
        if at + encoded.len() * 2 > ROOM {
            break;
        }
        for unit in encoded.iter() {
            block[at..at + 2].copy_from_slice(&unit.to_le_bytes());
            at += 2;
        }
    }
    block
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testing::{
        GRD_CLIPRDR_CAPS, RDPECLIP_4_1_1, RDPECLIP_4_1_2, RDPECLIP_4_1_3, RDPECLIP_4_1_5,
        RDPECLIP_4_1_6, RDPECLIP_4_2_1, RDPECLIP_4_2_2, RDPECLIP_4_4_1, RDPECLIP_4_4_2,
        RDPECLIP_4_4_3_1, RDPECLIP_4_4_3_2, RDPECLIP_4_4_4_1, RDPECLIP_4_4_4_2, RDPECLIP_4_5_1,
    };
    use proptest::prelude::*;

    fn named(id: u32, name: &str) -> Format {
        Format {
            id,
            name: name.to_string(),
        }
    }

    fn unnamed(id: u32) -> Format {
        named(id, "")
    }

    /// What a parse keeps of a server list of `formats`, written out from
    /// the rule rather than by the code under test: their number, whether
    /// one is CF_UNICODETEXT, and the first sixteen.
    fn kept(formats: &[Format]) -> ReceivedList {
        let named = |names: [&'static str; 2]| {
            move |f: &&Format| names.iter().any(|n| f.name.eq_ignore_ascii_case(n))
        };
        ReceivedList {
            count: formats.len(),
            has_unicode_text: formats.iter().any(|f| f.id == 13),
            png: formats
                .iter()
                .find(named(["image/png", "PNG"]))
                .map(|f| f.id),
            dibv5: formats.iter().any(|f| f.id == 17),
            dib: formats.iter().any(|f| f.id == 8),
            jpeg: formats
                .iter()
                .find(named(["image/jpeg", "JFIF"]))
                .map(|f| f.id),
            gif: formats
                .iter()
                .find(named(["image/gif", "GIF"]))
                .map(|f| f.id),
            files: formats
                .iter()
                .find(|f| f.name.eq_ignore_ascii_case("FileGroupDescriptorW"))
                .map(|f| f.id),
            other: formats.iter().any(|f| {
                ![13, 17, 8].contains(&f.id)
                    && ![
                        "image/png",
                        "PNG",
                        "image/jpeg",
                        "JFIF",
                        "image/gif",
                        "GIF",
                        "FileGroupDescriptorW",
                    ]
                    .iter()
                    .any(|name| f.name.eq_ignore_ascii_case(name))
            }),
            first: formats.iter().take(16).cloned().collect(),
        }
    }

    fn received(formats: &[Format]) -> ReceivedPdu {
        Pdu::FormatList(kept(formats))
    }

    /// Every entry the walker reads out of a Format List message, names
    /// and all, or its error.
    fn walk(message: &[u8], long_names: bool) -> Result<Vec<Format>, RdpError> {
        let (_, flags, body) = split_header(message)?;
        format_entries(body, long_names, flags & CB_ASCII_NAMES != 0)
            .map(|entry| entry.map(Entry::format))
            .collect()
    }

    /// 4.1.5's entries: `0xC004` "Native", then 3, 8 and 17 unnamed.
    fn list_4_1_5() -> Vec<Format> {
        vec![named(0xC004, "Native"), unnamed(3), unnamed(8), unnamed(17)]
    }

    /// 4.2.1's ten entries, in the order the dump lists them.
    fn list_4_2_1() -> Vec<Format> {
        vec![
            named(0xC08A, "Rich Text Format"),
            named(0xC145, "Rich Text Format Without Objects"),
            named(0xC143, "RTF As Text"),
            unnamed(1),
            unnamed(13),
            named(0xC004, "Native"),
            named(0xC00E, "Object Descriptor"),
            unnamed(3),
            unnamed(16),
            unnamed(7),
        ]
    }

    #[test]
    fn capabilities_given_the_specs_flags_are_the_specs_bytes() {
        let caps = Pdu::Capabilities {
            general_flags: 0x0E,
        };
        assert_eq!(caps.build(true), RDPECLIP_4_1_3);
        assert_eq!(caps.build(false), RDPECLIP_4_1_1);
    }

    /// What this client sends: long names only when the server set them,
    /// and one General set of exactly 12 bytes, which FreeRDP's server
    /// requires (`cliprdr_server_receive_general_capability`).
    #[test]
    fn this_clients_capabilities_are_the_designs_bytes() {
        let long = Pdu::Capabilities {
            general_flags: CB_USE_LONG_FORMAT_NAMES,
        };
        assert_eq!(
            long.build(true),
            [
                0x07, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00,
                0x0c, 0x00, 0x02, 0x00, 0x00, 0x00, 0x02, 0x00, 0x00, 0x00,
            ]
        );
        let short = Pdu::Capabilities { general_flags: 0 };
        assert_eq!(
            short.build(false),
            [
                0x07, 0x00, 0x00, 0x00, 0x10, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x00,
                0x0c, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
            ]
        );
    }

    #[test]
    fn monitor_ready_is_the_specs_bytes() {
        assert_eq!(Pdu::MonitorReady.build(true), RDPECLIP_4_1_2);
    }

    #[test]
    fn the_long_name_lists_are_the_specs_bytes() {
        assert_eq!(Pdu::FormatList(list_4_1_5()).build(true), RDPECLIP_4_1_5);
        assert_eq!(Pdu::FormatList(list_4_2_1()).build(true), RDPECLIP_4_2_1);
        assert_eq!(
            Pdu::FormatList(vec![named(0xC079, "FileGroupDescriptorW")]).build(true),
            RDPECLIP_4_5_1
        );
    }

    /// The first Format List this client sends, in either form: a header and
    /// nothing else.
    #[test]
    fn the_empty_list_is_a_header_alone() {
        let empty = [0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(Pdu::FormatList(Vec::new()).build(true), empty);
        assert_eq!(Pdu::FormatList(Vec::new()).build(false), empty);
    }

    /// An offer is one entry, CF_UNICODETEXT unnamed: in the long form a
    /// single Unicode NUL for the name (2.2.3.1.2.1), in the short form a
    /// 32-byte block of zeros (2.2.3.1.1.1), with msgFlags 0 because the name
    /// is not ASCII 8.
    #[test]
    fn an_offer_is_one_unnamed_entry_for_unicode_text() {
        let offer = Pdu::FormatList(vec![unnamed(CF_UNICODETEXT)]);
        assert_eq!(
            offer.build(true),
            [0x02, 0x00, 0x00, 0x00, 0x06, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00, 0x00, 0x00]
        );
        let mut short = vec![
            0x02, 0x00, 0x00, 0x00, 0x24, 0x00, 0x00, 0x00, 0x0d, 0x00, 0x00, 0x00,
        ];
        short.extend_from_slice(&[0u8; 32]);
        assert_eq!(offer.build(false), short);
    }

    /// 2.2.3.1.1.1 gives the block "the null-terminated name" and has a
    /// name that does not fit truncated, so this client keeps the NUL: 15
    /// UTF-16 units at most, then zeros. Windows fills all 16 units with no
    /// NUL, which the parser reads, but nothing obliges this client to send
    /// that form. A surrogate pair is not cut in half.
    #[test]
    fn a_short_name_keeps_its_nul() {
        let built =
            Pdu::FormatList(vec![named(0xC0FF, "Rich Text Format Without Objects")]).build(false);
        assert_eq!(built.len(), 8 + 36);
        let name: Vec<u16> = built[12..42]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&b| u16::from_le_bytes(b))
            .collect();
        assert_eq!(String::from_utf16(&name).unwrap(), "Rich Text Forma");
        assert_eq!(&built[42..44], &[0, 0]);

        // Fourteen units, then an emoji whose pair would need the 15th and a
        // 16th: the pair goes whole or not at all.
        let built = Pdu::FormatList(vec![named(1, "abcdefghijklmn😀")]).build(false);
        assert_eq!(&built[12 + 28..44], &[0, 0, 0, 0]);

        // Fifteen units fit, and come back.
        let built = Pdu::FormatList(vec![named(1, "abcdefghijklmno")]).build(false);
        assert_eq!(
            Pdu::parse(built, false).unwrap(),
            received(&[named(1, "abcdefghijklmno")])
        );
    }

    /// An image pasted as a JPEG or GIF lists its own names first, grd's
    /// mime name and the Windows name, at this client's ids
    /// (docs/design/2026-10-25-clipboard-image-formats.md, 3).
    #[test]
    fn an_offer_of_a_pasted_jpeg_or_gif_lists_its_own_names_first() {
        let ids = |original| {
            image_offer_formats(original)
                .into_iter()
                .map(|f| (f.id, f.name))
                .collect::<Vec<_>>()
        };
        let tail = [
            (0xD011, "image/png".to_string()),
            (0xD020, "PNG".to_string()),
            (17, String::new()),
            (8, String::new()),
        ];
        assert_eq!(ids(None), tail);
        assert_eq!(
            ids(Some(EncodedFormat::Jpeg)),
            [
                &[
                    (0xD012, "image/jpeg".to_string()),
                    (0xD021, "JFIF".to_string())
                ][..],
                &tail[..]
            ]
            .concat()
        );
        assert_eq!(
            ids(Some(EncodedFormat::Gif)),
            [
                &[
                    (0xD013, "image/gif".to_string()),
                    (0xD022, "GIF".to_string())
                ][..],
                &tail[..]
            ]
            .concat()
        );
    }

    /// An image offer's list, as the design's table has it
    /// (docs/design/2026-10-17-clipboard-images.md, "The bytes this client
    /// sends"): `image/png` as 0xD011, `PNG` as 0xD020, then, since
    /// docs/design/2026-10-25-clipboard-image-formats.md, CF_DIBV5 and
    /// CF_DIB unnamed.
    #[test]
    fn an_image_offer_is_the_designs_bytes_in_both_forms() {
        let offer = Pdu::FormatList(image_offer_formats(None));
        let mut long = vec![0x02, 0x00, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00];
        long.extend_from_slice(&[0x11, 0xd0, 0x00, 0x00]);
        long.extend_from_slice(&[
            0x69, 0x00, 0x6d, 0x00, 0x61, 0x00, 0x67, 0x00, 0x65, 0x00, 0x2f, 0x00, 0x70, 0x00,
            0x6e, 0x00, 0x67, 0x00, 0x00, 0x00,
        ]);
        long.extend_from_slice(&[0x20, 0xd0, 0x00, 0x00]);
        long.extend_from_slice(&[0x50, 0x00, 0x4e, 0x00, 0x47, 0x00, 0x00, 0x00]);
        long.extend_from_slice(&[0x11, 0x00, 0x00, 0x00, 0x00, 0x00]);
        long.extend_from_slice(&[0x08, 0x00, 0x00, 0x00, 0x00, 0x00]);
        assert_eq!(offer.build(true), long);

        let mut short = vec![0x02, 0x00, 0x00, 0x00, 0x90, 0x00, 0x00, 0x00];
        for (id, name) in [(0xD011u32, "image/png"), (0xD020, "PNG"), (17, ""), (8, "")] {
            short.extend_from_slice(&id.to_le_bytes());
            let mut block = [0u8; 32];
            for (i, unit) in name.encode_utf16().enumerate() {
                block[2 * i..2 * i + 2].copy_from_slice(&unit.to_le_bytes());
            }
            short.extend_from_slice(&block);
        }
        assert_eq!(offer.build(false), short);

        // Read back, it lists a PNG under the first name, and a DIB.
        for long_names in [true, false] {
            let Pdu::FormatList(list) = Pdu::parse(offer.build(long_names), long_names).unwrap()
            else {
                panic!("a Format List");
            };
            assert_eq!(list.png, Some(0xD011));
            assert!(list.dib && list.dibv5 && !list.has_unicode_text);
        }
    }

    /// 4.1.5's list carries CF_DIB and CF_DIBV5 beside `Native`.
    #[test]
    fn the_specs_list_holds_both_dibs() {
        let Pdu::FormatList(list) = Pdu::parse(RDPECLIP_4_1_5.to_vec(), true).unwrap() else {
            panic!("a Format List");
        };
        assert!(list.dib && list.dibv5);
        assert_eq!(list.png, None);
    }

    /// `other` is any entry the four kinds do not name, wherever it is in
    /// the list, past the sixteenth too: CF_TEXT (1), which grd lists
    /// beside CF_UNICODETEXT for a text (spike A), a named format such as
    /// 4.1.5's `Native`, or a registered id under another name. The kinds
    /// this client reads are never `other`, by id or by name.
    #[test]
    fn other_is_an_entry_none_of_the_kinds_names_anywhere_in_the_list() {
        let read = vec![
            unnamed(13),
            unnamed(17),
            unnamed(8),
            named(0xD011, "image/png"),
            named(0xC123, "PNG"),
            named(0xC079, "FileGroupDescriptorW"),
        ];
        let filler: Vec<Format> = (0..20).map(|_| unnamed(13)).collect();
        for (case, extra, other) in [
            ("the kinds alone", None, false),
            ("CF_TEXT", Some(unnamed(1)), true),
            ("a name no kind has", Some(named(0xC0FF, "Native")), true),
            ("a near name", Some(named(0xC0FE, "image/pngx")), true),
            (
                "a kind's name in another case",
                Some(named(0xC0FD, "png")),
                false,
            ),
        ] {
            let mut formats = read.clone();
            formats.extend(filler.iter().cloned());
            formats.extend(extra);
            let built = Pdu::FormatList(formats).build(true);
            let Pdu::FormatList(list) = Pdu::parse(built, true).unwrap() else {
                panic!("a Format List");
            };
            assert_eq!(list.other, other, "{case}");
        }
        // A Short Format Name is a 32-byte block, 16 Unicode characters, and
        // a name that does not fit "MUST be truncated" (2.2.3.1.1.1), so
        // `FileGroupDescriptorW`'s 20 are not named whole in one: there it is
        // no files, and so it is other.
        let built = Pdu::FormatList(read).build(false);
        let Pdu::FormatList(list) = Pdu::parse(built, false).unwrap() else {
            panic!("a Format List");
        };
        assert_eq!((list.files, list.other), (None, true), "short names");
        let Pdu::FormatList(list) = Pdu::parse(RDPECLIP_4_1_5.to_vec(), true).unwrap() else {
            panic!("a Format List");
        };
        assert!(list.other, "4.1.5's Native");
        let Pdu::FormatList(list) = Pdu::parse(Pdu::FormatList(vec![]).build(true), true).unwrap()
        else {
            panic!("a Format List");
        };
        assert!(!list.other, "a list of no formats");
    }

    /// grd's list for a GNOME screenshot: one entry, 0xD011 named
    /// `image/png` (`grd-clipboard-rdp.c`), in both forms.
    #[test]
    fn grds_png_entry_is_found_by_name_with_its_id() {
        for long_names in [true, false] {
            let built = Pdu::FormatList(vec![named(0xD011, "image/png")]).build(long_names);
            let Pdu::FormatList(list) = Pdu::parse(built, long_names).unwrap() else {
                panic!("a Format List");
            };
            assert_eq!(list.png, Some(0xD011), "long names {long_names}");
            assert!(!list.dib && !list.dibv5);
        }
    }

    /// The name is compared ignoring ASCII case, whole, in all three name
    /// forms, and the first entry so named wins, past the sixteenth too.
    #[test]
    fn a_png_name_matches_whole_ignoring_ascii_case_anywhere_in_the_list() {
        for (name, found) in [
            ("PNG", true),
            ("Png", true),
            ("png", true),
            ("IMAGE/PNG", true),
            ("image/pngx", false),
            ("image/pn", false),
            ("PNG ", false),
            ("JPEG", false),
            ("ＰＮＧ", false),
        ] {
            for long_names in [true, false] {
                let built =
                    Pdu::FormatList(vec![unnamed(13), named(0xC123, name)]).build(long_names);
                let Pdu::FormatList(list) = Pdu::parse(built, long_names).unwrap() else {
                    panic!("a Format List");
                };
                assert_eq!(
                    list.png.is_some(),
                    found,
                    "{name:?} long names {long_names}"
                );
            }
            // CB_ASCII_NAMES: 8-bit short names.
            if name.is_ascii() {
                let mut body = 0xC123u32.to_le_bytes().to_vec();
                let mut block = [0u8; 32];
                block[..name.len()].copy_from_slice(name.as_bytes());
                body.extend_from_slice(&block);
                let m = message(CB_FORMAT_LIST, CB_ASCII_NAMES, &body);
                let Pdu::FormatList(list) = Pdu::parse(m, false).unwrap() else {
                    panic!("a Format List");
                };
                assert_eq!(list.png.is_some(), found, "{name:?} in 8 bits");
            }
        }
        // The seventeenth entry, and the first of two.
        let mut formats: Vec<Format> = (0..16u32).map(|i| named(0xC000 + i, "x")).collect();
        formats.push(named(0xC0AA, "PNG"));
        formats.push(named(0xC0BB, "image/png"));
        for long_names in [true, false] {
            let built = Pdu::FormatList(formats.clone()).build(long_names);
            let Pdu::FormatList(list) = Pdu::parse(built, long_names).unwrap() else {
                panic!("a Format List");
            };
            assert_eq!(list.png, Some(0xC0AA));
            assert_eq!(list.first.len(), 16);
        }
    }

    #[test]
    fn the_list_responses_are_the_specs_bytes() {
        assert_eq!(
            Pdu::FormatListResponse { ok: true }.build(true),
            RDPECLIP_4_1_6
        );
        assert_eq!(
            Pdu::FormatListResponse { ok: true }.build(false),
            RDPECLIP_4_2_2
        );
        assert_eq!(
            Pdu::FormatListResponse { ok: false }.build(true),
            [0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00]
        );
    }

    #[test]
    fn the_request_for_unicode_text_is_the_specs_bytes() {
        let request = Pdu::FormatDataRequest {
            format_id: CF_UNICODETEXT,
        };
        assert_eq!(request.build(true), RDPECLIP_4_4_1);
    }

    #[test]
    fn a_response_carrying_data_is_the_specs_bytes() {
        let data = ClipboardBytes::from(RDPECLIP_4_4_2[8..].to_vec());
        assert_eq!(
            Pdu::FormatDataResponse(Some(data)).build(true),
            RDPECLIP_4_4_2
        );
    }

    /// 3.1.5.4.3: a failed request is answered with CB_RESPONSE_FAIL and a
    /// zero-length requestedFormatData.
    #[test]
    fn a_failed_response_carries_no_data() {
        assert_eq!(
            Pdu::FormatDataResponse(None).build(true),
            [0x05, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00]
        );
    }

    /// MS-RDPECLIP 4.4.3.1 and 4.4.3.2: a size request and a range request
    /// for the file at index 1, stream 2, the range 64 KiB from 0; 4.4.4.1
    /// and 4.4.4.2: their answers, the size 44 and the 44 bytes.
    #[test]
    fn the_file_contents_pdus_are_the_specs_bytes() {
        let size = Pdu::FileContentsRequest {
            stream_id: 2,
            index: 1,
            request: FileRequest::Size,
            clip_data_id: None,
        };
        assert_eq!(size.build(true), RDPECLIP_4_4_3_1);
        let range = Pdu::FileContentsRequest {
            stream_id: 2,
            index: 1,
            request: FileRequest::Range {
                offset: 0,
                len: 65536,
            },
            clip_data_id: None,
        };
        assert_eq!(range.build(false), RDPECLIP_4_4_3_2);
        let the_size = Pdu::FileContentsResponse {
            stream_id: 2,
            data: Some(ClipboardBytes::from(44u64.to_le_bytes().to_vec())),
        };
        assert_eq!(the_size.build(true), RDPECLIP_4_4_4_1);
        let the_bytes = Pdu::FileContentsResponse {
            stream_id: 2,
            data: Some(ClipboardBytes::from(
                b"The quick brown fox jumps over the lazy dog.".to_vec(),
            )),
        };
        assert_eq!(the_bytes.build(true), RDPECLIP_4_4_4_2);
        // A range past 4 GiB splits its offset over the two position fields,
        // and a clipDataId goes last.
        let far = Pdu::FileContentsRequest {
            stream_id: 7,
            index: 0,
            request: FileRequest::Range {
                offset: 0x0000_0001_0000_0010,
                len: 16,
            },
            clip_data_id: Some(0x1234),
        }
        .build(true);
        assert_eq!(far.len(), 8 + 28);
        assert_eq!(
            &far[20..28],
            &[0x10, 0, 0, 0, 1, 0, 0, 0],
            "positions low, high"
        );
        assert_eq!(&far[32..36], &[0x34, 0x12, 0, 0], "clipDataId");
        let failed = Pdu::FileContentsResponse {
            stream_id: 2,
            data: None,
        }
        .build(true);
        assert_eq!(
            failed,
            [9, 0, 2, 0, 4, 0, 0, 0, 2, 0, 0, 0],
            "FAIL, the stream id alone"
        );
    }

    #[test]
    fn a_file_offer_is_one_named_entry() {
        assert_eq!(
            Pdu::FormatList(file_offer_formats()).build(true),
            {
                let mut pdu = RDPECLIP_4_5_1.to_vec();
                pdu[8..12].copy_from_slice(&FILE_LIST_ID.to_le_bytes());
                pdu
            },
            "4.5.1's list under this client's id"
        );
    }

    #[test]
    fn the_bytes_of_a_text_print_their_length_and_never_themselves() {
        let data = ClipboardBytes::from(RDPECLIP_4_4_2[8..].to_vec());
        assert_eq!(format!("{data:?}"), "ClipboardBytes(24 bytes)");
        assert_eq!(data.len(), 24);
        assert_eq!(data.as_slice(), &RDPECLIP_4_4_2[8..]);
        let pdu: Pdu = Pdu::FormatDataResponse(Some(data));
        assert_eq!(
            format!("{pdu:?}"),
            "FormatDataResponse(Some(ClipboardBytes(24 bytes)))"
        );
    }

    // ── the parsers ─────────────────────────────────────────────────────

    fn parse_both(message: &[u8]) -> ReceivedPdu {
        let long = Pdu::parse(message.to_vec(), true).unwrap();
        assert_eq!(Pdu::parse(message.to_vec(), false).unwrap(), long);
        long
    }

    fn message(msg_type: u16, msg_flags: u16, body: &[u8]) -> Vec<u8> {
        let mut m = msg_type.to_le_bytes().to_vec();
        m.extend_from_slice(&msg_flags.to_le_bytes());
        m.extend_from_slice(&(body.len() as u32).to_le_bytes());
        m.extend_from_slice(body);
        m
    }

    fn error_text(message: &[u8], long_names: bool) -> String {
        match Pdu::parse(message.to_vec(), long_names) {
            Err(RdpError::Protocol(text)) => text,
            other => panic!("expected a protocol error, got {other:?}"),
        }
    }

    /// A Format List's entries are counted as they are read, so the entry an
    /// error names is the one at fault (cargo-mutants, 2026-10-30:
    /// `index += 1` read as `index *= 1` lived, which named entry 0 for
    /// every fault).
    #[test]
    fn a_format_list_error_names_the_entry_at_fault() {
        let mut body = Vec::new();
        for id in [13u32, 1, 49_324] {
            body.extend_from_slice(&id.to_le_bytes());
            body.extend_from_slice(&[0, 0]); // an unnamed format: the NUL alone
        }
        body.extend_from_slice(&7u32.to_le_bytes());
        body.extend_from_slice(b"n\0o\0"); // a name with no NUL to end it
        assert_eq!(
            error_text(&message(CB_FORMAT_LIST, 0, &body), true),
            "cliprdr Format List entry 3 has no NUL-terminated name in the 4 bytes left"
        );
    }

    #[test]
    fn the_specs_capabilities_and_grds_are_read() {
        assert_eq!(
            parse_both(&RDPECLIP_4_1_1),
            Pdu::Capabilities {
                general_flags: 0x0E
            }
        );
        assert_eq!(
            parse_both(&GRD_CLIPRDR_CAPS),
            Pdu::Capabilities {
                general_flags: 0x3E
            }
        );
    }

    /// 2.2.2.1.1.1: without a General set, "the default set of general
    /// capabilities MUST be assumed", which has no flags.
    #[test]
    fn capabilities_without_a_general_set_have_no_flags() {
        let none = message(CB_CLIP_CAPS, 0, &[0, 0, 0, 0]);
        assert_eq!(parse_both(&none), Pdu::Capabilities { general_flags: 0 });
        // A set of another type, then the General set: the General set counts.
        let mut body = vec![2, 0, 0, 0];
        body.extend_from_slice(&[0x09, 0x00, 0x06, 0x00, 0xAA, 0xBB]);
        body.extend_from_slice(&RDPECLIP_4_1_1[12..]);
        assert_eq!(
            parse_both(&message(CB_CLIP_CAPS, 0, &body)),
            Pdu::Capabilities {
                general_flags: 0x0E
            }
        );
    }

    /// A capability set of exactly its header (lengthCapability 4) is a set
    /// to step over, not one too short (cargo-mutants, 2026-10-30: `< 4`
    /// read as `<= 4` lived): the General set after it still counts.
    #[test]
    fn a_capability_set_of_its_header_alone_is_stepped_over() {
        let mut body = vec![2, 0, 0, 0];
        body.extend_from_slice(&[0x09, 0x00, 0x04, 0x00]);
        body.extend_from_slice(&RDPECLIP_4_1_1[12..]);
        assert_eq!(
            parse_both(&message(CB_CLIP_CAPS, 0, &body)),
            Pdu::Capabilities {
                general_flags: 0x0E
            }
        );
    }

    #[test]
    fn capabilities_whose_sets_do_not_fit_are_an_error() {
        // lengthCapability 2 is shorter than the set's own header, and 0
        // would leave a walker that trusted it standing still.
        for length in [0u8, 2] {
            let tiny = message(
                CB_CLIP_CAPS,
                0,
                &[1, 0, 0, 0, 0x09, 0x00, length, 0x00, 0, 0, 0, 0],
            );
            assert!(
                Pdu::parse(tiny.clone(), true).is_err(),
                "lengthCapability {length}"
            );
        }
        // Two sets announced, one present.
        let mut body = RDPECLIP_4_1_1[8..].to_vec();
        body[0] = 2;
        assert!(Pdu::parse(message(CB_CLIP_CAPS, 0, &body), true).is_err());
        // A General set of 8 bytes has no room for its flags.
        let short = message(
            CB_CLIP_CAPS,
            0,
            &[1, 0, 0, 0, 0x01, 0x00, 0x08, 0x00, 2, 0, 0, 0],
        );
        assert!(Pdu::parse(short, true).is_err());
        // Too short for cCapabilitiesSets and pad1.
        assert!(Pdu::parse(message(CB_CLIP_CAPS, 0, &[1, 0]), true).is_err());
    }

    #[test]
    fn monitor_ready_is_read() {
        assert_eq!(parse_both(&RDPECLIP_4_1_2), Pdu::MonitorReady);
    }

    #[test]
    fn the_specs_long_name_lists_are_read() {
        assert_eq!(
            Pdu::parse(RDPECLIP_4_1_5.to_vec(), true).unwrap(),
            received(&list_4_1_5())
        );
        assert_eq!(
            Pdu::parse(RDPECLIP_4_2_1.to_vec(), true).unwrap(),
            received(&list_4_2_1())
        );
        assert_eq!(
            Pdu::parse(RDPECLIP_4_5_1.to_vec(), true).unwrap(),
            received(&[named(0xC079, "FileGroupDescriptorW")])
        );
    }

    /// grd lists `1, 1, 13, 13` for Firefox (spike A): duplicates are kept,
    /// and the handler asks for 13 once.
    #[test]
    fn duplicate_ids_are_kept() {
        let list = vec![unnamed(1), unnamed(1), unnamed(13), unnamed(13)];
        let built = Pdu::FormatList(list.clone()).build(true);
        assert_eq!(Pdu::parse(built, true).unwrap(), received(&list));
    }

    /// MS-RDPECLIP 2.2.3.1 sets no limit on a list's entries, and none is
    /// refused: a list of any length is walked whole, so CF_UNICODETEXT is
    /// found after the sixteenth entry and every entry is counted, while
    /// only the first sixteen are kept, with their names.
    #[test]
    fn a_long_list_is_walked_whole_and_its_first_16_kept() {
        let mut formats: Vec<Format> = (0..1_000u32)
            .map(|i| named(0xC000 + i, &format!("f{i}")))
            .collect();
        formats.push(unnamed(CF_UNICODETEXT));
        for long_names in [true, false] {
            let built = Pdu::FormatList(formats.clone()).build(long_names);
            let Pdu::FormatList(list) = Pdu::parse(built.clone(), long_names).unwrap() else {
                panic!("a Format List");
            };
            assert_eq!(list.count, 1_001);
            assert!(list.has_unicode_text, "13 is the last entry");
            assert_eq!(list.first, formats[..16]);
            assert_eq!(walk(&built, long_names).unwrap(), formats);
        }
    }

    /// An entry cut short is the parse error it always was, wherever in the
    /// list it is, past the sixteenth included: keeping only a part of the
    /// list does not mean reading only a part of it.
    #[test]
    fn an_entry_cut_short_anywhere_is_an_error() {
        let formats: Vec<Format> = (0..20u32).map(unnamed).collect();
        for long_names in [true, false] {
            let whole = Pdu::FormatList(formats.clone()).build(long_names);
            let mut body = whole[8..].to_vec();
            // An id and a name with no NUL, or a short block cut in half.
            body.extend_from_slice(&[13, 0, 0, 0, 0x41, 0x00]);
            assert!(
                Pdu::parse(message(CB_FORMAT_LIST, 0, &body), long_names).is_err(),
                "long names {long_names}"
            );
            let walked = walk(&message(CB_FORMAT_LIST, 0, &body), long_names);
            assert!(walked.is_err());
        }
    }

    /// Some clients pad a long-name list with bytes that start no entry;
    /// FreeRDP stops reading at fewer than four (`cliprdr_read_format_list`),
    /// and so does this parser.
    #[test]
    fn a_long_name_lists_tail_of_under_four_bytes_is_ignored() {
        for pad in 1..4 {
            let mut body = RDPECLIP_4_1_5[8..].to_vec();
            body.extend(std::iter::repeat_n(0xEE, pad));
            assert_eq!(
                Pdu::parse(message(CB_FORMAT_LIST, 0, &body), true).unwrap(),
                received(&list_4_1_5()),
                "{pad} bytes"
            );
        }
    }

    #[test]
    fn a_long_name_with_no_nul_is_an_error() {
        let body = [0x0d, 0x00, 0x00, 0x00, 0x41, 0x00, 0x42, 0x00];
        assert!(Pdu::parse(message(CB_FORMAT_LIST, 0, &body), true).is_err());
        let odd = [0x0d, 0x00, 0x00, 0x00, 0x41];
        assert!(Pdu::parse(message(CB_FORMAT_LIST, 0, &odd), true).is_err());
    }

    /// There is no short-name dump: this rests on 2.2.3.1.1.1 and two
    /// examples, a block of zeros for an unnamed format and the 16 UTF-16
    /// characters with no NUL that Windows sends (FreeRDP's
    /// `cliprdr_read_format_list`).
    #[test]
    fn short_names_are_read_in_both_encodings() {
        let offer = Pdu::FormatList(vec![unnamed(CF_UNICODETEXT)]).build(false);
        assert_eq!(Pdu::parse(offer, false).unwrap(), received(&[unnamed(13)]));

        let mut full = 0xC08Au32.to_le_bytes().to_vec();
        for unit in "Rich Text Format".encode_utf16() {
            full.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(full.len(), 36);
        assert_eq!(
            Pdu::parse(message(CB_FORMAT_LIST, 0, &full), false).unwrap(),
            received(&[named(0xC08A, "Rich Text Format")])
        );

        // CB_ASCII_NAMES (2.2.3.1): 8-bit names, up to the first NUL or the
        // block's 32 bytes.
        let mut ascii = 0xC004u32.to_le_bytes().to_vec();
        ascii.extend_from_slice(b"Native");
        ascii.extend_from_slice(&[0u8; 26]);
        let mut long_ascii = 0xC005u32.to_le_bytes().to_vec();
        long_ascii.extend_from_slice(&[b'x'; 32]);
        ascii.extend_from_slice(&long_ascii);
        assert_eq!(
            Pdu::parse(message(CB_FORMAT_LIST, CB_ASCII_NAMES, &ascii), false).unwrap(),
            received(&[named(0xC004, "Native"), named(0xC005, &"x".repeat(32))])
        );
    }

    #[test]
    fn a_short_name_list_with_a_partial_entry_is_an_error() {
        let mut body = Pdu::FormatList(vec![unnamed(13)]).build(false)[8..].to_vec();
        body.extend_from_slice(&[1, 0, 0, 0, 0x41, 0]);
        assert!(Pdu::parse(message(CB_FORMAT_LIST, 0, &body), false).is_err());
        // Under four bytes left start no entry, as in the long form.
        let mut body = Pdu::FormatList(vec![unnamed(13)]).build(false)[8..].to_vec();
        body.extend_from_slice(&[1, 0, 0]);
        assert_eq!(
            Pdu::parse(message(CB_FORMAT_LIST, 0, &body), false).unwrap(),
            received(&[unnamed(13)])
        );
    }

    #[test]
    fn list_responses_are_read() {
        assert_eq!(
            parse_both(&RDPECLIP_4_1_6),
            Pdu::FormatListResponse { ok: true }
        );
        assert_eq!(
            parse_both(&RDPECLIP_4_2_2),
            Pdu::FormatListResponse { ok: true }
        );
        let fail = [0x03, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(parse_both(&fail), Pdu::FormatListResponse { ok: false });
        // Neither flag, or both, is not a success.
        for flags in [0, CB_RESPONSE_OK | CB_RESPONSE_FAIL] {
            assert_eq!(
                parse_both(&message(CB_FORMAT_LIST_RESPONSE, flags, &[])),
                Pdu::FormatListResponse { ok: false }
            );
        }
    }

    #[test]
    fn the_request_for_unicode_text_is_read() {
        assert_eq!(
            parse_both(&RDPECLIP_4_4_1),
            Pdu::FormatDataRequest { format_id: 13 }
        );
        assert!(Pdu::parse(message(CB_FORMAT_DATA_REQUEST, 0, &[13, 0]), true).is_err());
    }

    #[test]
    fn responses_are_read_with_their_data_or_none() {
        assert_eq!(
            parse_both(&RDPECLIP_4_4_2),
            Pdu::FormatDataResponse(Some(ClipboardBytes::from(RDPECLIP_4_4_2[8..].to_vec())))
        );
        let fail = [0x05, 0x00, 0x02, 0x00, 0x00, 0x00, 0x00, 0x00];
        assert_eq!(parse_both(&fail), Pdu::FormatDataResponse(None));
        // A failure's data, if a server sends any, is not the text.
        assert_eq!(
            parse_both(&message(
                CB_FORMAT_DATA_RESPONSE,
                CB_RESPONSE_FAIL,
                &[0x41, 0]
            )),
            Pdu::FormatDataResponse(None)
        );
    }

    /// 3.1.5.1 has an unexpected PDU ignored: Lock and Unlock (0x0A, 0x0B),
    /// File Contents (0x08, 0x09), a Temporary Directory (0x06) and any type
    /// this client has never heard of.
    #[test]
    fn the_file_contents_pdus_are_read() {
        assert_eq!(
            parse_both(&RDPECLIP_4_4_3_1),
            Pdu::FileContentsRequest {
                stream_id: 2,
                index: 1,
                request: FileRequest::Size,
                clip_data_id: None,
            }
        );
        assert_eq!(
            parse_both(&RDPECLIP_4_4_3_2),
            Pdu::FileContentsRequest {
                stream_id: 2,
                index: 1,
                request: FileRequest::Range {
                    offset: 0,
                    len: 65536
                },
                clip_data_id: None,
            }
        );
        assert_eq!(
            parse_both(&RDPECLIP_4_4_4_1),
            Pdu::FileContentsResponse {
                stream_id: 2,
                data: Some(ClipboardBytes::from(44u64.to_le_bytes().to_vec())),
            }
        );
        assert_eq!(
            parse_both(&RDPECLIP_4_4_4_2),
            Pdu::FileContentsResponse {
                stream_id: 2,
                data: Some(ClipboardBytes::from(
                    b"The quick brown fox jumps over the lazy dog.".to_vec()
                )),
            }
        );
        // A clipDataId is read and kept; a negative lindex is read as sent.
        let mut with_id = RDPECLIP_4_4_3_2.to_vec();
        with_id.extend_from_slice(&0x55u32.to_le_bytes());
        with_id[4..8].copy_from_slice(&28u32.to_le_bytes());
        with_id[12..16].copy_from_slice(&(-1i32).to_le_bytes());
        assert_eq!(
            parse_both(&with_id),
            Pdu::FileContentsRequest {
                stream_id: 2,
                index: -1,
                request: FileRequest::Range {
                    offset: 0,
                    len: 65536
                },
                clip_data_id: Some(0x55),
            }
        );
        // FAIL carries no data; an OK with the id alone is empty data.
        assert_eq!(
            parse_both(&message(
                CB_FILECONTENTS_RESPONSE,
                CB_RESPONSE_FAIL,
                &[2, 0, 0, 0, 9]
            )),
            Pdu::FileContentsResponse {
                stream_id: 2,
                data: None,
            }
        );
        assert_eq!(
            parse_both(&message(
                CB_FILECONTENTS_RESPONSE,
                CB_RESPONSE_OK,
                &[2, 0, 0, 0]
            )),
            Pdu::FileContentsResponse {
                stream_id: 2,
                data: Some(ClipboardBytes::from(vec![])),
            }
        );
    }

    #[test]
    fn a_malformed_file_contents_pdu_is_an_error_naming_numbers() {
        let short = message(CB_FILECONTENTS_REQUEST, 0, &[2, 0, 0, 0, 1, 0, 0, 0]);
        assert_eq!(
            error_text(&short, true),
            "cliprdr File Contents Request of dataLen 8 is shorter than its 24 bytes"
        );
        for flags in [0u32, 3, 4, 0x8000_0000] {
            let mut both = RDPECLIP_4_4_3_1.to_vec();
            both[16..20].copy_from_slice(&flags.to_le_bytes());
            assert_eq!(
                error_text(&both, true),
                format!(
                    "cliprdr File Contents Request streamId 2 has dwFlags {flags:#010x}, not \
                     FILECONTENTS_SIZE or FILECONTENTS_RANGE"
                )
            );
        }
        let no_id = message(CB_FILECONTENTS_RESPONSE, CB_RESPONSE_OK, &[2, 0]);
        assert_eq!(
            error_text(&no_id, true),
            "cliprdr File Contents Response of dataLen 2 has no streamId"
        );
    }

    #[test]
    fn a_file_list_entry_is_found_by_name_with_its_id() {
        let list = Pdu::parse(RDPECLIP_4_5_1.to_vec(), true).unwrap();
        assert_eq!(
            list,
            Pdu::FormatList(kept(&[named(0xC079, "FileGroupDescriptorW")]))
        );
        let Pdu::FormatList(list) = list else {
            unreachable!()
        };
        assert_eq!(list.files, Some(0xC079));
        let lower =
            Pdu::FormatList(vec![unnamed(13), named(0xD014, "filegroupdescriptorw")]).build(true);
        let Pdu::FormatList(list) = Pdu::parse(lower, true).unwrap() else {
            unreachable!()
        };
        assert_eq!((list.files, list.has_unicode_text), (Some(0xD014), true));
        let Pdu::FormatList(list) = Pdu::parse(RDPECLIP_4_1_5.to_vec(), false).unwrap() else {
            unreachable!()
        };
        assert_eq!(list.files, None);
    }

    #[test]
    fn a_type_this_client_does_not_act_on_is_read_as_other() {
        for msg_type in [0x0006, 0x000A, 0x000B, 0x0000, 0x4242] {
            assert_eq!(
                parse_both(&message(msg_type, 0, &[8, 0, 0, 0])),
                Pdu::Other { msg_type }
            );
        }
    }

    /// Product note <1>: Windows Server 2003 to 2012 R2 append four bytes that
    /// dataLen does not count. dataLen decides; the rest is ignored.
    #[test]
    fn bytes_past_data_len_are_ignored() {
        let mut padded = RDPECLIP_4_4_2.to_vec();
        padded.extend_from_slice(&[0xDE, 0xAD, 0xBE, 0xEF]);
        assert_eq!(parse_both(&padded), parse_both(&RDPECLIP_4_4_2));
        let mut padded = RDPECLIP_4_1_5.to_vec();
        padded.extend_from_slice(&[0, 0, 0, 0]);
        assert_eq!(
            Pdu::parse(padded.clone(), true).unwrap(),
            received(&list_4_1_5())
        );
    }

    /// A message shorter than its header, or than its dataLen, is an error
    /// whose text names the type, flags and lengths and holds no byte of the
    /// message, since a Format Data Response's bytes are clipboard text.
    #[test]
    fn a_short_message_is_an_error_that_names_lengths_only() {
        assert_eq!(
            error_text(&[0x05, 0x00, 0x01], true),
            "cliprdr message of 3 bytes is shorter than its 8-byte header"
        );
        assert_eq!(
            error_text(&RDPECLIP_4_4_2[..30], true),
            "cliprdr message type 0x0005 flags 0x0001 announces dataLen 24 \
             but carries 22 bytes"
        );
    }

    /// A format whose name the chosen form carries back unchanged: no NUL,
    /// which ends a name in both forms, and in the short form 15 UTF-16
    /// units at most, which is what the block holds before its NUL.
    fn arbitrary_format(long_names: bool) -> impl Strategy<Value = Format> {
        let name = "[^\u{0}]{0,20}".prop_filter("fits the short block", move |n: &String| {
            long_names || n.encode_utf16().count() <= 15
        });
        let id = prop_oneof![Just(CF_UNICODETEXT), any::<u32>()];
        (id, name).prop_map(|(id, name)| Format { id, name })
    }

    fn arbitrary_pdu(long_names: bool) -> impl Strategy<Value = Pdu> {
        prop_oneof![
            any::<u32>().prop_map(|general_flags| Pdu::Capabilities { general_flags }),
            Just(Pdu::MonitorReady),
            proptest::collection::vec(arbitrary_format(long_names), 0..8).prop_map(Pdu::FormatList),
            any::<bool>().prop_map(|ok| Pdu::FormatListResponse { ok }),
            any::<u32>().prop_map(|format_id| Pdu::FormatDataRequest { format_id }),
            proptest::option::of(proptest::collection::vec(any::<u8>(), 0..64))
                .prop_map(|data| Pdu::FormatDataResponse(data.map(ClipboardBytes::from))),
            (
                any::<u32>(),
                any::<i32>(),
                prop_oneof![
                    Just(FileRequest::Size),
                    (any::<u64>(), any::<u32>())
                        .prop_map(|(offset, len)| FileRequest::Range { offset, len }),
                ],
                proptest::option::of(any::<u32>()),
            )
                .prop_map(|(stream_id, index, request, clip_data_id)| {
                    Pdu::FileContentsRequest {
                        stream_id,
                        index,
                        request,
                        clip_data_id,
                    }
                }),
            (
                any::<u32>(),
                proptest::option::of(proptest::collection::vec(any::<u8>(), 0..64)),
            )
                .prop_map(|(stream_id, data)| Pdu::FileContentsResponse {
                    stream_id,
                    data: data.map(ClipboardBytes::from),
                }),
            any::<u16>()
                .prop_filter("a type this client does not act on", |t| !matches!(
                    *t,
                    CB_MONITOR_READY
                        | CB_FORMAT_LIST
                        | CB_FORMAT_LIST_RESPONSE
                        | CB_FORMAT_DATA_REQUEST
                        | CB_FORMAT_DATA_RESPONSE
                        | CB_CLIP_CAPS
                        | CB_FILECONTENTS_REQUEST
                        | CB_FILECONTENTS_RESPONSE
                ))
                .prop_map(|msg_type| Pdu::Other { msg_type }),
        ]
    }

    /// Everything a parse hands back that grew out of the input: names and
    /// data, and a Format's id. The bound the properties hold it to.
    fn read_size(pdu: &ReceivedPdu) -> usize {
        match pdu {
            Pdu::FormatList(list) => list.first.iter().map(|f| 4 + f.name.len()).sum(),
            Pdu::FormatDataResponse(Some(data)) => data.len(),
            Pdu::FileContentsResponse {
                data: Some(data), ..
            } => data.len(),
            _ => 0,
        }
    }

    /// `pdu` as a parse of its bytes should read it: the same PDU, with a
    /// Format List as what is kept of it.
    fn as_received(pdu: Pdu) -> ReceivedPdu {
        match pdu {
            Pdu::Capabilities { general_flags } => Pdu::Capabilities { general_flags },
            Pdu::MonitorReady => Pdu::MonitorReady,
            Pdu::FormatList(formats) => received(&formats),
            Pdu::FormatListResponse { ok } => Pdu::FormatListResponse { ok },
            Pdu::FormatDataRequest { format_id } => Pdu::FormatDataRequest { format_id },
            Pdu::FormatDataResponse(data) => Pdu::FormatDataResponse(data),
            Pdu::FileContentsRequest {
                stream_id,
                index,
                request,
                clip_data_id,
            } => Pdu::FileContentsRequest {
                stream_id,
                index,
                request,
                clip_data_id,
            },
            Pdu::FileContentsResponse { stream_id, data } => {
                Pdu::FileContentsResponse { stream_id, data }
            }
            Pdu::Other { msg_type } => Pdu::Other { msg_type },
        }
    }

    /// `parse(build(x)) == x` for every PDU but a Format List, whose parse
    /// keeps a part of it: that one comes back through the walker whole, and
    /// through the parse as what is kept of it.
    fn round_trips(pdu: Pdu, long_names: bool) -> Result<(), TestCaseError> {
        let built = pdu.build(long_names);
        let parsed = Pdu::parse(built.clone(), long_names).unwrap();
        if let Pdu::FormatList(formats) = &pdu {
            prop_assert_eq!(&walk(&built, long_names).unwrap(), formats);
        }
        prop_assert_eq!(parsed, as_received(pdu));
        Ok(())
    }

    proptest! {
        /// Untrusted bytes: a clipboard PDU comes from the server, and a
        /// parse never panics and never reads more than it was given. A
        /// UTF-16 unit is at most three bytes of UTF-8 and an 8-bit name byte
        /// at most two, so what comes out is at most twice what went in; and
        /// a list keeps sixteen entries at most, whatever its count.
        #[test]
        fn parsing_arbitrary_bytes_never_panics_and_stays_bounded(
            data in proptest::collection::vec(any::<u8>(), 0..512),
            long_names in any::<bool>(),
        ) {
            if let Ok(pdu) = Pdu::parse(data.clone(), long_names) {
                prop_assert!(read_size(&pdu) <= 2 * data.len());
                if let Pdu::FormatList(list) = &pdu {
                    let smallest = if long_names { 6 } else { 36 };
                    prop_assert!(list.count * smallest <= data.len());
                    prop_assert!(list.first.len() <= LOGGED_FORMATS.min(list.count));
                }
            }
        }

        /// The same over bytes that start with a real header, so the
        /// type-specific walkers get exercised rather than the header check.
        #[test]
        fn parsing_arbitrary_bodies_never_panics_and_stays_bounded(
            msg_type in 0u16..12,
            msg_flags in 0u16..8,
            body in proptest::collection::vec(any::<u8>(), 0..512),
            long_names in any::<bool>(),
        ) {
            let m = message(msg_type, msg_flags, &body);
            if let Ok(pdu) = Pdu::parse(m.clone(), long_names) {
                prop_assert!(read_size(&pdu) <= 2 * m.len());
                if let Pdu::FormatList(list) = &pdu {
                    prop_assert!(list.first.len() <= LOGGED_FORMATS.min(list.count));
                }
            }
        }

        #[test]
        fn every_long_name_pdu_round_trips(pdu in arbitrary_pdu(true)) {
            round_trips(pdu, true)?;
        }

        #[test]
        fn every_short_name_pdu_round_trips(pdu in arbitrary_pdu(false)) {
            round_trips(pdu, false)?;
        }

        /// Lists past the sixteen a parse keeps, in both forms.
        #[test]
        fn every_list_walks_back_whole_and_parses_to_what_is_kept(
            (long_names, formats) in any::<bool>().prop_flat_map(|long_names| (
                Just(long_names),
                proptest::collection::vec(arbitrary_format(long_names), 0..40),
            )),
        ) {
            round_trips(Pdu::FormatList(formats), long_names)?;
        }
    }
}
