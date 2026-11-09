//! H.264/AVC helpers.
//!
//! Core links no codec: RDPGFX hands each H.264 access unit to the frontend
//! raw, as [`H264NalEvent`](crate::protocol::rdpgfx::H264NalEvent), and the
//! frontend decodes it (the browser with WebCodecs' `VideoDecoder`).
//!
//! [`annexb`] splits the H.264 bytes a server sends into their NAL units,
//! for core and for the browser.

pub mod annexb;
