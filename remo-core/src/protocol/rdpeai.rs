//! A microphone of this computer's in the session: MS-RDPEAI, the Audio Input
//! Redirection Virtual Channel Extension
//! (`docs/design/2026-12-03-camera-microphone-and-usb.md`).
//!
//! The server opens [`CHANNEL`] only for a client whose Client Info PDU sets
//! `INFO_AUDIOCAPTURE` (MS-RDPBCGR 2.2.1.11.1.1). [`AudioInput`] is sans-I/O:
//! `drdynvc` routes the channel's data here and wraps what it answers in DVC
//! PDUs.
//!
//! The server speaks first (3.1.5.1), and the handler answers it alone: the
//! server's Version with its own, the server's Sound Formats with an Incoming
//! Data PDU and the formats of the server's list this client makes (16-bit
//! PCM, one or two channels, 8000 to 48000 samples a second), and the
//! server's Open, which names one of those by its index, with a Format
//! Change naming it and an Open Reply (3.2.5.1.7, 3.2.5.1.8). The frontend
//! hears the format and the frames a packet ([`MicEvent::Open`]) and from
//! then on hands the handler a packet at a time ([`AudioInput::data`]).
//!
//! gnome-remote-desktop 51.0 opens the channel only while an application in
//! the session records (its PipeWire source streaming), and closes it when
//! the recording stops, so there a channel's run is one recording; it gives
//! up on a client whose Open Reply has not come 10 s after the channel
//! opened (`grd-rdp-dvc-audio-input.c`, `PROTOCOL_TIMEOUT_MS`). A Windows
//! server waits 5 s for each answer (MS-RDPEAI product notes <2> to <4>).
//!
//! What a microphone carries is the person's (CLAUDE.md, Devices from this
//! computer): a packet's bytes are never logged, and [`MicOutput`]'s `Debug`
//! prints lengths.

use crate::core::lines::{log_per_message, PerMessage, LINES_A_KIND};
use crate::protocol::rdpsnd::WaveFormat;

/// The channel's name (MS-RDPEAI 2.1).
pub const CHANNEL: &str = "AUDIO_INPUT";

// The SNDIN_PDU header's MessageId (2.2.1).
const MSG_SNDIN_VERSION: u8 = 0x01;
const MSG_SNDIN_FORMATS: u8 = 0x02;
const MSG_SNDIN_OPEN: u8 = 0x03;
const MSG_SNDIN_OPEN_REPLY: u8 = 0x04;
const MSG_SNDIN_DATA_INCOMING: u8 = 0x05;
const MSG_SNDIN_DATA: u8 = 0x06;
const MSG_SNDIN_FORMATCHANGE: u8 = 0x07;

/// The version this client says in its Version PDU (2.2.2.1). Version 2
/// differs from 1 only in that a server may then send a Format Change for an
/// AAC format the network calls for (3.3.5.3.1). This client agrees to no
/// AAC format, and confirms every Format Change of its list whatever the
/// version ("The format change operation MUST always succeed", 3.2.5.3.2),
/// so it is a version 2 client.
const CLIENT_VERSION: u32 = 2;

/// WAVE_FORMAT_PCM (RFC 2361), which every implementation "MUST, at a
/// minimum, support" (2.2.2.2), and the one format this client makes.
const WAVE_FORMAT_PCM: u16 = 0x0001;

/// WAVE_FORMAT_EXTENSIBLE: an Open's capture format so tagged "MUST" have a
/// `cbSize` of 22, its ExtraFormatData a WAVEFORMAT_EXTENSIBLE (2.2.2.3,
/// 2.2.2.3.1).
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const EXTENSIBLE_LEN: usize = 22;

/// S_OK (MS-ERREF 2.1.1): the Open Reply's Result for an Open this client
/// takes. This client takes every Open it can serve: before the person
/// shares the microphone the frontend sends silence of the open format, so
/// an application recording in the session gets a quiet microphone rather
/// than one that fails (the design's section 4).
const S_OK: u32 = 0x0000_0000;

/// E_INVALIDARG (MS-ERREF 2.1.1, "One or more arguments are invalid"): the
/// Open Reply's Result for an Open naming no format of the agreed list, or
/// more frames a packet than this client buffers. The client "MUST inform
/// the server of the result" of an Open (3.2.5.1.8), and a failing one puts
/// both sides back where the formats are exchanged, where the server "MAY
/// send an additional Open PDU" (3.3.5.1.8), where silence would leave it to
/// its time-out.
const E_INVALIDARG: u32 = 0x8007_0057;

/// The rates this client makes: the page resamples what the browser
/// captures to the open format's rate, and these are the rates a browser's
/// audio runs at or under.
const MIN_SAMPLES_PER_SEC: u32 = 8_000;
const MAX_SAMPLES_PER_SEC: u32 = 48_000;

/// The most formats this client's Sound Formats PDU lists. The server picks
/// one by its index, so a short list costs nothing, and a server's list is
/// its own to size (as `rdpsnd`'s `MAX_CLIENT_FORMATS`).
const MAX_FORMATS: usize = 32;

/// The most frames a packet an Open may ask for: a second of the highest
/// rate this client makes. The page buffers a packet before it sends it,
/// and `FramesPerPacket` is a UINT32 the server chooses (2.2.2.3), so four
/// billion frames would be a packet of 16 GB the page buffers for a day.
/// gnome-remote-desktop asks for 441 (a hundredth of a second at 44100 Hz),
/// the specification's example for 2205 (4.1.6).
const MAX_FRAMES_PER_PACKET: u32 = 48_000;

/// An audio format as the Sound Formats PDU lists it (MS-RDPEAI 2.2.2.2, the
/// `AUDIO_FORMAT` of MS-RDPEA 2.2.2.1.1), without its extra data.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MicFormat {
    /// `wFormatTag`: 0x0001 for PCM.
    pub tag: u16,
    /// Interleaved channels.
    pub channels: u16,
    /// Samples a second a channel.
    pub samples_per_sec: u32,
    /// Bytes a second.
    pub avg_bytes_per_sec: u32,
    /// Bytes a frame of every channel.
    pub block_align: u16,
    /// Bits a sample.
    pub bits_per_sample: u16,
}

impl MicFormat {
    /// The frontend's view of a format of the server's list.
    fn of(format: &WaveFormat) -> Self {
        Self {
            tag: format.tag,
            channels: format.channels,
            samples_per_sec: format.samples_per_sec,
            avg_bytes_per_sec: format.avg_bytes_per_sec,
            block_align: format.block_align,
            bits_per_sample: format.bits_per_sample,
        }
    }

    /// The AUDIO_FORMAT again, for the client's Sound Formats PDU. A format
    /// this client makes has no extra data ([`makes`]), so it is the
    /// server's own bytes: the client's list "MUST be a subset of the list
    /// sent by the server" (3.2.5.1.5), and gnome-remote-desktop finds its
    /// formats in it field for field, `cbSize` included.
    fn wave(&self) -> WaveFormat {
        WaveFormat {
            tag: self.tag,
            channels: self.channels,
            samples_per_sec: self.samples_per_sec,
            avg_bytes_per_sec: self.avg_bytes_per_sec,
            block_align: self.block_align,
            bits_per_sample: self.bits_per_sample,
            extra_data: Vec::new(),
        }
    }
}

/// Whether this client makes `format`: 16-bit PCM in one or two channels at
/// 8000 to 48000 samples a second, a frame of every channel's sample
/// (`nBlockAlign`, by which a packet is whole frames), and no extra data.
fn makes(format: &WaveFormat) -> bool {
    format.tag == WAVE_FORMAT_PCM
        && format.bits_per_sample == 16
        && (format.channels == 1 || format.channels == 2)
        && (MIN_SAMPLES_PER_SEC..=MAX_SAMPLES_PER_SEC).contains(&format.samples_per_sec)
        && format.block_align == format.channels * 2
        && format.extra_data.is_empty()
}

/// What the microphone protocol tells the frontend.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MicEvent {
    /// Versions and formats are agreed: a microphone can be shared.
    Ready,
    /// The server asks for sound in this format, `frames_per_packet` frames
    /// a packet (Open PDU): send packets with [`AudioInput::data`].
    Open {
        /// The format packets are in.
        format: MicFormat,
        /// Frames a packet: "The product of nChannels, 2, and
        /// FramesPerPacket is the size of audio data that the client MUST
        /// put in a Data PDU" (2.2.2.3). The server's to choose, at most
        /// 48000 (a larger one is refused); 2.2.2.3 sets no floor, so 0
        /// names no size.
        frames_per_packet: u32,
    },
    /// The server asks for a format of the agreed list, maybe the one it
    /// had, and the handler has confirmed it: packets are in it from now,
    /// the Open's frames a packet each.
    FormatChanged {
        /// The format packets are in from now.
        format: MicFormat,
    },
    /// The channel closed: send nothing more.
    Closed,
}

/// What one call into the handler produced.
#[derive(Default)]
pub struct MicOutput {
    /// Payloads to send, each on the dynamic channel it names, not yet
    /// wrapped in DVC PDUs.
    pub sends: Vec<(u32, Vec<u8>)>,
    /// Channels the client closes (MS-RDPEDYC 2.2.4).
    pub closes: Vec<u32>,
    /// What the frontend hears.
    pub events: Vec<MicEvent>,
}

impl std::fmt::Debug for MicOutput {
    /// Lengths alone: a packet is the person's microphone.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let sends: Vec<(u32, usize)> = self.sends.iter().map(|(c, p)| (*c, p.len())).collect();
        f.debug_struct("MicOutput")
            .field("sends", &sends)
            .field("closes", &self.closes)
            .field("events", &self.events)
            .finish()
    }
}

// ── The PDUs ───────────────────────────────────────────────────────────────

/// The PDUs a server sends (2.2), read.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
enum ServerPdu {
    /// Version PDU (2.2.2.1): the server's version.
    Version(u32),
    /// Sound Formats PDU (2.2.2.2).
    Formats(SoundFormats),
    /// Open PDU (2.2.2.3).
    Open(Open),
    /// Format Change PDU (2.2.4.1): `NewFormat`.
    FormatChange(u32),
}

impl ServerPdu {
    /// The PDU's name, for a line.
    fn name(&self) -> &'static str {
        match self {
            Self::Version(_) => "a Version PDU",
            Self::Formats(_) => "a Sound Formats PDU",
            Self::Open(_) => "an Open PDU",
            Self::FormatChange(_) => "a Format Change PDU",
        }
    }
}

/// A Sound Formats PDU's fields (2.2.2.2).
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
struct SoundFormats {
    /// `SoundFormats`, `NumFormats` of them.
    formats: Vec<WaveFormat>,
    /// `cbSizeFormatsPacket`: "arbitrary" from a server, which the client
    /// "MUST" ignore; from a client the PDU's size less its ExtraData.
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "the handler ignores a server's, as 2.2.2.2 says; the tests read the \
                      client's, which the reader of both directions gives them"
        )
    )]
    size_field: u32,
    /// How many bytes of ExtraData follow the formats, which are
    /// "arbitrary and MUST be ignored by the recipient".
    #[cfg_attr(
        not(test),
        expect(
            dead_code,
            reason = "ignored by the handler, as 2.2.2.2 says; the tests read it"
        )
    )]
    extra_len: usize,
}

/// An Open PDU's fields (2.2.2.3).
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
struct Open {
    /// `FramesPerPacket`.
    frames_per_packet: u32,
    /// `initialFormat`: an index into the agreed list.
    initial_format: u32,
    /// `wFormatTag` to `ExtraFormatData`: the format the server would have
    /// the device capture in, which "SHOULD" be used (3.2.5.1.6). The page
    /// captures what the browser gives and converts it to the agreed format,
    /// so this is read for its shape and a line, and not used.
    capture: WaveFormat,
}

/// WAVEFORMAT_EXTENSIBLE (2.2.2.3.1): what an Open's WAVE_FORMAT_EXTENSIBLE
/// capture format carries as its ExtraFormatData.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
struct Extensible {
    /// `wValidBitsPerSample`, or `wSamplesPerBlock` for a compressed format.
    valid_bits: u16,
    /// `dwChannelMask`: the speaker positions recorded.
    channel_mask: u32,
    /// `SubFormat`, a GUID as the wire has it, which "MUST be set to
    /// KSDATAFORMAT_SUBTYPE_PCM".
    sub_format: [u8; 16],
}

impl Extensible {
    /// The structure at the front of `extra`.
    fn read(extra: &[u8]) -> Option<Self> {
        let mut r = Reader(extra);
        Some(Self {
            valid_bits: r.u16()?,
            channel_mask: r.u32()?,
            sub_format: r.take(16)?.try_into().ok()?,
        })
    }
}

/// Why a message was not read as one of the server's PDUs: each is a
/// message 3.1.5 has the client ignore.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unread {
    /// No MessageId at all.
    Empty,
    /// A MessageId 2.2.1 does not define: "unrecognized".
    Unknown(u8),
    /// An Open Reply, Incoming Data or Data PDU, which only a client sends.
    ClientsOwn(u8),
    /// A PDU that ends inside its fields or breaks a rule of 2.2:
    /// "malformed". The words say which.
    Malformed(&'static str),
}

impl std::fmt::Display for Unread {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Empty => f.write_str("an empty message"),
            Self::Unknown(id) => {
                write!(
                    f,
                    "a message of type 0x{id:02x}, which MS-RDPEAI does not define"
                )
            }
            Self::ClientsOwn(id) => {
                let name = match *id {
                    MSG_SNDIN_OPEN_REPLY => "Open Reply",
                    MSG_SNDIN_DATA_INCOMING => "Incoming Data",
                    _ => "Data",
                };
                write!(f, "a client's {name} PDU from the server")
            }
            Self::Malformed(why) => f.write_str(why),
        }
    }
}

/// The bytes of a PDU, read from the front.
struct Reader<'a>(&'a [u8]);

impl<'a> Reader<'a> {
    fn take(&mut self, n: usize) -> Option<&'a [u8]> {
        let (head, rest) = self.0.split_at_checked(n)?;
        self.0 = rest;
        Some(head)
    }

    fn u16(&mut self) -> Option<u16> {
        self.take(2)?.try_into().ok().map(u16::from_le_bytes)
    }

    fn u32(&mut self) -> Option<u32> {
        self.take(4)?.try_into().ok().map(u32::from_le_bytes)
    }

    /// An AUDIO_FORMAT, through `rdpsnd`'s one reader of it.
    fn format(&mut self) -> Option<WaveFormat> {
        let (format, end) = WaveFormat::unpack(self.0, 0)?;
        self.take(end)?;
        Some(format)
    }

    fn rest(&self) -> &'a [u8] {
        self.0
    }
}

/// One message of the channel as a PDU of the server's (2.2), its fields
/// whole and 2.2's rules for them kept. Bytes after a PDU's last field are
/// no field of 2.2's and are left, but for the Sound Formats PDU's, which
/// are its ExtraData.
fn read(message: &[u8]) -> Result<ServerPdu, Unread> {
    let (&id, body) = message.split_first().ok_or(Unread::Empty)?;
    let mut r = Reader(body);
    match id {
        MSG_SNDIN_VERSION => r
            .u32()
            .map(ServerPdu::Version)
            .ok_or(Unread::Malformed("a Version PDU shorter than its 5 bytes")),
        MSG_SNDIN_FORMATS => read_formats(&mut r).map(ServerPdu::Formats),
        MSG_SNDIN_OPEN => read_open(&mut r).map(ServerPdu::Open),
        MSG_SNDIN_FORMATCHANGE => r
            .u32()
            .map(ServerPdu::FormatChange)
            .ok_or(Unread::Malformed(
                "a Format Change PDU shorter than its 5 bytes",
            )),
        MSG_SNDIN_OPEN_REPLY | MSG_SNDIN_DATA_INCOMING | MSG_SNDIN_DATA => {
            Err(Unread::ClientsOwn(id))
        }
        _ => Err(Unread::Unknown(id)),
    }
}

/// A Sound Formats PDU's body (2.2.2.2).
fn read_formats(r: &mut Reader<'_>) -> Result<SoundFormats, Unread> {
    let short = Unread::Malformed("a Sound Formats PDU that ends inside its formats");
    let count = r.u32().ok_or(short)?;
    let size_field = r.u32().ok_or(short)?;
    // NumFormats is the sender's word, but each format takes 18 bytes or
    // more, so the list grows only as far as the message has bytes.
    let mut formats = Vec::new();
    for _ in 0..count {
        formats.push(r.format().ok_or(short)?);
    }
    Ok(SoundFormats {
        formats,
        size_field,
        extra_len: r.rest().len(),
    })
}

/// An Open PDU's body (2.2.2.3).
fn read_open(r: &mut Reader<'_>) -> Result<Open, Unread> {
    let short = Unread::Malformed("an Open PDU that ends inside its fields");
    let frames_per_packet = r.u32().ok_or(short)?;
    let initial_format = r.u32().ok_or(short)?;
    let capture = r.format().ok_or(short)?;
    if capture.tag == WAVE_FORMAT_EXTENSIBLE && capture.extra_data.len() != EXTENSIBLE_LEN {
        return Err(Unread::Malformed(
            "an Open PDU whose WAVE_FORMAT_EXTENSIBLE capture format is not 22 bytes of \
             WAVEFORMAT_EXTENSIBLE",
        ));
    }
    Ok(Open {
        frames_per_packet,
        initial_format,
        capture,
    })
}

/// A Version PDU (2.2.2.1).
fn version_pdu(version: u32) -> Vec<u8> {
    let mut out = vec![MSG_SNDIN_VERSION];
    out.extend_from_slice(&version.to_le_bytes());
    out
}

/// An Incoming Data PDU (2.2.3.1): the header alone.
fn incoming_data_pdu() -> Vec<u8> {
    vec![MSG_SNDIN_DATA_INCOMING]
}

/// A Sound Formats PDU (2.2.2.2) listing `formats`, as a client sends it:
/// with no ExtraData, so `cbSizeFormatsPacket`, "the size, in bytes, of the
/// entire PDU minus the size, in bytes, of the ExtraData field", is the whole
/// PDU's size.
fn formats_pdu(formats: &[WaveFormat]) -> Vec<u8> {
    let mut out = vec![MSG_SNDIN_FORMATS];
    // The client's list is at most `MAX_FORMATS` long, and the formats came
    // in a message of the server's, so neither number nears a UINT32's top.
    out.extend_from_slice(
        &u32::try_from(formats.len())
            .unwrap_or(u32::MAX)
            .to_le_bytes(),
    );
    out.extend_from_slice(&[0; 4]);
    for format in formats {
        out.extend_from_slice(&format.pack());
    }
    let size = u32::try_from(out.len()).unwrap_or(u32::MAX).to_le_bytes();
    if let Some(field) = out.get_mut(5..9) {
        field.copy_from_slice(&size);
    }
    out
}

/// A Format Change PDU (2.2.4.1).
fn format_change_pdu(index: u32) -> Vec<u8> {
    let mut out = vec![MSG_SNDIN_FORMATCHANGE];
    out.extend_from_slice(&index.to_le_bytes());
    out
}

/// An Open Reply PDU (2.2.2.4): an HRESULT.
fn open_reply_pdu(result: u32) -> Vec<u8> {
    let mut out = vec![MSG_SNDIN_OPEN_REPLY];
    out.extend_from_slice(&result.to_le_bytes());
    out
}

/// A Data PDU (2.2.3.2): the header, then the packet.
fn data_pdu(packet: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(1 + packet.len());
    out.push(MSG_SNDIN_DATA);
    out.extend_from_slice(packet);
    out
}

// ── The handler ────────────────────────────────────────────────────────────

/// Where the channel's sequence stands (3.1.5, its Figure 4).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Stage {
    /// The server's Version awaited: it "MUST be the first PDU received by
    /// the client" (3.2.5.1.1).
    #[default]
    Version,
    /// Versions exchanged, the server's Sound Formats awaited.
    Formats,
    /// Sound Formats exchanged: an Open may come, again after a failing
    /// Open Reply.
    Exchanged,
    /// Open: packets go in the format at `index` of the agreed list.
    Opened {
        /// The current audio format (3.1.1), an index into the list.
        index: usize,
        /// The Open's `FramesPerPacket`.
        frames_per_packet: u32,
    },
}

impl Stage {
    /// Where the sequence stands, for a line about a PDU out of it.
    fn words(self) -> &'static str {
        match self {
            Self::Version => "before the server's version",
            Self::Formats => "after the versions, before the server's formats",
            Self::Exchanged => "once the formats are exchanged, before an open",
            Self::Opened { .. } => "while open",
        }
    }
}

/// The audio input channel (MS-RDPEAI 3.2, the client's side).
#[derive(Default)]
pub struct AudioInput {
    /// The channel the server opened, while it is open.
    channel: Option<u32>,
    /// Where its sequence stands.
    stage: Stage,
    /// The version in force, once the Version PDUs have crossed.
    version: Option<u32>,
    /// The audio format list (3.1.1): the formats of the client's Sound
    /// Formats PDU, which an Open's `initialFormat` and a Format Change's
    /// `NewFormat` index.
    formats: Vec<MicFormat>,
    /// Warnings written of the channel's messages, ignored or refused, for
    /// their bound.
    warned: u32,
    /// Packets dropped since the current format began, not whole frames of
    /// it, for the bound on their lines.
    misfits: u32,
}

impl AudioInput {
    /// A handler with no channel open.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a channel the server opens by this name is the handler's.
    pub fn wants(&self, name: &str) -> bool {
        name == CHANNEL
    }

    /// The server opened the channel on `channel`. The server speaks first
    /// (3.1.5.1), so nothing is sent. A server that opens it again without
    /// closing the one open has lost that one: the client closes it
    /// (MS-RDPEDYC 3.2.5.2), the frontend hears it closed, and the new one
    /// starts from its Version.
    pub fn opened(&mut self, channel: u32) -> MicOutput {
        let mut out = MicOutput::default();
        if let Some(old) = self.channel {
            if old == channel {
                log::warn!("[rdpeai] the server opened channel {channel} again, starting over");
            } else {
                log::warn!(
                    "[rdpeai] the server opened {CHANNEL} on channel {channel} with channel {old} \
                     open, closing {old}"
                );
                out.closes.push(old);
            }
            self.say_counts(old);
            out.events.push(MicEvent::Closed);
        }
        *self = Self {
            channel: Some(channel),
            ..Self::default()
        };
        log::debug!("[rdpeai] channel {channel} open, waiting for the server's version");
        out
    }

    /// One whole message of `channel`. A message 3.1.5 has the client
    /// ignore, malformed, unrecognized or out of sequence, is ignored, with a
    /// warning for each of the first 16 of a channel and a count of the rest
    /// at its close; it never ends the session.
    pub fn process(&mut self, channel: u32, data: &[u8]) -> MicOutput {
        if self.channel != Some(channel) {
            log::debug!("[rdpeai] a message on channel {channel}, not the audio input's, ignored");
            return MicOutput::default();
        }
        let pdu = match read(data) {
            Ok(pdu) => pdu,
            Err(why) => {
                self.ignore(&why);
                return MicOutput::default();
            }
        };
        match (self.stage, pdu) {
            (Stage::Version, ServerPdu::Version(version)) => self.on_version(channel, version),
            (Stage::Formats, ServerPdu::Formats(pdu)) => self.on_formats(channel, &pdu),
            (Stage::Exchanged, ServerPdu::Open(open)) => self.on_open(channel, &open),
            (
                Stage::Opened {
                    frames_per_packet, ..
                },
                ServerPdu::FormatChange(new),
            ) => self.on_format_change(channel, new, frames_per_packet),
            (stage, pdu) => {
                self.ignore(&format_args!(
                    "{} {}, out of sequence",
                    pdu.name(),
                    stage.words()
                ));
                MicOutput::default()
            }
        }
    }

    /// `channel` closed: the frontend hears it, and every format and the
    /// version are forgotten.
    pub fn closed(&mut self, channel: u32) -> MicOutput {
        if self.channel != Some(channel) {
            return MicOutput::default();
        }
        self.say_counts(channel);
        log::debug!("[rdpeai] channel {channel} closed");
        *self = Self::default();
        MicOutput {
            events: vec![MicEvent::Closed],
            ..MicOutput::default()
        }
    }

    /// Whether versions and formats are agreed: a channel is open, its
    /// Sound Formats have been answered, and the answer listed a format.
    pub fn ready(&self) -> bool {
        self.channel.is_some()
            && matches!(self.stage, Stage::Exchanged | Stage::Opened { .. })
            && !self.formats.is_empty()
    }

    /// The version in force, once the Version PDUs have crossed: each side
    /// says its own (2.2.2.1), and neither sends what the other cannot
    /// process (1.7), so it is the lower of the server's and this client's.
    pub fn version(&self) -> Option<u32> {
        self.version
    }

    /// The format packets go in now, between an Open and the channel's
    /// close.
    pub fn open_format(&self) -> Option<&MicFormat> {
        match self.stage {
            Stage::Opened { index, .. } => self.formats.get(index),
            _ => None,
        }
    }

    /// The frames a packet while open: the Open's `FramesPerPacket`, which
    /// a Format Change keeps, the Open being the one PDU that carries it
    /// (2.2.2.3), so a packet is that many frames of whichever format is
    /// open.
    pub fn frames_per_packet(&self) -> Option<u32> {
        match self.stage {
            Stage::Opened {
                frames_per_packet, ..
            } => Some(frames_per_packet),
            _ => None,
        }
    }

    /// One packet of sound in the open format: an Incoming Data PDU and a
    /// Data PDU, the first "immediately before" the second (MS-RDPEAI
    /// 2.2.3.1, 2.2.3.2, 3.2.5.2.1). Nothing while not open.
    ///
    /// A packet "MUST" be `frames_per_packet` frames of the format (2.2.2.3),
    /// which the page cuts; the handler checks only that it is whole frames
    /// (`nBlockAlign` bytes each), and drops one that is not, with one debug
    /// line for the first of a format. An empty packet sends nothing. The
    /// bytes are not looked at.
    pub fn data(&mut self, bytes: &[u8]) -> MicOutput {
        let (Some(channel), Stage::Opened { index, .. }) = (self.channel, self.stage) else {
            return MicOutput::default();
        };
        let Some(format) = self.formats.get(index) else {
            return MicOutput::default();
        };
        if bytes.is_empty() {
            return MicOutput::default();
        }
        let frame = usize::from(format.block_align);
        if frame == 0 || !bytes.len().is_multiple_of(frame) {
            self.misfits = self.misfits.saturating_add(1);
            if self.misfits == 1 {
                log::debug!(
                    "[rdpeai] a packet of {} bytes is not a whole number of {frame}-byte frames, \
                     not sent",
                    bytes.len()
                );
            }
            return MicOutput::default();
        }
        MicOutput {
            sends: vec![(channel, incoming_data_pdu()), (channel, data_pdu(bytes))],
            ..MicOutput::default()
        }
    }

    /// The server's Version (3.2.5.1.1), answered with the client's
    /// (3.2.5.1.2). A version of 0 names none of 2.2.2.1's.
    fn on_version(&mut self, channel: u32, server: u32) -> MicOutput {
        if server == 0 {
            self.ignore(&"a Version PDU saying version 0, which 2.2.2.1 does not define");
            return MicOutput::default();
        }
        let agreed = server.min(CLIENT_VERSION);
        log::debug!(
            "[rdpeai] the server says version {server}, this client {CLIENT_VERSION}: \
             version {agreed}"
        );
        self.version = Some(agreed);
        self.stage = Stage::Formats;
        MicOutput {
            sends: vec![(channel, version_pdu(CLIENT_VERSION))],
            ..MicOutput::default()
        }
    }

    /// The server's Sound Formats (3.2.5.1.3), answered with an Incoming
    /// Data PDU, which the client "MUST send ... before responding to the
    /// server with a Sound Formats PDU" (3.2.5.1.4, and gnome-remote-desktop
    /// ends the channel without it), and the formats of the server's list
    /// this client makes, in the server's order (3.2.5.1.5). With none in
    /// common the list is empty, since the client "MUST respond", and no
    /// microphone is ready.
    fn on_formats(&mut self, channel: u32, pdu: &SoundFormats) -> MicOutput {
        let mut lines = PerMessage::default();
        let mut agreed: Vec<MicFormat> = Vec::new();
        let mut past_the_bound = false;
        for (i, format) in pdu.formats.iter().enumerate() {
            let made = makes(format);
            log_per_message!(
                lines,
                Debug,
                "server format",
                "[rdpeai] server format[{i}]: tag=0x{:04x} {}Hz {}ch {}bit{}",
                format.tag,
                format.samples_per_sec,
                format.channels,
                format.bits_per_sample,
                if made { "" } else { ", not made here" }
            );
            if made {
                if agreed.len() < MAX_FORMATS {
                    agreed.push(MicFormat::of(format));
                } else {
                    past_the_bound = true;
                }
            }
        }
        lines.finish("rdpeai");
        if past_the_bound {
            log::warn!(
                "[rdpeai] the server offered more than {MAX_FORMATS} formats this client makes, \
                 answering with the first {MAX_FORMATS}"
            );
        }
        let answer: Vec<WaveFormat> = agreed.iter().map(MicFormat::wave).collect();
        self.formats = agreed;
        self.stage = Stage::Exchanged;
        let mut out = MicOutput {
            sends: vec![
                (channel, incoming_data_pdu()),
                (channel, formats_pdu(&answer)),
            ],
            ..MicOutput::default()
        };
        if self.formats.is_empty() {
            log::warn!(
                "[rdpeai] none of the server's {} formats is one this client makes, so it can \
                 send no sound",
                pdu.formats.len()
            );
        } else {
            log::debug!(
                "[rdpeai] {} of the server's {} formats agreed",
                self.formats.len(),
                pdu.formats.len()
            );
            out.events.push(MicEvent::Ready);
        }
        out
    }

    /// The server's Open (3.2.5.1.6): a Format Change naming its initial
    /// format, "before sending Open Reply PDU" (3.2.5.1.7), then the Open
    /// Reply (3.2.5.1.8). An Open naming no format of the list, or more frames
    /// a packet than this client buffers, gets a failing Open Reply alone, a
    /// Format Change naming such a format being no confirmation of one.
    fn on_open(&mut self, channel: u32, open: &Open) -> MicOutput {
        log::debug!(
            "[rdpeai] open: format {}, {} frames a packet; the server's capture format \
             tag=0x{:04x} {}Hz {}ch {}bit{}",
            open.initial_format,
            open.frames_per_packet,
            open.capture.tag,
            open.capture.samples_per_sec,
            open.capture.channels,
            open.capture.bits_per_sample,
            extensible_words(&open.capture)
        );
        let chosen = usize::try_from(open.initial_format)
            .ok()
            .and_then(|index| Some((index, self.formats.get(index)?.clone())));
        let Some((index, format)) = chosen else {
            self.warn(&format_args!(
                "an Open PDU naming format {} of a list of {}, answered with E_INVALIDARG",
                open.initial_format,
                self.formats.len()
            ));
            return refusal(channel);
        };
        if open.frames_per_packet > MAX_FRAMES_PER_PACKET {
            self.warn(&format_args!(
                "an Open PDU asking for {} frames a packet, more than {MAX_FRAMES_PER_PACKET}, \
                 answered with E_INVALIDARG",
                open.frames_per_packet
            ));
            return refusal(channel);
        }
        self.stage = Stage::Opened {
            index,
            frames_per_packet: open.frames_per_packet,
        };
        self.misfits = 0;
        log::debug!(
            "[rdpeai] open in format {index}: {}Hz {}ch, {} frames a packet",
            format.samples_per_sec,
            format.channels,
            open.frames_per_packet
        );
        MicOutput {
            sends: vec![
                (channel, format_change_pdu(open.initial_format)),
                (channel, open_reply_pdu(S_OK)),
            ],
            events: vec![MicEvent::Open {
                format,
                frames_per_packet: open.frames_per_packet,
            }],
            ..MicOutput::default()
        }
    }

    /// The server's Format Change (3.2.5.3.1): the client changes to it and
    /// confirms it with the same index (3.2.5.3.2), which "MUST always
    /// succeed" for a format of the list. One naming no format of it is
    /// malformed and ignored, and both sides go on in the format they had.
    fn on_format_change(&mut self, channel: u32, new: u32, frames_per_packet: u32) -> MicOutput {
        let chosen = usize::try_from(new)
            .ok()
            .and_then(|index| Some((index, self.formats.get(index)?.clone())));
        let Some((index, format)) = chosen else {
            self.ignore(&format_args!(
                "a Format Change PDU naming format {new} of a list of {}",
                self.formats.len()
            ));
            return MicOutput::default();
        };
        self.say_misfits();
        self.misfits = 0;
        self.stage = Stage::Opened {
            index,
            frames_per_packet,
        };
        log::debug!(
            "[rdpeai] format change to format {index}: {}Hz {}ch",
            format.samples_per_sec,
            format.channels
        );
        MicOutput {
            sends: vec![(channel, format_change_pdu(new))],
            events: vec![MicEvent::FormatChanged { format }],
            ..MicOutput::default()
        }
    }

    /// A message ignored (3.1.5), and why.
    fn ignore(&mut self, why: &dyn std::fmt::Display) {
        self.warn(&format_args!("{why}, ignored"));
    }

    /// A warning of one of the server's messages, written for the first
    /// [`LINES_A_KIND`] of a channel and counted after: a server's messages
    /// are its own to repeat, and each is a line in the card's Details.
    fn warn(&mut self, line: &dyn std::fmt::Display) {
        self.warned = self.warned.saturating_add(1);
        if self.warned <= LINES_A_KIND {
            log::warn!("[rdpeai] {line}");
        }
    }

    /// What a channel's lines owe at its end: the warnings past the ones
    /// written, and the packets dropped past the one said.
    fn say_counts(&self, channel: u32) {
        if self.warned > LINES_A_KIND {
            log::warn!(
                "[rdpeai] {} more warnings of channel {channel}'s messages, not written",
                self.warned - LINES_A_KIND
            );
        }
        self.say_misfits();
    }

    fn say_misfits(&self) {
        if self.misfits > 1 {
            log::debug!(
                "[rdpeai] {} more packets of the format were not whole frames, not sent",
                self.misfits - 1
            );
        }
    }
}

/// A failing Open Reply alone (3.2.5.1.8).
fn refusal(channel: u32) -> MicOutput {
    MicOutput {
        sends: vec![(channel, open_reply_pdu(E_INVALIDARG))],
        ..MicOutput::default()
    }
}

/// What a WAVE_FORMAT_EXTENSIBLE capture format adds, for the Open's line.
fn extensible_words(capture: &WaveFormat) -> String {
    if capture.tag != WAVE_FORMAT_EXTENSIBLE {
        return String::new();
    }
    match Extensible::read(&capture.extra_data) {
        Some(e) => format!(
            " ({} valid bits, channel mask 0x{:x}{})",
            e.valid_bits,
            e.channel_mask,
            if e.sub_format == KSDATAFORMAT_SUBTYPE_PCM {
                ", PCM"
            } else {
                ", not PCM"
            }
        ),
        None => String::new(),
    }
}

/// KSDATAFORMAT_SUBTYPE_PCM ({00000001-0000-0010-8000-00aa00389b71}) as the
/// wire has a GUID (2.2.2.3.1, 4.1.6).
const KSDATAFORMAT_SUBTYPE_PCM: [u8; 16] = [
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b, 0x71,
];

/// An Open PDU (2.2.2.3), which only a server sends: for the tests' servers.
#[cfg(test)]
fn open_pdu(open: &Open) -> Vec<u8> {
    let mut out = vec![MSG_SNDIN_OPEN];
    out.extend_from_slice(&open.frames_per_packet.to_le_bytes());
    out.extend_from_slice(&open.initial_format.to_le_bytes());
    out.extend_from_slice(&open.capture.pack());
    out
}

#[cfg(test)]
impl Extensible {
    /// The structure as the wire has it, for the tests' servers.
    fn write(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(EXTENSIBLE_LEN);
        out.extend_from_slice(&self.valid_bits.to_le_bytes());
        out.extend_from_slice(&self.channel_mask.to_le_bytes());
        out.extend_from_slice(&self.sub_format);
        out
    }
}

/// The PDUs a client sends (2.2), read back by the tests.
#[cfg(test)]
#[derive(PartialEq, Eq)]
enum ClientPdu<'a> {
    Version(u32),
    Formats(SoundFormats),
    OpenReply(u32),
    IncomingData,
    Data(&'a [u8]),
    FormatChange(u32),
}

#[cfg(test)]
impl std::fmt::Debug for ClientPdu<'_> {
    /// A Data PDU by its length: it carries the person's microphone.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Version(v) => f.debug_tuple("Version").field(v).finish(),
            Self::Formats(s) => f.debug_tuple("Formats").field(s).finish(),
            Self::OpenReply(r) => f.debug_tuple("OpenReply").field(r).finish(),
            Self::IncomingData => f.write_str("IncomingData"),
            Self::Data(packet) => write!(f, "Data({} bytes)", packet.len()),
            Self::FormatChange(i) => f.debug_tuple("FormatChange").field(i).finish(),
        }
    }
}

/// One message as a PDU of the client's. The Version, Sound Formats and
/// Format Change PDUs are laid out alike both ways (2.2.2.1, 2.2.2.2,
/// 2.2.4.1), so they are read by [`read`], the one reader of them.
#[cfg(test)]
fn read_client(message: &[u8]) -> Option<ClientPdu<'_>> {
    let (&id, body) = message.split_first()?;
    match id {
        MSG_SNDIN_OPEN_REPLY => Reader(body).u32().map(ClientPdu::OpenReply),
        MSG_SNDIN_DATA_INCOMING => body.is_empty().then_some(ClientPdu::IncomingData),
        MSG_SNDIN_DATA => Some(ClientPdu::Data(body)),
        MSG_SNDIN_VERSION | MSG_SNDIN_FORMATS | MSG_SNDIN_FORMATCHANGE => {
            match read(message).ok()? {
                ServerPdu::Version(version) => Some(ClientPdu::Version(version)),
                ServerPdu::Formats(formats) => Some(ClientPdu::Formats(formats)),
                ServerPdu::FormatChange(index) => Some(ClientPdu::FormatChange(index)),
                ServerPdu::Open(_) => None,
            }
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_log;
    use proptest::prelude::*;

    fn hex(s: &str) -> Vec<u8> {
        let s: String = s.chars().filter(|c| !c.is_whitespace()).collect();
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    // ── The annotated dumps of MS-RDPEAI section 4 ─────────────────────────

    /// 4.1.1 Server Version PDU, and 4.1.2's Client Version PDU, the same
    /// bytes: version 1.
    const VERSION_1: [u8; 5] = [0x01, 0x01, 0x00, 0x00, 0x00];

    /// 4.1.3 Server Sound Formats PDU: 21 formats, `cbSizeFormatsPacket`
    /// 0x80000000 (arbitrary from a server), no ExtraData.
    const SERVER_FORMATS_4_1_3: &str = "
        02 15 00 00 00 00 00 00 80 01 00 02 00 44 ac 00
        00 10 b1 02 00 04 00 10 00 00 00 02 00 02 00 44
        ac 00 00 47 ad 00 00 00 08 04 00 20 00 f4 07 07
        00 00 01 00 00 00 02 00 ff 00 00 00 00 c0 00 40
        00 f0 00 00 00 cc 01 30 ff 88 01 18 ff 11 00 02
        00 44 ac 00 00 db ac 00 00 00 08 04 00 02 00 f9
        07 02 00 02 00 22 56 00 00 27 57 00 00 00 04 04
        00 20 00 f4 03 07 00 00 01 00 00 00 02 00 ff 00
        00 00 00 c0 00 40 00 f0 00 00 00 cc 01 30 ff 88
        01 18 ff 11 00 02 00 22 56 00 00 b9 56 00 00 00
        04 04 00 02 00 f9 03 02 00 01 00 44 ac 00 00 a3
        56 00 00 00 04 04 00 20 00 f4 07 07 00 00 01 00
        00 00 02 00 ff 00 00 00 00 c0 00 40 00 f0 00 00
        00 cc 01 30 ff 88 01 18 ff 11 00 01 00 44 ac 00
        00 6d 56 00 00 00 04 04 00 02 00 f9 07 02 00 02
        00 11 2b 00 00 19 2c 00 00 00 02 04 00 20 00 f4
        01 07 00 00 01 00 00 00 02 00 ff 00 00 00 00 c0
        00 40 00 f0 00 00 00 cc 01 30 ff 88 01 18 ff 11
        00 02 00 11 2b 00 00 a9 2b 00 00 00 02 04 00 02
        00 f9 01 02 00 01 00 22 56 00 00 93 2b 00 00 00
        02 04 00 20 00 f4 03 07 00 00 01 00 00 00 02 00
        ff 00 00 00 00 c0 00 40 00 f0 00 00 00 cc 01 30
        ff 88 01 18 ff 11 00 01 00 22 56 00 00 5c 2b 00
        00 00 02 04 00 02 00 f9 03 31 00 01 00 44 ac 00
        00 fd 22 00 00 41 00 00 00 02 00 40 01 02 00 02
        00 40 1f 00 00 00 20 00 00 00 02 04 00 20 00 f4
        01 07 00 00 01 00 00 00 02 00 ff 00 00 00 00 c0
        00 40 00 f0 00 00 00 cc 01 30 ff 88 01 18 ff 11
        00 02 00 40 1f 00 00 ae 1f 00 00 00 02 04 00 02
        00 f9 01 02 00 01 00 11 2b 00 00 0c 16 00 00 00
        01 04 00 20 00 f4 01 07 00 00 01 00 00 00 02 00
        ff 00 00 00 00 c0 00 40 00 f0 00 00 00 cc 01 30
        ff 88 01 18 ff 11 00 01 00 11 2b 00 00 d4 15 00
        00 00 01 04 00 02 00 f9 01 31 00 01 00 22 56 00
        00 7e 11 00 00 41 00 00 00 02 00 40 01 02 00 01
        00 40 1f 00 00 00 10 00 00 00 01 04 00 20 00 f4
        01 07 00 00 01 00 00 00 02 00 ff 00 00 00 00 c0
        00 40 00 f0 00 00 00 cc 01 30 ff 88 01 18 ff 11
        00 01 00 40 1f 00 00 d7 0f 00 00 00 01 04 00 02
        00 f9 01 31 00 01 00 11 2b 00 00 bf 08 00 00 41
        00 00 00 02 00 40 01 31 00 01 00 40 1f 00 00 59
        06 00 00 41 00 00 00 02 00 40 01";

    /// 4.1.5 Client Sound Formats PDU: the same 21 formats, `cbSizeFormatsPacket`
    /// 0x29b (667, the PDU's size less its ExtraData), then 357 bytes of
    /// zeros as ExtraData to 0x400. The dump prints its first line, then
    /// 4.1.3's formats byte for byte from offset 9 to 0x29b, then zeros
    /// (its lines 0x2b0 to 0x3e0 elided as "..."), so it is built so here.
    fn client_formats_4_1_5() -> Vec<u8> {
        let server = hex(SERVER_FORMATS_4_1_3);
        let mut client = hex("02 15 00 00 00 9b 02 00 00");
        client.extend_from_slice(&server[9..]);
        client.resize(0x400, 0);
        client
    }

    /// 4.1.4 and 4.2.1 Incoming Data PDU.
    const INCOMING_DATA: [u8; 1] = [0x05];

    /// 4.1.6 Open PDU: 2205 frames a packet, initial format 11, captured as
    /// WAVE_FORMAT_EXTENSIBLE, 2 channels at 44100 Hz in 16 bits, front left
    /// and right, KSDATAFORMAT_SUBTYPE_PCM.
    const OPEN_4_1_6: &str = "
        03 9d 08 00 00 0b 00 00 00 fe ff 02 00 44 ac 00
        00 10 b1 02 00 04 00 10 00 16 00 10 00 03 00 00
        00 01 00 00 00 00 00 10 00 80 00 00 aa 00 38 9b
        71";

    /// 4.1.7 Format Change PDU, and 4.3.1's and 4.3.2's, the same bytes:
    /// format 11.
    const FORMAT_CHANGE_11: [u8; 5] = [0x07, 0x0b, 0x00, 0x00, 0x00];

    /// 4.1.8 Open Reply PDU: S_OK.
    const OPEN_REPLY_OK: [u8; 5] = [0x04, 0x00, 0x00, 0x00, 0x00];

    /// 4.2.2 Data PDU: 390 bytes of audio after the header.
    const DATA_4_2_2: &str = "
        06 d6 38 99 59 05 ac 56 93 24 05 d4 df 13 5a c6
        7c b6 6e 7b 0b bb 2d d9 e9 5c 04 2e fc 64 d9 89
        1d 59 89 71 1d 2d b1 b2 b1 e5 1c b9 4c 78 c1 f7
        6d 13 3b b6 77 26 ed b6 bd eb b6 d9 60 df 4e 2d
        59 a7 97 09 93 11 d3 76 9a 4d b9 60 5b c6 ca 3b
        2d 2b 75 d9 a3 c4 18 99 36 49 d3 44 2e f6 c9 34
        11 48 56 95 91 24 28 f5 c0 8f 76 24 17 6e 51 c2
        ac 00 00 10 04 74 16 25 49 92 24 a1 61 da 44 44
        49 92 24 d3 07 d7 cd a2 bd 95 e4 48 ae 06 07 4b
        7d fb 38 52 e2 a8 24 2d 09 12 40 49 62 c3 6c 00
        12 24 49 f2 6c 8e ee 40 5e ce 86 20 49 22 45 cf
        8f 49 92 24 c9 37 76 35 61 78 dc b6 8d 2b 9c 38
        0c 49 92 24 d3 08 d7 d5 14 65 4c 10 80 04 00 f2
        db 7b db c6 53 e1 bc 23 99 64 73 92 24 49 55 39
        22 c9 7d 7d bb 80 33 19 4c 52 ee fe fb b4 db 96
        3f c6 8a 96 64 db 96 e5 88 51 52 1b b7 8d 78 5c
        fe ff ff ff ff 51 e8 16 11 63 5f ac 22 cd 92 65
        51 0f 98 1f 49 92 24 c9 cc 96 24 49 92 0c 3c 6d
        f6 dc 48 92 94 77 8d 91 9d 51 d0 6f c9 91 24 89
        95 67 b1 73 46 db 4c 99 a9 c0 25 77 2e 61 92 3d
        42 6d df fe 5d df 93 f8 d6 95 53 a3 d1 ff 6f db
        b6 bd 66 b2 ed d9 b6 6d 5b 77 7c db b6 6d 60 67
        cf 14 27 49 92 24 6b a1 b0 19 31 57 67 99 eb 25
        dd ea e2 9a 71 e1 25 49 92 be 9c 63 92 65 07 c5
        c9 c2 c7 92 23 b4 4d";

    /// KSDATAFORMAT_SUBTYPE_PCM ({00000001-0000-0010-8000-00aa00389b71}) as
    /// the wire has a GUID (2.2.2.3.1, 4.1.6).
    const SUBTYPE_PCM: [u8; 16] = [
        0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x10, 0x00, 0x80, 0x00, 0x00, 0xaa, 0x00, 0x38, 0x9b,
        0x71,
    ];

    // ── Formats and servers ────────────────────────────────────────────────

    /// 16-bit PCM, as a server lists it.
    fn pcm(channels: u16, rate: u32) -> WaveFormat {
        WaveFormat {
            tag: WAVE_FORMAT_PCM,
            channels,
            samples_per_sec: rate,
            avg_bytes_per_sec: rate * u32::from(channels) * 2,
            block_align: channels * 2,
            bits_per_sample: 16,
            extra_data: Vec::new(),
        }
    }

    /// The frontend's view of [`pcm`].
    fn mic_format(channels: u16, rate: u32) -> MicFormat {
        MicFormat {
            tag: WAVE_FORMAT_PCM,
            channels,
            samples_per_sec: rate,
            avg_bytes_per_sec: rate * u32::from(channels) * 2,
            block_align: channels * 2,
            bits_per_sample: 16,
        }
    }

    /// gnome-remote-desktop 51.0's two formats, A-law first
    /// (`audio_format_alaw`, `audio_format_pcm` in
    /// `grd-rdp-dvc-audio-input.c`): two channels at 44100 Hz, A-law in 8
    /// bits and PCM in 16, no extra data.
    fn grd_formats() -> Vec<WaveFormat> {
        let alaw = WaveFormat {
            tag: 0x0006,
            channels: 2,
            samples_per_sec: 44_100,
            avg_bytes_per_sec: 44_100 * 2,
            block_align: 2,
            bits_per_sample: 8,
            extra_data: Vec::new(),
        };
        vec![alaw, pcm(2, 44_100)]
    }

    /// gnome-remote-desktop 51.0's Open (`audin_receive_formats`): 441 frames
    /// a packet (a hundredth of a second), the client's index of its PCM
    /// format, captured as WAVE_FORMAT_EXTENSIBLE, two channels at 44100 Hz
    /// in 16 bits, front left and right, PCM.
    fn grd_open(initial_format: u32) -> Open {
        let extensible = Extensible {
            valid_bits: 16,
            channel_mask: 0x3,
            sub_format: SUBTYPE_PCM,
        };
        Open {
            frames_per_packet: 441,
            initial_format,
            capture: WaveFormat {
                tag: WAVE_FORMAT_EXTENSIBLE,
                extra_data: extensible.write(),
                ..pcm(2, 44_100)
            },
        }
    }

    /// A Sound Formats PDU from a server, its `cbSizeFormatsPacket` and
    /// ExtraData as a server pleases.
    fn server_formats_with(formats: &[WaveFormat], size_field: u32, extra: &[u8]) -> Vec<u8> {
        let mut pdu = formats_pdu(formats);
        pdu[5..9].copy_from_slice(&size_field.to_le_bytes());
        pdu.extend_from_slice(extra);
        pdu
    }

    const CH: u32 = 7;

    /// A handler whose channel `CH` has exchanged versions and `formats`.
    fn agreed(formats: &[WaveFormat]) -> AudioInput {
        let mut mic = AudioInput::new();
        mic.opened(CH);
        mic.process(CH, &version_pdu(2));
        mic.process(CH, &formats_pdu(formats));
        mic
    }

    /// A handler open in the format at `index` of `formats`.
    fn open_at(formats: &[WaveFormat], index: u32) -> AudioInput {
        let mut mic = agreed(formats);
        let out = mic.process(CH, &open_pdu(&grd_open(index)));
        assert!(matches!(out.events[..], [MicEvent::Open { .. }]), "{out:?}");
        mic
    }

    /// What `out` sends, read back as the client's PDUs, each on its channel.
    fn sent(out: &MicOutput) -> Vec<(u32, ClientPdu<'_>)> {
        out.sends
            .iter()
            .map(|(ch, pdu)| {
                let read =
                    read_client(pdu).unwrap_or_else(|| panic!("not a client PDU: {pdu:02x?}"));
                (*ch, read)
            })
            .collect()
    }

    fn formats_answer(formats: &[WaveFormat]) -> ClientPdu<'static> {
        let size = 9 + formats.iter().map(|f| f.pack().len()).sum::<usize>();
        ClientPdu::Formats(SoundFormats {
            formats: formats.to_vec(),
            size_field: u32::try_from(size).unwrap(),
            extra_len: 0,
        })
    }

    // ── Each PDU against its dump ──────────────────────────────────────────

    #[test]
    fn the_server_version_of_4_1_1_reads_as_version_1() {
        assert_eq!(read(&VERSION_1), Ok(ServerPdu::Version(1)));
    }

    #[test]
    fn the_client_version_of_4_1_2_is_built_and_read_back() {
        assert_eq!(version_pdu(1), VERSION_1);
        assert_eq!(read_client(&VERSION_1), Some(ClientPdu::Version(1)));
    }

    #[test]
    fn the_server_sound_formats_of_4_1_3_read_as_its_21_formats() {
        let Ok(ServerPdu::Formats(pdu)) = read(&hex(SERVER_FORMATS_4_1_3)) else {
            panic!("not read as a Sound Formats PDU");
        };
        assert_eq!(pdu.formats.len(), 21);
        // The arbitrary size field is kept as read, for the client to ignore.
        assert_eq!((pdu.size_field, pdu.extra_len), (0x8000_0000, 0));
        // The first and the last as the dump annotates them.
        assert_eq!(pdu.formats[0], pcm(2, 44_100));
        let gsm = &pdu.formats[20];
        assert_eq!(
            (
                gsm.tag,
                gsm.channels,
                gsm.samples_per_sec,
                gsm.avg_bytes_per_sec
            ),
            (0x0031, 1, 8000, 1625)
        );
        assert_eq!(
            (gsm.block_align, gsm.bits_per_sample, &gsm.extra_data[..]),
            (65, 0, &[0x40, 0x01][..])
        );
        let tags: Vec<u16> = pdu.formats.iter().map(|f| f.tag).collect();
        assert_eq!(tags.iter().filter(|&&t| t == WAVE_FORMAT_PCM).count(), 1);
    }

    #[test]
    fn the_incoming_data_pdu_of_4_1_4_and_4_2_1_is_built_and_read_back() {
        assert_eq!(incoming_data_pdu(), INCOMING_DATA);
        assert_eq!(read_client(&INCOMING_DATA), Some(ClientPdu::IncomingData));
    }

    /// The client's `cbSizeFormatsPacket` is the PDU's size less its
    /// ExtraData (2.2.2.2): the builder writes the dump's 0x29b for its 21
    /// formats, and the reader finds the dump's 357 bytes of ExtraData.
    #[test]
    fn the_client_sound_formats_of_4_1_5_are_built_and_read_back() {
        let dump = client_formats_4_1_5();
        let Some(ClientPdu::Formats(pdu)) = read_client(&dump) else {
            panic!("not read as a Sound Formats PDU");
        };
        assert_eq!(
            (pdu.formats.len(), pdu.size_field, pdu.extra_len),
            (21, 667, 357)
        );
        assert_eq!(formats_pdu(&pdu.formats), dump[..667]);
    }

    #[test]
    fn the_open_of_4_1_6_reads_and_is_built_again() {
        let dump = hex(OPEN_4_1_6);
        let Ok(ServerPdu::Open(open)) = read(&dump) else {
            panic!("not read as an Open PDU");
        };
        assert_eq!((open.frames_per_packet, open.initial_format), (2205, 11));
        let c = &open.capture;
        assert_eq!(
            (
                c.tag,
                c.channels,
                c.samples_per_sec,
                c.avg_bytes_per_sec,
                c.block_align
            ),
            (WAVE_FORMAT_EXTENSIBLE, 2, 44_100, 176_400, 4)
        );
        assert_eq!((c.bits_per_sample, c.extra_data.len()), (16, 22));
        assert_eq!(
            Extensible::read(&c.extra_data),
            Some(Extensible {
                valid_bits: 16,
                channel_mask: 0x3,
                sub_format: SUBTYPE_PCM,
            })
        );
        assert_eq!(open_pdu(&open), dump);
    }

    #[test]
    fn the_format_changes_of_4_1_7_and_4_3_read_both_ways() {
        assert_eq!(read(&FORMAT_CHANGE_11), Ok(ServerPdu::FormatChange(11)));
        assert_eq!(format_change_pdu(11), FORMAT_CHANGE_11);
        assert_eq!(
            read_client(&FORMAT_CHANGE_11),
            Some(ClientPdu::FormatChange(11))
        );
    }

    #[test]
    fn the_open_reply_of_4_1_8_is_built_and_read_back() {
        assert_eq!(open_reply_pdu(S_OK), OPEN_REPLY_OK);
        assert_eq!(
            read_client(&OPEN_REPLY_OK),
            Some(ClientPdu::OpenReply(S_OK))
        );
    }

    #[test]
    fn the_data_pdu_of_4_2_2_is_built_and_read_back() {
        let dump = hex(DATA_4_2_2);
        assert_eq!(dump.len(), 391);
        assert_eq!(data_pdu(&dump[1..]), dump);
        assert_eq!(read_client(&dump), Some(ClientPdu::Data(&dump[1..])));
    }

    // ── What is refused as no PDU of the server's ───────────────────────────

    #[test]
    fn a_message_short_of_its_fields_or_breaking_a_rule_is_not_read() {
        assert_eq!(read(&[]), Err(Unread::Empty));
        assert_eq!(read(&[0x08]), Err(Unread::Unknown(0x08)));
        assert_eq!(read(&[0x00, 1, 2, 3, 4]), Err(Unread::Unknown(0x00)));
        for id in [
            MSG_SNDIN_OPEN_REPLY,
            MSG_SNDIN_DATA_INCOMING,
            MSG_SNDIN_DATA,
        ] {
            assert_eq!(read(&[id, 0, 0, 0, 0]), Err(Unread::ClientsOwn(id)));
        }
        for whole in [
            VERSION_1.to_vec(),
            FORMAT_CHANGE_11.to_vec(),
            hex(OPEN_4_1_6),
            hex(SERVER_FORMATS_4_1_3),
        ] {
            for cut in 1..whole.len() {
                assert!(
                    matches!(read(&whole[..cut]), Err(Unread::Malformed(_))),
                    "{:02x?} cut at {cut}",
                    &whole[..1]
                );
            }
        }
        // An extensible capture format whose cbSize is not 22 (2.2.2.3).
        let mut open = grd_open(0);
        open.capture.extra_data.push(0);
        assert!(matches!(read(&open_pdu(&open)), Err(Unread::Malformed(_))));
        // Any other tag takes any extra data.
        open.capture.tag = WAVE_FORMAT_PCM;
        assert!(matches!(read(&open_pdu(&open)), Ok(ServerPdu::Open(_))));
    }

    /// NumFormats is the server's word, but a format is 18 bytes or more, so
    /// a count of four billion reads as far as the message goes and no
    /// further.
    #[test]
    fn a_count_past_the_message_is_refused_without_reading_on() {
        let mut pdu = formats_pdu(&[pcm(1, 8000)]);
        pdu[1..5].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(matches!(read(&pdu), Err(Unread::Malformed(_))));
    }

    /// Bytes after a PDU's last field are no field of 2.2's, and are left.
    #[test]
    fn bytes_after_the_last_field_are_left() {
        let mut version = VERSION_1.to_vec();
        version.push(0xaa);
        assert_eq!(read(&version), Ok(ServerPdu::Version(1)));
        let mut open = hex(OPEN_4_1_6);
        open.push(0xaa);
        assert!(matches!(read(&open), Ok(ServerPdu::Open(_))));
    }

    // ── The handler: the sequences ─────────────────────────────────────────

    /// The whole of section 4's sequence, from this client: its Version
    /// says 2, its Sound Formats answer the one format of the 21 it makes,
    /// after an Incoming Data PDU (3.2.5.1.4), and the dump's Open, whose
    /// initial format 11 is an index into the dump's client list of 21, names
    /// no format of this client's list of one and gets a failing Open Reply;
    /// an Open naming format 0 then opens.
    #[test]
    fn section_4s_sequence_from_this_client() {
        let mut mic = AudioInput::new();
        let out = mic.opened(CH);
        assert!(out.sends.is_empty() && out.events.is_empty(), "{out:?}");

        let out = mic.process(CH, &VERSION_1);
        assert_eq!(sent(&out), [(CH, ClientPdu::Version(2))]);
        assert_eq!(mic.version(), Some(1));
        assert!(!mic.ready());

        let out = mic.process(CH, &hex(SERVER_FORMATS_4_1_3));
        assert_eq!(
            sent(&out),
            [
                (CH, ClientPdu::IncomingData),
                (CH, formats_answer(&[pcm(2, 44_100)]))
            ]
        );
        assert_eq!(out.events, [MicEvent::Ready]);
        assert!(mic.ready());
        assert_eq!(mic.open_format(), None);

        let out = mic.process(CH, &hex(OPEN_4_1_6));
        assert_eq!(sent(&out), [(CH, ClientPdu::OpenReply(E_INVALIDARG))]);
        assert!(out.events.is_empty());
        assert_eq!(mic.open_format(), None);

        let mut open = hex(OPEN_4_1_6);
        open[5..9].copy_from_slice(&0u32.to_le_bytes());
        let out = mic.process(CH, &open);
        assert_eq!(
            sent(&out),
            [
                (CH, ClientPdu::FormatChange(0)),
                (CH, ClientPdu::OpenReply(S_OK))
            ]
        );
        assert_eq!(
            out.events,
            [MicEvent::Open {
                format: mic_format(2, 44_100),
                frames_per_packet: 2205
            }]
        );
        assert_eq!(mic.open_format(), Some(&mic_format(2, 44_100)));
    }

    /// What gnome-remote-desktop 51.0 runs (`grd-rdp-dvc-audio-input.c`):
    /// its Version says 2; its formats are A-law and PCM, two channels at
    /// 44100 Hz; it looks for each among the client's formats field for
    /// field, cbSize and data included (`are_audio_formats_equal`), so the
    /// answer is its PCM format byte for byte; it needs the Incoming Data PDU
    /// before the Sound Formats ("stray Sound Formats PDU" otherwise); its
    /// Open names the client's index of its PCM format with 441 frames a
    /// packet, and it needs the Format Change naming that index before the
    /// Open Reply; then an Incoming Data PDU before each Data PDU ("stray
    /// Data PDU" otherwise); and it closes the channel when recording stops.
    #[test]
    fn the_sequence_gnome_remote_desktop_runs() {
        let mut mic = AudioInput::new();
        mic.opened(CH);
        let out = mic.process(CH, &version_pdu(2));
        assert_eq!(out.sends, [(CH, version_pdu(2))]);
        assert_eq!(mic.version(), Some(2));

        let out = mic.process(CH, &formats_pdu(&grd_formats()));
        let pcm_bytes = pcm(2, 44_100).pack();
        let mut answer = vec![0x02, 0x01, 0x00, 0x00, 0x00, 0x1b, 0x00, 0x00, 0x00];
        answer.extend_from_slice(&pcm_bytes);
        assert_eq!(out.sends, [(CH, INCOMING_DATA.to_vec()), (CH, answer)]);
        assert_eq!(out.events, [MicEvent::Ready]);

        let out = mic.process(CH, &open_pdu(&grd_open(0)));
        assert_eq!(
            out.sends,
            [(CH, format_change_pdu(0)), (CH, OPEN_REPLY_OK.to_vec())]
        );
        assert_eq!(
            out.events,
            [MicEvent::Open {
                format: mic_format(2, 44_100),
                frames_per_packet: 441
            }]
        );

        let packet = vec![0x11; 441 * 4];
        let out = mic.data(&packet);
        let mut data = vec![MSG_SNDIN_DATA];
        data.extend_from_slice(&packet);
        assert_eq!(out.sends, [(CH, INCOMING_DATA.to_vec()), (CH, data)]);

        let out = mic.closed(CH);
        assert!(out.sends.is_empty() && out.closes.is_empty());
        assert_eq!(out.events, [MicEvent::Closed]);
        assert!(!mic.ready());
        assert_eq!((mic.open_format(), mic.frames_per_packet()), (None, None));
        assert_eq!(mic.version(), None);
        assert!(mic.data(&packet).sends.is_empty());

        // The next recording opens the channel again and starts over.
        mic.opened(CH + 1);
        assert_eq!(mic.process(CH + 1, &version_pdu(2)).sends.len(), 1);
    }

    #[test]
    fn which_formats_are_made() {
        let made = [
            pcm(1, 8000),
            pcm(2, 8000),
            pcm(1, 48_000),
            pcm(2, 44_100),
            pcm(1, 16_000),
        ];
        let mut eight_bit = pcm(1, 8000);
        eight_bit.bits_per_sample = 8;
        eight_bit.block_align = 1;
        let mut wrong_align = pcm(2, 8000);
        wrong_align.block_align = 2;
        let mut extra = pcm(2, 8000);
        extra.extra_data = vec![0, 0];
        let not_made = [
            pcm(3, 8000),
            pcm(0, 8000),
            pcm(1, 7999),
            pcm(1, 48_001),
            eight_bit,
            wrong_align,
            extra,
            WaveFormat {
                tag: 0x0006,
                ..pcm(1, 8000)
            },
            grd_formats()[0].clone(),
        ];
        let mut offered: Vec<WaveFormat> = Vec::new();
        for (m, n) in made.iter().zip(&not_made) {
            offered.push(n.clone());
            offered.push(m.clone());
        }
        offered.extend(not_made[made.len()..].iter().cloned());
        let mut mic = AudioInput::new();
        mic.opened(CH);
        mic.process(CH, &version_pdu(2));
        let out = mic.process(CH, &formats_pdu(&offered));
        assert_eq!(sent(&out)[1], (CH, formats_answer(&made)));
    }

    #[test]
    fn the_answer_keeps_the_servers_order_and_its_first_32() {
        let offered: Vec<WaveFormat> = (0..40)
            .map(|i| pcm(1 + (i % 2), 8000 + 1000 * u32::from(i)))
            .collect();
        let offered: Vec<WaveFormat> = offered
            .into_iter()
            .filter(|f| f.samples_per_sec <= 48_000)
            .collect();
        assert!(offered.len() > MAX_FORMATS);
        let mut mic = AudioInput::new();
        mic.opened(CH);
        mic.process(CH, &version_pdu(2));
        let out = mic.process(CH, &formats_pdu(&offered));
        assert_eq!(sent(&out)[1], (CH, formats_answer(&offered[..MAX_FORMATS])));
    }

    /// The client "MUST respond" with its own list (3.2.5.1.5), and with
    /// none in common the list is empty: nothing can be recorded, so no
    /// microphone is ready and every Open fails.
    #[test]
    fn no_format_in_common_answers_an_empty_list_and_is_not_ready() {
        let mut mic = AudioInput::new();
        mic.opened(CH);
        mic.process(CH, &version_pdu(2));
        let out = mic.process(CH, &formats_pdu(&grd_formats()[..1]));
        assert_eq!(
            sent(&out),
            [(CH, ClientPdu::IncomingData), (CH, formats_answer(&[]))]
        );
        assert!(out.events.is_empty());
        assert!(!mic.ready());
        let out = mic.process(CH, &open_pdu(&grd_open(0)));
        assert_eq!(sent(&out), [(CH, ClientPdu::OpenReply(E_INVALIDARG))]);
    }

    #[test]
    fn the_servers_size_field_and_extra_data_are_ignored() {
        let mut mic = AudioInput::new();
        mic.opened(CH);
        mic.process(CH, &version_pdu(2));
        let pdu = server_formats_with(&[pcm(1, 16_000)], 0xdead_beef, &[0x5a; 300]);
        let out = mic.process(CH, &pdu);
        assert_eq!(sent(&out)[1], (CH, formats_answer(&[pcm(1, 16_000)])));
    }

    /// Version 1 and 2 differ only in a Format Change for AAC (3.3.5.3.1),
    /// so this client says 2 whatever the server says, and the version both
    /// support is in force (1.7). A version of 0 names none (2.2.2.1).
    #[test]
    fn every_version_is_answered_with_2_and_the_lower_is_kept() {
        for (server, kept) in [(1, 1), (2, 2), (3, 2), (u32::MAX, 2)] {
            let mut mic = AudioInput::new();
            mic.opened(CH);
            let out = mic.process(CH, &version_pdu(server));
            assert_eq!(sent(&out), [(CH, ClientPdu::Version(2))]);
            assert_eq!(mic.version(), Some(kept));
        }
        let mut mic = AudioInput::new();
        mic.opened(CH);
        assert!(mic.process(CH, &version_pdu(0)).sends.is_empty());
        assert_eq!(mic.version(), None);
        // The real Version still opens the sequence.
        assert_eq!(mic.process(CH, &version_pdu(2)).sends.len(), 1);
    }

    /// An Open naming no format of the list is answered with a failing Open
    /// Reply (3.2.5.1.8), and both sides are back where formats are
    /// exchanged, where the server may send another (3.3.5.1.8).
    #[test]
    fn an_open_naming_no_format_fails_and_another_may_follow() {
        let formats = [pcm(1, 16_000), pcm(2, 48_000)];
        let mut mic = agreed(&formats);
        for index in [2, 3, u32::MAX] {
            let out = mic.process(CH, &open_pdu(&grd_open(index)));
            assert_eq!(sent(&out), [(CH, ClientPdu::OpenReply(E_INVALIDARG))]);
            assert!(out.events.is_empty());
            assert_eq!(mic.open_format(), None);
            assert!(mic.data(&[0; 4]).sends.is_empty());
        }
        let out = mic.process(CH, &open_pdu(&grd_open(1)));
        assert_eq!(out.events.len(), 1);
        assert_eq!(mic.open_format(), Some(&mic_format(2, 48_000)));
    }

    /// The page buffers a packet before it sends it, so a server's
    /// FramesPerPacket past a second of the highest rate this client makes
    /// is not taken.
    #[test]
    fn an_open_past_a_seconds_frames_fails() {
        let mut mic = agreed(&[pcm(2, 44_100)]);
        let mut open = grd_open(0);
        open.frames_per_packet = MAX_FRAMES_PER_PACKET + 1;
        let out = mic.process(CH, &open_pdu(&open));
        assert_eq!(sent(&out), [(CH, ClientPdu::OpenReply(E_INVALIDARG))]);
        open.frames_per_packet = MAX_FRAMES_PER_PACKET;
        let out = mic.process(CH, &open_pdu(&open));
        assert_eq!(sent(&out)[1], (CH, ClientPdu::OpenReply(S_OK)));
        // FramesPerPacket has no floor in 2.2.2.3: 0 is the server's, to say.
        let mut mic = agreed(&[pcm(2, 44_100)]);
        open.frames_per_packet = 0;
        let out = mic.process(CH, &open_pdu(&open));
        assert_eq!(
            out.events,
            [MicEvent::Open {
                format: mic_format(2, 44_100),
                frames_per_packet: 0
            }]
        );
    }

    /// The client confirms a Format Change with the same index (3.2.5.3.2)
    /// and encodes in that format from then on.
    #[test]
    fn a_format_change_is_confirmed_and_said() {
        let formats = [pcm(2, 44_100), pcm(1, 16_000)];
        let mut mic = open_at(&formats, 0);
        let out = mic.process(CH, &format_change_pdu(1));
        assert_eq!(sent(&out), [(CH, ClientPdu::FormatChange(1))]);
        assert_eq!(
            out.events,
            [MicEvent::FormatChanged {
                format: mic_format(1, 16_000)
            }]
        );
        assert_eq!(mic.open_format(), Some(&mic_format(1, 16_000)));
        // The Open's frames a packet stay: only the Open carries them.
        assert_eq!(mic.frames_per_packet(), Some(441));
        // A two-byte frame now.
        assert_eq!(mic.data(&[0; 6]).sends.len(), 2);
        // The same index again is confirmed as well.
        let out = mic.process(CH, &format_change_pdu(1));
        assert_eq!(sent(&out), [(CH, ClientPdu::FormatChange(1))]);
    }

    #[test]
    fn a_format_change_naming_no_format_is_ignored() {
        let formats = [pcm(2, 44_100), pcm(1, 16_000)];
        let mut mic = open_at(&formats, 0);
        for index in [2, u32::MAX] {
            let out = mic.process(CH, &format_change_pdu(index));
            assert!(out.sends.is_empty() && out.events.is_empty(), "{out:?}");
        }
        assert_eq!(mic.open_format(), Some(&mic_format(2, 44_100)));
    }

    /// 3.1.5: out-of-sequence packets "MUST be ignored". Its Figure 4 has
    /// the Version first, the Sound Formats after it, an Open once formats
    /// are exchanged, and a Format Change only once open.
    #[test]
    fn a_pdu_out_of_sequence_is_ignored() {
        let formats = [pcm(2, 44_100), pcm(1, 16_000)];
        let quiet = |out: MicOutput| {
            assert!(
                out.sends.is_empty() && out.events.is_empty() && out.closes.is_empty(),
                "{out:?}"
            )
        };

        let mut mic = AudioInput::new();
        mic.opened(CH);
        quiet(mic.process(CH, &formats_pdu(&formats)));
        quiet(mic.process(CH, &open_pdu(&grd_open(0))));
        quiet(mic.process(CH, &format_change_pdu(0)));
        mic.process(CH, &version_pdu(2));
        quiet(mic.process(CH, &version_pdu(2)));
        quiet(mic.process(CH, &open_pdu(&grd_open(0))));
        quiet(mic.process(CH, &format_change_pdu(0)));
        mic.process(CH, &formats_pdu(&formats));
        quiet(mic.process(CH, &version_pdu(2)));
        quiet(mic.process(CH, &formats_pdu(&formats)));
        quiet(mic.process(CH, &format_change_pdu(1)));
        assert_eq!(mic.open_format(), None);
        mic.process(CH, &open_pdu(&grd_open(0)));
        quiet(mic.process(CH, &version_pdu(2)));
        quiet(mic.process(CH, &formats_pdu(&formats)));
        quiet(mic.process(CH, &open_pdu(&grd_open(1))));
        assert_eq!(mic.open_format(), Some(&mic_format(2, 44_100)));
    }

    #[test]
    fn a_clients_pdu_or_a_malformed_one_from_the_server_is_ignored() {
        let mut mic = open_at(&[pcm(2, 44_100)], 0);
        for message in [
            vec![],
            vec![0x09],
            OPEN_REPLY_OK.to_vec(),
            INCOMING_DATA.to_vec(),
            hex(DATA_4_2_2),
            vec![MSG_SNDIN_FORMATCHANGE, 0],
        ] {
            let out = mic.process(CH, &message);
            assert!(out.sends.is_empty() && out.events.is_empty(), "{out:?}");
        }
        assert_eq!(mic.open_format(), Some(&mic_format(2, 44_100)));
    }

    #[test]
    fn a_message_or_a_close_of_another_channel_is_not_the_handlers() {
        let mut mic = AudioInput::new();
        assert!(mic.process(CH, &version_pdu(2)).sends.is_empty());
        mic.opened(CH);
        assert!(mic.process(CH + 1, &version_pdu(2)).sends.is_empty());
        let out = mic.closed(CH + 1);
        assert!(out.events.is_empty());
        assert_eq!(mic.process(CH, &version_pdu(2)).sends.len(), 1);
    }

    /// A server that opens the channel again without closing it has lost the
    /// first: the client closes that one (MS-RDPEDYC 3.2.5.2), the frontend
    /// hears it closed, and the new one starts from its Version.
    #[test]
    fn a_second_channel_replaces_the_first() {
        let mut mic = open_at(&[pcm(2, 44_100)], 0);
        let out = mic.opened(CH + 1);
        assert_eq!(out.closes, [CH]);
        assert_eq!(out.events, [MicEvent::Closed]);
        assert!(out.sends.is_empty());
        assert!(!mic.ready());
        assert_eq!(mic.open_format(), None);
        assert!(mic.process(CH, &version_pdu(2)).sends.is_empty());
        assert_eq!(
            sent(&mic.process(CH + 1, &version_pdu(2))),
            [(CH + 1, ClientPdu::Version(2))]
        );
        // The first's close, when it comes, is no longer the handler's.
        assert!(mic.closed(CH).events.is_empty());
    }

    // ── The packets ────────────────────────────────────────────────────────

    #[test]
    fn nothing_is_sent_before_an_open_or_after_a_close() {
        let mut mic = AudioInput::new();
        assert!(mic.data(&[0; 4]).sends.is_empty());
        let mut mic = agreed(&[pcm(2, 44_100)]);
        assert!(mic.data(&[0; 4]).sends.is_empty());
        let mut mic = open_at(&[pcm(2, 44_100)], 0);
        mic.closed(CH);
        assert!(mic.data(&[0; 4]).sends.is_empty());
    }

    /// Only whole frames go: the page cuts the packets, and a packet that is
    /// not whole frames is dropped with one debug line, however many come.
    #[test]
    fn a_packet_of_part_of_a_frame_is_dropped_with_one_debug_line() {
        test_log::install();
        let mut mic = open_at(&[pcm(2, 44_100)], 0);
        for len in [1, 2, 3, 5, 1763] {
            assert!(mic.data(&vec![0; len]).sends.is_empty(), "{len}");
        }
        assert!(mic.data(&[]).sends.is_empty());
        assert_eq!(mic.data(&[0; 8]).sends.len(), 2);
        let lines: Vec<_> = test_log::records()
            .into_iter()
            .filter(|(_, line)| line.contains("whole number"))
            .collect();
        assert_eq!(lines.len(), 1, "{lines:?}");
        assert_eq!(lines[0].0, log::Level::Debug);
    }

    // ── Bounds and privacy ─────────────────────────────────────────────────

    /// A warning for each of the first 16 messages a channel ignores, then
    /// one line at its close counting the rest.
    #[test]
    fn the_warnings_of_ignored_messages_are_bounded() {
        test_log::install();
        log::warn!("[rdpeai] capture check");
        assert!(
            test_log::records()
                .iter()
                .any(|(_, l)| l == "[rdpeai] capture check"),
            "the capture is not live"
        );
        test_log::install();
        let mut mic = AudioInput::new();
        mic.opened(CH);
        for _ in 0..100 {
            mic.process(CH, &[0x09]);
        }
        mic.closed(CH);
        let warnings: Vec<String> = test_log::records()
            .into_iter()
            .filter(|(level, _)| *level == log::Level::Warn)
            .map(|(_, line)| line)
            .collect();
        assert_eq!(warnings.len(), 17, "{warnings:?}");
        assert!(
            warnings[16].contains("84 more warnings"),
            "{}",
            warnings[16]
        );
    }

    /// A packet's bytes are the person's microphone: no form of them is in
    /// a line of any level or in a `Debug` of what the handler answers.
    #[test]
    fn no_packet_byte_is_logged_or_printed() {
        test_log::install();
        log::trace!("[rdpeai] capture check");
        assert!(
            test_log::records()
                .iter()
                .any(|(_, l)| l == "[rdpeai] capture check"),
            "the capture is not live"
        );
        // An ASCII packet, so that every form a dump or `{:?}` prints of its
        // bytes is one of `marker_forms`'.
        let marker = "MICROPHONESOUNDS";
        let mut mic = open_at(&[pcm(2, 44_100), pcm(1, 16_000)], 0);
        let mut printed = String::new();
        for packet in [
            marker.as_bytes(),
            &marker.as_bytes()[..15],
            &marker.as_bytes()[..6],
        ] {
            let out = mic.data(packet);
            printed.push_str(&format!("{out:?}"));
        }
        printed.push_str(&format!("{:?}", mic.process(CH, &format_change_pdu(1))));
        printed.push_str(&format!("{:?}", mic.data(&marker.as_bytes()[..15])));
        printed.push_str(&format!("{:?}", mic.closed(CH)));
        let lines: Vec<String> = test_log::records().into_iter().map(|(_, l)| l).collect();
        for form in crate::testing::marker_forms(marker) {
            assert!(!printed.contains(&form), "{form:?} in {printed}");
            for line in &lines {
                assert!(!line.contains(&form), "{form:?} in {line}");
            }
        }
        assert!(
            printed.contains("(7, 17)"),
            "the lengths are printed: {printed}"
        );
    }

    // ── Properties ─────────────────────────────────────────────────────────

    fn wave_format() -> impl Strategy<Value = WaveFormat> {
        (
            any::<u16>(),
            any::<u16>(),
            any::<u32>(),
            any::<u32>(),
            any::<u16>(),
            any::<u16>(),
            proptest::collection::vec(any::<u8>(), 0..30),
        )
            .prop_map(
                |(tag, channels, rate, avg, align, bits, extra)| WaveFormat {
                    tag,
                    channels,
                    samples_per_sec: rate,
                    avg_bytes_per_sec: avg,
                    block_align: align,
                    bits_per_sample: bits,
                    extra_data: extra,
                },
            )
    }

    /// A format as servers list them: mostly ones this client makes.
    fn listed_format() -> impl Strategy<Value = WaveFormat> {
        prop_oneof![
            3 => (1u16..=2, prop::sample::select(vec![8000u32, 16_000, 44_100, 48_000]))
                .prop_map(|(c, r)| pcm(c, r)),
            1 => wave_format(),
        ]
    }

    /// An Open as `read` takes it: an extensible capture format is 22 bytes
    /// of extra data (2.2.2.3).
    fn open() -> impl Strategy<Value = Open> {
        (any::<u32>(), any::<u32>(), wave_format()).prop_map(|(frames, index, mut capture)| {
            if capture.tag == WAVE_FORMAT_EXTENSIBLE {
                capture.extra_data.resize(EXTENSIBLE_LEN, 0);
            }
            Open {
                frames_per_packet: frames,
                initial_format: index,
                capture,
            }
        })
    }

    /// A message a server might send: its PDUs with any fields, mostly
    /// plausible ones, then the same cut short or with a byte changed, then
    /// any bytes at all.
    fn server_message() -> impl Strategy<Value = Vec<u8>> {
        let pdu = prop_oneof![
            (0u32..4).prop_map(version_pdu),
            any::<u32>().prop_map(version_pdu),
            proptest::collection::vec(listed_format(), 0..5).prop_map(|f| formats_pdu(&f)),
            (
                0u32..3,
                prop::sample::select(vec![0u32, 441, 48_000, 48_001])
            )
                .prop_map(|(i, frames)| open_pdu(&Open {
                    frames_per_packet: frames,
                    ..grd_open(i)
                })),
            open().prop_map(|o| open_pdu(&o)),
            (0u32..4).prop_map(format_change_pdu),
            any::<u32>().prop_map(format_change_pdu),
        ]
        .boxed();
        prop_oneof![
            4 => pdu.clone(),
            1 => (pdu.clone(), any::<prop::sample::Index>())
                .prop_map(|(p, at)| p[..at.index(p.len())].to_vec()),
            1 => (pdu, any::<prop::sample::Index>(), any::<u8>()).prop_map(|(mut p, at, b)| {
                let i = at.index(p.len());
                p[i] = b;
                p
            }),
            1 => proptest::collection::vec(any::<u8>(), 0..40),
        ]
    }

    #[derive(Clone, Debug)]
    enum Step {
        Opened(u32),
        Closed(u32),
        Message(u32, Vec<u8>),
        Data(usize),
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            1 => (1u32..=3).prop_map(Step::Opened),
            1 => (1u32..=3).prop_map(Step::Closed),
            8 => (1u32..=3, server_message()).prop_map(|(c, m)| Step::Message(c, m)),
            3 => (0usize..2000).prop_map(Step::Data),
        ]
    }

    proptest! {
        #[test]
        fn read_never_panics_and_holds_no_more_than_its_message(
            message in proptest::collection::vec(any::<u8>(), 0..300),
        ) {
            match read(&message) {
                Ok(ServerPdu::Formats(pdu)) => {
                    let held: usize = pdu.formats.iter().map(|f| 18 + f.extra_data.len()).sum();
                    prop_assert!(held + 9 + pdu.extra_len <= message.len());
                }
                Ok(ServerPdu::Open(open)) => {
                    prop_assert!(open.capture.extra_data.len() + 27 <= message.len());
                }
                _ => {}
            }
        }

        #[test]
        fn read_client_never_panics(message in proptest::collection::vec(any::<u8>(), 0..300)) {
            let _ = read_client(&message);
        }

        #[test]
        fn extensible_read_never_panics(extra in proptest::collection::vec(any::<u8>(), 0..40)) {
            if let Some(e) = Extensible::read(&extra) {
                prop_assert_eq!(e.write(), &extra[..EXTENSIBLE_LEN]);
            }
        }

        #[test]
        fn a_version_round_trips_both_ways(version in any::<u32>()) {
            let pdu = version_pdu(version);
            prop_assert_eq!(read(&pdu), Ok(ServerPdu::Version(version)));
            prop_assert_eq!(read_client(&pdu), Some(ClientPdu::Version(version)));
        }

        #[test]
        fn a_format_change_round_trips_both_ways(index in any::<u32>()) {
            let pdu = format_change_pdu(index);
            prop_assert_eq!(read(&pdu), Ok(ServerPdu::FormatChange(index)));
            prop_assert_eq!(read_client(&pdu), Some(ClientPdu::FormatChange(index)));
        }

        #[test]
        fn an_open_reply_round_trips(result in any::<u32>()) {
            let pdu = open_reply_pdu(result);
            prop_assert_eq!(read_client(&pdu), Some(ClientPdu::OpenReply(result)));
        }

        #[test]
        fn a_data_pdu_round_trips(packet in proptest::collection::vec(any::<u8>(), 0..300)) {
            let pdu = data_pdu(&packet);
            prop_assert_eq!(read_client(&pdu), Some(ClientPdu::Data(&packet)));
        }

        #[test]
        fn sound_formats_round_trip_both_ways(
            formats in proptest::collection::vec(wave_format(), 0..6),
            size_field in any::<u32>(),
            extra in proptest::collection::vec(any::<u8>(), 0..40),
        ) {
            let from_server = server_formats_with(&formats, size_field, &extra);
            prop_assert_eq!(
                read(&from_server),
                Ok(ServerPdu::Formats(SoundFormats {
                    formats: formats.clone(),
                    size_field,
                    extra_len: extra.len(),
                }))
            );
            let from_client = formats_pdu(&formats);
            prop_assert_eq!(read_client(&from_client), Some(formats_answer(&formats)));
        }

        #[test]
        fn an_open_round_trips(open in open()) {
            let pdu = open_pdu(&open);
            prop_assert_eq!(read(&pdu), Ok(ServerPdu::Open(open)));
        }

        /// Whatever the server sends after whatever came before, the handler
        /// answers only on the channel it holds, closes only one it held,
        /// sends only well-formed client PDUs, is open only once ready, and
        /// sends a packet as exactly an Incoming Data PDU and a Data PDU.
        #[test]
        fn the_handler_takes_any_sequence(steps in proptest::collection::vec(step(), 0..40)) {
            let mut mic = AudioInput::new();
            let mut held: Option<u32> = None;
            for step in steps {
                let before = held;
                let out = match &step {
                    Step::Opened(ch) => { held = Some(*ch); mic.opened(*ch) }
                    Step::Closed(ch) => {
                        if held == Some(*ch) { held = None; }
                        mic.closed(*ch)
                    }
                    Step::Message(ch, message) => mic.process(*ch, message),
                    Step::Data(len) => {
                        let packet = vec![0x33; *len];
                        let open = mic.open_format().cloned();
                        let out = mic.data(&packet);
                        if out.sends.is_empty() {
                            prop_assert!(
                                open.is_none()
                                    || packet.is_empty()
                                    || packet.len() % usize::from(open.unwrap().block_align) != 0
                            );
                        } else {
                            let mut data = vec![MSG_SNDIN_DATA];
                            data.extend_from_slice(&packet);
                            prop_assert_eq!(
                                &out.sends,
                                &vec![(held.unwrap(), INCOMING_DATA.to_vec()), (held.unwrap(), data)]
                            );
                        }
                        out
                    }
                };
                for (ch, pdu) in &out.sends {
                    prop_assert_eq!(Some(*ch), held, "{:?}", step);
                    prop_assert!(read_client(pdu).is_some(), "{:02x?}", pdu);
                }
                for ch in &out.closes {
                    prop_assert_eq!(Some(*ch), before);
                    prop_assert_ne!(Some(*ch), held);
                }
                if mic.open_format().is_some() {
                    prop_assert!(mic.ready());
                }
            }
        }
    }

    #[test]
    fn mic_output_prints_lengths() {
        let out = MicOutput {
            sends: vec![(CH, vec![0xab; 5])],
            closes: vec![],
            events: vec![MicEvent::Closed],
        };
        let printed = format!("{out:?}");
        assert!(printed.contains("(7, 5)"), "{printed}");
        assert!(!printed.contains("171"), "{printed}");
    }
}
