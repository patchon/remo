//! The page's own round trip, to the proxy and back
//! (docs/design/2026-11-17-a-round-trip-of-our-own.md).
//!
//! RDP has no echo a client may send: the round trip is the server's to
//! measure (MS-RDPBCGR 2.2.14), and xrdp measures none, while a Windows
//! server's reports are rare and do not show a stall. So the page asks the
//! proxy, on the session's own websocket: a Text message `PING: <n>`, which
//! the proxy answers with `PONG: <n>` in order with what it relays. A
//! [`PathProbe`] keeps the pings that wait and what their answers said: one
//! at a time for the round trip, and while a shared folder's files leave one
//! behind each part of them (`pace.rs`).
//! Pure, with the time handed in, so it is tested without a browser.

use std::collections::VecDeque;

/// The most pings that wait for their answers at a time: more than there are
/// parts of a file on their way (`pace.rs`).
const MOST_WAITING: usize = 512;

/// One connection's pings to the proxy and what came of them. Times are the
/// page's `performance.now()`, milliseconds on a clock that never goes back.
#[derive(Debug, Default)]
pub struct PathProbe {
    /// The number the next ping carries.
    next: u32,
    /// The pings that wait for their answers, the oldest first: each one's
    /// number and when it went.
    waiting: VecDeque<(u32, f64)>,
    /// The latest round trip, in milliseconds.
    latest: Option<f64>,
    /// How many pings have been answered.
    answers: u64,
    /// When the ping last answered was sent: what was sent before it has
    /// reached the proxy by its answer, which is what tells that a pasted
    /// text has arrived (`late.rs`, the workaround for gnome-remote-desktop's
    /// four seconds).
    answered_sent: Option<f64>,
}

impl PathProbe {
    /// The number of a ping to send at `now_ms`, or `None` while one still
    /// waits for its answer: one at a time, so a stalled connection is not
    /// sent a queue of them, and how long the one has waited is how long
    /// the round trip is at least.
    pub fn ask(&mut self, now_ms: f64) -> Option<u32> {
        if !self.waiting.is_empty() {
            return None;
        }
        self.ask_behind(now_ms)
    }

    /// The number of a ping to send at `now_ms` whether or not others wait,
    /// behind something whose arrival its answer is to say; `None` while
    /// `MOST_WAITING` do.
    pub fn ask_behind(&mut self, now_ms: f64) -> Option<u32> {
        if self.waiting.len() >= MOST_WAITING || !now_ms.is_finite() {
            return None;
        }
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        self.waiting.push_back((number, now_ms));
        Some(number)
    }

    /// The ping just asked could not be sent: it does not wait.
    pub fn unsent(&mut self) {
        self.waiting.pop_back();
    }

    /// The proxy answered ping `number`, at `now_ms`: its round trip is
    /// kept and counted. The proxy answers in order and drops a ping that
    /// comes while an answer still waits to leave, so those before it are
    /// answered by it too. An answer to a number that does not wait, or at
    /// no time, is none; `true` when it was taken.
    pub fn answered(&mut self, number: u32, now_ms: f64) -> bool {
        let at = self.waiting.iter().position(|(n, _)| *n == number);
        let Some(at) = at.filter(|_| now_ms.is_finite()) else {
            return false;
        };
        let Some((_, sent_ms)) = self.waiting.drain(..=at).next_back() else {
            return false;
        };
        self.latest = Some((now_ms - sent_ms).max(0.0));
        self.answers = self.answers.saturating_add(1);
        self.answered_sent = Some(sent_ms);
        true
    }

    /// The latest round trip, in milliseconds, or `None` before the first.
    #[must_use]
    pub fn latest_ms(&self) -> Option<u32> {
        self.latest.map(whole_ms)
    }

    /// The same as the clock gave it, for whoever measures by it.
    #[must_use]
    pub fn latest(&self) -> Option<f64> {
        self.latest
    }

    /// When the ping last answered was sent, on the clock it was asked by,
    /// or `None` before the first answer.
    #[must_use]
    pub fn answered_sent_ms(&self) -> Option<f64> {
        self.answered_sent
    }

    /// How many pings have been answered, so a reader tells a fresh round
    /// trip from the last it read.
    #[must_use]
    pub fn answers(&self) -> u64 {
        self.answers
    }

    /// How long the oldest ping that waits has waited at `now_ms`, in
    /// milliseconds, or `None` when none does: the round trip now is at
    /// least that.
    #[must_use]
    pub fn waiting_ms(&self, now_ms: f64) -> Option<u32> {
        self.waiting
            .front()
            .filter(|_| now_ms.is_finite())
            .map(|(_, sent_ms)| whole_ms(now_ms - sent_ms))
    }
}

/// `ms` as whole milliseconds: rounded, nothing below 0, and held to what a
/// `u32` holds.
fn whole_ms(ms: f64) -> u32 {
    // `as` saturates a float out of range and takes NaN as 0.
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let whole = ms.round().max(0.0) as u32;
    whole
}

#[cfg(test)]
mod tests {
    use super::PathProbe;

    #[test]
    fn one_ping_waits_at_a_time_and_its_answer_is_the_round_trip() {
        let mut probe = PathProbe::default();
        assert_eq!((probe.latest_ms(), probe.answers()), (None, 0));
        assert_eq!(probe.waiting_ms(1000.0), None, "nothing asked yet");
        assert_eq!(probe.ask(1000.0), Some(0));
        assert_eq!(probe.ask(1500.0), None, "the first still waits");
        assert_eq!(probe.waiting_ms(1500.0), Some(500));
        assert_eq!(probe.answered_sent_ms(), None, "nothing answered yet");
        assert!(probe.answered(0, 1041.6));
        assert_eq!((probe.latest_ms(), probe.answers()), (Some(42), 1));
        // When the answered ping went: what was sent before it has arrived.
        assert_eq!(probe.answered_sent_ms(), Some(1000.0));
        assert_eq!(probe.waiting_ms(1600.0), None);
        assert_eq!(probe.ask(1600.0), Some(1), "the next number");
        assert!(probe.answered(1, 2900.0));
        assert_eq!((probe.latest_ms(), probe.answers()), (Some(1300), 2));
        assert_eq!(probe.answered_sent_ms(), Some(1600.0));
    }

    /// Behind the parts of a file: each its own answer, one dropped made up
    /// for by the next, and the wait told is the oldest's.
    #[test]
    fn pings_behind_one_another_are_answered_in_order() {
        let mut probe = PathProbe::default();
        for at in [10.0, 20.0, 30.0] {
            assert!(probe.ask_behind(at).is_some());
        }
        assert_eq!(probe.ask(40.0), None, "others wait");
        assert_eq!(probe.waiting_ms(40.0), Some(30));
        assert!(probe.answered(1, 45.4));
        assert_eq!(probe.latest(), Some(45.4 - 20.0));
        assert_eq!(probe.answered_sent_ms(), Some(20.0));
        assert!(!probe.answered(0, 46.0), "answered by the one after it");
        assert_eq!((probe.answers(), probe.waiting_ms(50.0)), (1, Some(20)));
        for _ in 1..super::MOST_WAITING {
            assert!(probe.ask_behind(50.0).is_some());
        }
        assert_eq!(probe.ask_behind(51.0), None);
        probe.unsent();
        assert!(probe.ask_behind(51.0).is_some());
    }

    #[test]
    fn an_answer_to_another_ping_or_to_none_is_no_answer() {
        let mut probe = PathProbe::default();
        assert!(!probe.answered(0, 10.0), "nothing was asked");
        assert_eq!(probe.ask(100.0), Some(0));
        assert!(!probe.answered(7, 110.0), "another number");
        assert!(!probe.answered(0, f64::NAN), "no time");
        assert_eq!((probe.latest_ms(), probe.answers()), (None, 0));
        assert_eq!(probe.waiting_ms(150.0), Some(50), "still waiting");
        assert!(probe.answered(0, 90.0), "a clock read a moment apart");
        assert_eq!(probe.latest_ms(), Some(0), "never below nothing");
        assert!(!probe.answered(0, 120.0), "answered once");
    }

    #[test]
    fn a_ping_that_could_not_be_sent_does_not_wait_and_a_time_that_is_none_asks_nothing() {
        let mut probe = PathProbe::default();
        assert_eq!(probe.ask(f64::INFINITY), None);
        assert_eq!(probe.ask(5.0), Some(0));
        probe.unsent();
        assert_eq!(probe.waiting_ms(9.0), None);
        assert_eq!(probe.ask(10.0), Some(1));
        assert_eq!(probe.waiting_ms(f64::NAN), None);
        // A wait past what the count holds is held to it.
        assert_eq!(probe.waiting_ms(1e300), Some(u32::MAX));
    }
}
