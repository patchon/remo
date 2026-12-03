//! A microphone of this computer's in the session: MS-RDPEAI, the Audio Input
//! Redirection Virtual Channel Extension
//! (`docs/design/2026-12-03-camera-microphone-and-usb.md`).
//!
//! The server opens [`CHANNEL`] only for a client whose Client Info PDU sets
//! `INFO_AUDIOCAPTURE`. [`AudioInput`] is sans-I/O: `drdynvc` routes the
//! channel's data here and wraps what it answers in DVC PDUs.
//!
//! What a microphone carries is the person's (CLAUDE.md, Devices from this
//! computer): a packet's bytes are never logged, and [`MicOutput`]'s `Debug`
//! prints lengths.

/// The channel's name (MS-RDPEAI 2.1).
pub const CHANNEL: &str = "AUDIO_INPUT";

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
        /// Frames a packet.
        frames_per_packet: u32,
    },
    /// The server asks for another format of the agreed list.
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

/// The audio input channel (MS-RDPEAI 3.2, the client's side).
#[derive(Default)]
pub struct AudioInput {}

impl AudioInput {
    /// A handler with no channel open.
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether a channel the server opens by this name is the handler's.
    pub fn wants(&self, name: &str) -> bool {
        name == CHANNEL
    }

    /// The server opened the channel on `channel`.
    pub fn opened(&mut self, _channel: u32) -> MicOutput {
        MicOutput::default()
    }

    /// One whole message of `channel`.
    pub fn process(&mut self, _channel: u32, _data: &[u8]) -> MicOutput {
        MicOutput::default()
    }

    /// `channel` closed.
    pub fn closed(&mut self, _channel: u32) -> MicOutput {
        MicOutput::default()
    }

    /// Whether versions and formats are agreed.
    pub fn ready(&self) -> bool {
        false
    }

    /// The format packets go in now, between an Open and the channel's
    /// close.
    pub fn open_format(&self) -> Option<&MicFormat> {
        None
    }

    /// One packet of sound in the open format: an Incoming Data PDU and a
    /// Data PDU (MS-RDPEAI 2.2.3.1, 2.2.3.2). Nothing while not open.
    pub fn data(&mut self, _bytes: &[u8]) -> MicOutput {
        MicOutput::default()
    }
}
