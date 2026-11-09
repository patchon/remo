//! Which message the proxy's first one has to be: the policy frame that says
//! how the browser is to check the RDP server's certificate
//! (`docs/design/2026-10-09-browser-tls.md`, "The policy frame"). The frame
//! itself is read by `remo_tls`'s one reader, through the tunnel; what is
//! decided here is only whether the first message is one at all, and so
//! where each message goes ([`FirstMessage`]).

/// What the page is told when the proxy's first message is not a policy
/// frame: the likely cause is a proxy from an older build than the page,
/// whose first message is the Connection Confirm. The other way round, a page
/// older than its proxy, never gets here: the proxy refuses it before the
/// frame, by the version marker it does not send (BT-W3).
pub const NO_POLICY_FRAME: &str =
    "the proxy sent no policy frame first (a proxy from an older build?)";

/// What the proxy's first message must be. Checked as the message arrives
/// and not at `start_tls`, because core reads the Connection Confirm first:
/// a proxy from an older build sends the CC as its first message, and must
/// fail here, not one PDU later with an X.224 error about its old control
/// frame. The frame's magic starts with `0x72`, which no TPKT does (`0x03`,
/// RFC 1006 section 6), so the four bytes tell the two apart.
///
/// # Errors
///
/// [`NO_POLICY_FRAME`], for the page's status line, when the four bytes are
/// not the magic or there are fewer.
pub(crate) fn route_first(data: &[u8]) -> Result<(), String> {
    if data.len() >= 4 && data[..4] == remo_tls::MAGIC {
        Ok(())
    } else {
        Err(NO_POLICY_FRAME.into())
    }
}

/// What the socket's `onmessage` does with a binary message, as
/// [`FirstMessage::route`] decides it.
#[derive(Debug, PartialEq, Eq)]
pub enum Route {
    /// The first message, the proxy's policy frame: kept for `start_tls`,
    /// and nothing to queue.
    Frame,
    /// The first message is no policy frame. The stream ends here: the
    /// handler queues this reason, which every read then reports, and drops
    /// its sender.
    Refuse(String),
    /// A chunk of the stream, for the queue.
    Stream(Vec<u8>),
    /// A message after a refusal: the stream has ended, so it goes nowhere.
    Drop,
}

/// The proxy's first message and what became of it, held between the
/// socket's `onmessage`, which routes every binary message through it, and
/// `start_tls`, which takes the frame. Pure, so the routing the handler
/// does is tested natively; the handler only carries out what it is told.
#[derive(Default)]
pub struct FirstMessage {
    seen: bool,
    refused: bool,
    frame: Option<Vec<u8>>,
}

impl FirstMessage {
    /// Where `message` goes: the first is kept as the frame or refused
    /// (`route_first`), every later one is the stream, and after a
    /// refusal nothing is.
    pub fn route(&mut self, message: Vec<u8>) -> Route {
        if self.refused {
            return Route::Drop;
        }
        if std::mem::replace(&mut self.seen, true) {
            return Route::Stream(message);
        }
        match route_first(&message) {
            Ok(()) => {
                self.frame = Some(message);
                Route::Frame
            }
            Err(why) => {
                self.refused = true;
                Route::Refuse(why)
            }
        }
    }

    /// The policy frame, once: `None` before it has come, after a refusal,
    /// and once taken, so a second `start_tls` finds none.
    pub fn take_frame(&mut self) -> Option<Vec<u8>> {
        self.frame.take()
    }
}

#[cfg(test)]
mod tests {
    use super::{route_first, FirstMessage, Route, NO_POLICY_FRAME};

    /// The start of a frame, which is all the router reads.
    fn frame() -> Vec<u8> {
        let mut frame = remo_tls::MAGIC.to_vec();
        frame.extend_from_slice(&[remo_tls::VERSION, 0, 9, b'l']);
        frame
    }

    #[test]
    fn the_frame_is_kept_once_and_every_later_message_is_the_stream() {
        let mut first = FirstMessage::default();
        assert_eq!(first.route(frame()), Route::Frame);
        // Only the first message is the proxy's: a later one that happens
        // to start with the magic is a chunk of the stream like any other.
        assert_eq!(first.route(frame()), Route::Stream(frame()));
        let cc = vec![0x03, 0x00, 0x00, 0x13];
        assert_eq!(first.route(cc.clone()), Route::Stream(cc));
        assert_eq!(first.take_frame(), Some(frame()));
        // `start_tls` takes it once; a second call finds none and says so.
        assert_eq!(first.take_frame(), None);
    }

    #[test]
    fn a_first_message_that_is_no_frame_is_refused_and_nothing_follows_it() {
        // A proxy from an older build sends the Connection Confirm first.
        let mut first = FirstMessage::default();
        assert_eq!(
            first.route(vec![0x03, 0x00, 0x00, 0x13]),
            Route::Refuse(NO_POLICY_FRAME.into())
        );
        // The stream ended with the refusal: nothing after it is queued,
        // a frame included, and there is no frame for `start_tls`.
        assert_eq!(first.route(frame()), Route::Drop);
        assert_eq!(first.route(vec![0x03, 0x00, 0x00, 0x13]), Route::Drop);
        assert_eq!(first.take_frame(), None);
    }

    #[test]
    fn nothing_is_routed_before_the_first_message() {
        assert_eq!(FirstMessage::default().take_frame(), None);
    }

    #[test]
    fn a_policy_frame_is_routed_to_the_slot() {
        let mut frame = remo_tls::MAGIC.to_vec();
        frame.extend_from_slice(&[remo_tls::VERSION, 0, 9, b'l']);
        assert_eq!(route_first(&frame), Ok(()));
        // The magic alone is enough to route by: the reader behind the slot
        // refuses a frame cut short, in its own words.
        assert_eq!(route_first(&remo_tls::MAGIC), Ok(()));
    }

    #[test]
    fn a_tpkt_and_an_empty_message_are_refused_naming_the_frame() {
        // What a proxy from before the switch sends first: the Connection
        // Confirm, a TPKT.
        for first in [&[0x03, 0x00, 0x00, 0x13][..], &[], &[0x72, 0x72, 0x70]] {
            let err = route_first(first).expect_err("not a policy frame");
            assert_eq!(err, NO_POLICY_FRAME);
            assert!(err.contains("policy frame"), "{err}");
        }
    }
}
