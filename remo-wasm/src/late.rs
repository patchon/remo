//! When the last chunk of a pasted text's answer goes: **a workaround for
//! gnome-remote-desktop, not a rule of RDP's**
//! (docs/design/2026-11-24-a-text-that-arrives-late.md, SC-35 of
//! docs/audit/2026-11-16-server-compatibility.md; the maintainer's word of
//! 2026-11-24, that it be said wherever it is what it is and why).
//!
//! # Why
//!
//! gnome-remote-desktop asks for an offered text as it is offered and waits
//! four seconds for the whole answer (`MAX_WAIT_TIME_MS`, 4000, in its
//! `src/grd-clipboard-rdp.c`, read in 51.0). FreeRDP hands it an answer only
//! once the last chunk is in, so it sees nothing of one still arriving, and
//! one that lands after the four seconds is dropped. The paste's keys then
//! make it ask again, the whole text is uploaded again, and that request
//! dies the same way: over an uplink of 10 Mbit/s a text of 2.5 MB was
//! pasted as nothing and sent twice. MS-RDPECLIP sets no deadline for a
//! Format Data Response and gives a client no way to ask for time.
//!
//! # How
//!
//! An answer names no request (MS-RDPECLIP 2.2.5.2), and a channel message
//! completes at its last chunk (MS-RDPBCGR 3.1.5.2.1). So core keeps a
//! text's answer's last chunk back
//! (`remo_core::LoginOptions::clipboard_end_held`), and this module says
//! when it goes:
//!
//! - **In time**: at once. The server still waits for its first request.
//! - **Late**: after the paste's keys, so that it completes the answer to
//!   the request the application makes when it pastes, within a round trip
//!   whatever the upload took. Where the first request came before any key
//!   went out, the remote desktop's own early read, the chunk waits for
//!   that request however long it is in coming; where it came behind a key
//!   an application may wait on it, and the chunk waits only a moment.
//!
//! Late or in time is read off the proxy's echo (`PING: `, answered in order
//! with what the proxy relays, docs/design/2026-11-17-a-round-trip-of-our-own.md):
//! `WebSocket.send` takes every slice within a fraction of a second, so
//! "sent" says nothing of where the text is, while the answer to a ping sent
//! behind the last slice says the text has reached the proxy, which stands
//! beside the server.
//!
//! A chunk sent late behind the keys with no new request having come
//! ([`Step::SendEndLate`]) may have reached a server that had stopped
//! waiting for it, which then holds no copy of the text though the remote
//! clipboard is still ours: the session loop tells core so
//! (`remo_core::RdpSession::clipboard_answer_late`), and a paste of the same
//! text is then a new offer whose list has the server read it anew, rather
//! than one still offered whose keys would overtake a text the server has
//! to ask for again (docs/design/2026-12-11-an-offer-sent-once.md).
//!
//! Pure, with the time and the proxy's answers handed in, so it is tested
//! without a browser; the session loop does what each [`Step`] says.

use remo_core::ClipboardEndHeld;
use std::time::Duration;

/// How long gnome-remote-desktop waits for the whole answer to its Format
/// Data Request before it drops the request: its `MAX_WAIT_TIME_MS`. The
/// one server measured to have such a wait, and the one this module is for;
/// a server that waits longer loses nothing by the number (the design, 5).
pub const GNOME_REMOTE_DESKTOP_WAIT: Duration = Duration::from_millis(4_000);

/// How long a late text's last chunk waits, after the proxy has answered the
/// ping sent behind the paste's keys, for the server's new request to send
/// it. The request an application makes when it pastes follows the keys by
/// some milliseconds; a server that asks nothing new, still waiting for its
/// first request, gets the chunk this much late.
pub const END_SETTLE: Duration = Duration::from_millis(150);

/// What the session's host has heard of the path to the proxy
/// (`SessionHost::path_seen`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PathSeen {
    /// How many of this connection's pings the proxy has answered.
    pub answers: u64,
    /// When the ping last answered was sent, on the session's clock.
    pub asked: Option<Duration>,
    /// The latest round trip to the proxy.
    pub round_trip: Option<Duration>,
}

/// Whether a text whose request was read at `asked` and whose every chunk
/// but the last has reached the proxy by `now` is late for
/// gnome-remote-desktop: the last chunk needs about one more round trip to
/// get there, and has to be there within [`GNOME_REMOTE_DESKTOP_WAIT`] of
/// the request. A session with no clock, or a round trip not yet known,
/// goes by what it has.
#[must_use]
pub fn is_late(asked: Option<Duration>, now: Duration, round_trip: Option<Duration>) -> bool {
    let Some(asked) = asked else {
        return false;
    };
    let age = now.saturating_sub(asked);
    age.saturating_add(round_trip.unwrap_or_default()) >= GNOME_REMOTE_DESKTOP_WAIT
}

/// Where the session loop stands with a held last chunk.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum End {
    /// None is held, or none is watched.
    #[default]
    None,
    /// The text has left the browser, and a ping follows it: its answer
    /// says the text has reached the proxy. The page has not been told the
    /// text has left. `since` is when the watch began: only the answer to a
    /// ping sent then or later says anything of the text.
    Arriving {
        /// When the watch began.
        since: Duration,
        /// The round trip to the proxy as it was known then. The answer
        /// this state waits for comes through the upload's own backlog and
        /// says the text's time, not the path's: at 12 Mbit/s it read
        /// 3.4 s, and a text 3.4 s old was taken for late (2026-11-24).
        round_trip: Option<Duration>,
    },
    /// The text arrived late. The page has been told it has left, so the
    /// paste's keys go, and a ping follows them.
    Settling {
        /// When the text was found late, and the page told it had left.
        since: Duration,
    },
    /// The keys have arrived: the chunk goes after [`END_SETTLE`], unless
    /// the server's new request has sent it.
    LastCall,
    /// The text arrived late for a request that came before any key went
    /// out ([`ClipboardEndHeld::early`]). The page has been told it has
    /// left, and the chunk stays until core sends it: at the server's next
    /// request for it, which a paste makes, with the page's keys or from
    /// the remote desktop's own menu, or when the channel has something
    /// else to send.
    Kept,
}

/// What the loop does next for a held last chunk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Nothing: wait for the proxy's next answer, or the sleep's end.
    Wait,
    /// Ask the proxy for a round trip.
    Ping,
    /// Send the chunk.
    SendEnd,
    /// Send the chunk, late behind the paste's keys with no new request of
    /// the server's having come: the server may have stopped waiting for
    /// it and hold no copy, so core is told the answer went late
    /// (`remo_core::RdpSession::clipboard_answer_late`).
    SendEndLate,
    /// Ask the proxy for a round trip; the page hears the text has left by
    /// the state this comes with.
    PingBehindTheKeys,
    /// Nothing more: the chunk waits for the server's next request, and the
    /// page hears the text has left by the state this comes with.
    KeepForTheRequest,
    /// Sleep [`END_SETTLE`].
    Sleep,
}

impl End {
    /// Whether the page is still to be told the text has left: while a
    /// chunk is held and the watch has not found it late.
    #[must_use]
    pub fn keeps_the_keys(self) -> bool {
        matches!(self, End::None | End::Arriving { .. })
    }

    /// Whether the loop waits for the proxy's next answer.
    #[must_use]
    pub fn awaits_an_answer(self) -> bool {
        matches!(self, End::Arriving { .. } | End::Settling { .. })
    }

    /// A last chunk has just been found held, at `now`. A connection whose
    /// proxy has answered no ping has no echo to go by, and its chunk goes
    /// at once, as it did before the workaround.
    #[must_use]
    pub fn held(now: Duration, path: PathSeen) -> (End, Step) {
        if path.answers == 0 {
            (End::None, Step::SendEnd)
        } else {
            (
                End::Arriving {
                    since: now,
                    round_trip: path.round_trip,
                },
                Step::Ping,
            )
        }
    }

    /// The proxy answered a ping, as `path` has it, at `now`; `held` is what
    /// core says of the held chunk: when its request was read, and whether
    /// that was before any key.
    #[must_use]
    pub fn answered(self, path: PathSeen, held: ClipboardEndHeld, now: Duration) -> (End, Step) {
        // The answer to a ping sent before the watch began says nothing of
        // what was sent since: ask again.
        let since_then = |since: Duration| path.asked.is_some_and(|sent| sent >= since);
        match self {
            End::Arriving { since, .. } if !since_then(since) => (self, Step::Ping),
            End::Arriving { round_trip, .. } if is_late(held.asked, now, round_trip) => {
                if held.early {
                    (End::Kept, Step::KeepForTheRequest)
                } else {
                    (End::Settling { since: now }, Step::PingBehindTheKeys)
                }
            }
            End::Arriving { .. } => (End::None, Step::SendEnd),
            End::Settling { since } if !since_then(since) => (self, Step::Ping),
            End::Settling { .. } => (End::LastCall, Step::Sleep),
            End::None | End::LastCall | End::Kept => (self, Step::Wait),
        }
    }

    /// The last call's sleep is over, and no new request of the server's
    /// has sent the chunk: it goes late.
    #[must_use]
    pub fn slept(self) -> (End, Step) {
        match self {
            End::LastCall => (End::None, Step::SendEndLate),
            other => (other, Step::Wait),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    /// A held chunk whose request was read at `asked`: behind a key, as a
    /// paste's on a server that asks only then, or `early`, before any.
    fn behind_a_key(asked: u64) -> ClipboardEndHeld {
        ClipboardEndHeld {
            asked: Some(ms(asked)),
            early: false,
        }
    }

    fn early(asked: u64) -> ClipboardEndHeld {
        ClipboardEndHeld {
            asked: Some(ms(asked)),
            early: true,
        }
    }

    fn path(answers: u64, asked: u64, round_trip: u64) -> PathSeen {
        PathSeen {
            answers,
            asked: Some(ms(asked)),
            round_trip: Some(ms(round_trip)),
        }
    }

    /// The number is gnome-remote-desktop's own, `MAX_WAIT_TIME_MS`.
    #[test]
    fn the_wait_is_gnome_remote_desktops_four_seconds() {
        assert_eq!(GNOME_REMOTE_DESKTOP_WAIT, ms(4_000));
        assert_eq!(END_SETTLE, ms(150));
    }

    #[test]
    fn late_is_the_age_and_one_more_round_trip_at_four_seconds() {
        // Asked at 1 s: 3.9 s old at 4.9 s.
        assert!(!is_late(Some(ms(1_000)), ms(4_900), Some(ms(20))));
        assert!(is_late(Some(ms(1_000)), ms(4_980), Some(ms(20))));
        assert!(is_late(Some(ms(1_000)), ms(5_000), Some(ms(0))));
        assert!(!is_late(Some(ms(1_000)), ms(4_999), None));
        assert!(is_late(Some(ms(1_000)), ms(26_000), None));
        // The round trip counts: the chunk has that way still to go.
        assert!(is_late(Some(ms(0)), ms(3_700), Some(ms(300))));
        assert!(!is_late(Some(ms(0)), ms(3_699), Some(ms(300))));
        // No clock, no age.
        assert!(!is_late(None, ms(60_000), Some(ms(20))));
        // A clock read before the request, which a monotonic one never is.
        assert!(!is_late(Some(ms(5_000)), ms(1_000), None));
    }

    #[test]
    fn with_no_answer_from_the_proxy_yet_the_chunk_goes_at_once() {
        assert_eq!(
            End::held(ms(1_000), PathSeen::default()),
            (End::None, Step::SendEnd)
        );
    }

    #[test]
    fn a_text_in_time_has_its_chunk_sent_at_the_answer() {
        let (end, step) = End::held(ms(1_100), path(3, 900, 20));
        let arriving = End::Arriving {
            since: ms(1_100),
            round_trip: Some(ms(20)),
        };
        assert_eq!((end, step), (arriving, Step::Ping));
        assert!(end.keeps_the_keys() && end.awaits_an_answer());
        // The ping sent at 1.1 s is answered at 1.6 s: 0.6 s after the
        // request of 1.0 s.
        assert_eq!(
            end.answered(path(4, 1_100, 20), behind_a_key(1_000), ms(1_600)),
            (End::None, Step::SendEnd)
        );
    }

    #[test]
    fn an_answer_to_an_older_ping_says_nothing_of_the_text() {
        let (end, _) = End::held(ms(1_100), path(3, 900, 20));
        // The ping that waited when the text left, sent at 1.05 s.
        let (next, step) = end.answered(path(4, 1_050, 20), behind_a_key(1_000), ms(9_000));
        assert_eq!((next, step), (end, Step::Ping));
        let end = next;
        // And an answer that says no time at all.
        let none = PathSeen {
            answers: 5,
            asked: None,
            round_trip: None,
        };
        assert_eq!(
            end.answered(none, behind_a_key(1_000), ms(9_000)).1,
            Step::Ping
        );
    }

    #[test]
    fn a_late_text_keeps_its_chunk_until_the_keys_have_arrived_and_settled() {
        let (end, _) = End::held(ms(1_100), path(3, 900, 20));
        // Answered 4.2 s after the request: late.
        let (end, step) = end.answered(path(4, 1_100, 20), behind_a_key(1_000), ms(5_200));
        assert_eq!(
            (end, step),
            (End::Settling { since: ms(5_200) }, Step::PingBehindTheKeys)
        );
        assert!(!end.keeps_the_keys(), "the page is told the text has left");
        assert!(end.awaits_an_answer());
        // An older ping's answer: asked again.
        assert_eq!(
            end.answered(path(5, 5_100, 20), behind_a_key(1_000), ms(5_210)),
            (end, Step::Ping)
        );
        // The ping behind the keys is answered: the last call.
        let (end, step) = end.answered(path(6, 5_200, 20), behind_a_key(1_000), ms(5_240));
        assert_eq!((end, step), (End::LastCall, Step::Sleep));
        assert!(!end.awaits_an_answer() && !end.keeps_the_keys());
        // Another answer changes nothing; the sleep's end sends the chunk.
        assert_eq!(
            end.answered(path(7, 5_300, 20), behind_a_key(1_000), ms(5_320)),
            (End::LastCall, Step::Wait)
        );
        assert_eq!(end.slept(), (End::None, Step::SendEndLate));
    }

    /// Late for a request that came before any key, gnome-remote-desktop's
    /// own read of an offer: nothing waits on that request, so the chunk is
    /// kept for the next one, with no ping and no sleep, and nothing but
    /// core sends it. In time, such a request is answered at once like any.
    #[test]
    fn a_late_text_asked_for_before_any_key_keeps_its_chunk_for_the_next_request() {
        let (end, _) = End::held(ms(1_100), path(3, 900, 20));
        let (end, step) = end.answered(path(4, 1_100, 20), early(1_000), ms(5_200));
        assert_eq!((end, step), (End::Kept, Step::KeepForTheRequest));
        assert!(!end.keeps_the_keys(), "the page is told the text has left");
        assert!(!end.awaits_an_answer());
        assert_eq!(
            end.answered(path(5, 5_200, 20), early(1_000), ms(65_000)),
            (End::Kept, Step::Wait)
        );
        assert_eq!(end.slept(), (End::Kept, Step::Wait));

        let (end, _) = End::held(ms(1_100), path(3, 900, 20));
        assert_eq!(
            end.answered(path(4, 1_100, 20), early(1_000), ms(1_600)),
            (End::None, Step::SendEnd)
        );
    }

    /// The answer that says the text has arrived came through the upload's
    /// own backlog, so its round trip is the upload's time: the one that
    /// counts is the path's, known when the text left. Found at 12 Mbit/s,
    /// where a text 3.4 s old was taken for late.
    #[test]
    fn the_round_trip_that_counts_is_the_one_known_when_the_text_left() {
        let (end, _) = End::held(ms(1_100), path(3, 900, 20));
        // 3.4 s after the request, the answer's own round trip 3.3 s.
        assert_eq!(
            end.answered(path(4, 1_100, 3_300), behind_a_key(1_000), ms(4_400)),
            (End::None, Step::SendEnd)
        );
        // And with the path's 20 ms, late from 3.98 s.
        assert_eq!(
            end.answered(path(4, 1_100, 3_300), behind_a_key(1_000), ms(4_980))
                .1,
            Step::PingBehindTheKeys
        );
    }

    #[test]
    fn nothing_watched_does_nothing() {
        assert_eq!(End::None.slept(), (End::None, Step::Wait));
        assert_eq!(
            End::None.answered(
                path(1, 0, 0),
                ClipboardEndHeld {
                    asked: None,
                    early: true
                },
                ms(0)
            ),
            (End::None, Step::Wait)
        );
        let arriving = End::Arriving {
            since: ms(0),
            round_trip: None,
        };
        assert_eq!(arriving.slept(), (arriving, Step::Wait));
    }
}
