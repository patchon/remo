//! What the relay tells the browser it did before the relay, as websocket
//! Text messages `STEP: <text>` sent ahead of the policy frame
//! (`docs/design/2026-10-19-connect-details.md`): the page shows them in the
//! card's Details, beside its own log's lines.
//!
//! By default a session is sent one, where it connected and how long that
//! took, and only on success: what a dial meets on the way (a name that does
//! not resolve, an address that refuses, one that never answers) is the scan
//! oracle of PRX-02, and the browser gets the class of a failure in its close
//! reason alone. `--show-dial-steps` is the operator's choice to send the dial
//! as the journal has it, live.

use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};

/// The most step lines one session is sent: a dial of a name with many
/// addresses, each refused, says two lines an address, and the browser's
/// Details is for reading, not for a log of every address a name has.
pub const MAX_STEP_LINES: usize = 16;

/// The most bytes one step message carries, its `STEP: ` included. A step
/// quotes a host name and an OS error, both short; the bound keeps a long
/// name, or a resolver's list of addresses, from making a message of any
/// size.
pub const MAX_STEP_BYTES: usize = 200;

/// What begins every step message, so the page can tell one from the other
/// text a relay may send (`ERROR:`, from proxies before the close reasons).
pub const STEP_PREFIX: &str = "STEP: ";

/// The step lines a session may still send: the count of `MAX_STEP_LINES`
/// and the cut to `MAX_STEP_BYTES` in one place, for every line the session
/// sends, the dial's and its own.
#[derive(Debug, Default)]
pub struct StepBudget {
    sent: usize,
}

impl StepBudget {
    /// The message that carries `text`, or `None` once the session has sent
    /// its `MAX_STEP_LINES`, or `stop` was called. Counted as sent: the
    /// caller sends what it is given.
    pub fn message(&mut self, text: &str) -> Option<String> {
        if self.sent >= MAX_STEP_LINES {
            return None;
        }
        self.sent += 1;
        let room = MAX_STEP_BYTES.saturating_sub(STEP_PREFIX.len());
        // The longest prefix of `text` within `room` that ends on a char
        // boundary: a Text message must be UTF-8, so a cut may not split a
        // character.
        let mut end = text.len().min(room);
        while !text.is_char_boundary(end) {
            end -= 1;
        }
        Some(format!("{STEP_PREFIX}{}", &text[..end]))
    }

    /// Send no more lines. A step the browser did not take means its socket
    /// is gone or full, and the policy frame's send, which follows, is what
    /// ends such a session; no further step waits on it until then.
    pub fn stop(&mut self) {
        self.sent = MAX_STEP_LINES;
    }
}

/// Where a dial reports its steps as it takes them: the session's channel
/// when --show-dial-steps is on, nowhere when it is off.
///
/// The dial runs in a task of its own (`with_connect_timeout`), so its steps
/// cross to the session through a channel the session drains to the
/// browser while it waits. Without the flag nothing is formatted at all.
/// At most `MAX_STEP_LINES` less one are queued, whatever the dial says:
/// the session sends no more than `MAX_STEP_LINES`, and keeps the last for
/// the dial's outcome (`connected to`, or why the target is unavailable),
/// which a name with many refusing addresses otherwise spent (audit
/// 2026-10-22); the channel is unbounded only up to there.
#[derive(Debug)]
pub struct DialSteps {
    to: Option<UnboundedSender<String>>,
    left: usize,
}

impl DialSteps {
    /// A dial whose steps go nowhere, the default.
    pub fn silent() -> Self {
        Self { to: None, left: 0 }
    }

    /// A dial whose steps go to the receiver returned with it.
    pub fn channel() -> (Self, UnboundedReceiver<String>) {
        let (to, from) = unbounded_channel();
        (
            Self {
                to: Some(to),
                left: MAX_STEP_LINES - 1,
            },
            from,
        )
    }

    /// Report a step. `text` is called only when the step goes somewhere,
    /// so a silent dial pays nothing for the line it would have written.
    /// A session that has stopped listening loses the step, which is all a
    /// step is worth to a session that has gone.
    pub fn say(&mut self, text: impl FnOnce() -> String) {
        if self.left == 0 {
            return;
        }
        if let Some(to) = &self.to {
            self.left -= 1;
            let _ = to.send(text());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A dial is given every line but one, which the session keeps for its
    /// outcome (`connected to`, or why the target is unavailable): a name
    /// with seven refusing addresses spent all sixteen, and the outcome the
    /// flag exists for was dropped (audit 2026-10-22).
    #[test]
    fn the_dial_leaves_the_outcome_its_line() {
        let (mut dial, mut from) = DialSteps::channel();
        for n in 0..2 * MAX_STEP_LINES {
            dial.say(|| format!("connect to address {n} failed"));
        }
        let mut budget = StepBudget::default();
        let mut sent = 0;
        while let Ok(line) = from.try_recv() {
            assert!(budget.message(&line).is_some());
            sent += 1;
        }
        assert_eq!(sent, MAX_STEP_LINES - 1);
        assert!(budget
            .message("connected to 192.0.2.8:3389 in 40 ms")
            .is_some());
        assert!(budget.message("one more").is_none());
    }
}
