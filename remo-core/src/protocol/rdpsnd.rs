//! Audio output (MS-RDPEA), server to client.
//!
//! The `rdpsnd` static virtual channel. The two sides agree on a list of wave
//! formats up front, then the server sends WAVE PDUs referring to a format by
//! index; each one has to be confirmed or the server stops sending. It
//! offers back PCM always and Opus when the login asked for it
//! ([`crate::client::LoginOptions::audio_opus`]); a format this side cannot
//! handle is not offered, and core never decodes — a compressed block is
//! handed up as one packet for the frontend to decode
//! (`docs/design/2026-11-01-sound-settings.md`).

use crate::core::lines::{log_per_message, PerMessage};

// PDU type codes
const SNDC_CLOSE: u8 = 0x01;
const SNDC_WAVE: u8 = 0x02;
const SNDC_WAVECONFIRM: u8 = 0x05;
const SNDC_TRAINING: u8 = 0x06;
const SNDC_FORMATS: u8 = 0x07;
const SNDC_QUALITYMODE: u8 = 0x0C;
const SNDC_WAVE2: u8 = 0x0D;

const WAVE_FORMAT_PCM: u16 = 0x0001;
/// Opus (RFC 6716) over `rdpsnd`, FreeRDP's `WAVE_FORMAT_OPUS`
/// (`libfreerdp/codec/audio.h`); gnome-remote-desktop offers it at 48 kHz
/// stereo. Offered back only when the caller sets
/// [`crate::client::LoginOptions::audio_opus`] (the frontend can decode it):
/// core never decodes, it hands each block up as one Opus packet
/// (`docs/design/2026-11-01-sound-settings.md`).
const WAVE_FORMAT_OPUS: u16 = 0x704F;
const TSSNDCAPS_ALIVE: u32 = 0x00000001;
const RDPSND_VERSION_MAJOR: u16 = 0x08;

/// The most audio formats this client announces back to the server.
///
/// The server's Server Audio Formats PDU (MS-RDPEA 2.2.2.1) is its own to
/// size, and the Client Audio Formats reply has to describe itself in a
/// UINT16 wNumberOfFormats and a UINT16 BodySize. Echoing an unbounded list
/// could outgrow both. Only one format is ever used -- the server picks it
/// by index -- so a short list costs nothing.
const MAX_CLIENT_FORMATS: usize = 32;
const DYNAMIC_QUALITY: u16 = 0x0000;

/// The wire codec a block's `data` is in.
///
/// Core never decodes audio; the codec tells a frontend how to. A format is
/// offered back during the handshake only when this side can handle it, so an
/// event never names a codec the login did not ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AudioCodec {
    /// Uncompressed PCM: `bits_per_sample`-bit samples interleaved by channel.
    Pcm,
    /// One Opus packet (RFC 6716), to be decoded to PCM by the frontend (e.g.
    /// WebCodecs' `AudioDecoder`). Offered only when
    /// [`crate::client::LoginOptions::audio_opus`] is set and the server
    /// offered Opus; the sample rate and channel count come from the format,
    /// the frame size from the packet itself.
    Opus,
}

/// Describes an audio stream delivered to the application.
#[derive(Clone)]
pub struct AudioFormat {
    /// Number of interleaved channels: 1 for mono, 2 for stereo. Samples in a
    /// PCM block alternate between channels; for Opus it is the decoded
    /// stream's channel count.
    pub channels: u16,
    /// Samples per second per channel, e.g. 44100 or 48000.
    pub sample_rate: u32,
    /// Bits in one sample of one channel: 8 (unsigned) or 16 (signed
    /// little-endian), which is what PCM over `rdpsnd` uses. One PCM frame is
    /// therefore `channels * bits_per_sample / 8` bytes. For a compressed
    /// codec it is the nominal decoded width and is not the block's shape.
    pub bits_per_sample: u16,
    /// How `data` is encoded. [`AudioCodec::Pcm`] unless the login asked for
    /// a compressed codec and the server chose it.
    pub codec: AudioCodec,
}

/// A block of audio to be played.
pub struct AudioEvent {
    /// The format `data` is in. It can change between events if the server
    /// switches format, so a sink has to check it rather than latch it once.
    pub format: AudioFormat,
    /// The audio bytes: interleaved PCM samples for [`AudioCodec::Pcm`], or
    /// one encoded packet for a compressed codec. Not necessarily a whole
    /// number of PCM frames — the block boundary is the server's. May be
    /// empty.
    pub data: Vec<u8>,
}

/// An AUDIO_FORMAT (MS-RDPEA 2.2.2.1.1, a WAVEFORMATEX with its extra data).
///
/// Its reader and writer, [`unpack`](Self::unpack) and [`pack`](Self::pack),
/// are the only ones in the tree: MS-RDPEAI's Sound Formats PDU (2.2.2.2)
/// lists the same structure, and the microphone's handler
/// (`protocol::rdpeai`) reads and writes it through these, since a second
/// copy of a parser of the same bytes drifts (CLAUDE.md, One copy of each
/// rule).
#[derive(Clone)]
// Test-only: proptest prints the generated formats on failure and the
// round-trip tests compare them whole.
#[cfg_attr(test, derive(Debug, PartialEq, Eq))]
pub(crate) struct WaveFormat {
    /// `wFormatTag`: 0x0001 for PCM.
    pub(crate) tag: u16,
    /// `nChannels`.
    pub(crate) channels: u16,
    /// `nSamplesPerSec`.
    pub(crate) samples_per_sec: u32,
    /// `nAvgBytesPerSec`.
    pub(crate) avg_bytes_per_sec: u32,
    /// `nBlockAlign`.
    pub(crate) block_align: u16,
    /// `wBitsPerSample`.
    pub(crate) bits_per_sample: u16,
    /// `data`, `cbSize` bytes of it.
    pub(crate) extra_data: Vec<u8>,
}

impl WaveFormat {
    /// How a block in this format is encoded. The one place a format tag
    /// becomes an [`AudioCodec`].
    fn codec(&self) -> AudioCodec {
        match self.tag {
            WAVE_FORMAT_OPUS => AudioCodec::Opus,
            _ => AudioCodec::Pcm,
        }
    }

    /// The format as the wire has it: the 18 bytes of WAVEFORMATEX, its
    /// `cbSize` included, then the extra data.
    pub(crate) fn pack(&self) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&self.tag.to_le_bytes());
        b.extend_from_slice(&self.channels.to_le_bytes());
        b.extend_from_slice(&self.samples_per_sec.to_le_bytes());
        b.extend_from_slice(&self.avg_bytes_per_sec.to_le_bytes());
        b.extend_from_slice(&self.block_align.to_le_bytes());
        b.extend_from_slice(&self.bits_per_sample.to_le_bytes());
        // cbSize is a UINT16 (MS-RDPEA 2.2.2.1.1, WAVEFORMATEX), and this
        // vector was read out of one by `unpack`, so it fits by construction.
        b.extend_from_slice(
            &u16::try_from(self.extra_data.len())
                .unwrap_or(u16::MAX)
                .to_le_bytes(),
        );
        b.extend_from_slice(&self.extra_data);
        b
    }

    /// The format that starts at `offset` of `data`, and where it ends; or
    /// `None` when `data` ends before its 18 bytes or before the `cbSize`
    /// bytes of extra data it announces.
    pub(crate) fn unpack(data: &[u8], offset: usize) -> Option<(WaveFormat, usize)> {
        if data.len() < offset + 18 {
            return None;
        }
        let tag = u16::from_le_bytes([data[offset], data[offset + 1]]);
        let channels = u16::from_le_bytes([data[offset + 2], data[offset + 3]]);
        let samples_per_sec = u32::from_le_bytes([
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ]);
        let avg_bytes_per_sec = u32::from_le_bytes([
            data[offset + 8],
            data[offset + 9],
            data[offset + 10],
            data[offset + 11],
        ]);
        let block_align = u16::from_le_bytes([data[offset + 12], data[offset + 13]]);
        let bits_per_sample = u16::from_le_bytes([data[offset + 14], data[offset + 15]]);
        let cb_size = u16::from_le_bytes([data[offset + 16], data[offset + 17]]) as usize;
        let end = offset + 18 + cb_size;
        if end > data.len() {
            return None;
        }
        let extra_data = data[offset + 18..end].to_vec();
        Some((
            WaveFormat {
                tag,
                channels,
                samples_per_sec,
                avg_bytes_per_sec,
                block_align,
                bits_per_sample,
                extra_data,
            },
            end,
        ))
    }
}

/// Stateful RDPSND handler. Feed MCS channel payloads (after virtual-channel
/// fragment reassembly) to `process_data`; send any returned bytes back on the
/// rdpsnd MCS channel.
pub struct RdpsndHandler {
    server_formats: Vec<WaveFormat>,
    client_format_indices: Vec<usize>,
    active_format_index: Option<usize>,
    wave_timestamp: u16,
    wave_block_no: u8,
    pending_wave: Vec<u8>,
    expecting_wave: bool,
    /// Whether a wave naming no format has been warned of: once a session.
    warned_format: bool,
    /// Whether to offer Opus back when the server offers it, from
    /// [`crate::client::LoginOptions::audio_opus`]. Off by default: a frontend
    /// that cannot decode Opus is given PCM.
    announce_opus: bool,
}

impl Default for RdpsndHandler {
    fn default() -> Self {
        Self::new()
    }
}

impl RdpsndHandler {
    /// A handler before the format handshake has run: it has no formats and
    /// will produce no audio until the server has sent its list and this side
    /// has answered.
    pub fn new() -> Self {
        RdpsndHandler {
            server_formats: Vec::new(),
            client_format_indices: Vec::new(),
            active_format_index: None,
            wave_timestamp: 0,
            wave_block_no: 0,
            pending_wave: Vec::new(),
            expecting_wave: false,
            warned_format: false,
            announce_opus: false,
        }
    }

    /// Offer Opus (`WAVE_FORMAT_OPUS`) back when the server offers it, because
    /// the frontend can decode it. Set from the login's
    /// [`crate::client::LoginOptions::audio_opus`] before the format handshake
    /// runs; off means PCM only, as before.
    pub fn set_announce_opus(&mut self, yes: bool) {
        self.announce_opus = yes;
    }

    /// Whether a format is agreed with the server on this channel: whether
    /// the last Client Audio Formats and Version PDU this handler answered
    /// with listed one (MS-RDPEA 2.2.2.2), which is the list of formats
    /// common to both sides that all audio is sent in (1.3.2.1, 2.2.2).
    /// The list is replaced only by the answer to a new Server Audio
    /// Formats PDU, so a Close PDU leaves it.
    pub(crate) fn agreed(&self) -> bool {
        !self.client_format_indices.is_empty()
    }

    /// A message on this channel was lost on the way, in the reassembly of
    /// its chunks. A WaveInfo's Wave PDU (MS-RDPEA 2.2.3.4) is the one
    /// message read by its place rather than its header, so if one was
    /// awaited it is the message lost, and the next is read as a PDU of
    /// its own: kept waiting, the handler would play the next PDU as the
    /// lost wave, confirm it under that wave's timestamp, and read the
    /// wave after it as a PDU (audit 2026-10-22, BUG-023). The lost wave is
    /// not confirmed, since nothing of it was played.
    pub(crate) fn message_lost(&mut self) {
        if self.expecting_wave {
            log::warn!(
                "[rdpsnd] the Wave PDU of block {} was lost on the way, not played",
                self.wave_block_no
            );
        }
        self.expecting_wave = false;
        self.pending_wave.clear();
    }

    /// Process a reassembled RDPSND PDU. Returns `(response_bytes, Option<AudioEvent>)`.
    /// The caller must send `response_bytes` on the rdpsnd channel.
    pub fn process_data(&mut self, data: &[u8]) -> (Vec<u8>, Option<AudioEvent>) {
        // If we are waiting for the SNDC_WAVE body PDU, the entire next data is the body.
        if self.expecting_wave {
            return self.process_wave_body(data);
        }

        if data.len() < 4 {
            return (Vec::new(), None);
        }

        let msg_type = data[0];
        // data[1] is bPad
        let body_size = u16::from_le_bytes([data[2], data[3]]) as usize;
        let body_end = (4 + body_size).min(data.len());
        let body = &data[4..body_end];

        log::trace!(
            "[rdpsnd] recv msgType=0x{:02x} bodySize={}",
            msg_type,
            body_size
        );

        match msg_type {
            SNDC_FORMATS => self.process_server_formats(body),
            SNDC_TRAINING => self.process_training(body),
            SNDC_WAVE => {
                self.process_wave_info(body);
                (Vec::new(), None)
            }
            SNDC_WAVE2 => self.process_wave2(body),
            SNDC_CLOSE => {
                log::debug!("[rdpsnd] SNDC_CLOSE: audio channel closed by server");
                (Vec::new(), None)
            }
            _ => {
                log::debug!("[rdpsnd] unhandled msgType=0x{:02x}", msg_type);
                (Vec::new(), None)
            }
        }
    }

    fn process_server_formats(&mut self, body: &[u8]) -> (Vec<u8>, Option<AudioEvent>) {
        if body.len() < 20 {
            log::warn!("[rdpsnd] Server Formats PDU too short");
            return (Vec::new(), None);
        }
        let num_formats = u16::from_le_bytes([body[14], body[15]]) as usize;
        let server_version = u16::from_le_bytes([body[17], body[18]]);

        log::debug!(
            "[rdpsnd] Server Formats: version={} numFormats={}",
            server_version,
            num_formats
        );

        let mut offset = 20;
        self.server_formats.clear();
        // An index into the old list means nothing in the new one (CH-18).
        self.active_format_index = None;
        // A line a format for the first 16, then one counting the rest: the
        // body holds up to 3,639 of them (BUG-006, R2-14).
        let mut lines = PerMessage::default();
        for i in 0..num_formats {
            match WaveFormat::unpack(body, offset) {
                Some((fmt, new_offset)) => {
                    log_per_message!(
                        lines,
                        Debug,
                        "server format",
                        "[rdpsnd] server format[{}]: tag=0x{:04x} {}Hz {}ch {}bit",
                        i,
                        fmt.tag,
                        fmt.samples_per_sec,
                        fmt.channels,
                        fmt.bits_per_sample
                    );
                    self.server_formats.push(fmt);
                    offset = new_offset;
                }
                None => break,
            }
        }
        lines.finish("rdpsnd");

        // Offer back the formats this side can play, Opus first when the
        // caller can decode it and the server offered it, then PCM. The
        // server picks one by its index into this reply, and offering Opus
        // ahead of PCM is how grd is led to choose it (it prefers AAC >
        // Opus > PCM among a client's list; MS-RDPEA 2.2.2.1,
        // docs/design/2026-11-01-sound-settings.md). A rate of 0 names no
        // stream any sink can play (Web Audio's createBuffer MUST throw for
        // it), so it is never offered back (BUG-008).
        self.client_format_indices.clear();
        if self.announce_opus {
            for (i, f) in self.server_formats.iter().enumerate() {
                // Opus is 48 kHz stereo from grd, but take the server's rate
                // and channel count; the decoder reads the frame size from
                // the packet itself (RFC 6716).
                if f.tag == WAVE_FORMAT_OPUS
                    && (f.channels == 1 || f.channels == 2)
                    && f.samples_per_sec > 0
                    && self.client_format_indices.len() < MAX_CLIENT_FORMATS
                {
                    self.client_format_indices.push(i);
                }
            }
        }
        for (i, f) in self.server_formats.iter().enumerate() {
            if f.tag == WAVE_FORMAT_PCM
                && (f.bits_per_sample == 8 || f.bits_per_sample == 16)
                && (f.channels == 1 || f.channels == 2)
                && f.samples_per_sec > 0
            {
                if self.client_format_indices.len() == MAX_CLIENT_FORMATS {
                    log::warn!(
                        "[rdpsnd] server offered more than {} supported formats, \
                         announcing the first {}",
                        MAX_CLIENT_FORMATS,
                        MAX_CLIENT_FORMATS
                    );
                    break;
                }
                self.client_format_indices.push(i);
            }
        }

        if self.client_format_indices.is_empty() {
            log::warn!("[rdpsnd] no supported audio format found");
        }

        let resp = self.build_client_formats(server_version);
        (resp, None)
    }

    fn build_client_formats(&self, server_version: u16) -> Vec<u8> {
        let version = server_version.min(RDPSND_VERSION_MAJOR);

        let mut format_data = Vec::new();
        for &idx in &self.client_format_indices {
            format_data.extend_from_slice(&self.server_formats[idx].pack());
        }

        // Header: dwFlags(4)+dwVolume(4)+dwPitch(4)+wDGramPort(2)+wNumberOfFormats(2)
        //         +cLastBlockConfirmed(1)+wVersion(2)+bPad(1)
        let mut hdr = Vec::new();
        hdr.extend_from_slice(&TSSNDCAPS_ALIVE.to_le_bytes()); // dwFlags
        hdr.extend_from_slice(&0u32.to_le_bytes()); // dwVolume
        hdr.extend_from_slice(&0u32.to_le_bytes()); // dwPitch
        hdr.extend_from_slice(&0u16.to_le_bytes()); // wDGramPort
                                                    // wNumberOfFormats is bounded by MAX_CLIENT_FORMATS. The BodySize
                                                    // below is bounded by the formats' own sizes, which came in a
                                                    // server PDU whose bodySize was a u16 (CH-61).
        hdr.extend_from_slice(
            &u16::try_from(self.client_format_indices.len())
                .unwrap_or(u16::MAX)
                .to_le_bytes(),
        );
        hdr.push(0); // cLastBlockConfirmed
        hdr.extend_from_slice(&version.to_le_bytes()); // wVersion
        hdr.push(0); // bPad

        let body: Vec<u8> = hdr.iter().chain(format_data.iter()).cloned().collect();

        let mut pdu = Vec::new();
        pdu.push(SNDC_FORMATS);
        pdu.push(0); // bPad
        pdu.extend_from_slice(&u16::try_from(body.len()).unwrap_or(u16::MAX).to_le_bytes());
        pdu.extend_from_slice(&body);

        log::debug!(
            "[rdpsnd] sending Client Formats: version={} numFormats={}",
            version,
            self.client_format_indices.len()
        );

        // Quality Mode (MS-RDPEA 2.2.2.3) is for both sides at version 6 or
        // later (CH-45); Windows, which is, waits ~10 s without it.
        let mut out = pdu;
        if version >= 6 {
            out.extend_from_slice(&self.build_quality_mode());
        }
        out
    }

    fn build_quality_mode(&self) -> Vec<u8> {
        let mut pdu = Vec::new();
        pdu.push(SNDC_QUALITYMODE);
        pdu.push(0); // bPad
        pdu.extend_from_slice(&4u16.to_le_bytes()); // bodySize
        pdu.extend_from_slice(&DYNAMIC_QUALITY.to_le_bytes()); // wQualityMode
        pdu.extend_from_slice(&0u16.to_le_bytes()); // Reserved
        pdu
    }

    fn process_training(&self, body: &[u8]) -> (Vec<u8>, Option<AudioEvent>) {
        if body.len() < 4 {
            return (Vec::new(), None);
        }
        let timestamp = u16::from_le_bytes([body[0], body[1]]);
        let pack_size = u16::from_le_bytes([body[2], body[3]]);
        log::debug!("[rdpsnd] training: ts={} packSize={}", timestamp, pack_size);

        let mut pdu = Vec::new();
        pdu.push(SNDC_TRAINING);
        pdu.push(0); // bPad
        pdu.extend_from_slice(&4u16.to_le_bytes()); // bodySize
        pdu.extend_from_slice(&timestamp.to_le_bytes());
        pdu.extend_from_slice(&pack_size.to_le_bytes());

        log::debug!("[rdpsnd] sent Training Confirm");
        (pdu, None)
    }

    fn process_wave_info(&mut self, body: &[u8]) {
        if body.len() < 12 {
            log::warn!("[rdpsnd] WaveInfo body too short");
            return;
        }
        let timestamp = u16::from_le_bytes([body[0], body[1]]);
        let format_no = u16::from_le_bytes([body[2], body[3]]) as usize;
        let block_no = body[4];
        let initial_data = body[8..12].to_vec(); // 4 bytes carried into next PDU

        self.wave_timestamp = timestamp;
        self.wave_block_no = block_no;
        self.pending_wave = initial_data;

        self.select_format(format_no);

        self.expecting_wave = true;
        log::trace!(
            "[rdpsnd] WaveInfo: ts={} fmt={} block={}",
            timestamp,
            format_no,
            block_no
        );
    }

    fn process_wave_body(&mut self, data: &[u8]) -> (Vec<u8>, Option<AudioEvent>) {
        self.expecting_wave = false;
        // First 4 bytes of wave body duplicate the WaveInfo header (padding); skip them.
        let audio_data: Vec<u8> = self
            .pending_wave
            .iter()
            .chain(if data.len() > 4 {
                data[4..].iter()
            } else {
                [].iter()
            })
            .cloned()
            .collect();
        self.pending_wave.clear();

        log::trace!("[rdpsnd] Wave body: {} bytes audio", audio_data.len());

        let confirm = self.build_wave_confirm(self.wave_timestamp, self.wave_block_no);
        let event = self.make_audio_event(audio_data);
        (confirm, event)
    }

    fn process_wave2(&mut self, body: &[u8]) -> (Vec<u8>, Option<AudioEvent>) {
        if body.len() < 12 {
            log::warn!("[rdpsnd] Wave2 body too short");
            return (Vec::new(), None);
        }
        let timestamp = u16::from_le_bytes([body[0], body[1]]);
        let format_no = u16::from_le_bytes([body[2], body[3]]) as usize;
        let block_no = body[4];
        let audio_data = body[12..].to_vec();

        self.select_format(format_no);

        log::trace!(
            "[rdpsnd] Wave2: ts={} fmt={} block={} dataLen={}",
            timestamp,
            format_no,
            block_no,
            audio_data.len()
        );

        let confirm = self.build_wave_confirm(timestamp, block_no);
        let event = self.make_audio_event(audio_data);
        (confirm, event)
    }

    /// The format a wave names by `wFormatNo`, an index into the Client
    /// Audio Formats this side sent. One out of range names no format: the
    /// wave is confirmed and not played, rather than played under the last
    /// one (CH-18). Warned once a session, then at `debug`, as a server
    /// that does it once does it for every wave (CH-61).
    fn select_format(&mut self, format_no: usize) {
        self.active_format_index = self.client_format_indices.get(format_no).copied();
        if self.active_format_index.is_none() {
            let count = self.client_format_indices.len();
            if std::mem::replace(&mut self.warned_format, true) {
                log::debug!("[rdpsnd] wave format index {format_no} out of range (of {count})");
            } else {
                log::warn!(
                    "[rdpsnd] wave format index {format_no} out of range (of {count}), \
                     not playing it or any like it"
                );
            }
        }
    }

    /// The Wave Confirm PDU (MS-RDPEA 2.2.3.8). `wTimeStamp` is the wave's
    /// own, echoed: the spec has the client add the time from receipt to
    /// playback, so the server can estimate latency, but core never learns
    /// when a frontend plays a wave. A deliberate deviation (CH-46): the
    /// server's estimate is always zero.
    fn build_wave_confirm(&self, timestamp: u16, block_no: u8) -> Vec<u8> {
        let mut pdu = Vec::new();
        pdu.push(SNDC_WAVECONFIRM);
        pdu.push(0); // bPad
        pdu.extend_from_slice(&4u16.to_le_bytes()); // bodySize
        pdu.extend_from_slice(&timestamp.to_le_bytes());
        pdu.push(block_no);
        pdu.push(0); // bPad
        pdu
    }

    fn make_audio_event(&self, data: Vec<u8>) -> Option<AudioEvent> {
        let idx = self.active_format_index?;
        let f = self.server_formats.get(idx)?;
        Some(AudioEvent {
            format: AudioFormat {
                channels: f.channels,
                sample_rate: f.samples_per_sec,
                bits_per_sample: f.bits_per_sample,
                codec: f.codec(),
            },
            data,
        })
    }
}

#[cfg(test)]
mod tests {
    //! Characterization tests: they pin the handler's current behaviour for
    //! every PDU type in MS-RDPEA 2.2 so later changes are deliberate.
    use super::*;
    use proptest::prelude::*;

    /// SNDPROLOG (2.2.1): msgType, bPad, bodySize, then the body.
    fn pdu(msg_type: u8, body: &[u8]) -> Vec<u8> {
        let mut out = vec![msg_type, 0];
        out.extend_from_slice(&(body.len() as u16).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    fn pcm(channels: u16, rate: u32, bits: u16) -> WaveFormat {
        WaveFormat {
            tag: WAVE_FORMAT_PCM,
            channels,
            samples_per_sec: rate,
            avg_bytes_per_sec: rate * u32::from(channels) * u32::from(bits) / 8,
            block_align: channels * bits / 8,
            bits_per_sample: bits,
            extra_data: Vec::new(),
        }
    }

    /// An Opus Server Audio Format as grd advertises it: the tag is what
    /// matters, the other WAVEFORMATEX fields are nominal (cbSize 0).
    fn opus(channels: u16, rate: u32) -> WaveFormat {
        WaveFormat {
            tag: WAVE_FORMAT_OPUS,
            channels,
            samples_per_sec: rate,
            avg_bytes_per_sec: 0,
            block_align: 0,
            bits_per_sample: 16,
            extra_data: Vec::new(),
        }
    }

    /// An AAC Server Audio Format (`WAVE_FORMAT_AAC_MS`), grd's first choice,
    /// which this client never offers back.
    fn aac(channels: u16, rate: u32) -> WaveFormat {
        WaveFormat {
            tag: 0xA106,
            ..pcm(channels, rate, 16)
        }
    }

    /// Server Audio Formats PDU body (2.2.2.1) for `formats` at `version`.
    fn server_formats_body(formats: &[WaveFormat], version: u16) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&0u32.to_le_bytes()); // dwFlags
        body.extend_from_slice(&0u32.to_le_bytes()); // dwVolume
        body.extend_from_slice(&0u32.to_le_bytes()); // dwPitch
        body.extend_from_slice(&0u16.to_le_bytes()); // wDGramPort
        body.extend_from_slice(&(formats.len() as u16).to_le_bytes());
        body.push(0); // cLastBlockConfirmed
        body.extend_from_slice(&version.to_le_bytes());
        body.push(0); // bPad
        for f in formats {
            body.extend_from_slice(&f.pack());
        }
        body
    }

    fn server_formats(formats: &[WaveFormat], version: u16) -> Vec<u8> {
        pdu(SNDC_FORMATS, &server_formats_body(formats, version))
    }

    /// Client Audio Formats (2.2.2.2) followed by Quality Mode (2.2.2.3),
    /// the exact reply the handler is expected to send.
    fn expected_client_formats(formats: &[WaveFormat], version: u16) -> Vec<u8> {
        let mut body = Vec::new();
        body.extend_from_slice(&TSSNDCAPS_ALIVE.to_le_bytes());
        body.extend_from_slice(&[0u8; 10]); // dwVolume, dwPitch, wDGramPort
        body.extend_from_slice(&(formats.len() as u16).to_le_bytes());
        body.push(0);
        body.extend_from_slice(&version.to_le_bytes());
        body.push(0);
        for f in formats {
            body.extend_from_slice(&f.pack());
        }
        let mut out = pdu(SNDC_FORMATS, &body);
        if version >= 6 {
            out.extend_from_slice(&[SNDC_QUALITYMODE, 0, 4, 0, 0, 0, 0, 0]);
        }
        out
    }

    /// WaveInfo body (2.2.3.3): wTimeStamp, wFormatNo, cBlockNo, bPad[3], Data[4].
    fn wave_info_body(ts: u16, format_no: u16, block: u8, first4: [u8; 4]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&ts.to_le_bytes());
        b.extend_from_slice(&format_no.to_le_bytes());
        b.push(block);
        b.extend_from_slice(&[0, 0, 0]);
        b.extend_from_slice(&first4);
        b
    }

    /// Wave2 body (2.2.3.10): like WaveInfo but dwAudioTimeStamp then all data.
    fn wave2_body(ts: u16, format_no: u16, block: u8, audio: &[u8]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(&ts.to_le_bytes());
        b.extend_from_slice(&format_no.to_le_bytes());
        b.push(block);
        b.extend_from_slice(&[0, 0, 0]);
        b.extend_from_slice(&0u32.to_le_bytes());
        b.extend_from_slice(audio);
        b
    }

    fn wave_confirm(ts: u16, block: u8) -> Vec<u8> {
        let mut out = vec![SNDC_WAVECONFIRM, 0, 4, 0];
        out.extend_from_slice(&ts.to_le_bytes());
        out.push(block);
        out.push(0);
        out
    }

    /// A handler that has negotiated one 16-bit stereo PCM format.
    fn negotiated() -> RdpsndHandler {
        let mut h = RdpsndHandler::new();
        let (resp, ev) = h.process_data(&server_formats(&[pcm(2, 44100, 16)], 6));
        assert!(!resp.is_empty());
        assert!(ev.is_none());
        h
    }

    #[test]
    fn default_is_a_fresh_handler() {
        let h = RdpsndHandler::default();
        assert!(h.server_formats.is_empty());
        assert!(h.client_format_indices.is_empty());
        assert_eq!(h.active_format_index, None);
        assert!(!h.expecting_wave);
    }

    #[test]
    fn pdus_shorter_than_the_prolog_are_ignored() {
        let mut h = RdpsndHandler::new();
        for n in 0..4 {
            let (resp, ev) = h.process_data(&[SNDC_TRAINING; 3][..n]);
            assert!(resp.is_empty(), "{n} bytes");
            assert!(ev.is_none());
        }
    }

    /// SNDC_CLOSE (MS-RDPEA 2.2.3.9) is a prolog with no body: four bytes
    /// are a whole PDU, read and said in its own words (cargo-mutants,
    /// 2026-10-30: `< 4` read as `<= 4` lived, and the arm's deletion fell
    /// through to the unhandled line).
    #[test]
    fn a_close_of_its_prolog_alone_is_read_as_the_close_it_is() {
        let mut h = negotiated();
        crate::test_log::install();
        let (resp, ev) = h.process_data(&pdu(SNDC_CLOSE, &[]));
        assert!(resp.is_empty());
        assert!(ev.is_none());
        let lines: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| *l == log::Level::Debug && m.starts_with("[rdpsnd]"))
            .map(|(_, m)| m)
            .collect();
        assert_eq!(
            lines,
            ["[rdpsnd] SNDC_CLOSE: audio channel closed by server"]
        );
    }

    #[test]
    fn formats_reply_lists_only_the_supported_pcm_formats_and_appends_quality_mode() {
        let offered = [
            pcm(2, 44100, 16),
            WaveFormat {
                tag: 0x0002, // ADPCM
                ..pcm(2, 22050, 4)
            },
            pcm(1, 8000, 8),
            pcm(2, 48000, 24),
            pcm(6, 48000, 16),
            WaveFormat {
                extra_data: vec![1, 2, 3],
                ..pcm(1, 16000, 16)
            },
        ];
        let mut h = RdpsndHandler::new();
        let (resp, ev) = h.process_data(&server_formats(&offered, 6));
        assert!(ev.is_none());
        assert_eq!(h.client_format_indices, vec![0, 2, 5]);
        assert_eq!(
            resp,
            expected_client_formats(
                &[offered[0].clone(), offered[2].clone(), offered[5].clone()],
                6
            )
        );
    }

    /// A PCM entry whose nSamplesPerSec is 0 names no stream any sink can
    /// play (Web Audio's createBuffer MUST throw for a rate of zero), so it
    /// is not offered back, and a Wave naming it has no format: audit
    /// 2026-10-22, BUG-008, where it reached the page and every block threw
    /// unseen.
    #[test]
    fn a_pcm_format_at_zero_samples_a_second_is_not_offered_back() {
        let offered = [pcm(2, 0, 16), pcm(2, 44100, 16)];
        let mut h = RdpsndHandler::new();
        let (resp, _) = h.process_data(&server_formats(&offered, 6));
        assert_eq!(h.client_format_indices, vec![1]);
        assert_eq!(resp, expected_client_formats(&[offered[1].clone()], 6));
    }

    /// With Opus enabled and grd's offer (AAC, Opus, PCM), the reply offers
    /// Opus first and PCM second. grd prefers AAC > Opus > PCM among a
    /// client's list, so offering Opus ahead of PCM is how it is led to
    /// choose it (docs/design/2026-11-01-sound-settings.md).
    #[test]
    fn opus_is_offered_first_then_pcm_when_enabled() {
        let offered = [aac(2, 44100), opus(2, 48000), pcm(2, 44100, 16)];
        let mut h = RdpsndHandler::new();
        h.set_announce_opus(true);
        let (resp, ev) = h.process_data(&server_formats(&offered, 8));
        assert!(ev.is_none());
        assert_eq!(h.client_format_indices, vec![1, 2]);
        assert_eq!(
            resp,
            expected_client_formats(&[offered[1].clone(), offered[2].clone()], 8)
        );
    }

    /// Opus is never offered back without the flag, even when the server
    /// offers it: PCM alone, as every login did before.
    #[test]
    fn opus_is_not_offered_when_the_login_did_not_ask_for_it() {
        let offered = [aac(2, 44100), opus(2, 48000), pcm(2, 44100, 16)];
        let mut h = RdpsndHandler::new();
        let (resp, _) = h.process_data(&server_formats(&offered, 8));
        assert_eq!(h.client_format_indices, vec![2]);
        assert_eq!(resp, expected_client_formats(&[offered[2].clone()], 8));
    }

    /// Opus enabled but none offered falls back to PCM.
    #[test]
    fn opus_enabled_with_no_opus_offered_still_takes_pcm() {
        let offered = [aac(2, 44100), pcm(1, 8000, 16)];
        let mut h = RdpsndHandler::new();
        h.set_announce_opus(true);
        h.process_data(&server_formats(&offered, 8));
        assert_eq!(h.client_format_indices, vec![1]);
    }

    /// An Opus format at zero samples a second is no stream, so it is not
    /// offered back even with Opus enabled (BUG-008, for the Opus path).
    #[test]
    fn an_opus_format_at_zero_samples_a_second_is_not_offered_back() {
        let offered = [opus(2, 0), pcm(2, 44100, 16)];
        let mut h = RdpsndHandler::new();
        h.set_announce_opus(true);
        h.process_data(&server_formats(&offered, 8));
        assert_eq!(h.client_format_indices, vec![1], "the PCM format alone");
    }

    /// After negotiating Opus, a Wave2 naming it hands the block up as one
    /// Opus packet, tagged [`AudioCodec::Opus`] with the format's rate and
    /// channels; core does not decode it.
    #[test]
    fn an_opus_wave2_is_handed_up_as_an_opus_block() {
        let offered = [aac(2, 44100), opus(2, 48000), pcm(2, 44100, 16)];
        let mut h = RdpsndHandler::new();
        h.set_announce_opus(true);
        h.process_data(&server_formats(&offered, 8));
        // format_no 0 addresses the first announced format, which is Opus.
        let packet = [0x4f, 0x01, 0x02, 0x03, 0x04];
        let (resp, ev) = h.process_data(&pdu(SNDC_WAVE2, &wave2_body(0x0102, 0, 9, &packet)));
        assert_eq!(resp, wave_confirm(0x0102, 9));
        let ev = ev.expect("an audio event");
        assert_eq!(ev.data, packet, "the block is handed up whole, not decoded");
        assert_eq!(ev.format.codec, AudioCodec::Opus);
        assert_eq!(ev.format.sample_rate, 48000);
        assert_eq!(ev.format.channels, 2);
    }

    /// A PCM block keeps [`AudioCodec::Pcm`].
    #[test]
    fn a_pcm_wave2_is_tagged_pcm() {
        let mut h = negotiated(); // 16-bit stereo PCM at 44100
        let (_, ev) = h.process_data(&pdu(SNDC_WAVE2, &wave2_body(1, 0, 1, &[1, 2, 3, 4])));
        assert_eq!(ev.expect("event").format.codec, AudioCodec::Pcm);
    }

    /// MS-RDPEA 2.2.2.2 Client Audio Formats: wNumberOfFormats is a UINT16
    /// and the SNDPROLOG BodySize in front of it (2.2.1) is another, so the
    /// echo of the server's list is capped at `MAX_CLIENT_FORMATS`. The
    /// server addresses a format by its index into this reply, so the ones
    /// past the cap are simply never offered.
    #[test]
    fn formats_reply_announces_at_most_max_client_formats() {
        let offered: Vec<WaveFormat> = (0..MAX_CLIENT_FORMATS + 8)
            .map(|i| pcm(1, 8000 + u32::try_from(i).expect("index fits"), 16))
            .collect();
        let mut h = RdpsndHandler::new();
        let (resp, ev) = h.process_data(&server_formats(&offered, 6));
        assert!(ev.is_none());
        assert_eq!(
            h.client_format_indices,
            (0..MAX_CLIENT_FORMATS).collect::<Vec<usize>>(),
            "the first MAX_CLIENT_FORMATS supported formats, in the order offered"
        );
        assert_eq!(
            resp,
            expected_client_formats(&offered[..MAX_CLIENT_FORMATS], 6)
        );
        assert_eq!(
            h.server_formats.len(),
            offered.len(),
            "the cap is on what is announced back, not on what is parsed"
        );
    }

    /// One Server Audio Formats PDU writes a line for each of its first 16
    /// formats and one counting the rest (CLAUDE.md, Logging conventions):
    /// a body of 65,535 bytes holds 3,639 formats, each a debug line in the
    /// card's Details, on the static channel and on each audio DVC, as often
    /// as the server sends one (release review 2026-11-06, R2-14).
    #[test]
    fn a_formats_pdu_writes_sixteen_format_lines_and_one_count() {
        crate::test_log::install();
        let offered: Vec<WaveFormat> = (0..40).map(|i| pcm(1, 8000 + i, 16)).collect();
        let mut h = RdpsndHandler::new();
        h.process_data(&server_formats(&offered, 6));
        let lines = crate::test_log::records_above_trace();
        let formats: Vec<&String> = lines
            .iter()
            .filter(|(level, text)| {
                *level == log::Level::Debug && text.starts_with("[rdpsnd] server format[")
            })
            .map(|(_, text)| text)
            .collect();
        assert_eq!(formats.len(), 16, "{lines:?}");
        assert_eq!(
            formats.last().map(|text| text.as_str()),
            Some("[rdpsnd] server format[15]: tag=0x0001 8015Hz 1ch 16bit")
        );
        assert!(
            lines.contains(&(
                log::Level::Debug,
                "[rdpsnd] 24 more server format lines in this message, not written".to_owned()
            )),
            "{lines:?}"
        );
        assert_eq!(h.server_formats.len(), 40, "every format is still read");
    }

    #[test]
    fn formats_reply_caps_the_version_at_eight() {
        let mut h = RdpsndHandler::new();
        let (resp, _) = h.process_data(&server_formats(&[pcm(1, 8000, 8)], 0x1234));
        assert_eq!(resp, expected_client_formats(&[pcm(1, 8000, 8)], 8));
    }

    #[test]
    fn formats_without_a_supported_pcm_format_still_reply_with_an_empty_list() {
        let mut h = RdpsndHandler::new();
        let adpcm = WaveFormat {
            tag: 0x0011,
            ..pcm(1, 8000, 4)
        };
        let (resp, _) = h.process_data(&server_formats(&[adpcm], 6));
        assert!(h.client_format_indices.is_empty());
        assert_eq!(resp, expected_client_formats(&[], 6));
    }

    #[test]
    fn formats_body_shorter_than_the_header_is_ignored() {
        let mut h = RdpsndHandler::new();
        let body = server_formats_body(&[], 6);
        let (resp, ev) = h.process_data(&pdu(SNDC_FORMATS, &body[..19]));
        assert!(resp.is_empty());
        assert!(ev.is_none());
        assert!(h.server_formats.is_empty());
    }

    #[test]
    fn formats_stop_at_the_first_truncated_entry() {
        let mut h = RdpsndHandler::new();
        let mut body = server_formats_body(&[pcm(1, 8000, 8), pcm(2, 44100, 16)], 6);
        body.truncate(20 + 18 + 5);
        let (resp, _) = h.process_data(&pdu(SNDC_FORMATS, &body));
        assert_eq!(h.server_formats.len(), 1);
        assert_eq!(resp, expected_client_formats(&[pcm(1, 8000, 8)], 6));
    }

    #[test]
    fn formats_count_larger_than_the_body_parses_what_is_there() {
        let mut h = RdpsndHandler::new();
        let mut body = server_formats_body(&[pcm(1, 8000, 8)], 6);
        body[14] = 0xff;
        body[15] = 0xff;
        h.process_data(&pdu(SNDC_FORMATS, &body));
        assert_eq!(h.server_formats.len(), 1);
    }

    #[test]
    fn a_second_formats_pdu_replaces_the_first() {
        let mut h = negotiated();
        h.process_data(&server_formats(&[pcm(1, 8000, 8), pcm(1, 22050, 16)], 6));
        assert_eq!(h.server_formats.len(), 2);
        assert_eq!(h.client_format_indices, vec![0, 1]);
    }

    /// MS-RDPEA 1.3.2.1: once the client has sent its Client Audio Formats
    /// and Version PDU, "the server and client have [...] a synchronized
    /// list of supported audio formats", in which all audio is sent
    /// (2.2.2). A format is agreed when that answer lists one: the page
    /// drew the speaker on from what Connect asked for, before any server
    /// had agreed anything (R3-11, RD-14 of
    /// docs/audit/2026-11-06-release-review/).
    #[test]
    fn a_format_is_agreed_once_the_answer_lists_one() {
        let mut h = RdpsndHandler::new();
        assert!(!h.agreed(), "nothing before the server's list");
        let (resp, _) = h.process_data(&server_formats(&[pcm(2, 44100, 16)], 6));
        assert_eq!(resp, expected_client_formats(&[pcm(2, 44100, 16)], 6));
        assert!(h.agreed());
    }

    /// An answer listing none leaves no format both sides support, so no
    /// wave can name one (3.1.1.2): nothing is agreed, the first time or
    /// after a later Server Audio Formats PDU, which restarts the protocol
    /// (3.2.5.2.1.7).
    #[test]
    fn an_answer_listing_no_format_agrees_none() {
        let adpcm = WaveFormat {
            tag: 0x0002,
            ..pcm(2, 22050, 4)
        };
        let mut h = RdpsndHandler::new();
        let (resp, _) = h.process_data(&server_formats(std::slice::from_ref(&adpcm), 6));
        assert_eq!(resp, expected_client_formats(&[], 6), "an empty answer");
        assert!(!h.agreed());

        let mut h = negotiated();
        h.process_data(&server_formats(&[adpcm], 6));
        assert!(!h.agreed(), "the later list's empty answer ends the first");
    }

    /// What does not reach the answer leaves the agreement as it was: a
    /// Server Audio Formats PDU too short to read, which is ignored (3.1.5),
    /// and a message lost on the way.
    #[test]
    fn what_is_not_answered_keeps_the_agreement() {
        let mut h = negotiated();
        let body = server_formats_body(&[], 6);
        let (resp, _) = h.process_data(&pdu(SNDC_FORMATS, &body[..19]));
        assert!(resp.is_empty(), "ignored, unanswered");
        assert!(h.agreed());
        h.message_lost();
        assert!(h.agreed());
    }

    /// A Close PDU says audio streaming has stopped (2.2.3.9); the list
    /// stays, and a wave after it plays in it, as xrdp's chansrv sends one
    /// after a Close with no new Server Audio Formats PDU
    /// (`process_pcm_message` in sesman/chansrv/sound.c): a departure from
    /// 3.2.5.2.1.7, which has a client render nothing after a Close until
    /// the server restarts the protocol. So the agreement stands through it.
    #[test]
    fn a_close_keeps_the_agreement_and_the_wave_after_it_plays() {
        let mut h = negotiated();
        h.process_data(&pdu(SNDC_CLOSE, &[]));
        assert!(h.agreed());
        let (resp, ev) = h.process_data(&pdu(SNDC_WAVE2, &wave2_body(1, 0, 1, &[5, 6])));
        assert_eq!(resp, wave_confirm(1, 1));
        assert_eq!(ev.expect("played").data, [5, 6]);
    }

    #[test]
    fn training_is_confirmed_with_the_same_timestamp_and_pack_size() {
        let mut h = RdpsndHandler::new();
        let (resp, ev) = h.process_data(&pdu(SNDC_TRAINING, &[0x34, 0x12, 0x00, 0x04]));
        assert_eq!(resp, vec![SNDC_TRAINING, 0, 4, 0, 0x34, 0x12, 0x00, 0x04]);
        assert!(ev.is_none());
    }

    #[test]
    fn training_shorter_than_four_bytes_is_ignored() {
        let mut h = RdpsndHandler::new();
        let (resp, ev) = h.process_data(&pdu(SNDC_TRAINING, &[1, 2, 3]));
        assert!(resp.is_empty());
        assert!(ev.is_none());
    }

    #[test]
    fn wave_info_then_body_yields_one_confirm_and_the_joined_audio() {
        let mut h = negotiated();
        let (resp, ev) = h.process_data(&pdu(
            SNDC_WAVE,
            &wave_info_body(0x0102, 0, 7, [0xA0, 0xA1, 0xA2, 0xA3]),
        ));
        assert!(resp.is_empty(), "WaveInfo itself is not confirmed");
        assert!(ev.is_none());
        assert!(h.expecting_wave);

        let mut body = vec![0, 0, 0, 0];
        body.extend_from_slice(&[0xB0, 0xB1, 0xB2]);
        let (resp, ev) = h.process_data(&body);
        assert_eq!(resp, wave_confirm(0x0102, 7));
        let ev = ev.expect("audio event");
        assert_eq!(ev.data, vec![0xA0, 0xA1, 0xA2, 0xA3, 0xB0, 0xB1, 0xB2]);
        assert_eq!(ev.format.channels, 2);
        assert_eq!(ev.format.sample_rate, 44100);
        assert_eq!(ev.format.bits_per_sample, 16);
        assert!(!h.expecting_wave);
        assert!(h.pending_wave.is_empty());
    }

    #[test]
    fn a_lost_message_ends_the_wait_for_a_wave_body_with_one_warning() {
        crate::test_log::install();
        let mut h = negotiated();
        h.message_lost();
        h.process_data(&pdu(
            SNDC_WAVE,
            &wave_info_body(0x0102, 0, 7, [0xA0, 0xA1, 0xA2, 0xA3]),
        ));
        h.message_lost();
        assert!(!h.expecting_wave);
        assert!(h.pending_wave.is_empty());
        let (resp, ev) = h.process_data(&pdu(SNDC_TRAINING, &[0x34, 0x12, 0x00, 0x04]));
        assert_eq!(
            resp,
            vec![SNDC_TRAINING, 0, 4, 0, 0x34, 0x12, 0x00, 0x04],
            "read as a PDU of its own"
        );
        assert!(ev.is_none());
        let warnings: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| *l == log::Level::Warn && m.starts_with("[rdpsnd]"))
            .map(|(_, m)| m)
            .collect();
        assert_eq!(
            warnings,
            ["[rdpsnd] the Wave PDU of block 7 was lost on the way, not played"],
            "one line, and none for a loss while no wave was awaited"
        );
    }

    #[test]
    fn wave_body_of_four_bytes_or_less_carries_only_the_wave_info_bytes() {
        for body_len in 0..=4 {
            let mut h = negotiated();
            h.process_data(&pdu(SNDC_WAVE, &wave_info_body(1, 0, 1, [1, 2, 3, 4])));
            let (resp, ev) = h.process_data(&vec![0xEE; body_len]);
            assert_eq!(resp, wave_confirm(1, 1), "{body_len}");
            assert_eq!(ev.expect("event").data, vec![1, 2, 3, 4], "{body_len}");
        }
    }

    #[test]
    fn the_pdu_after_wave_info_is_always_taken_as_the_body() {
        let mut h = negotiated();
        h.process_data(&pdu(SNDC_WAVE, &wave_info_body(9, 0, 2, [0; 4])));
        // Looks like a Training PDU, but arrives while a body is expected.
        let training = pdu(SNDC_TRAINING, &[1, 0, 2, 0]);
        let (resp, ev) = h.process_data(&training);
        assert_eq!(resp, wave_confirm(9, 2));
        assert_eq!(
            ev.expect("event").data,
            [[0u8; 4].as_slice(), &training[4..]].concat()
        );
        // And the state machine is back to normal afterwards.
        let (resp, _) = h.process_data(&training);
        assert_eq!(resp[0], SNDC_TRAINING);
    }

    #[test]
    fn wave_info_shorter_than_twelve_bytes_does_not_arm_the_body_state() {
        let mut h = negotiated();
        let (resp, ev) = h.process_data(&pdu(SNDC_WAVE, &[0; 11]));
        assert!(resp.is_empty());
        assert!(ev.is_none());
        assert!(!h.expecting_wave);
    }

    #[test]
    fn wave_with_an_out_of_range_format_is_confirmed_and_not_played() {
        // CH-18: it once played under the previous wave's format. This test
        // pinned that and now asserts nothing is played.
        let mut h = negotiated();
        h.process_data(&pdu(SNDC_WAVE, &wave_info_body(1, 0, 1, [0; 4])));
        h.process_data(&[0; 4]);
        assert_eq!(h.active_format_index, Some(0));

        h.process_data(&pdu(SNDC_WAVE, &wave_info_body(2, 5, 2, [0; 4])));
        let (resp, ev) = h.process_data(&[0; 4]);
        assert_eq!(resp, wave_confirm(2, 2));
        assert!(ev.is_none(), "no format named");
        assert_eq!(h.active_format_index, None);
    }

    #[test]
    fn a_new_formats_pdu_forgets_the_format_in_use() {
        // CH-18: formats [PCM 8k/8, PCM 44.1k/16], a wave at index 1, then
        // [PCM 8k/8, ADPCM 6ch/4bit]: a wave naming index 7 played as the
        // ADPCM entry, a format never offered.
        let mut h = RdpsndHandler::new();
        h.process_data(&server_formats(&[pcm(1, 8000, 8), pcm(2, 44100, 16)], 6));
        h.process_data(&pdu(SNDC_WAVE2, &wave2_body(1, 1, 1, &[1])));
        let mut adpcm = pcm(6, 44100, 4);
        adpcm.tag = 0x0002;
        h.process_data(&server_formats(&[pcm(1, 8000, 8), adpcm], 6));
        assert_eq!(h.active_format_index, None);
        let (resp, ev) = h.process_data(&pdu(SNDC_WAVE2, &wave2_body(2, 7, 2, &[1])));
        assert_eq!(resp, wave_confirm(2, 2));
        assert!(ev.is_none());
    }

    #[test]
    fn quality_mode_goes_only_to_a_version_6_server() {
        // CH-45: MS-RDPEA 2.2.2.3 is for both sides at version 6 or later.
        let mut h = RdpsndHandler::new();
        let (resp, _) = h.process_data(&server_formats(&[pcm(1, 8000, 8)], 5));
        assert_eq!(resp, expected_client_formats(&[pcm(1, 8000, 8)], 5));
        assert!(!resp.windows(2).any(|w| w == [SNDC_QUALITYMODE, 0]));
        let mut h = RdpsndHandler::new();
        let (resp, _) = h.process_data(&server_formats(&[pcm(1, 8000, 8)], 6));
        assert!(resp.ends_with(&[SNDC_QUALITYMODE, 0, 4, 0, 0, 0, 0, 0]));
    }

    #[test]
    fn a_selected_format_that_a_later_formats_pdu_removes_yields_no_audio() {
        let mut h = RdpsndHandler::new();
        h.process_data(&server_formats(&[pcm(1, 8000, 8), pcm(2, 44100, 16)], 6));
        h.process_data(&pdu(SNDC_WAVE2, &wave2_body(1, 1, 1, &[1])));
        assert_eq!(h.active_format_index, Some(1));

        h.process_data(&server_formats(&[pcm(1, 8000, 8)], 6));
        assert_eq!(h.active_format_index, None, "forgotten at renegotiation");
        h.process_data(&pdu(SNDC_WAVE, &wave_info_body(2, 9, 2, [0; 4])));
        let (resp, ev) = h.process_data(&[0; 4]);
        assert_eq!(resp, wave_confirm(2, 2));
        assert!(ev.is_none());
    }

    #[test]
    fn wave_before_any_formats_is_confirmed_but_produces_no_audio() {
        let mut h = RdpsndHandler::new();
        h.process_data(&pdu(SNDC_WAVE, &wave_info_body(3, 0, 4, [0; 4])));
        let (resp, ev) = h.process_data(&[0; 8]);
        assert_eq!(resp, wave_confirm(3, 4));
        assert!(ev.is_none());
    }

    #[test]
    fn wave2_is_confirmed_and_delivers_the_audio_after_twelve_bytes() {
        let mut h = negotiated();
        let audio = [9u8, 8, 7, 6, 5];
        let (resp, ev) = h.process_data(&pdu(SNDC_WAVE2, &wave2_body(0x2211, 0, 3, &audio)));
        assert_eq!(resp, wave_confirm(0x2211, 3));
        assert_eq!(ev.expect("event").data, audio);
        assert!(!h.expecting_wave);
    }

    #[test]
    fn wave2_shorter_than_twelve_bytes_is_ignored() {
        let mut h = negotiated();
        let (resp, ev) = h.process_data(&pdu(SNDC_WAVE2, &[0; 11]));
        assert!(resp.is_empty());
        assert!(ev.is_none());
    }

    #[test]
    fn wave2_with_an_out_of_range_format_still_confirms() {
        let mut h = RdpsndHandler::new();
        let (resp, ev) = h.process_data(&pdu(SNDC_WAVE2, &wave2_body(1, 3, 1, &[1])));
        assert_eq!(resp, wave_confirm(1, 1));
        assert!(ev.is_none());
    }

    #[test]
    fn close_and_unknown_messages_produce_nothing() {
        let mut h = negotiated();
        for msg in [SNDC_CLOSE, 0x00, 0x03, 0x04, 0x08, 0xff] {
            let (resp, ev) = h.process_data(&pdu(msg, &[1, 2, 3, 4]));
            assert!(resp.is_empty(), "msgType 0x{msg:02x}");
            assert!(ev.is_none());
        }
    }

    #[test]
    fn body_is_clamped_to_body_size_and_to_the_data() {
        // bodySize smaller than the data: trailing bytes are not part of the body.
        let mut h = negotiated();
        let mut wave2 = pdu(SNDC_WAVE2, &wave2_body(1, 0, 1, &[]));
        wave2.extend_from_slice(&[0xAA; 3]);
        let (_, ev) = h.process_data(&wave2);
        assert!(ev.expect("event").data.is_empty());

        // bodySize larger than the data: the body is what is there.
        let mut short = pdu(SNDC_TRAINING, &[1, 0, 2, 0]);
        short[2] = 0xff;
        short[3] = 0xff;
        let (resp, _) = h.process_data(&short);
        assert_eq!(resp, vec![SNDC_TRAINING, 0, 4, 0, 1, 0, 2, 0]);
    }

    /// `AudioFormat` is `Clone`, for a frontend that keeps a block's format:
    /// the clone and the original are both read, so this fails to build
    /// without it, where `let g = f;` was a move that needed nothing
    /// (release review 2026-11-06, R2-15).
    #[test]
    fn audio_format_is_cloneable() {
        let f = AudioFormat {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 8,
            codec: AudioCodec::Pcm,
        };
        let g = f.clone();
        assert_eq!(
            (f.channels, f.sample_rate, f.bits_per_sample, f.codec),
            (g.channels, g.sample_rate, g.bits_per_sample, g.codec)
        );
        assert_eq!((g.channels, g.sample_rate, g.bits_per_sample), (1, 8000, 8));
        assert_eq!(g.codec, AudioCodec::Pcm);
    }

    #[test]
    fn wave_format_unpack_rejects_short_headers_and_short_extra_data() {
        let packed = WaveFormat {
            extra_data: vec![1, 2],
            ..pcm(1, 8000, 8)
        }
        .pack();
        assert_eq!(packed.len(), 20);
        for n in 0..20 {
            assert!(WaveFormat::unpack(&packed[..n], 0).is_none(), "{n}");
        }
        assert!(WaveFormat::unpack(&packed, 1).is_none());
        let (f, end) = WaveFormat::unpack(&packed, 0).unwrap();
        assert_eq!(end, 20);
        assert_eq!(f.extra_data, vec![1, 2]);
    }

    fn wave_format_strategy() -> impl Strategy<Value = WaveFormat> {
        (
            any::<u16>(),
            any::<u16>(),
            any::<u32>(),
            any::<u32>(),
            any::<u16>(),
            any::<u16>(),
            proptest::collection::vec(any::<u8>(), 0..40),
        )
            .prop_map(
                |(tag, channels, samples_per_sec, avg_bytes_per_sec, block_align, bits, extra)| {
                    WaveFormat {
                        tag,
                        channels,
                        samples_per_sec,
                        avg_bytes_per_sec,
                        block_align,
                        bits_per_sample: bits,
                        extra_data: extra,
                    }
                },
            )
    }

    fn supported(f: &WaveFormat) -> bool {
        f.tag == WAVE_FORMAT_PCM
            && (f.bits_per_sample == 8 || f.bits_per_sample == 16)
            && (f.channels == 1 || f.channels == 2)
            && f.samples_per_sec > 0
    }

    /// Every valid PDU shape the handler understands, for mutation tests.
    fn valid_pdus() -> Vec<Vec<u8>> {
        vec![
            server_formats(&[pcm(2, 44100, 16), pcm(1, 8000, 8)], 6),
            pdu(SNDC_TRAINING, &[1, 0, 0, 4]),
            pdu(SNDC_WAVE, &wave_info_body(1, 0, 1, [1, 2, 3, 4])),
            pdu(SNDC_WAVE2, &wave2_body(1, 0, 1, &[5, 6, 7, 8])),
            pdu(SNDC_CLOSE, &[]),
        ]
    }

    /// A response is at most the Client Formats reply (which echoes every
    /// accepted format) plus the fixed-size Quality Mode / confirm PDUs.
    fn response_bound(input_len: usize) -> usize {
        4 + 20 + input_len + 8
    }

    proptest! {
        #[test]
        fn wave_format_round_trips_through_pack_and_unpack(
            f in wave_format_strategy(),
            prefix in proptest::collection::vec(any::<u8>(), 0..8),
            suffix in proptest::collection::vec(any::<u8>(), 0..8),
        ) {
            let packed = f.pack();
            let mut data = prefix.clone();
            data.extend_from_slice(&packed);
            data.extend_from_slice(&suffix);
            let (g, end) = WaveFormat::unpack(&data, prefix.len()).unwrap();
            prop_assert_eq!(end, prefix.len() + packed.len());
            prop_assert_eq!(g.pack(), packed);
            prop_assert_eq!(g, f);
        }

        #[test]
        fn wave_format_unpack_never_panics_on_arbitrary_bytes(
            data in proptest::collection::vec(any::<u8>(), 0..64),
            offset in 0usize..70,
        ) {
            if let Some((f, end)) = WaveFormat::unpack(&data, offset) {
                prop_assert!(end <= data.len());
                prop_assert_eq!(end, offset + 18 + f.extra_data.len());
            }
        }

        #[test]
        fn server_formats_round_trip_selects_exactly_the_supported_pcm_formats(
            formats in proptest::collection::vec(wave_format_strategy(), 0..8),
            version in any::<u16>(),
        ) {
            let mut h = RdpsndHandler::new();
            let (resp, ev) = h.process_data(&server_formats(&formats, version));
            prop_assert!(ev.is_none());
            let expected: Vec<usize> = formats
                .iter()
                .enumerate()
                .filter(|(_, f)| supported(f))
                .map(|(i, _)| i)
                .collect();
            prop_assert_eq!(&h.client_format_indices, &expected);
            prop_assert_eq!(h.server_formats.len(), formats.len());
            let accepted: Vec<WaveFormat> = expected.iter().map(|&i| formats[i].clone()).collect();
            prop_assert_eq!(resp, expected_client_formats(&accepted, version.min(8)));
        }

        #[test]
        fn wave2_round_trips_timestamp_block_and_audio(
            ts in any::<u16>(),
            block in any::<u8>(),
            audio in proptest::collection::vec(any::<u8>(), 0..200),
        ) {
            let mut h = negotiated();
            let (resp, ev) = h.process_data(&pdu(SNDC_WAVE2, &wave2_body(ts, 0, block, &audio)));
            prop_assert_eq!(resp, wave_confirm(ts, block));
            prop_assert_eq!(ev.unwrap().data, audio);
        }

        #[test]
        fn wave_info_and_body_round_trip(
            ts in any::<u16>(),
            block in any::<u8>(),
            first4 in any::<[u8; 4]>(),
            rest in proptest::collection::vec(any::<u8>(), 0..200),
        ) {
            let mut h = negotiated();
            h.process_data(&pdu(SNDC_WAVE, &wave_info_body(ts, 0, block, first4)));
            let mut body = first4.to_vec();
            body.extend_from_slice(&rest);
            let (resp, ev) = h.process_data(&body);
            prop_assert_eq!(resp, wave_confirm(ts, block));
            let mut expected = first4.to_vec();
            expected.extend_from_slice(&rest);
            prop_assert_eq!(ev.unwrap().data, expected);
        }

        #[test]
        fn arbitrary_bytes_never_panic_and_the_reply_is_bounded(
            data in proptest::collection::vec(any::<u8>(), 0..300),
        ) {
            let mut h = negotiated();
            let (resp, _) = h.process_data(&data);
            prop_assert!(resp.len() <= response_bound(data.len()));
        }

        /// The Opus selection and the compressed-block path are as untrusting
        /// of the wire as the PCM one.
        #[test]
        fn arbitrary_bytes_never_panic_with_opus_enabled(
            data in proptest::collection::vec(any::<u8>(), 0..300),
        ) {
            let mut h = RdpsndHandler::new();
            h.set_announce_opus(true);
            h.process_data(&server_formats(
                &[aac(2, 44100), opus(2, 48000), pcm(2, 44100, 16)],
                8,
            ));
            let (resp, _) = h.process_data(&data);
            prop_assert!(resp.len() <= response_bound(data.len()));
        }

        #[test]
        fn arbitrary_pdu_sequences_never_panic(
            pdus in proptest::collection::vec(proptest::collection::vec(any::<u8>(), 0..64), 0..16),
        ) {
            let mut h = RdpsndHandler::new();
            for p in &pdus {
                let (resp, _) = h.process_data(p);
                prop_assert!(resp.len() <= response_bound(p.len()));
            }
        }

        #[test]
        fn one_flipped_byte_in_a_valid_pdu_never_panics(
            which in 0usize..5,
            index in 0usize..80,
            value in any::<u8>(),
        ) {
            let mut p = valid_pdus()[which].clone();
            let index = index % p.len();
            p[index] = value;
            let mut h = negotiated();
            let (resp, _) = h.process_data(&p);
            prop_assert!(resp.len() <= response_bound(p.len()));
        }
    }

    #[test]
    fn every_valid_pdu_truncated_at_every_offset_never_panics() {
        for p in valid_pdus() {
            for n in 0..=p.len() {
                let mut h = negotiated();
                let (resp, _) = h.process_data(&p[..n]);
                assert!(resp.len() <= response_bound(n));
            }
        }
    }

    #[test]
    fn length_fields_off_by_one_and_at_maximum_never_panic() {
        for p in valid_pdus() {
            let body_len = (p.len() - 4) as u16;
            for body_size in [0u16, 1, body_len.saturating_sub(1), body_len + 1, u16::MAX] {
                let mut q = p.clone();
                q[2..4].copy_from_slice(&body_size.to_le_bytes());
                let mut h = negotiated();
                h.process_data(&q);
            }
        }
        // Formats PDU: wNumberOfFormats and cbSize at their maximum.
        let mut body = server_formats_body(&[pcm(1, 8000, 8)], 6);
        body[14] = 0xff;
        body[15] = 0xff;
        body[20 + 16] = 0xff;
        body[20 + 17] = 0xff;
        let mut h = RdpsndHandler::new();
        h.process_data(&pdu(SNDC_FORMATS, &body));
        assert!(
            h.server_formats.is_empty(),
            "the cbSize overrun rejects the entry"
        );
    }
}
