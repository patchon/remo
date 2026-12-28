//! A session that opened one program in place of a desktop (MS-RDPERP;
//! docs/design/2026-12-28-one-program-in-the-tab.md): its `rail` channel and
//! the orders updates that name its windows, handed to
//! [`RailHandler`](crate::protocol::rail::RailHandler), which decides.

use super::channel::{virtual_channel_chunks, Reassembly, ShowProtocol, CHANNEL_CHUNK_LENGTH};
use super::fastpath::parse_fastpath_updates;
use super::{message_or_drop, RdpEvent, RdpSession, UpdateBudget};
use crate::error::RdpError;
use crate::protocol::pdu::caps::ProgramSupport;
use crate::protocol::rail::{Program, RailHandler, MAX_RAIL_MESSAGE_LEN, RAIL};
use crate::protocol::Transport;

/// What a login ends with when the server cannot open one program: its
/// Demand Active lacks the capability sets that say it does, for which "the
/// client MUST drop the connection" (MS-RDPERP 3.2.5.1.5), or it assigned no
/// channel. A frontend knows the text (`PROGRAMS_UNSUPPORTED` in the page).
pub(super) const NO_SINGLE_PROGRAMS: &str = "the server does not open single programs";

/// The channel of a session with one program.
pub(super) struct ProgramChannel {
    id: u16,
    /// What the server's Demand Active says of single programs, which each
    /// Confirm Active answers.
    pub(super) support: ProgramSupport,
    handler: RailHandler,
    reassembly: Reassembly,
}

impl ProgramChannel {
    pub(super) fn new(id: u16, support: ProgramSupport, program: Program) -> Self {
        ProgramChannel {
            id,
            support,
            handler: RailHandler::new(program),
            reassembly: Reassembly::new(RAIL, MAX_RAIL_MESSAGE_LEN),
        }
    }
}

impl<T: Transport> RdpSession<T> {
    /// Ask for the program again, in a session whose last window is closed
    /// ([`ProgramEvent::Closed`](crate::ProgramEvent::Closed)) or that did
    /// not start it. Nothing before the server's handshake.
    ///
    /// # Errors
    ///
    /// [`RdpError::Protocol`] in a session whose login named no
    /// [`program`](crate::LoginOptions::program); otherwise the transport's.
    pub async fn start_program(&mut self) -> Result<(), RdpError> {
        let Some(program) = &mut self.program else {
            return Err(RdpError::Protocol(
                "this session opened no single program".into(),
            ));
        };
        let messages = program.handler.start();
        self.send_rail(messages).await
    }

    /// Whether `channel` is the program's.
    pub(super) fn is_rail(&self, channel: u16) -> bool {
        self.program.as_ref().is_some_and(|p| p.id == channel)
    }

    /// A chunk of the `rail` channel.
    pub(super) async fn handle_rail_data(&mut self, data: &[u8]) -> Result<(), RdpError> {
        let Some(program) = &mut self.program else {
            return Ok(());
        };
        let pushed = program.reassembly.push(data);
        let Some(message) = message_or_drop(RAIL, MAX_RAIL_MESSAGE_LEN, pushed) else {
            return Ok(());
        };
        let replies = program.handler.process(&message);
        self.send_rail(replies).await
    }

    /// The orders updates of one message, each its numberOrders and its
    /// orderData: read only here, since only a session with one program is
    /// owed any.
    pub(super) async fn handle_orders(
        &mut self,
        updates: Vec<(u16, Vec<u8>)>,
    ) -> Result<(), RdpError> {
        for (number, data) in updates {
            let Some(program) = &mut self.program else {
                return Ok(());
            };
            let replies = program.handler.take_orders(number, &data);
            self.send_rail(replies).await?;
        }
        Ok(())
    }

    /// A fast-path PDU between the Font List and the Font Map: the server
    /// may send output from the first of them (MS-RDPBCGR 1.3.1.1), and the
    /// windows it names are named once. Its pictures are asked for again
    /// once the session is ready, as every login's are.
    pub(super) async fn handle_early_fastpath(&mut self, data: &[u8]) -> Result<(), RdpError> {
        if self.program.is_none() {
            return Ok(());
        }
        let mut budget = UpdateBudget::new();
        let orders = parse_fastpath_updates(data, &mut self.frag_buf, &mut budget).orders;
        budget.finish();
        self.handle_orders(orders).await
    }

    /// Let the program's handler see the time, whenever something is read.
    pub(super) async fn tick_program(&mut self) -> Result<(), RdpError> {
        let now = self.now();
        let Some(program) = &mut self.program else {
            return Ok(());
        };
        let messages = program.handler.tick(now);
        self.send_rail(messages).await
    }

    /// Queue what the program's handler has to say and send `messages`, each
    /// a message of its own, with CHANNEL_FLAG_SHOW_PROTOCOL on every chunk:
    /// the server "expects that the Channel PDU Header ... is visible for
    /// all data that flows over the RAIL virtual channel" (1.5).
    async fn send_rail(&mut self, messages: Vec<Vec<u8>>) -> Result<(), RdpError> {
        let Some(program) = &mut self.program else {
            return Ok(());
        };
        let id = program.id;
        let events = program.handler.take_events();
        self.pending_events
            .extend(events.into_iter().map(RdpEvent::Program));
        for message in messages {
            let chunks =
                virtual_channel_chunks(&message, CHANNEL_CHUNK_LENGTH, ShowProtocol::Always);
            if let Some(chunks) = chunks {
                self.send_chunks(id, &chunks).await?;
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::LoginOptions;
    use crate::testing::{self, block_on, Harness, Script, DRDYNVC_CHANNEL, RAIL_CHANNEL};
    use crate::{ProgramEvent, RdpEvent};

    fn options() -> LoginOptions {
        let mut options = testing::options();
        options.audio = false;
        options.program = Some(Program::new("notepad", "").unwrap());
        options
    }

    fn script() -> Script {
        Script {
            channels: vec![DRDYNVC_CHANNEL, RAIL_CHANNEL],
            programs: Some(0x81),
            ..Script::default()
        }
    }

    fn logged_in(script: &[u8]) -> (Harness, RdpSession<testing::Scripted>) {
        let (harness, transport) = Harness::new(script);
        let session = block_on(RdpSession::login(transport, &options())).expect("a login");
        (harness, session)
    }

    /// The next event but `Ready`, which every session begins with.
    fn next(session: &mut RdpSession<testing::Scripted>) -> RdpEvent {
        loop {
            match block_on(session.recv_event()).expect("an event") {
                RdpEvent::Ready => {}
                event => return event,
            }
        }
    }

    fn rail_messages(harness: &Harness) -> Vec<Vec<u8>> {
        testing::sent_on_channel(&harness.drain_sent(), RAIL_CHANNEL)
            .into_iter()
            .map(|chunk| {
                assert_eq!(chunk.flags & 0x10, 0x10, "SHOW_PROTOCOL on every chunk");
                chunk.data
            })
            .collect()
    }

    #[test]
    fn a_login_for_a_program_says_so_and_asks_for_it() {
        let (harness, mut session) = logged_in(&script().complete());
        let sent = harness.drain_sent().concat();
        // The channel's definition: its name, NUL-padded, and its options.
        let named = [b"rail\0\0\0\0".as_slice(), &0xC020_0000_u32.to_le_bytes()].concat();
        let holds = |bytes: &[u8]| sent.windows(bytes.len()).any(|w| w == bytes);
        assert!(holds(&named));
        // Confirm Active's two sets, no icon cache past the server's.
        assert!(holds(&[
            0x17, 0, 8, 0, 0x81, 0, 0, 0, 0x18, 0, 11, 0, 2, 0, 0, 0, 3, 12, 0
        ]));

        harness.push(&testing::rail_handshake());
        harness.push(&testing::program_windows(&[]));
        harness.push(&testing::program_result(0));
        let event = next(&mut session);
        assert!(matches!(
            event,
            RdpEvent::Program(ProgramEvent::Started { already: false })
        ));
        assert!(!event.is_session_output());
        let orders: Vec<u8> = rail_messages(&harness).iter().map(|m| m[0]).collect();
        assert_eq!(orders, [0x05, 0x0B, 0x03, 0x01]);

        harness.push(&testing::program_windows(&[7]));
        assert!(matches!(
            next(&mut session),
            RdpEvent::Program(ProgramEvent::Shown)
        ));
        // Made to fill the desktop, and given the keyboard.
        let maximise = vec![0x04, 0, 0x0a, 0, 7, 0, 0, 0, 0x30, 0xF0];
        let activate = vec![0x02, 0, 0x09, 0, 7, 0, 0, 0, 1];
        assert_eq!(rail_messages(&harness), [maximise, activate]);

        // Every window gone, told slow-path this time.
        harness.push(&testing::program_windows_slow_path(&[]));
        assert!(matches!(
            next(&mut session),
            RdpEvent::Program(ProgramEvent::Closed)
        ));
        block_on(session.start_program()).unwrap();
        assert_eq!(rail_messages(&harness)[0][0], 0x01);
    }

    /// What the server says before the Font Map is not said again.
    #[test]
    fn windows_named_while_the_login_ends_are_kept() {
        let script = script();
        let mut bytes = script.until_demand_active();
        bytes.extend(testing::program_windows(&[]));
        bytes.extend(testing::rail_handshake());
        bytes.extend(testing::fontmap(script.share_id));
        let (harness, _session) = logged_in(&bytes);
        let last = rail_messages(&harness)
            .pop()
            .expect("the program asked for");
        assert_eq!(last[0], 0x01);
    }

    #[test]
    fn a_server_that_opens_no_single_programs_ends_the_login() {
        let without_sets = Script {
            programs: None,
            ..script()
        };
        let not_supported = Script {
            programs: Some(0x80),
            ..script()
        };
        let without_a_channel = Script {
            channels: vec![DRDYNVC_CHANNEL],
            ..script()
        };
        for script in [without_sets, not_supported, without_a_channel] {
            let (_harness, transport) = Harness::new(&script.complete());
            let end = block_on(RdpSession::login(transport, &options()));
            let said = end.err().expect("no session").to_string();
            assert_eq!(said, format!("Unsupported: {NO_SINGLE_PROGRAMS}"));
        }
    }

    /// A desktop's login says nothing of single programs, whatever the
    /// server offers, and reads no orders.
    #[test]
    fn a_desktops_login_is_as_it_was() {
        let script = Script {
            channels: vec![DRDYNVC_CHANNEL],
            programs: Some(0x81),
            ..Script::default()
        };
        let mut options = options();
        options.program = None;
        let (harness, transport) = Harness::new(&script.complete());
        let mut session = block_on(RdpSession::login(transport, &options)).unwrap();
        let sent = harness.drain_sent().concat();
        assert!(!sent.windows(4).any(|w| w == b"rail"));
        assert!(!sent.windows(4).any(|w| w == [0x17, 0, 8, 0]));
        harness.push(&testing::program_windows(&[7]));
        harness.hang_up();
        assert!(next_or_end(&mut session).is_none());
        assert!(block_on(session.start_program()).is_err());
    }

    fn next_or_end(session: &mut RdpSession<testing::Scripted>) -> Option<RdpEvent> {
        loop {
            match block_on(session.recv_event()) {
                Ok(RdpEvent::Ready) => {}
                Ok(event) => return Some(event),
                Err(_) => return None,
            }
        }
    }
}
