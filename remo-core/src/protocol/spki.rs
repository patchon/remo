//! The subjectPublicKey of an X.509 certificate.
//!
//! The walk itself is the remo-spki crate, which depends on nothing, so
//! remo-tls, the one check of the server's certificate, which the proxy
//! builds as well as the browser and the live harness, can take the same one without taking
//! remo-core and its dependency graph with it (SEC-11). The proxy reads
//! no key itself since the browser does the server's TLS. Nothing about the
//! walk is core-specific: it reads bytes a TCP peer presented and returns
//! bytes no caller interprets.
//!
//! This module stays so that `protocol::spki` keeps naming that walk and
//! its `Pin` for the callers which already have the path -- remo-live,
//! remo-wasm and `remo-core/tests/spki_walker.rs`, which drives the
//! real certificate fixtures through it.

pub use remo_spki::{
    not_after, rsa_key, subject_public_key, subject_public_key_info, Pin, PinParseError,
};
