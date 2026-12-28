//! What a session's controller shares with its task and its sockets beyond
//! the traffic meter, and outlives them with: the routing token of the
//! session's last login, which the page reads when the session ends and
//! hands back to `connect()` as `rejoin`, and the TLS policy the current
//! connection checked the server under, which decides whether a redirected
//! login may sign in over RDSTLS (docs/design/2026-10-21-rejoin-after-a-drop.md,
//! D3 and D4), and the current socket, which the page's notes to the proxy
//! go on (docs/design/2026-10-21-end-reports.md), and the text core holds
//! offered, which a large pasted text is compared with as it is read
//! (docs/design/2026-12-11-an-offer-sent-once.md).
//!
//! One value, cloned into each holder, on the wasm main thread where the
//! page's calls and the task take turns, so `RefCell`s behind an `Rc` are
//! all it needs, as for [`Traffic`](crate::socket::Traffic).

use crate::late::PathSeen;
use crate::probe::PathProbe;
use crate::socket::{send_note, NoteKind, NoteOutbound, WsClose};
use remo_core::bitmap::{BitmapCodecs, Painted};
use remo_core::protocol::autodetect::{Heartbeat, NetworkCharacteristics, NetworkSeen};
use remo_core::ClipboardTextOffered;
use remo_tls::PolicyKind;
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::task::{Poll, Waker};
use std::time::Duration;

/// The controller's side of a session that is not bytes counted: see the
/// module docs. Every clone reads and writes the same state.
#[derive(Clone, Default)]
pub struct Link(Rc<LinkState>);

#[derive(Default)]
struct LinkState {
    /// The routing token of the login that ran last, or is running: a
    /// followed redirect's LoadBalanceInfo, a rejoin's own token, or `None`
    /// for a plain first login. Held in memory only and never logged (D6).
    rejoin_token: RefCell<Option<Vec<u8>>>,
    /// The policy the current connection's TLS ran under, `None` from the
    /// moment a socket opens until its handshake has run.
    policy: Cell<Option<PolicyKind>>,
    /// The session's current socket and the number [`Link::socket_opened`]
    /// gave it, while it lasts: what a note goes on.
    socket: RefCell<Option<(u64, Box<dyn NoteOutbound>)>>,
    /// The number the next socket gets.
    sockets: Cell<u64>,
    /// What the current socket's Close event said, once it has closed, until
    /// the next socket opens: the code and reason the kind of a session's
    /// end is read from (`EndStatus`, D-7).
    last_close: RefCell<Option<WsClose>>,
    /// The server's latest Network Characteristics Result as the session
    /// task last read it, which the page's Automatic typing reads
    /// (docs/design/2026-11-04-typing-modes.md).
    network: Cell<Option<NetworkCharacteristics>>,
    /// How many results the current login has had, so the page tells a
    /// fresh one from the last.
    network_results: Cell<u64>,
    /// How many round-trip requests the current login has had: requests
    /// with no new result are a round trip long now.
    rtt_requests: Cell<u64>,
    /// How many of them the server sent unprompted, one straight after
    /// another (`NetworkSeen::rtt_requests_unprompted`): the cadence the
    /// page's watch for a silent connection needs to have seen.
    rtt_requests_unprompted: Cell<u64>,
    /// How many Heartbeat PDUs the current login has had and what the
    /// latest said (`NetworkSeen::heartbeats`): a Windows server's word
    /// while its desktop is still, missed ones a lost connection.
    heartbeats: Cell<u64>,
    heartbeat: Cell<Option<Heartbeat>>,
    /// The pictures core painted itself and handed to the page as bitmaps,
    /// for the life of the controller and across any redirect, and the
    /// codecs they came in (`RdpEvent::Painted`): what the page's
    /// Statistics adds to the H.264 pictures it counts itself.
    pictures: Cell<u64>,
    picture_codecs: Cell<BitmapCodecs>,
    /// The current socket's pings to the proxy and their answers: the
    /// page's own round trip
    /// (docs/design/2026-11-17-a-round-trip-of-our-own.md).
    probe: RefCell<PathProbe>,
    /// Who waits for the proxy's next answer to a ping
    /// ([`Link::path_answer`]): the session loop, while it holds a pasted
    /// text's last chunk (`late.rs`, the workaround for
    /// gnome-remote-desktop's four seconds).
    answer_waker: RefCell<Option<Waker>>,
    /// The text core holds offered to the remote desktop, as the session
    /// loop last said it (`SessionHost::text_offered`): what a large text
    /// read in pieces is compared with as it is read (`paste::prepare`,
    /// docs/design/2026-12-11-an-offer-sent-once.md). The person's
    /// clipboard: kept no longer than the session holds it, the loop saying
    /// none at a redirect and at the session's end, and printed by its size
    /// alone.
    text_offered: RefCell<Option<ClipboardTextOffered>>,
}

impl Link {
    /// Record the routing token of the login about to run, as
    /// `SessionHost::login_token` is told it: what a rejoin of this session
    /// would carry.
    pub fn set_rejoin_token(&self, token: Option<&[u8]>) {
        *self.0.rejoin_token.borrow_mut() = token.map(<[u8]>::to_vec);
    }

    /// The routing token of the session's last login, a fresh copy for the
    /// page, or `None` when that login carried none.
    #[must_use]
    pub fn rejoin_token(&self) -> Option<Vec<u8>> {
        self.0.rejoin_token.borrow().clone()
    }

    /// Record the text core holds offered, or none, as
    /// `SessionHost::text_offered` is told it.
    pub fn set_text_offered(&self, offered: Option<ClipboardTextOffered>) {
        *self.0.text_offered.borrow_mut() = offered;
    }

    /// The text core holds offered, as the session loop last said it: a
    /// handle to core's own, which core knows its offer by.
    #[must_use]
    pub fn text_offered(&self) -> Option<ClipboardTextOffered> {
        self.0.text_offered.borrow().clone()
    }

    /// Record what the session has heard of the network, as
    /// `SessionHost::network` is told it: the latest result, how many the
    /// login has had, and how many round-trip requests.
    pub fn set_network(&self, seen: NetworkSeen) {
        self.0.network.set(seen.latest);
        self.0.network_results.set(seen.results);
        self.0.rtt_requests.set(seen.rtt_requests);
        self.0
            .rtt_requests_unprompted
            .set(seen.rtt_requests_unprompted);
        self.0.heartbeats.set(seen.heartbeats);
        self.0.heartbeat.set(seen.heartbeat);
    }

    /// Add the pictures core says it painted, as `SessionHost::painted` is
    /// told them, and their codecs.
    pub fn painted(&self, painted: Painted) {
        self.0.pictures.set(
            self.0
                .pictures
                .get()
                .saturating_add(u64::from(painted.pictures)),
        );
        let mut codecs = self.0.picture_codecs.get();
        codecs.insert(painted.codecs);
        self.0.picture_codecs.set(codecs);
    }

    /// How many pictures core has painted itself in this session.
    #[must_use]
    pub fn pictures(&self) -> u64 {
        self.0.pictures.get()
    }

    /// The codecs of the pictures core painted itself in this session.
    #[must_use]
    pub fn picture_codecs(&self) -> BitmapCodecs {
        self.0.picture_codecs.get()
    }

    /// How many round-trip requests the current login has had.
    #[must_use]
    pub fn rtt_requests(&self) -> u64 {
        self.0.rtt_requests.get()
    }

    /// How many of them the server sent unprompted.
    #[must_use]
    pub fn rtt_requests_unprompted(&self) -> u64 {
        self.0.rtt_requests_unprompted.get()
    }

    /// How many Heartbeat PDUs the current login has had.
    #[must_use]
    pub fn heartbeats(&self) -> u64 {
        self.0.heartbeats.get()
    }

    /// The current login's latest heartbeat, or `None`.
    #[must_use]
    pub fn heartbeat(&self) -> Option<Heartbeat> {
        self.0.heartbeat.get()
    }

    /// How many Network Characteristics Results the current login has had.
    #[must_use]
    pub fn network_results(&self) -> u64 {
        self.0.network_results.get()
    }

    /// The server's latest Network Characteristics Result, or `None`.
    #[must_use]
    pub fn network(&self) -> Option<NetworkCharacteristics> {
        self.0.network.get()
    }

    /// `socket` has opened and is the session's current one: notes go on it
    /// from now, and nothing is known of how it will check the server until
    /// its handshake. The answer is its number, which
    /// [`socket_closed`](Self::socket_closed) takes.
    pub fn socket_opened(&self, socket: Box<dyn NoteOutbound>) -> u64 {
        let number = self.0.sockets.get().wrapping_add(1);
        self.0.sockets.set(number);
        self.0.policy.set(None);
        // A new connection's path is its own: its pings start over.
        *self.0.probe.borrow_mut() = PathProbe::default();
        *self.0.socket.borrow_mut() = Some((number, socket));
        *self.0.last_close.borrow_mut() = None;
        number
    }

    /// The socket numbered `number` closed, and `close` is what its Close
    /// event said: recorded while it is the current socket (the close of a
    /// socket a redirect has replaced, or one the transport closed itself,
    /// is not the session's end) and kept until the next socket opens.
    pub fn peer_closed(&self, number: u64, close: &WsClose) {
        let current = self.0.socket.borrow().as_ref().map(|(n, _)| *n);
        if current == Some(number) {
            *self.0.last_close.borrow_mut() = Some(close.clone());
        }
    }

    /// The current socket's Close event, if it has closed: a fresh copy.
    #[must_use]
    pub fn last_close(&self) -> Option<WsClose> {
        self.0.last_close.borrow().clone()
    }

    /// The socket numbered `number` is going: no note goes on it any more.
    /// A socket that is no longer the current one changes nothing.
    pub fn socket_closed(&self, number: u64) {
        let mut socket = self.0.socket.borrow_mut();
        if socket
            .as_ref()
            .is_some_and(|(current, _)| *current == number)
        {
            *socket = None;
        }
    }

    /// Send the proxy `text` as a note on the current socket
    /// ([`send_note`]): nothing when there is none or it is not open, and
    /// a socket that throws is said at `debug`, never to the page.
    pub fn note(&self, text: &str) {
        self.send_note(NoteKind::End, text);
    }

    /// Send the proxy `text` as one of the page's debug lines, as
    /// [`note`](Self::note) sends a note.
    pub fn debug_line(&self, text: &str) {
        self.send_note(NoteKind::Debug, text);
    }

    /// Ask the proxy for a round trip at `now_ms`, the page's
    /// `performance.now()`: a ping on the current socket while it is open,
    /// its handshake has run and none waits for its answer
    /// ([`PathProbe::ask`]).
    ///
    /// Not before the handshake: the proxy answers a ping only once the
    /// server's first byte has passed, and drops one that comes sooner
    /// without a word, while the probe keeps one ping waiting at a time, so
    /// such a ping waited for ever and no other was sent on that
    /// connection. A redirected login's socket is open for some hundred
    /// milliseconds before the server's first byte, under the page's
    /// half-second tick (found 2026-11-24: a session whose proxy answered
    /// no ping for its whole life, so that the page had no round trip to
    /// the proxy and the watch of a pasted text's last chunk nothing to go
    /// by). The handshake follows the server's first bytes.
    pub fn ping(&self, now_ms: f64) {
        self.send_ping(|probe| probe.ask(now_ms));
    }

    /// Ask the proxy for a round trip behind what was just sent, whether or
    /// not other pings wait ([`PathProbe::ask_behind`]): its answer says
    /// that has arrived (`pace.rs`).
    pub fn ping_behind(&self, now_ms: f64) {
        self.send_ping(|probe| probe.ask_behind(now_ms));
    }

    fn send_ping(&self, ask: impl FnOnce(&mut PathProbe) -> Option<u32>) {
        if self.0.policy.get().is_none() {
            return;
        }
        let socket = self.0.socket.borrow();
        let Some((_, socket)) = socket.as_ref().filter(|(_, socket)| socket.is_open()) else {
            return;
        };
        let mut probe = self.0.probe.borrow_mut();
        if let Some(number) = ask(&mut probe) {
            if let Err(e) = send_note(socket.as_ref(), NoteKind::Ping, &number.to_string()) {
                probe.unsent();
                log::debug!("ping to the proxy not sent: {e}");
            }
        }
    }

    /// The proxy answered ping `number`, at `now_ms` on the same clock.
    pub fn pong(&self, number: u32, now_ms: f64) {
        let taken = self.0.probe.borrow_mut().answered(number, now_ms);
        if taken {
            if let Some(waker) = self.0.answer_waker.borrow_mut().take() {
                waker.wake();
            }
        }
    }

    /// What has been heard of the path to the proxy on the current socket,
    /// for the session loop's watch of a pasted text's last chunk
    /// (`late.rs`, the workaround for gnome-remote-desktop's four seconds)
    /// and its pace of a shared folder's files (`pace.rs`):
    /// how many pings were answered, when the one last answered was sent,
    /// and the latest round trip.
    #[must_use]
    pub fn path_seen(&self) -> PathSeen {
        let probe = self.0.probe.borrow();
        PathSeen {
            answers: probe.answers(),
            asked: probe
                .answered_sent_ms()
                .map(crate::session::since_the_time_origin),
            round_trip: probe
                .latest()
                .and_then(|ms| Duration::try_from_secs_f64(ms / 1000.0).ok()),
        }
    }

    /// A future that completes once the proxy has answered a ping after
    /// this call. One waiter at a time: the session loop.
    pub fn path_answer(&self) -> impl std::future::Future<Output = ()> {
        let link = self.clone();
        let before = link.path_round_trips();
        std::future::poll_fn(move |cx| {
            if link.path_round_trips() == before {
                *link.0.answer_waker.borrow_mut() = Some(cx.waker().clone());
                Poll::Pending
            } else {
                Poll::Ready(())
            }
        })
    }

    /// The latest round trip to the proxy on the current socket, in
    /// milliseconds, or `None` before its first.
    #[must_use]
    pub fn path_round_trip_ms(&self) -> Option<u32> {
        self.0.probe.borrow().latest_ms()
    }

    /// How many of the current socket's pings the proxy has answered.
    #[must_use]
    pub fn path_round_trips(&self) -> u64 {
        self.0.probe.borrow().answers()
    }

    /// How long the ping that waits has waited at `now_ms`, or `None`.
    #[must_use]
    pub fn path_waiting_ms(&self, now_ms: f64) -> Option<u32> {
        self.0.probe.borrow().waiting_ms(now_ms)
    }

    fn send_note(&self, kind: NoteKind, text: &str) {
        if let Some((_, socket)) = self.0.socket.borrow().as_ref() {
            if let Err(e) = send_note(socket.as_ref(), kind, text) {
                log::debug!("note to the proxy not sent: {e}");
            }
        }
    }

    /// The current connection's handshake ran under `kind`, the policy the
    /// proxy's frame named.
    pub fn handshake_done(&self, kind: PolicyKind) {
        self.0.policy.set(Some(kind));
    }

    /// The policy the current connection's TLS ran under, `None` before its
    /// handshake.
    #[must_use]
    pub fn policy(&self) -> Option<PolicyKind> {
        self.0.policy.get()
    }
}

#[cfg(test)]
mod tests {
    use super::Link;
    use crate::socket::WsClose;
    use crate::socket::{NoteOutbound, Outbound};
    use remo_core::RdpError;
    use std::cell::RefCell;
    use std::rc::Rc;

    /// The pictures are the session's, summed for the controller's life: a
    /// redirected login's `set_network` starts the network's numbers over
    /// and leaves these.
    #[test]
    fn the_pictures_painted_add_up_across_logins_and_every_clone_reads_them() {
        use remo_core::bitmap::{BitmapCodecs, Painted};
        use remo_core::protocol::autodetect::NetworkSeen;
        let link = Link::default();
        let page = link.clone();
        assert_eq!(page.pictures(), 0);
        assert!(page.picture_codecs().is_empty());
        link.painted(Painted::one(BitmapCodecs::PLANAR));
        link.painted(Painted {
            pictures: 3,
            codecs: BitmapCodecs::PROGRESSIVE,
        });
        link.set_network(NetworkSeen::default());
        link.painted(Painted::one(BitmapCodecs::default()));
        assert_eq!(page.pictures(), 5);
        assert_eq!(
            page.picture_codecs().names().collect::<Vec<_>>(),
            ["Planar", "Progressive"]
        );
    }

    #[test]
    fn the_servers_network_result_is_the_last_said_and_every_clone_reads_it() {
        use remo_core::protocol::autodetect::{Heartbeat, NetworkCharacteristics, NetworkSeen};
        let link = Link::default();
        let page = link.clone();
        assert_eq!(page.network(), None, "nothing before a result");
        assert_eq!(page.network_results(), 0);
        let result = NetworkCharacteristics {
            base_rtt_ms: Some(3),
            bandwidth_kbps: Some(121_320),
            average_rtt_ms: 950,
        };
        link.set_network(NetworkSeen {
            latest: Some(result),
            results: 7,
            rtt_requests: 12,
            rtt_requests_unprompted: 9,
            heartbeats: 4,
            heartbeat: Some(Heartbeat {
                period_s: 1,
                warn_after: 8,
                reconnect_after: 12,
            }),
        });
        assert_eq!(
            (page.network(), page.network_results(), page.rtt_requests()),
            (Some(result), 7, 12)
        );
        assert_eq!(page.rtt_requests_unprompted(), 9);
        assert_eq!(
            (
                page.heartbeats(),
                page.heartbeat().map(|b| (b.warn_ms(), b.reconnect_ms()))
            ),
            (4, Some((8_000, 20_000)))
        );
        // A redirected login starts its own detection, none until its server
        // says: core's login tells its network sink so before it reads
        // anything (R1-01), and `BrowserHost::network` brings it here.
        link.set_network(NetworkSeen::default());
        assert_eq!(
            (
                page.network(),
                page.network_results(),
                page.rtt_requests() + page.rtt_requests_unprompted() + page.heartbeats()
            ),
            (None, 0, 0)
        );
    }

    #[test]
    fn the_token_is_the_last_logins_and_every_clone_reads_it() {
        let link = Link::default();
        let page = link.clone();
        assert_eq!(page.rejoin_token(), None, "a plain first login has none");
        link.set_rejoin_token(Some(b"Cookie: msts=1\r\n"));
        assert_eq!(page.rejoin_token(), Some(b"Cookie: msts=1\r\n".to_vec()));
        link.set_rejoin_token(Some(b"Cookie: msts=2\r\n"));
        assert_eq!(page.rejoin_token(), Some(b"Cookie: msts=2\r\n".to_vec()));
        link.set_rejoin_token(None);
        assert_eq!(page.rejoin_token(), None);
    }

    /// A socket that records its notes and shares the record with the test.
    struct Recorder(Rc<RefCell<Vec<String>>>, bool);

    impl Outbound for Recorder {
        fn is_open(&self) -> bool {
            self.1
        }

        fn send_message(&self, _bytes: &[u8]) -> Result<(), RdpError> {
            panic!("a note is never bytes");
        }
    }

    impl NoteOutbound for Recorder {
        fn send_text(&self, text: &str) -> Result<(), RdpError> {
            self.0.borrow_mut().push(text.to_owned());
            Ok(())
        }
    }

    fn recorder(open: bool) -> (Box<dyn NoteOutbound>, Rc<RefCell<Vec<String>>>) {
        let sent = Rc::new(RefCell::new(Vec::new()));
        (Box::new(Recorder(sent.clone(), open)), sent)
    }

    /// D-7: the close the session's end is read from is the current
    /// socket's; a socket the transport has let go of, or one a redirect
    /// replaced, records nothing, and the next socket starts clean.
    #[test]
    fn the_current_sockets_close_is_kept_until_the_next_socket_opens() {
        let link = Link::default();
        let cut = WsClose {
            code: 1006,
            reason: String::new(),
        };
        assert_eq!(link.last_close(), None, "nothing before a socket");
        let (first, _) = recorder(true);
        let one = link.socket_opened(first);
        link.peer_closed(one, &cut);
        assert_eq!(link.last_close(), Some(cut.clone()), "the current socket's");
        // The transport let go of it (a redirect): a late close of it, the
        // browser's own 1000, is not the session's.
        link.socket_closed(one);
        link.peer_closed(
            one,
            &WsClose {
                code: 1000,
                reason: String::new(),
            },
        );
        assert_eq!(
            link.last_close(),
            Some(cut),
            "a stale close changes nothing"
        );
        let (second, _) = recorder(true);
        let two = link.socket_opened(second);
        assert_eq!(link.last_close(), None, "a new socket starts clean");
        link.peer_closed(
            one,
            &WsClose {
                code: 1001,
                reason: "going away".into(),
            },
        );
        assert_eq!(
            link.last_close(),
            None,
            "the old number is not the current one"
        );
        link.peer_closed(
            two,
            &WsClose {
                code: 1001,
                reason: "going away".into(),
            },
        );
        assert_eq!(link.last_close().map(|c| c.code), Some(1001));
    }

    #[test]
    fn a_note_goes_on_the_current_socket_and_nowhere_without_one() {
        let link = Link::default();
        let page = link.clone();
        page.note("before any socket");
        let (first, first_sent) = recorder(true);
        let one = link.socket_opened(first);
        page.note("on the first");
        // A redirect: the first goes, then the second opens.
        link.socket_closed(one);
        page.note("between the two");
        let (second, second_sent) = recorder(true);
        let two = link.socket_opened(second);
        page.note("on the second");
        assert_eq!(*first_sent.borrow(), ["NOTE: on the first"]);
        assert_eq!(*second_sent.borrow(), ["NOTE: on the second"]);
        // A stale number closes nothing.
        link.socket_closed(one);
        page.note("still the second");
        assert_eq!(second_sent.borrow().len(), 2);
        link.socket_closed(two);
        page.note("after the session");
        assert_eq!(second_sent.borrow().len(), 2);
    }

    /// The page's own round trip
    /// (docs/design/2026-11-17-a-round-trip-of-our-own.md): a ping on the
    /// current socket, one at a time, timed to its answer, and a new socket
    /// starts over, its path being its own.
    #[test]
    fn a_ping_goes_on_the_open_socket_one_at_a_time_and_its_answer_is_the_round_trip() {
        let link = Link::default();
        let page = link.clone();
        page.ping(10.0);
        assert_eq!(page.path_waiting_ms(20.0), None, "no socket: none sent");
        let (closed, closed_sent) = recorder(false);
        let one = link.socket_opened(closed);
        page.ping(30.0);
        assert!(closed_sent.borrow().is_empty(), "not to a socket not open");
        assert_eq!(page.path_waiting_ms(40.0), None, "and none waits");
        link.socket_closed(one);

        let (socket, sent) = recorder(true);
        link.socket_opened(socket);
        // Not before the connection's handshake: the proxy answers no ping
        // until the server's first byte has passed, and a ping it does not
        // answer would wait for ever, one waiting at a time. A redirected
        // login's socket is open for some hundred milliseconds before
        // that, under the page's half-second tick (found 2026-11-24: a
        // session whose proxy answered no ping for its whole life).
        page.ping(900.0);
        assert!(sent.borrow().is_empty(), "not before the handshake");
        assert_eq!(page.path_waiting_ms(950.0), None, "and none waits");
        link.handshake_done(remo_tls::PolicyKind::Pins);
        page.ping(1000.0);
        page.ping(1500.0);
        assert_eq!(*sent.borrow(), ["PING: 0"], "the second waits its turn");
        assert_eq!(page.path_waiting_ms(1500.0), Some(500));
        link.pong(0, 1042.0);
        assert_eq!(
            (page.path_round_trip_ms(), page.path_round_trips()),
            (Some(42), 1)
        );
        page.ping(2000.0);
        assert_eq!(sent.borrow().last().map(String::as_str), Some("PING: 1"));
        // A redirect's socket: nothing of the last one's path stands, and a
        // late answer to its ping is none.
        let (next, next_sent) = recorder(true);
        link.socket_opened(next);
        assert_eq!(
            (page.path_round_trip_ms(), page.path_round_trips()),
            (None, 0)
        );
        link.pong(1, 2100.0);
        assert_eq!(page.path_round_trips(), 0);
        page.ping(2900.0);
        assert!(next_sent.borrow().is_empty(), "nor before its handshake");
        link.handshake_done(remo_tls::PolicyKind::Pins);
        page.ping(3000.0);
        assert_eq!(*next_sent.borrow(), ["PING: 0"]);
    }

    #[test]
    fn a_debug_line_goes_on_the_current_socket_beside_the_notes() {
        let link = Link::default();
        let page = link.clone();
        page.debug_line("before any socket");
        let (socket, sent) = recorder(true);
        link.socket_opened(socket);
        page.note("a note");
        page.debug_line("bar dropped on top, asked left");
        assert_eq!(
            *sent.borrow(),
            ["NOTE: a note", "DEBUG: bar dropped on top, asked left"]
        );
    }

    #[test]
    fn a_socket_that_is_not_open_takes_no_note() {
        let link = Link::default();
        let (closing, sent) = recorder(false);
        link.socket_opened(closing);
        link.note("x");
        assert!(sent.borrow().is_empty());
    }

    #[test]
    fn the_policy_is_the_current_connections_and_none_before_its_handshake() {
        use remo_tls::PolicyKind;
        let link = Link::default();
        assert_eq!(link.policy(), None);
        link.socket_opened(recorder(true).0);
        link.handshake_done(PolicyKind::Insecure);
        assert_eq!(link.policy(), Some(PolicyKind::Insecure));
        link.socket_opened(recorder(true).0);
        assert_eq!(link.policy(), None, "a new socket forgets the last one's");
        link.handshake_done(remo_tls::PolicyKind::Pins);
        assert_eq!(link.policy(), Some(PolicyKind::Pins));
    }

    /// The page reads the token once the session task has ended, which
    /// drops the task's clone, and before it frees the controller.
    #[test]
    fn the_token_outlives_the_task_that_recorded_it() {
        let page = Link::default();
        let task = page.clone();
        task.set_rejoin_token(Some(b"tok"));
        drop(task);
        assert_eq!(page.rejoin_token(), Some(b"tok".to_vec()));
    }
}
