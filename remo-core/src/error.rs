//! The one error type every fallible operation in this crate returns.

use thiserror::Error;

/// Everything that can go wrong in a session, from the transport up.
///
/// The payload of each variant is a human-readable message meant for a log
/// line, not for matching on: its wording is not stable. Match on the variant
/// when behaviour depends on the kind of failure — [`Closed`](Self::Closed) is
/// the one a read loop normally treats as "the session ended" rather than "the
/// session broke".
///
/// The crate never chains a source error: `std::error::Error::source` always
/// returns `None`, and an [`std::io::Error`] converted through `From` keeps
/// only its `Display` text.
#[derive(Debug, Error)]
pub enum RdpError {
    /// The transport failed. Produced by the `From<std::io::Error>` impl below
    /// and by frontends whose transport is not `std::io` based.
    #[error("IO error: {0}")]
    Io(String),
    /// A peer sent bytes this crate could not make sense of: a header field out
    /// of range, a length that does not fit the buffer it describes, a PDU that
    /// does not belong in the current state. This is the variant every parser
    /// returns instead of panicking on malformed wire data, so it is the
    /// expected outcome of a hostile or buggy server, not a bug here.
    #[error("Protocol error: {0}")]
    Protocol(String),
    /// Authentication was rejected, or the authentication exchange did not run
    /// to completion: bad credentials, a missing or mismatched CredSSP
    /// `pubKeyAuth`, an NTLM message that does not verify.
    #[error("Authentication error: {0}")]
    Auth(String),
    /// A cryptographic primitive could not be used at all — today only a
    /// failure to draw random bytes from the platform. Distinct from
    /// [`Auth`](Self::Auth), which means the crypto ran and the answer was no.
    #[error("Crypto error: {0}")]
    Crypto(String),
    /// The peer closed the connection, or the transport reached end of stream
    /// part-way through a PDU. Returned by the TPKT reader when a read yields
    /// zero bytes.
    #[error("Connection closed")]
    Closed,
    /// The server ended the connection, during the login or after it, and
    /// said why first: a Set Error Info PDU (MS-RDPBCGR 2.2.5.1.1) came
    /// before the disconnect, and this carries its code with the
    /// specification's meaning. What would have been
    /// [`Closed`](Self::Closed) with no such PDU, so a frontend that treats
    /// `Closed` as the session's end treats this the same, and can say the
    /// reason (D-11, `docs/audit/2026-10-30-full-review/`; R1-61).
    #[error("the server ended the session: {0}")]
    Disconnected(crate::protocol::pdu::error_info::ErrorInfo),
    /// The peer asked for something this crate deliberately does not implement,
    /// such as a Server Redirection PDU arriving before the session is active.
    #[error("Unsupported: {0}")]
    Unsupported(String),
}

impl From<std::io::Error> for RdpError {
    fn from(e: std::io::Error) -> Self {
        RdpError::Io(e.to_string())
    }
}

impl RdpError {
    /// The end this error makes once the server has said why it is ending
    /// the connection, `reason` being the last code other than ERRINFO_NONE
    /// of a Set Error Info PDU (MS-RDPBCGR 2.2.5.1.1) read before it:
    /// [`Closed`](Self::Closed) with a reason is
    /// [`Disconnected`](Self::Disconnected) carrying it, and any other
    /// error, or `Closed` with none, is itself. The one rule the login and
    /// the session's reads end by (COR-006, D-11; R1-61).
    pub(crate) fn with_server_reason(
        self,
        reason: Option<crate::protocol::pdu::error_info::ErrorInfo>,
    ) -> Self {
        match (self, reason) {
            (RdpError::Closed, Some(info)) => RdpError::Disconnected(info),
            (other, _) => other,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_prefixes_each_variant() {
        assert_eq!(RdpError::Io("x".into()).to_string(), "IO error: x");
        assert_eq!(
            RdpError::Protocol("x".into()).to_string(),
            "Protocol error: x"
        );
        assert_eq!(
            RdpError::Auth("x".into()).to_string(),
            "Authentication error: x"
        );
        assert_eq!(RdpError::Crypto("x".into()).to_string(), "Crypto error: x");
        assert_eq!(RdpError::Closed.to_string(), "Connection closed");
        assert_eq!(
            RdpError::Unsupported("x".into()).to_string(),
            "Unsupported: x"
        );
    }

    #[test]
    fn io_errors_convert_to_the_io_variant_by_message() {
        let e: RdpError = std::io::Error::new(std::io::ErrorKind::TimedOut, "slow").into();
        assert!(matches!(&e, RdpError::Io(m) if m == "slow"));
        assert_eq!(format!("{e:?}"), "Io(\"slow\")");
    }

    /// Only the end of the stream takes the server's reason: a failure of
    /// another kind is still itself, and an end with no reason said is
    /// `Closed` (R1-61).
    #[test]
    fn closed_after_a_stated_reason_is_that_reason_and_nothing_else_is() {
        use crate::protocol::pdu::error_info::ErrorInfo;
        let reason = Some(ErrorInfo(0x09));
        assert!(matches!(
            RdpError::Closed.with_server_reason(reason),
            RdpError::Disconnected(ErrorInfo(0x09))
        ));
        assert!(matches!(
            RdpError::Closed.with_server_reason(None),
            RdpError::Closed
        ));
        assert!(matches!(
            RdpError::Io("boom".into()).with_server_reason(reason),
            RdpError::Io(m) if m == "boom"
        ));
        assert!(matches!(
            RdpError::Protocol("licensing failed".into()).with_server_reason(reason),
            RdpError::Protocol(m) if m == "licensing failed"
        ));
    }

    #[test]
    fn is_a_std_error_without_a_source() {
        let e: Box<dyn std::error::Error> = Box::new(RdpError::Closed);
        assert!(e.source().is_none());
    }
}
