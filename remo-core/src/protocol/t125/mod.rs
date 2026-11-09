//! The MCS layer (T.125) and the encodings it is built from.
//!
//! [`mcs`] runs the channel setup — Connect Initial/Response, domain join,
//! channel join — and then carries every slow-path PDU as an MCS Send Data
//! unit. [`gcc`] is the Generic Conference Control payload inside the connect
//! exchange, where client and server state their display settings, security
//! parameters and virtual channels. [`ber`] and [`per`] are the two ASN.1
//! encodings those use: BER for the MCS connect PDUs, PER for the rest.

pub mod ber;
pub mod gcc;
pub mod mcs;
pub mod per;
