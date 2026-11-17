//! H.264/AVC helpers.
//!
//! Core links no codec: RDPGFX hands each H.264 access unit to the frontend
//! raw, as [`H264NalEvent`](crate::protocol::rdpgfx::H264NalEvent), and the
//! frontend decodes it (the browser with WebCodecs' `VideoDecoder`).
//!
//! [`annexb`] splits the H.264 bytes a server sends into their NAL units,
//! for core and for the browser. [`sps`] makes a stream's sequence
//! parameter set say the colour the graphics channel's pictures are in,
//! which a server may leave unsaid and a decoder then guesses.

pub mod annexb;
pub mod sps;
