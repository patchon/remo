//! How fast a shared folder's files leave, so that what the person types
//! meanwhile does not wait behind them
//! (docs/design/2026-12-28-a-folder-of-this-computers.md).
//!
//! `WebSocket.send` takes whatever it is given: a file handed to it whole
//! stands in the browser's queue, and every key pressed after it waits for
//! the uplink to carry it. A copy goes on for minutes, so slices leave only
//! as the line takes them. What the line has taken is read off the proxy's
//! echo, answered in order with what the proxy relays
//! (docs/design/2026-11-17-a-round-trip-of-our-own.md): the answer to a
//! ping says that every slice sent before it has arrived, and how much
//! longer than the path's own round trip it took says how much stands in
//! the queue.
//!
//! The aim is RFC 6817's (LEDBAT), for traffic that is to give way: as many
//! slices on their way as keep the queue they make at [`QUEUE_TARGET`]. How
//! many that is comes from what the line has been seen to carry: the slices
//! that arrived over the time they arrived in, times the path's own round
//! trip and the target. That is a little more than the line holds, so a
//! line that can carry more shows it, and the number follows. A ping goes
//! behind every slice: with one at a time, answers came too seldom to keep
//! a long line busy (54 % of 100 Mbit/s over 120 ms, simulated).
//!
//! Pure, with the time and the answers handed in, so it is tested without a
//! browser; the session loop sends and asks.

use crate::late::PathSeen;
use std::collections::VecDeque;
use std::time::Duration;

/// The delay a copy may add to what else the connection carries. RFC 6817
/// allows 100 ms at most (section 2.4.2); a key's own way to its picture is
/// held to 100 ms in all here, so this is less.
pub const QUEUE_TARGET: Duration = Duration::from_millis(40);

/// The slices on their way at first, before the line has been measured.
const FIRST: usize = 4;

/// The most slices on their way at a time, 4 MB of them: what a line of
/// 1 Gbit/s holds over 30 ms.
const MOST: usize = 256;

/// How long arrivals are counted for one measure of the line's rate: over
/// less, a browser's timer and a burst say more than the line.
const RATE_OVER: Duration = Duration::from_millis(20);

/// How many of the latest measures the line's rate is the highest of: one
/// alone reads low when the line was given too little for a moment.
const RATES: usize = 3;

/// A slice on its way.
#[derive(Debug, Clone, Copy)]
struct Sent {
    at: Duration,
    /// Those on their way before it.
    ahead: usize,
}

/// What the session loop goes by: how many slices may be on their way, and
/// which are.
#[derive(Debug)]
pub struct Pace {
    window: usize,
    sent: VecDeque<Sent>,
    /// The path's round trip with no queue of ours in it.
    least: Option<Duration>,
    /// The line's latest rates, in slices a second.
    rates: VecDeque<f64>,
    /// Since when arrivals are counted, how many have, and whether the
    /// window held slices back all the while.
    counted: Option<(Duration, usize, bool)>,
    /// The proxy's answers read so far.
    answers: u64,
}

impl Default for Pace {
    fn default() -> Self {
        Pace {
            window: FIRST,
            sent: VecDeque::new(),
            least: None,
            rates: VecDeque::new(),
            counted: None,
            answers: 0,
        }
    }
}

impl Pace {
    /// Whether a slice may leave now.
    #[must_use]
    pub fn may_send(&self) -> bool {
        self.sent.len() < self.window
    }

    /// Whether slices are on their way whose arrival is not known: a ping's
    /// answer is then waited for.
    #[must_use]
    pub fn on_the_way(&self) -> bool {
        !self.sent.is_empty()
    }

    /// A slice left at `at`, a ping behind it.
    pub fn sent(&mut self, at: Duration) {
        let ahead = self.sent.len();
        self.sent.push_back(Sent { at, ahead });
    }

    /// What is known of the path now. Reads each of the proxy's answers
    /// once, however often it is called.
    pub fn heard(&mut self, path: PathSeen) {
        let (Some(asked), Some(round_trip)) = (path.asked, path.round_trip) else {
            return;
        };
        if path.answers == self.answers {
            return;
        }
        self.answers = path.answers;
        // Whether the window is what held slices back, and so the arrivals
        // what the line carries rather than what there was to send.
        let full = !self.may_send();
        // What was on its way when the ping left has arrived; a slice of
        // the ping's own moment may have left after it.
        let arrived = self.sent.iter().take_while(|s| s.at <= asked).count();
        let last = self.sent.drain(..arrived).next_back();
        // With nothing of ours ahead a ping saw the path itself, which can
        // have become longer: a train, another network. A window made for a
        // shorter one comes down to one slice by itself.
        let alone = last.is_none_or(|slice| slice.ahead == 0);
        let least = match self.least {
            Some(least) if !alone => least.min(round_trip),
            _ => round_trip,
        };
        self.least = Some(least);

        let now = asked + round_trip;
        let (since, count, held) = match self.counted {
            // What arrived before a count is under way says when it began.
            None => {
                self.counted = Some((now, 0, true));
                return;
            }
            Some((since, count, held)) => (since, count + arrived, held && full),
        };
        let over = now.saturating_sub(since);
        if over < RATE_OVER {
            self.counted = Some((since, count, held));
            return;
        }
        // Nothing on its way: the next count begins with the next answer.
        self.counted = self.on_the_way().then_some((now, 0, true));
        #[allow(clippy::cast_precision_loss)] // At most `MOST`.
        let rate = count as f64 / over.as_secs_f64();
        let highest = |rates: &VecDeque<f64>| rates.iter().copied().fold(0.0, f64::max);
        if count == 0 || (!held && rate <= highest(&self.rates)) {
            return;
        }
        self.rates.push_back(rate);
        if self.rates.len() > RATES {
            self.rates.pop_front();
        }
        let holds = highest(&self.rates) * (least + QUEUE_TARGET).as_secs_f64();
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        // `as` saturates, and the clamp follows.
        let window = holds.ceil() as usize;
        self.window = window.clamp(1, MOST);
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests {
    use super::*;
    use proptest::prelude::*;

    fn ms(ms: u64) -> Duration {
        Duration::from_millis(ms)
    }

    fn path(answers: u64, asked: u64, round_trip: u64) -> PathSeen {
        PathSeen {
            answers,
            asked: Some(ms(asked)),
            round_trip: Some(ms(round_trip)),
        }
    }

    #[test]
    fn slices_stop_at_the_window_and_go_on_as_they_arrive() {
        let mut pace = Pace::default();
        assert!(!pace.on_the_way());
        for at in 1..=FIRST as u64 {
            assert!(pace.may_send());
            pace.sent(ms(at));
        }
        assert!(!pace.may_send() && pace.on_the_way());
        // Nothing heard yet, then the answer to a ping from before them.
        pace.heard(PathSeen::default());
        pace.heard(path(1, 0, 20));
        assert_eq!(pace.sent.len(), FIRST);
        // The pings behind two of them: two have arrived, in 25 ms, which
        // over the path's own 25 and the target's 40 is 5.2 slices.
        pace.heard(path(2, 1, 25));
        assert_eq!((pace.sent.len(), pace.window), (3, FIRST));
        pace.heard(path(3, 2, 43));
        assert_eq!((pace.sent.len(), pace.window), (2, 6));
        // The same answer again says nothing new.
        pace.heard(path(3, 2, 43));
        assert_eq!((pace.sent.len(), pace.window), (2, 6));
        // Fewer arriving because there were fewer to send is no slow line,
        // and an answer the proxy dropped is made up for by the next.
        pace.heard(path(4, 100, 20));
        assert_eq!((pace.sent.len(), pace.window), (0, 6));
    }

    /// A window made for a short path is too large for a longer one: the
    /// arrivals bring it down until a slice alone measures the path anew.
    #[test]
    fn a_path_that_becomes_longer_is_measured_anew() {
        let mut pace = Pace {
            window: 60,
            least: Some(ms(20)),
            rates: VecDeque::from([1000.0]),
            ..Pace::default()
        };
        let (mut now, mut answer) = (0, 0);
        for _ in 0..30 {
            let mut asked = Vec::new();
            while pace.may_send() {
                now += 1;
                pace.sent(ms(now));
                asked.push(now);
            }
            for at in asked {
                answer += 1;
                pace.heard(path(answer, at, 400));
            }
            now += 400;
        }
        assert_eq!(pace.least, Some(ms(400)), "{pace:?}");
        assert!(pace.window > 1, "{pace:?}");
    }

    /// A line of `bits` a second with `way` each way, carrying slices as the
    /// loop sends them for `seconds`: the share of the line used over the
    /// second half, and the longest a byte sent then would have waited
    /// behind them.
    fn run(bits: f64, way: f64, seconds: f64) -> (f64, f64) {
        const SLICE_BITS: f64 = 16_300.0 * 8.0;
        let mut pace = Pace::default();
        let (mut now, mut free_at, mut carried, mut longest) = (0.0f64, 0.0f64, 0.0, 0.0f64);
        let mut pings: VecDeque<(f64, f64)> = VecDeque::new();
        let mut answers = 0;
        while now < seconds {
            while let Some((asked, back)) = pings.pop_front_if(|(_, back)| *back <= now) {
                answers += 1;
                pace.heard(PathSeen {
                    answers,
                    asked: Some(Duration::from_secs_f64(asked)),
                    round_trip: Some(Duration::from_secs_f64(back - asked)),
                });
            }
            if pace.may_send() {
                free_at = free_at.max(now) + SLICE_BITS / bits;
                pace.sent(Duration::from_secs_f64(now));
                pings.push_back((now, free_at + 2.0 * way));
                if now > seconds / 2.0 {
                    carried += SLICE_BITS;
                }
            }
            if now > seconds / 2.0 {
                longest = longest.max(free_at - now);
            }
            now += 0.000_1;
        }
        (carried / (bits * seconds / 2.0), longest)
    }

    #[test]
    fn a_line_is_used_and_a_key_hardly_waits_behind_a_copy() {
        for (mbit, way) in [
            (1.0, 0.02),
            (5.0, 0.03),
            (10.0, 0.005),
            (10.0, 0.04),
            (50.0, 0.02),
            (100.0, 0.001),
            (100.0, 0.06),
        ] {
            let (used, longest) = run(mbit * 1e6, way, 10.0);
            println!("{mbit} Mbit/s, {way} s each way: {used:.2} used, {longest:.3} s");
            assert!(used > 0.95, "{mbit} Mbit/s, {way} s: {used:.2} of the line");
            // The target, what a burst's measure can add to it, and the two
            // slices a slow line has on it, 130 ms each at 1 Mbit/s.
            assert!(
                longest < 0.06 + 2.0 * 0.13 / mbit,
                "{mbit} Mbit/s, {way} s: {longest:.3} s"
            );
        }
    }

    proptest! {
        /// Whatever is heard, one slice may always leave once those on their
        /// way have arrived, and never more than the most.
        #[test]
        fn a_window_is_never_nothing_and_never_past_the_most(
            steps in proptest::collection::vec((0u64..2_000, 0u64..5_000, any::<bool>()), 1..200)
        ) {
            let mut pace = Pace::default();
            for (answer, (asked, round_trip, send)) in (1u64..).zip(steps) {
                if send {
                    pace.sent(ms(answer));
                }
                pace.heard(path(answer, asked, round_trip));
                prop_assert!((1..=MOST).contains(&pace.window));
            }
            pace.heard(path(u64::MAX, u64::MAX, 1));
            prop_assert!(pace.may_send() && !pace.on_the_way());
        }
    }
}
