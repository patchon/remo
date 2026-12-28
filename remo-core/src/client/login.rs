//! The connection sequence, from the X.224 request to the first frame.
//!
//! `login` runs it end to end -- X.224, TLS, NLA, MCS/GCC, licensing,
//! capabilities, activation -- and returns a session `recv_event` can read
//! from. The activation half is here too: `answer_demand_active` takes a
//! Demand Active and sends the activation PDUs, and `wait_for_fontmap` waits
//! for the FontMap that ends login's activation. `recv_event` answers a
//! reactivation through the same `answer_demand_active` and waits for its
//! FontMap with `awaiting_fontmap`, since it must not block.

use super::channel::{Outbox, Reassembly, MAX_CHANNEL_MESSAGE_LEN};
use super::options::Stage;
use super::program::{ProgramChannel, NO_SINGLE_PROGRAMS};
use super::{
    fastpath_input_allowed, hwheel_input_allowed, unicode_input_allowed, ClipboardChannel,
};
use crate::client::pdu::{build_client_info, build_data_pdu, next_share_control_pdu};
use crate::client::{
    answer_message_channel, Credentials, LoginOptions, RdpEvent, RdpSession, RdstlsCredentials,
};
use crate::core::lines::{log_per_message, PerMessage};
use crate::error::RdpError;
use crate::protocol::autodetect::AutoDetect;
use crate::protocol::drdynvc::DrdynvcHandler;
use crate::protocol::lic::{is_licensing_pdu, secured, LicenseNews, Licensing, Step};
use crate::protocol::nla::cssp::Cssp;
use crate::protocol::pdu::caps::{
    build_all_capabilities, build_program_capabilities, parse_demand_active, DemandActive,
};
use crate::protocol::pdu::error_info::ErrorInfo;
use crate::protocol::pdu::{
    build_confirm_active, build_control, build_font_list, build_synchronize, keep_error_info,
    ShareControlHeader, ShareDataHeader, CTRLACTION_COOPERATE, CTRLACTION_REQUEST_CONTROL,
    PDUTYPE2_CONTROL, PDUTYPE2_FONTLIST, PDUTYPE2_FONTMAP, PDUTYPE2_SET_ERROR_INFO_PDU,
    PDUTYPE2_SYNCHRONIZE, PDUTYPE_CONFIRMACTIVEPDU, PDUTYPE_DATAPDU, PDUTYPE_DEACTIVATEALLPDU,
    PDUTYPE_DEMANDACTIVEPDU, PDUTYPE_SERVER_REDIR_PKT,
};
use crate::protocol::rail::{RAIL, RAIL_OPTIONS};
use crate::protocol::rdpdr::{RdpdrHandler, MAX_RDPDR_MESSAGE_LEN, RDPDR, RDPDR_OPTIONS};
use crate::protocol::rdpsnd::RdpsndHandler;
use crate::protocol::rdstls::{
    build_authentication_request, AuthResponse, Capabilities, CAPABILITIES_LEN, RESPONSE_LEN,
};
use crate::protocol::t125::gcc::{create_gcc_data, Channel, ClientData, MonitorLayout, ServerData};
use crate::protocol::t125::mcs::McsClient;
use crate::protocol::tpkt::Tpkt;
use crate::protocol::x224::{
    requested_names, requested_protocols, PROTOCOL_HYBRID, PROTOCOL_RDSTLS, PROTOCOL_SSL, X224,
};
use crate::protocol::Transport;

/// The clipboard's static channel, in lower case: FreeRDP's server opens a
/// static channel by a case-sensitive compare with the name the client sent
/// (`libfreerdp/core/server.c`), although MS-RDPECLIP 2.1 spells it
/// `CLIPRDR`.
const CLIPRDR: &str = "cliprdr";

/// Its CHANNEL_DEF options (MS-RDPBCGR 2.2.1.3.4.1): INITIALIZED,
/// ENCRYPT_RDP, COMPRESS_RDP and SHOW_PROTOCOL, as FreeRDP's client asks,
/// which worked against grd in spike A. The server ignores all but
/// COMPRESS_RDP, which asks for compression only "if RDP data is being
/// compressed", and this client asks for none.
const CLIPRDR_OPTIONS: u32 = 0xC0A0_0000;

/// How long a frontend gives one connection attempt before it gives up on
/// it, the deadline it hands [`RdpSession::login_with_deadline`].
///
/// The browser gives the proxy this long to open the WebSocket and then the
/// login as long again; the live harness gives its TCP connect and the login
/// one window of this length. It is the caller's policy rather than anything
/// a protocol asks for,
/// but kept here so that it exists once (WASM-14).
pub const CONNECT_TIMEOUT: core::time::Duration = core::time::Duration::from_secs(30);

impl<T: Transport> RdpSession<T> {
    /// [`RdpSession::login`] with a deadline: whichever of the two finishes
    /// first decides, and a login that loses is dropped, which drops the
    /// transport and so closes the socket.
    ///
    /// A server is free to accept a connection and then say nothing, and
    /// none of the reads in the connection sequence has a timeout of its
    /// own; the browser had no deadline at all and stayed at "connecting"
    /// for as long as the peer kept the socket open (WASM-14).
    ///
    /// `expires` is the caller's timer, because core has no runtime: it is
    /// driven by tokio in the live checks and by the browser's event loop in
    /// wasm, and a sleep that works in one does not exist in the other. Pass
    /// `tokio::time::sleep(d)` or a `setTimeout` wrapped in a future. A
    /// timer that never fires makes this exactly [`RdpSession::login`].
    ///
    /// The login is polled first, so a result that is already there is
    /// never thrown away for a deadline that came due in the same poll.
    ///
    /// # Errors
    ///
    /// Everything [`RdpSession::login`] can return, plus [`RdpError::Io`] with
    /// a "login timed out" message when `expires` wins the race.
    pub async fn login_with_deadline<F: core::future::Future<Output = ()>>(
        transport: T,
        options: &LoginOptions,
        expires: F,
    ) -> Result<Self, RdpError> {
        let started = web_time::Instant::now();
        let mut login = Box::pin(Self::login(transport, options));
        let mut expires = Box::pin(expires);
        let finished = core::future::poll_fn(|cx| {
            if let core::task::Poll::Ready(result) = core::future::Future::poll(login.as_mut(), cx)
            {
                return core::task::Poll::Ready(Some(result));
            }
            match core::future::Future::poll(expires.as_mut(), cx) {
                core::task::Poll::Ready(()) => core::task::Poll::Ready(None),
                core::task::Poll::Pending => core::task::Poll::Pending,
            }
        })
        .await;
        finished.unwrap_or_else(|| {
            let waited = started.elapsed();
            log::error!("[client] login timed out after {waited:?}");
            Err(RdpError::Io(format!("login timed out after {waited:?}")))
        })
    }

    /// Perform full RDP login and return a ready session.
    ///
    /// Runs X.224 -> TLS -> CredSSP/NLA, or RDSTLS when the options carry a
    /// redirect's credentials and the server selects it -> MCS/GCC ->
    /// licensing -> capabilities -> activation with the given
    /// [`LoginOptions`]. H.264 the graphics
    /// channel carries is handed on undecoded (`RdpEvent::H264Nal`).
    ///
    /// When `recv_event` later returns `RdpEvent::Redirect(r)`, this session is
    /// over: drop it, open a new transport to `r.target_host()` or the same
    /// host, and call `login` again with `options.follow(&r)`.
    ///
    /// None of the reads in the sequence has a timeout of its own, so a server
    /// that accepts the connection and then goes quiet leaves this future
    /// pending for as long as it keeps the socket open.
    /// [`RdpSession::login_with_deadline`] is the same sequence for a caller
    /// that cannot wait that long.
    ///
    /// # Errors
    ///
    /// - [`RdpError::Io`] or [`RdpError::Closed`] if the transport fails or
    ///   the peer hangs up part-way through the sequence.
    /// - [`RdpError::Disconnected`] in `Closed`'s place when the server said
    ///   why first, in a Set Error Info PDU (MS-RDPBCGR 2.2.5.1.1), as
    ///   `recv_event` ends; the reason stays the session's after a login that
    ///   goes on.
    /// - [`RdpError::Auth`] if the server rejects the credentials, or the
    ///   CredSSP/NTLM exchange does not verify, or the server refuses an
    ///   RDSTLS sign-in, naming its result code.
    /// - [`RdpError::Protocol`] if any PDU of the sequence is malformed, or
    ///   the server answers with one that does not belong at that step —
    ///   including a licensing error PDU that is not the "no licence needed"
    ///   one, or a Server Core Data echoing other requested protocols than
    ///   the X.224 Connection Request's (MS-RDPBCGR 3.2.5.3.4).
    /// - [`RdpError::Unsupported`] if the server sends a Server Redirection
    ///   PDU before the session is active; that case has to be handled from
    ///   `recv_event`, not from here.
    ///
    /// On any error the transport is dropped with the session, so the socket
    /// closes.
    pub async fn login(transport: T, options: &LoginOptions) -> Result<Self, RdpError> {
        // The server's reason, should it end the connection during the login
        // once it has said why: a Windows server refusing an account the
        // right to sign in remotely, or a licence it cannot grant, sends a
        // Set Error Info PDU and then disconnects (R1-61).
        let mut reason = None;
        let login = Self::connection_sequence(transport, options, &mut reason).await;
        login.map_err(|e| e.with_server_reason(reason))
    }

    /// The sequence [`RdpSession::login`] runs, keeping in `reason` the last
    /// code other than ERRINFO_NONE of a Set Error Info PDU it reads, before
    /// the Demand Active and during activation alike, which the session it
    /// returns keeps.
    async fn connection_sequence(
        transport: T,
        options: &LoginOptions,
        reason: &mut Option<ErrorInfo>,
    ) -> Result<Self, RdpError> {
        let Credentials {
            domain,
            user,
            password,
        } = &options.credentials;
        let kbd_layout = options.kbd_layout;

        // This login's auto-detection, which has heard nothing, and the
        // network sink is told so before anything is read: each login's
        // counts start at 0, and a frontend holds what it was told last, a
        // redirected or rejoined login's earlier server's round trip, until
        // it hears otherwise (R1-01).
        let mut autodetect = AutoDetect::new();
        if let Some(sink) = &options.network_sink {
            sink(autodetect.seen());
        }

        // Step 1: X.224 connection negotiation
        let tpkt = Tpkt::new(transport);
        let mut x224 = X224::new(tpkt);
        options.stage(Stage::Negotiating);
        // RDSTLS only with something to sign in with: a server may select
        // only what was asked (MS-RDPBCGR 2.2.1.2.1).
        let requested = requested_protocols(options.rdstls.is_some());
        x224.connect(user, options.routing_token.as_deref(), requested)
            .await?;
        // Never the user: after a redirect it is the redirect's, half of a
        // one-time credential (CLAUDE.md, Logging conventions).
        log::debug!(
            "[client] X.224 Connection Request sent, asking for {}",
            requested_names(requested)
        );
        // `recv_confirm` names what the server selected.
        let selected_protocol = x224.recv_confirm().await?;
        let negotiation = x224.negotiation();
        let extended_client_data = x224.extended_client_data();
        let monitors = login_monitors(options, extended_client_data);
        // The session's desktop, which the Confirm Active's Bitmap
        // Capability Set and Suppress Output's rectangle carry: a server that
        // reads the monitors makes the desktop they span.
        let (width, height) = match (&monitors, &options.monitors) {
            (Some(layout), _) => layout.size(),
            (None, Some(refused)) => primary_size(refused),
            (None, None) => (options.width, options.height),
        };
        let (core_width, core_height) = monitors.as_ref().map_or((width, height), core_data_size);
        if (core_width, core_height) != (width, height) {
            log::debug!(
                "[client] the {width}x{height} union is past Client Core Data's {MAX_CORE_DESKTOP}, \
                 which asks for the {core_width}x{core_height} primary (MS-RDPBCGR 3.3.5.3.3)"
            );
        }

        // Step 2: TLS upgrade. The transport runs its own TLS to the server
        // and hands back the subjectPublicKey of the certificate its
        // handshake was given, verified unless the user turned verification
        // off (`--insecure-server-tls`), in which case only the handshake
        // signature proves the server holds that key: in the browser the
        // `Tunnel` the wasm's `WsTransport` runs over the
        // WebSocket (docs/design/2026-10-09-browser-tls.md).
        let pub_key = if matches!(
            selected_protocol,
            PROTOCOL_SSL | PROTOCOL_HYBRID | PROTOCOL_RDSTLS
        ) {
            options.stage(Stage::Securing);
            let pk = x224.tpkt_mut().transport_mut().start_tls().await?;
            log::debug!(
                "[client] TLS established, the server's public key is {} bytes",
                pk.len()
            );
            // CredSSP seals the credentials against the server's public key
            // (MS-CSSP 3.1.5 pubKeyAuth); an empty key is no binding at all,
            // so a MITM that terminated the TLS leg would get the password.
            // Refuse before step 3 writes anything. PROTOCOL_SSL never reads
            // the key, so it stays free to hand back an empty one.
            if selected_protocol == PROTOCOL_HYBRID && pk.is_empty() {
                return Err(RdpError::Protocol(
                    "server public key is missing, cannot bind CredSSP to the server certificate"
                        .into(),
                ));
            }
            pk
        } else {
            Vec::new()
        };

        // Step 3: CredSSP / NLA authentication, or RDSTLS's in its place
        if matches!(selected_protocol, PROTOCOL_HYBRID | PROTOCOL_RDSTLS) {
            options.stage(Stage::Authenticating);
        }
        let transport = if selected_protocol == PROTOCOL_HYBRID {
            let inner_transport = x224.into_tpkt().into_transport();
            let mut cssp = Cssp::new(inner_transport, domain, user, password);
            // `authenticate` says each of its steps.
            cssp.authenticate(&pub_key).await?;
            cssp.into_transport()
        } else if selected_protocol == PROTOCOL_RDSTLS {
            // `recv_confirm` takes RDSTLS only after a request that named it,
            // which only options with the credentials make.
            let Some(rdstls) = &options.rdstls else {
                return Err(RdpError::Protocol(
                    "the server selected RDSTLS, and this login has no credentials for it".into(),
                ));
            };
            let mut transport = x224.into_tpkt().into_transport();
            rdstls_sign_in(&mut transport, rdstls, domain).await?;
            transport
        } else {
            x224.into_tpkt().into_transport()
        };

        // Step 4: Re-wrap transport (after CredSSP the TLS stream is reused)
        let tpkt = Tpkt::new(transport);
        let x224 = X224::resume(tpkt, negotiation);

        // Step 5: MCS / GCC connection
        let mut client_data = ClientData {
            width: core_width,
            height: core_height,
            kbd_layout,
            server_selected_protocol: selected_protocol,
            redirected_session_id: options.redirected_session_id,
            scale: options.scale,
            monitors,
            extended_client_data,
            ..ClientData::default()
        };
        if let Some(scale) = options.scale {
            log::debug!(
                "[client] login asks for {}x{} at desktop scale {}% (MS-RDPBCGR 2.2.1.3.2)",
                core_width,
                core_height,
                scale.desktop()
            );
        }

        if !options.audio && !options.redirects() {
            // A login that may share a printer or a folder names it even with the sound off: a
            // Windows server starts no device redirection without it
            // (measured 2026-12-28 on Windows 11 and Server 2025: `rdpdr`
            // joined and never a Server Announce Request). Client Info then
            // says INFO_NOAUDIOPLAYBACK all the same, and nothing reads the
            // channel. Otherwise a channel cannot be given back once it is named, and naming it
            // is what starts the capture (see `LoginOptions::audio`).
            client_data.channels.retain(|c| c.name != "rdpsnd");
        }
        if options.clipboard.is_some() {
            // Named only when asked: grd creates its clipboard for a client
            // that joined `cliprdr` and no other (`grd-session-rdp.c`).
            client_data.channels.push(Channel {
                name: CLIPRDR.into(),
                options: CLIPRDR_OPTIONS,
            });
        }
        if options.audio || options.redirects() {
            // Device redirection, for a printer or a folder the frontend may
            // share (`protocol::rdpepc`, `protocol::drive`), and with sound alone of no device: a
            // Windows server sets sound up only for a client whose `rdpdr`
            // initialization has run (`protocol::rdpdr`, SC-19). Last, so
            // the channels before it keep the ids they had.
            client_data.channels.push(Channel {
                name: RDPDR.into(),
                options: RDPDR_OPTIONS,
            });
        }
        if options.program.is_some() {
            client_data.channels.push(Channel {
                name: RAIL.into(),
                options: RAIL_OPTIONS,
            });
        }
        let gcc_data = create_gcc_data(&client_data)?;
        options.stage(Stage::Connecting);
        let mut mcs = McsClient::new(x224);
        mcs.connect(&gcc_data).await?;
        log::debug!(
            "[client] MCS Connect Initial sent: desktop {core_width}x{core_height}, static channels {}",
            channel_names(&client_data.channels)
        );
        let server_data = mcs.recv_connect_response().await?;
        check_requested_protocols(server_data.client_requested_protocols, requested)?;
        mcs.erect_domain().await?;
        mcs.attach_user().await?;
        mcs.recv_attach_user_confirm().await?;

        // Step 6: Join all channels
        let user_channel = mcs.user_channel;
        let io_channel = mcs.io_channel();
        mcs.channel_join(user_channel).await?;
        mcs.recv_channel_join_confirm(user_channel).await?;
        mcs.channel_join(io_channel).await?;
        mcs.recv_channel_join_confirm(io_channel).await?;
        if let Some(msg_ch) = server_data.msg_channel {
            mcs.channel_join(msg_ch).await?;
            mcs.recv_channel_join_confirm(msg_ch).await?;
        }
        for ch in server_data.channels_to_join(&client_data.channels) {
            mcs.channel_join(ch).await?;
            mcs.recv_channel_join_confirm(ch).await?;
        }
        log::debug!(
            "[client] MCS channels joined: {}",
            joined_channels(
                user_channel,
                io_channel,
                &server_data,
                &client_data.channels
            )
        );

        // `recv_event` and the Demand Active wait below read the message
        // channel before the I/O channel, so one given an id already in use
        // would take that channel's PDUs (CL-20).
        let msg_channel = distinct_channel(
            "the message",
            server_data.msg_channel,
            &[
                (Some(io_channel), "the I/O channel"),
                (Some(user_channel), "the user channel"),
                (Some(FAST_PATH_MARKER), "the fast-path marker"),
            ],
            "the session answers no auto-detect request",
        );

        // Step 7: Send ClientInfo PDU (with 4-byte security header for enhanced security)
        // The password rides in Client Info only after CredSSP ran: NLA is the
        // one step that binds the credential to the TLS key, and the
        // browser's verification of the server certificate can be turned
        // off (`--insecure-server-tls`), so on a TLS-only session the
        // password could go to whoever terminated TLS. Without NLA the
        // server gets no password and shows its own logon screen (SEC-01).
        let info_password = if selected_protocol == PROTOCOL_HYBRID {
            Some(password.as_str())
        } else if selected_protocol == PROTOCOL_RDSTLS {
            // RDSTLS signed the login in with the redirect's one-time
            // credential, unbound to the TLS key as CredSSP binds it, so the
            // person's password has no business here either.
            log::debug!("[client] signed in over RDSTLS: the password stays out of Client Info");
            None
        } else {
            log::warn!(
                "[client] selected_protocol=0x{:08x} is not PROTOCOL_HYBRID: the password stays out of Client Info, log in on the remote logon screen",
                selected_protocol
            );
            None
        };
        let info_pdu = build_client_info(
            domain,
            user,
            info_password,
            options.audio,
            options.microphone,
            options.program.is_some(),
        );
        mcs.send_data(io_channel, &info_pdu).await?;
        log::debug!("[client] Client Info sent");
        options.stage(Stage::Licensing);

        // Steps 8-9: License exchange loop + Demand Active PDU
        // License PDUs carry a TS_SECURITY_HEADER; Demand Active has none and
        // starts with a ShareControlHeader.
        let mut licensing =
            Licensing::new(options.license_device.as_ref(), &options.licenses, user);
        let mut asked = false;
        let active = loop {
            let (channel, data) = mcs.recv_data().await?;
            // Lengths and ids only: this may be any channel's data, the
            // clipboard's included.
            log::trace!(
                "[client] step8: {} bytes on channel {}",
                data.len(),
                channel
            );
            if data.is_empty() {
                continue;
            }
            if Some(channel) == msg_channel {
                answer_message_channel(
                    &mut mcs,
                    &mut autodetect,
                    options.network_sink.as_ref(),
                    channel,
                    &data,
                )
                .await?;
                continue;
            }
            // A fast-path update before Demand Active is skipped as
            // `wait_for_fontmap` skips one, without a line; data on another
            // channel is said, since nothing should be there yet.
            if channel == 0xFFFF {
                continue;
            }
            if channel != io_channel {
                log::warn!(
                    "[client] ignoring {} bytes on channel {} while waiting for Demand Active",
                    data.len(),
                    channel
                );
                continue;
            }
            if is_licensing_pdu(&data) {
                if data.len() >= 4 {
                    // An `Err` means the licensing phase has nowhere to go,
                    // so no Demand Active is coming and propagating beats
                    // waiting for it.
                    match licensing.receive(&data[4..])? {
                        Step::Wait => {}
                        Step::Answer(message) => {
                            // Before the first of them goes: it is what tells
                            // the server who this device is.
                            if !std::mem::replace(&mut asked, true) {
                                say_license(options, LicenseNews::Asked);
                            }
                            mcs.send_data(io_channel, &secured(&message)).await?;
                        }
                        Step::Done(issued) => {
                            log::debug!("[client] licensing done");
                            if let Some(license) = issued {
                                say_license(options, LicenseNews::Issued(license));
                            }
                        }
                        Step::Refuse(message, error) => {
                            mcs.send_data(io_channel, &secured(&message)).await?;
                            return Err(error);
                        }
                    }
                } else {
                    log::warn!(
                        "[client] a licensing PDU of {} bytes, too short for its security header, skipped",
                        data.len()
                    );
                }
            } else {
                // No security header: Share Control PDUs, as many as the
                // indication carries, each its `totalLength` long
                // (MS-RDPBCGR 2.2.8.1.1.1.1), as `recv_event` reads them
                // (audit 2026-10-22, REF-008), the indication's lines one
                // message's, however the walk ends (R3-03).
                let mut lines = PerMessage::default();
                let found = demand_active_in(&data, options, reason, &mut lines);
                lines.finish("client");
                if let Some(active) = found? {
                    break active;
                }
            }
        };
        options.stage(Stage::Activating);
        // The desktop the server's Demand Active names, taken by the rule a
        // reactivation's is: the session's size, and what the first Confirm
        // Active and Suppress Output carry (D-12, R1-60). One Demand Active,
        // whose lines no bound reaches.
        let (width, height) = session_desktop(
            (width, height),
            active.desktop,
            "client",
            &mut PerMessage::default(),
        );

        // The two static channels this client reads from. Their ids come
        // back in the order the names went out in Client Network Data
        // (MS-RDPBCGR 2.2.1.4.4), so they are found by pairing the reply
        // with the list that was sent rather than by a constant index:
        // indexing couples the two ends silently, and a reordered request
        // would route audio into the graphics handler with every PDU still
        // parsing.
        //
        // MS-RDPBCGR 2.2.1.4.4 has the server name every id and nothing there
        // stops it naming one already in use, while `recv_event` reads an id
        // as one channel, in the order message channel, rdpsnd, cliprdr,
        // drdynvc, I/O. So each channel is refused an id one before it in
        // that order, or the I/O or user channel, already has (CL-20).
        let mut in_use = vec![
            (Some(io_channel), "the I/O channel"),
            (Some(user_channel), "the user channel"),
            (msg_channel, "the message channel"),
            // Not a channel: `McsClient::recv_data`'s id for a fast-path PDU,
            // which `recv_event` reads first, so a channel given it would
            // never read a PDU.
            (Some(FAST_PATH_MARKER), "the fast-path marker"),
        ];
        let rdpsnd_channel = server_data.static_channel_id(&client_data.channels, "rdpsnd");
        let drdynvc_channel = server_data.static_channel_id(&client_data.channels, "drdynvc");
        // A server may answer for fewer channels than were asked for. The
        // session still runs: without rdpsnd it is silent, and without
        // drdynvc there are no dynamic virtual channels, so no RDPGFX and
        // only the legacy bitmap updates. Neither is worth refusing a
        // desktop over, but both are worth saying out loud.
        // Only when it was asked for: a session that chose silence has no
        // rdpsnd channel by construction, and warning about that would train
        // the reader to ignore the case where a server really did withhold it.
        if options.audio && rdpsnd_channel.is_none() {
            log::warn!("[client] the server assigned no rdpsnd channel, the session has no audio");
        }
        if drdynvc_channel.is_none() {
            log::warn!(
                "[client] the server assigned no drdynvc channel, the session has no dynamic virtual channels and so no RDPGFX"
            );
        }
        let rdpsnd_channel = distinct_channel(
            "rdpsnd",
            rdpsnd_channel,
            &in_use,
            "the session has no audio",
        );
        in_use.push((rdpsnd_channel, "rdpsnd"));
        let drdynvc_channel = distinct_channel(
            "drdynvc",
            drdynvc_channel,
            &in_use,
            "the session has no dynamic virtual channels and so no RDPGFX",
        );
        in_use.push((drdynvc_channel, "drdynvc"));
        // A server that assigns it none, or an id another channel has,
        // leaves the session without it: sound from a Windows server is
        // what goes with it, said by the speaker that never turns on.
        let rdpdr_channel = distinct_channel(
            RDPDR,
            server_data.static_channel_id(&client_data.channels, RDPDR),
            &in_use,
            "a Windows server sets no sound up, and there are no devices",
        );
        in_use.push((rdpdr_channel, RDPDR));
        let program = match &options.program {
            None => None,
            Some(program) => {
                let id = distinct_channel(
                    RAIL,
                    server_data.static_channel_id(&client_data.channels, RAIL),
                    &in_use,
                    "the program cannot be asked for",
                );
                let (Some(id), Some(support)) = (id, active.programs) else {
                    return Err(RdpError::Unsupported(NO_SINGLE_PROGRAMS.into()));
                };
                in_use.push((Some(id), RAIL));
                Some(ProgramChannel::new(id, support, program.clone()))
            }
        };
        let clipboard = options.clipboard.and_then(|direction| {
            let id = server_data.static_channel_id(&client_data.channels, CLIPRDR);
            let Some(id) = id else {
                log::warn!(
                    "[client] the server assigned no cliprdr channel, the session has no clipboard"
                );
                return None;
            };
            // The transport's trace dumps print the I/O channel's user data
            // whole, so a clipboard on that id would put its text in a trace
            // log; on any other id in use it would take that channel's PDUs
            // or miss its own.
            let id =
                distinct_channel("cliprdr", Some(id), &in_use, "the session has no clipboard")?;
            Some(ClipboardChannel::new(id, direction, options))
        });

        let mut session = RdpSession {
            mcs,
            share_id: active.share_id,
            io_channel,
            user_channel,
            width,
            height,
            kbd_layout,
            frag_buf: super::fastpath::FragmentChain::default(),
            // Named for the printer's sake alone, it is nobody's to read.
            rdpsnd_channel: rdpsnd_channel.filter(|_| options.audio),
            rdpsnd_handler: {
                let mut h = RdpsndHandler::new();
                h.set_announce_opus(options.audio_opus);
                h
            },
            rdpsnd_reassembly: Reassembly::new("rdpsnd", MAX_CHANNEL_MESSAGE_LEN),
            rdpdr_channel,
            rdpdr_handler: RdpdrHandler::new(),
            rdpdr_reassembly: Reassembly::new(RDPDR, MAX_RDPDR_MESSAGE_LEN),
            rdpdr_outbox: Outbox::for_devices(),
            printing: options.printer,
            folders: options.drive,
            program,
            drdynvc_channel,
            msg_channel,
            autodetect,
            drdynvc_handler: {
                let mut h = DrdynvcHandler::new();
                h.set_audio(options.audio);
                h.set_announce_opus(options.audio_opus);
                h.set_ack_frames_when_decoded(options.ack_frames_when_decoded);
                h.set_devices(options.camera, options.microphone, options.usb);
                if let Some(clock) = &options.clock {
                    h.set_clock(std::rc::Rc::clone(clock));
                }
                h
            },
            drdynvc_reassembly: Reassembly::new("drdynvc", MAX_CHANNEL_MESSAGE_LEN),
            pending_audio: std::collections::VecDeque::new(),
            pending_events: std::collections::VecDeque::new(),
            awaiting_fontmap: false,
            last_error_info: *reason,
            last_force_refresh: None,
            pending_acks: std::collections::VecDeque::new(),
            pending_frame_acks: std::collections::VecDeque::new(),
            fastpath_input: fastpath_input_allowed(active.input_flags),
            unicode_input: unicode_input_allowed(active.input_flags),
            hwheel_input: hwheel_input_allowed(active.input_flags),
            hwheel_refused_said: false,
            clipboard,
            clock: options.clock.clone(),
            stage_sink: options.stage_sink.clone(),
            network_sink: options.network_sink.clone(),
        };

        // Steps 10-12: Confirm Active, sync sequence, wait for FontMap. What
        // the server says meanwhile is the session's to keep
        // (`activation_pdu`), and the login's reason should it end here.
        let activated = session.complete_activation().await;
        *reason = session.last_error_info;
        activated?;

        // Tell the server to start sending display updates (MS-RDPBCGR
        // 2.2.11.3.1): one Suppress Output, whose line no bound reaches.
        session
            .send_suppress_output(&mut PerMessage::default())
            .await?;

        // The connection sequence is over: `complete_activation` consumed the
        // Font Map PDU, which is the last PDU of the Connection Finalization
        // phase (MS-RDPBCGR 1.3.1.1 phase 10, section 2.2.1.22). Report it as
        // the session's first event, ahead of anything the server sends.
        session.pending_events.push_back(RdpEvent::Ready);

        Ok(session)
    }

    /// Confirm Active PDU + synchronize sequence + wait for FontMap.
    /// Called from `login`; a cancelled login (`login_with_deadline`'s
    /// deadline) drops the session with it, so nothing here has to survive
    /// a cancel. A reactivation inside `recv_event` uses
    /// [`answer_demand_active`](Self::answer_demand_active) and
    /// `awaiting_fontmap` instead.
    async fn complete_activation(&mut self) -> Result<(), RdpError> {
        // One Confirm Active, whose line no bound reaches.
        self.send_activation(&mut PerMessage::default()).await?;
        self.wait_for_fontmap().await
    }

    /// The client half of activation (MS-RDPBCGR 1.3.1.1 steps 10-12, sends
    /// only): Confirm Active, Synchronize, Control Cooperate, Control Request
    /// and FontList, its line through `lines`, the count of the message
    /// whose Demand Active it answers.
    pub(super) async fn send_activation(&mut self, lines: &mut PerMessage) -> Result<(), RdpError> {
        // Confirm Active PDU (2.2.1.13.2)
        let (mut caps, mut num_caps) =
            build_all_capabilities(self.width, self.height, self.kbd_layout);
        if let Some(program) = &self.program {
            let (sets, num) = build_program_capabilities(&program.support);
            caps.extend_from_slice(&sets);
            num_caps += num;
        }
        let confirm_body = build_confirm_active(self.share_id, &caps, num_caps)?;
        let confirm_sch = ShareControlHeader::build(
            PDUTYPE_CONFIRMACTIVEPDU,
            self.user_channel,
            confirm_body.len(),
        );
        let confirm_pdu = [confirm_sch, confirm_body].concat();
        self.mcs.send_data(self.io_channel, &confirm_pdu).await?;
        log_per_message!(
            lines,
            Debug,
            "Confirm Active",
            "[client] Confirm Active sent: desktop {}x{}, share 0x{:08x}",
            self.width,
            self.height,
            self.share_id
        );

        // Synchronize (2.2.1.14), Control Cooperate (2.2.1.15), Control
        // Request (2.2.1.16) and Font List (2.2.1.18)
        for (pdu_type2, body) in [
            (PDUTYPE2_SYNCHRONIZE, build_synchronize()),
            (PDUTYPE2_CONTROL, build_control(CTRLACTION_COOPERATE)),
            (PDUTYPE2_CONTROL, build_control(CTRLACTION_REQUEST_CONTROL)),
            (PDUTYPE2_FONTLIST, build_font_list()),
        ] {
            let pdu = build_data_pdu(self.share_id, self.user_channel, pdu_type2, &body);
            self.mcs.send_data(self.io_channel, &pdu).await?;
        }
        Ok(())
    }

    /// Take a Demand Active (MS-RDPBCGR 2.2.1.13.1) whose `shareId` starts
    /// at `pos`: its share id, desktop ([`session_desktop`]) and input flags
    /// become the session's, and the activation PDUs go out under them.
    /// Login's wait for the FontMap and `recv_event`'s reactivation
    /// (1.3.1.3) both answer through here, so a reactivation is the same
    /// exchange wherever it lands. `Ok(false)` for a Demand Active too short
    /// to hold its share id, which is ignored. Its lines go through
    /// `lines`, its message's count of each kind, since one indication may
    /// carry thousands of Demand Actives (R3-03).
    pub(super) async fn answer_demand_active(
        &mut self,
        data: &[u8],
        pos: usize,
        context: &str,
        lines: &mut PerMessage,
    ) -> Result<bool, RdpError> {
        let Some(active) = parse_demand_active(data, pos) else {
            log_per_message!(
                lines,
                Warn,
                "short Demand Active",
                "[{context}] Demand Active too short, ignored"
            );
            return Ok(false);
        };
        if let Some(program) = &mut self.program {
            program.support = active
                .programs
                .ok_or_else(|| RdpError::Unsupported(NO_SINGLE_PROGRAMS.into()))?;
        }
        self.share_id = active.share_id;
        (self.width, self.height) =
            session_desktop((self.width, self.height), active.desktop, context, lines);
        self.fastpath_input = fastpath_input_allowed(active.input_flags);
        self.unicode_input = unicode_input_allowed(active.input_flags);
        self.hwheel_input = hwheel_input_allowed(active.input_flags);
        log_per_message!(
            lines,
            Debug,
            "Demand Active",
            "[{context}] Demand Active received: share 0x{:08x}, fast-path input {}",
            self.share_id,
            allowed(self.fastpath_input)
        );
        self.send_activation(lines).await?;
        Ok(true)
    }

    /// Block until the server's FontMap PDU, which ends activation. A
    /// Deactivate All and a new Demand Active before it re-run activation
    /// (MS-RDPBCGR 1.3.1.3), and the wait goes on for the FontMap that ends
    /// that one (CL-4).
    async fn wait_for_fontmap(&mut self) -> Result<(), RdpError> {
        log::trace!("[client] waiting for the Font Map");
        loop {
            let (ch, data) = self.mcs.recv_data().await?;
            if ch == 0xFFFF {
                self.handle_early_fastpath(&data).await?;
                continue;
            }
            if self.is_rail(ch) {
                self.handle_rail_data(&data).await?;
                continue;
            }
            if Some(ch) == self.msg_channel {
                answer_message_channel(
                    &mut self.mcs,
                    &mut self.autodetect,
                    self.network_sink.as_ref(),
                    ch,
                    &data,
                )
                .await?;
                continue;
            }
            // Share-control PDUs arrive on the I/O channel and nowhere else,
            // as in `recv_event`: anything on another channel is static
            // channel data, and read as a share header it could end
            // activation. A server has no business sending any before the
            // session is ready (grd starts its clipboard only then), so it
            // is said, by channel and length alone, since the bytes can be a
            // clipboard's.
            if ch != self.io_channel {
                log::warn!(
                    "[client] ignoring {} bytes on channel {} while waiting for FontMap",
                    data.len(),
                    ch
                );
                continue;
            }
            // As many Share Control PDUs as the indication carries, each
            // its `totalLength` long (audit 2026-10-22, REF-008), the
            // indication's lines one message's, however the walk ends
            // (R3-03).
            let mut lines = PerMessage::default();
            let ended = self.walk_activation_pdus(&data, &mut lines).await;
            lines.finish("client");
            if ended? {
                return Ok(());
            }
        }
    }

    /// Every Share Control PDU of one I/O channel indication during
    /// activation, through [`activation_pdu`](Self::activation_pdu) with the
    /// indication's count of lines: `true` once the FontMap has come.
    async fn walk_activation_pdus(
        &mut self,
        data: &[u8],
        lines: &mut PerMessage,
    ) -> Result<bool, RdpError> {
        let mut offset = 0;
        while let Some((pdu, next)) = next_share_control_pdu(data, offset) {
            offset = next;
            if self.activation_pdu(pdu, lines).await? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// One Share Control PDU of the I/O channel during activation: `true`
    /// for the FontMap, which ends it. A Demand Active is answered, a Set
    /// Error Info logged, and a Server Redirection refused, as before the
    /// Demand Active: the login is not done, so there is no session to hand
    /// it to. Its lines go through `lines`, its indication's count of each
    /// kind.
    async fn activation_pdu(
        &mut self,
        pdu: &[u8],
        lines: &mut PerMessage,
    ) -> Result<bool, RdpError> {
        let mut pos = 0;
        let Ok(hdr) = ShareControlHeader::parse(pdu, &mut pos) else {
            log_per_message!(
                lines,
                Debug,
                "no share PDU",
                "[client] {} bytes on the I/O channel during activation that are no share PDU, skipped",
                pdu.len()
            );
            return Ok(false);
        };
        log::trace!("[client] activation: share PDU type 0x{:04x}", hdr.pdu_type);
        match hdr.pdu_type {
            PDUTYPE_DATAPDU => {
                if let Ok(dh) = ShareDataHeader::parse(pdu, &mut pos) {
                    if self.server_said(dh.pdu_type2, pdu, pos, lines) {
                        return Ok(false);
                    }
                    if dh.pdu_type2 == PDUTYPE2_FONTMAP {
                        log::info!("[client] Font Map received, the session is ready");
                        self.stage(Stage::Ready);
                        return Ok(true);
                    }
                    if dh.pdu_type2 == PDUTYPE2_SET_ERROR_INFO_PDU {
                        keep_error_info(pdu, pos, &mut self.last_error_info, lines);
                    }
                }
            }
            PDUTYPE_DEACTIVATEALLPDU => {
                log_per_message!(
                    lines,
                    Debug,
                    "Deactivate All",
                    "[client] Deactivate All during activation, waiting for Demand Active"
                );
            }
            PDUTYPE_DEMANDACTIVEPDU => {
                self.answer_demand_active(pdu, pos, "client", lines).await?;
            }
            PDUTYPE_SERVER_REDIR_PKT => {
                return Err(RdpError::Unsupported(
                    "server redirection before activation".into(),
                ))
            }
            _ => {}
        }
        Ok(false)
    }
}

/// Tells the frontend what the login heard of a licence, if it listens.
fn say_license(options: &LoginOptions, news: LicenseNews) {
    if let Some(sink) = &options.license_sink {
        sink(news);
    }
}

/// The `statusCode` of a Status Info PDU (2.2.5.2) among the share PDUs
/// before Demand Active, `None` for any other PDU or one cut short.
fn status_info_in(pdu: &[u8]) -> Option<u32> {
    let mut pos = 0;
    let hdr = ShareControlHeader::parse(pdu, &mut pos).ok()?;
    if hdr.pdu_type != PDUTYPE_DATAPDU {
        return None;
    }
    let dh = ShareDataHeader::parse(pdu, &mut pos).ok()?;
    if dh.pdu_type2 != crate::protocol::pdu::PDUTYPE2_STATUS_INFO_PDU {
        return None;
    }
    crate::protocol::pdu::status_info_code(pdu, pos)
}

/// The Demand Active among the Share Control PDUs of `data`, one I/O
/// channel indication before activation, or `None`: a Status Info before it
/// goes to the stage sink, any other PDU to [`before_demand_active`], and
/// the walk ends at the Demand Active. Its lines go through `lines`, the
/// indication's count of each kind.
fn demand_active_in(
    data: &[u8],
    options: &LoginOptions,
    reason: &mut Option<ErrorInfo>,
    lines: &mut PerMessage,
) -> Result<Option<DemandActive>, RdpError> {
    let mut offset = 0;
    while let Some((pdu, next)) = next_share_control_pdu(data, offset) {
        offset = next;
        // A Windows server readying a destination says so here, before any
        // Demand Active (2.2.5.2).
        if let Some(code) = status_info_in(pdu) {
            log_per_message!(
                lines,
                Debug,
                "server status",
                "[client] server status 0x{code:08x}"
            );
            options.stage(Stage::ServerStatus(code));
            continue;
        }
        if let Some(active) = before_demand_active(pdu, reason, lines)? {
            return Ok(Some(active));
        }
    }
    Ok(None)
}

/// One Share Control PDU of the I/O channel before the Demand Active: the
/// Demand Active itself, or `None` for any other, which is logged or
/// skipped, a Set Error Info's code kept in `reason`, every line through
/// `lines`. A Server Redirection there is refused, since there is no
/// session to hand it to yet.
fn before_demand_active(
    pdu: &[u8],
    reason: &mut Option<ErrorInfo>,
    lines: &mut PerMessage,
) -> Result<Option<DemandActive>, RdpError> {
    let mut pos = 0;
    let Ok(hdr) = ShareControlHeader::parse(pdu, &mut pos) else {
        log_per_message!(
            lines,
            Debug,
            "no share PDU",
            "[client] {} bytes on the I/O channel before Demand Active that are no share PDU, skipped",
            pdu.len()
        );
        return Ok(None);
    };
    match hdr.pdu_type {
        PDUTYPE_SERVER_REDIR_PKT => {
            return Err(RdpError::Unsupported(
                "server redirection before activation".into(),
            ))
        }
        PDUTYPE_DEMANDACTIVEPDU => {
            // The capability sets follow the share id, and one of them says
            // whether input may go out fast-path.
            if let Some(active) = parse_demand_active(pdu, pos) {
                log_per_message!(
                    lines,
                    Debug,
                    "Demand Active",
                    "[client] Demand Active received: share 0x{:08x}, fast-path input {}",
                    active.share_id,
                    allowed(fastpath_input_allowed(active.input_flags))
                );
                return Ok(Some(active));
            }
            log_per_message!(
                lines,
                Warn,
                "short Demand Active",
                "[client] Demand Active too short, ignored"
            );
        }
        PDUTYPE_DATAPDU => {
            if let Ok(dh) = ShareDataHeader::parse(pdu, &mut pos) {
                if dh.pdu_type2 == PDUTYPE2_SET_ERROR_INFO_PDU {
                    keep_error_info(pdu, pos, reason, lines);
                }
            }
        }
        PDUTYPE_DEACTIVATEALLPDU => {
            log_per_message!(
                lines,
                Debug,
                "Deactivate All",
                "[client] Deactivate All before Demand Active, waiting for it"
            );
        }
        other => log_per_message!(
            lines,
            Debug,
            "unhandled share PDU",
            "[client] share PDU type 0x{other:04x} before Demand Active, skipped"
        ),
    }
    Ok(None)
}

/// The session's desktop once a Demand Active (MS-RDPBCGR 2.2.1.13.1)
/// whose Bitmap Capability Set names `named` has come, `current` being the
/// session's until then: desktopWidth and desktopHeight are "the desktop in
/// the session" (2.2.7.1.2), the server's say over the size asked for,
/// which the Confirm Active echoes, at the login and at every reactivation
/// (1.3.1.3), which is how a server resizes a client that set
/// desktopResizeFlag, as this one does (D-12). No event is made of it
/// (PROTO-014, DEC-025). A side of 0 is no desktop and keeps `current`,
/// with a warning; a change is said at `info`, each through `lines`, the
/// count of the message the Demand Active came in. `None`, a Demand Active
/// with no Bitmap Capability Set read, keeps `current`.
fn session_desktop(
    current: (u16, u16),
    named: Option<(u16, u16)>,
    context: &str,
    lines: &mut PerMessage,
) -> (u16, u16) {
    let (width, height) = current;
    match named {
        Some((w, h)) if w == 0 || h == 0 => {
            log_per_message!(
                lines,
                Warn,
                "desktop of no size",
                "[{context}] Demand Active names a {w}x{h} desktop, kept at {width}x{height}"
            );
            current
        }
        Some((w, h)) if (w, h) != current => {
            log_per_message!(
                lines,
                Info,
                "desktop size",
                "[{context}] the server's desktop is {w}x{h}, not the {width}x{height} asked for; \
                 the Confirm Active echoes it"
            );
            (w, h)
        }
        _ => current,
    }
}

/// `allowed` or `not allowed`, for a line that says whether the server lets
/// something happen.
fn allowed(yes: bool) -> &'static str {
    if yes {
        "allowed"
    } else {
        "not allowed"
    }
}

/// The static channels a Connect Initial names, by name: `rdpsnd, drdynvc`,
/// or `none`.
fn channel_names(channels: &[Channel]) -> String {
    if channels.is_empty() {
        return "none".into();
    }
    channels
        .iter()
        .map(|c| c.name.as_str())
        .collect::<Vec<_>>()
        .join(", ")
}

/// Every channel login joined, by name and id, in the order joined: `user
/// 1007, I/O 1003, message 1008, rdpsnd 1004, drdynvc 1005`. The static
/// channels by the names they were asked for under (`named_channels`), so
/// the line pairs them as login reads them.
fn joined_channels(
    user_channel: u16,
    io_channel: u16,
    server_data: &ServerData,
    requested: &[Channel],
) -> String {
    let mut joined = vec![format!("user {user_channel}"), format!("I/O {io_channel}")];
    if let Some(msg) = server_data.msg_channel {
        joined.push(format!("message {msg}"));
    }
    joined.extend(
        server_data
            .named_channels(requested)
            .map(|(name, id)| format!("{name} {id}")),
    );
    joined.join(", ")
}

/// The monitor layout to put in the Connect Initial: the one asked for, if
/// the server said it takes Extended Client Data Blocks, which Client Monitor
/// Data is and "MUST NOT be sent" otherwise (MS-RDPBCGR 2.2.1.3.6).
fn login_monitors(options: &LoginOptions, extended_client_data: bool) -> Option<MonitorLayout> {
    let layout = options.monitors.as_ref()?;
    if extended_client_data {
        for m in layout.monitors() {
            log::debug!(
                "[client] login asks for a {}x{} monitor at ({}, {}){} (MS-RDPBCGR 2.2.1.3.6)",
                m.width,
                m.height,
                m.left,
                m.top,
                if m.primary { ", primary" } else { "" }
            );
        }
        Some(layout.clone())
    } else {
        let (w, h) = primary_size(layout);
        log::warn!(
            "[client] the server does not take monitor data (no EXTENDED_CLIENT_DATA_SUPPORTED), \
             asking for the {w}x{h} primary monitor alone"
        );
        None
    }
}

/// The largest `desktopWidth` and `desktopHeight` Client Core Data asks for
/// beside monitor data. MS-RDPBCGR 2.2.1.3.2 leaves both fields' validation
/// to 3.3.5.3.3, which has a server take a value past its maximum as that
/// maximum, and notes <46> and <47> give 8,192 for Windows since RDP 8.0.
const MAX_CORE_DESKTOP: u16 = 8192;

/// Compares Server Core Data's clientRequestedProtocols, "the flags sent by
/// the client in the requestedProtocols field of the RDP Negotiation
/// Request" (MS-RDPBCGR 2.2.1.4.2), with `requested`, what the X.224
/// Connection Request asked for. That request crosses before TLS, so a
/// difference means something on the path changed it, perhaps to steer the
/// server's choice, and 3.2.5.3.4 has the client drop the connection then
/// (CL-23, DEC-REQ-003). A block without the field passes: 3.2.5.3.4 would
/// read it as PROTOCOL_RDP, which no request of this client is, and
/// CLAUDE.md's Login rule chose to take such a server rather than refuse it.
///
/// # Errors
///
/// [`RdpError::Protocol`] naming both values when they differ.
fn check_requested_protocols(echoed: Option<u32>, requested: u32) -> Result<(), RdpError> {
    match echoed {
        Some(echoed) if echoed != requested => Err(RdpError::Protocol(format!(
            "Server Core Data echoes requested protocols 0x{echoed:08x} where the X.224 \
             Connection Request asked for 0x{requested:08x}, so the request was changed on the \
             way (MS-RDPBCGR 3.2.5.3.4)"
        ))),
        _ => Ok(()),
    }
}

/// The RDSTLS exchange (MS-RDPBCGR 5.4.5.3.1) over `transport`, whose TLS is
/// up: the server's Capabilities PDU (2.2.17.1), the Authentication Request
/// with Password Credentials (2.2.17.2) in one send, carrying `credentials`
/// and `domain`, then the Authentication Response (2.2.17.4). Each step is
/// said at `debug` by lengths and codes alone, since the request carries
/// half of grd's one-time credential in the user and the other in the
/// password.
///
/// # Errors
///
/// [`RdpError::Protocol`] for a PDU of the wrong shape or a request that
/// cannot be built, [`RdpError::Auth`] for a refusal, and the transport's.
async fn rdstls_sign_in<T: Transport>(
    transport: &mut T,
    credentials: &RdstlsCredentials,
    domain: &str,
) -> Result<(), RdpError> {
    let capabilities = Capabilities::parse(&transport.recv_exact(CAPABILITIES_LEN).await?)?;
    log::debug!(
        "[RDSTLS] the server supports versions 0x{:04x}",
        capabilities.supported_versions
    );
    let request = build_authentication_request(
        credentials.guid(),
        credentials.user(),
        domain,
        credentials.password(),
    )?;
    transport.send(&request).await?;
    log::debug!(
        "[RDSTLS] Authentication Request sent: {} bytes (GUID {} bytes, user {} characters, \
         password {} bytes)",
        request.len(),
        credentials.guid().len(),
        credentials.user().chars().count(),
        credentials.password().len()
    );
    let response = AuthResponse::parse(&transport.recv_exact(RESPONSE_LEN).await?)?;
    response.accepted()?;
    log::debug!(
        "[RDSTLS] the server accepted the sign-in (result code 0x{:08x})",
        response.result_code
    );
    Ok(())
}

/// `McsClient::recv_data`'s channel id for a fast-path PDU.
const FAST_PATH_MARKER: u16 = crate::protocol::t125::mcs::FAST_PATH_CHANNEL;

/// `id`, or `None` with a warning when it is one of `in_use`'s, whose owner
/// the warning names. `name` is the channel as the warning names it and
/// `consequence` what the session goes without.
fn distinct_channel(
    name: &str,
    id: Option<u16>,
    in_use: &[(Option<u16>, &str)],
    consequence: &str,
) -> Option<u16> {
    let id = id?;
    match in_use.iter().find(|(taken, _)| *taken == Some(id)) {
        Some((_, owner)) => {
            log::warn!(
                "[client] the server assigned {name} channel {id}, which is {owner}'s, {consequence}"
            );
            None
        }
        None => Some(id),
    }
}

/// Client Core Data's desktop size beside `layout` sent as Client Monitor
/// Data: the layout's union while it is at most [`MAX_CORE_DESKTOP`] each
/// way, so every layout whose union fits sends the bytes it always did, and
/// the primary's size past that.
///
/// grd falls back to this size for a layout of more monitors than it reads:
/// sharing a user's own session in its `extend` mode it reads one
/// (`MAX_MONITOR_COUNT_SCREEN_SHARE`, `grd-session-rdp.c`), takes Core
/// Data's size instead (`grd_rdp_monitor_config_new_from_client_data`,
/// `grd-rdp-monitor-config.c`) and closes the connection over a side past
/// 8192 (`rdp_peer_capabilities`) where 3.3.5.3.3 clamps. Asked for the
/// primary, one of the monitors and so a size grd takes in every layout a
/// frontend makes, it serves that one monitor, which a frontend takes as
/// fewer monitors served than asked.
///
/// A union past 8192 is not only extend mode's failure, though: grd's
/// system, headless and handover modes read up to 16 monitors and hold each
/// one to 200..=8192 but never their union
/// (`create_monitor_config_from_client_monitor_data`,
/// `verify_monitor_config`), so they took such a layout, and its Core Data
/// now carries the primary where it carried the union. Those modes never
/// read the field: `rdp_peer_capabilities` replaces DesktopWidth and
/// DesktopHeight with the monitors' union before FreeRDP sends the Demand
/// Active (`rdp_peer_handle_state_demand_active`), and FreeRDP in server mode
/// never takes the client's Confirm Active size
/// (`rdp_apply_bitmap_capability_set`). xrdp with `allow_multimon` replaces
/// it with the union the same way (`xrdp_sec_process_mcs_data_monitors`);
/// without it xrdp skips monitor data and now takes the primary's size
/// where it took the union's. What Windows does with the field beside
/// monitor data MS-RDPBCGR 2.2.1.3.6 does not say, and it was not checked;
/// 3.3.5.3.3 already had it take a side past its maximum as that maximum.
fn core_data_size(layout: &MonitorLayout) -> (u16, u16) {
    let (width, height) = layout.size();
    if width <= MAX_CORE_DESKTOP && height <= MAX_CORE_DESKTOP {
        (width, height)
    } else {
        primary_size(layout)
    }
}

/// The primary monitor's size, which a layout always has: `MonitorLayout::new`
/// refuses one without, and a monitor is at most 32,766 wide there.
fn primary_size(layout: &MonitorLayout) -> (u16, u16) {
    layout
        .monitors()
        .iter()
        .find(|m| m.primary)
        .map_or(layout.size(), |m| {
            (
                u16::try_from(m.width).unwrap_or(u16::MAX),
                u16::try_from(m.height).unwrap_or(u16::MAX),
            )
        })
}

/// `login` over a scripted transport: the server's side of the connection
/// sequence is queued up front, so one poll runs the client through it
/// and a partial script parks it at the step under test.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::tests::*;
    use crate::client::RdstlsCredentials;
    use crate::core::io::{read_u16_le, read_u32_le};
    use crate::protocol::autodetect::SEC_AUTODETECT_REQ;
    use crate::protocol::nla::ntlm::to_utf16_le;
    use crate::protocol::pdu::PDUTYPE2_SUPPRESS_OUTPUT;
    use crate::protocol::rdpedisp::DisplayControl;
    use crate::protocol::rdstls::build_authentication_request;
    use crate::protocol::x224::PROTOCOL_HYBRID;
    use crate::protocol::x224::PROTOCOL_RDP;
    use crate::protocol::x224::{build_connection_request, PROTOCOL_RDSTLS};
    // The script and the peer that answers it: `crate::testing`, which the
    // wasm and the live harness use to drive their own session loops against the same wire.
    use crate::testing::{
        attach_user_confirm, channel_join_confirm, connect_response, connection_confirm,
        demand_active, fontmap, license_valid_client, mcs_indication, options, tpkt, Harness,
        Script, CHANNELS, DRDYNVC_CHANNEL, IO_CHANNEL, MSG_CHANNEL,
    };
    use std::task::Poll;

    /// Poll `login` once: `Ready` when the script covered the whole
    /// sequence, `Pending` at the first read the script does not answer.
    fn run_login(
        transport: Scripted,
        options: &LoginOptions,
    ) -> Poll<Result<RdpSession<Scripted>, RdpError>> {
        let mut fut = Box::pin(RdpSession::login(transport, options));
        poll_once(&mut fut)
    }

    fn login_ready(transport: Scripted, options: &LoginOptions) -> RdpSession<Scripted> {
        match run_login(transport, options) {
            Poll::Ready(Ok(session)) => session,
            Poll::Ready(Err(e)) => panic!("login failed: {e}"),
            Poll::Pending => panic!("login parked before the script ran out"),
        }
    }

    fn login_error(transport: Scripted, options: &LoginOptions) -> RdpError {
        match run_login(transport, options) {
            Poll::Ready(Err(e)) => e,
            Poll::Ready(Ok(_)) => panic!("login succeeded"),
            Poll::Pending => panic!("login parked before the script ran out"),
        }
    }

    fn login_pends(transport: Scripted, options: &LoginOptions) {
        match run_login(transport, options) {
            Poll::Pending => {}
            Poll::Ready(Ok(_)) => panic!("login completed before the script ran out"),
            Poll::Ready(Err(e)) => panic!("login failed: {e}"),
        }
    }

    /// The (pduType, pduType2) kinds of the frames sent after the MCS
    /// channel joins, i.e. from ClientInfo on.
    fn kinds_after_join(frames: &[Vec<u8>]) -> Vec<(u16, Option<u8>)> {
        frames
            .iter()
            .filter(|f| f.len() > 7 && f[7] >> 2 == 25)
            .skip(1) // ClientInfo has a security header, not a share header
            .map(|f| share_control(f))
            .collect()
    }

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn contains(haystack: &[u8], needle: &[u8]) -> bool {
        haystack.windows(needle.len()).any(|w| w == needle)
    }

    #[test]
    fn login_sends_the_connection_request_and_waits_for_the_confirm() {
        let (h, transport) = Harness::new(&[]);
        login_pends(transport, &options());
        let sent = h.sent();
        assert_eq!(sent.len(), 1);
        assert_eq!(
            sent[0],
            tpkt(
                &crate::protocol::x224::build_connection_request(
                    "alice",
                    None,
                    crate::protocol::x224::requested_protocols(false)
                )
                .unwrap()
            )
        );
        assert_eq!(h.tls_starts(), 0);
    }

    #[test]
    fn login_with_a_routing_token_puts_it_in_the_connection_request() {
        let (h, transport) = Harness::new(&[]);
        let mut o = options();
        o.routing_token = Some(b"Cookie: msts=99\r\n".to_vec());
        login_pends(transport, &o);
        assert!(contains(&h.sent()[0], b"Cookie: msts=99\r\n"));
        assert!(!contains(&h.sent()[0], b"mstshash"));
    }

    /// The RDSTLS credentials grd's handover carries: a base64 GUID and the
    /// Password field as UTF-16 with its NUL, both as bytes.
    const GUID: &[u8] = b"Q\0U\0I\0D\0=\0\0\0";
    const ONE_TIME_USER: &str = "otu-zq7x";
    const ONE_TIME_PASSWORD: &[u8] = b"o\0t\0p\0w\0\0\0";

    /// A redirected login's options with the redirect's RDSTLS credentials.
    fn with_rdstls() -> LoginOptions {
        let mut o = options();
        o.routing_token = Some(b"Cookie: msts=7\r\n".to_vec());
        o.redirected_session_id = 7;
        o.rdstls = Some(RdstlsCredentials::new(
            GUID.to_vec(),
            ONE_TIME_USER.into(),
            ONE_TIME_PASSWORD.to_vec(),
        ));
        o
    }

    fn debug_lines() -> Vec<String> {
        crate::test_log::records()
            .into_iter()
            .filter(|(l, _)| *l == log::Level::Debug)
            .map(|(_, m)| m)
            .collect()
    }

    #[test]
    fn a_login_asks_for_tls_and_credssp_and_says_so() {
        crate::test_log::install();
        let (h, transport) = Harness::new(&[]);
        login_pends(transport, &options());
        assert_eq!(&h.sent()[0][h.sent()[0].len() - 4..], &[3, 0, 0, 0]);
        assert!(debug_lines().contains(
            &"[client] X.224 Connection Request sent, asking for SSL (TLS) or HYBRID (CredSSP)"
                .to_string()
        ));
    }

    /// D2 of docs/design/2026-10-21-rejoin-after-a-drop.md, end to end over
    /// the scripted server: a login with the redirect's credentials asks for
    /// RDSTLS too, and when the server selects it signs in after TLS with
    /// 2.2.17.2's request carrying them, in one send, then goes on to MCS
    /// with no CredSSP and no password in Client Info.
    #[test]
    fn a_login_the_server_takes_over_rdstls_signs_in_with_the_redirects_credentials() {
        crate::test_log::install();
        let script = Script {
            protocol: Some(PROTOCOL_RDSTLS),
            ..Script::default()
        };
        let (h, transport) = Harness::new(&script.complete());
        let session = login_ready(transport, &with_rdstls());
        assert!(session.share_id != 0);
        let sent = h.sent();
        assert_eq!(
            sent[0],
            tpkt(
                &build_connection_request(
                    "alice",
                    Some(b"Cookie: msts=7\r\n"),
                    PROTOCOL_SSL | PROTOCOL_HYBRID | PROTOCOL_RDSTLS
                )
                .unwrap()
            ),
            "the request asks for RDSTLS beside TLS and CredSSP"
        );
        assert_eq!(h.tls_starts(), 1);
        let request =
            build_authentication_request(GUID, ONE_TIME_USER, "CORP", ONE_TIME_PASSWORD).unwrap();
        assert_eq!(sent[1], request.as_slice(), "the request, whole, after TLS");
        assert_eq!(
            &sent[2][4..9],
            &[0x02, 0xF0, 0x80, 0x7F, 0x65],
            "then the MCS Connect Initial"
        );
        assert!(
            !sent.iter().any(|f| contains(f, b"NTLMSSP\0")),
            "no CredSSP"
        );
        assert!(sent.iter().any(|f| contains(
            f,
            &build_client_info("CORP", "alice", None, true, false, false)
        )));
        assert!(!sent.iter().any(|f| contains(f, &to_utf16_le(PASSWORD))));

        let debug = debug_lines();
        for expected in [
            "[client] X.224 Connection Request sent, asking for SSL (TLS), HYBRID (CredSSP) or RDSTLS",
            "[X224] the server selected RDSTLS, selectedProtocol 0x00000004, flags 0x00",
            "[RDSTLS] the server supports versions 0x0003",
            "[RDSTLS] Authentication Request sent: 64 bytes (GUID 12 bytes, user 8 characters, password 10 bytes)",
            "[RDSTLS] the server accepted the sign-in (result code 0x00000000)",
            "[client] signed in over RDSTLS: the password stays out of Client Info",
        ] {
            assert!(debug.contains(&expected.to_string()), "{expected:?} not in {debug:?}");
        }
        let records = crate::test_log::records();
        let warns: Vec<&String> = records
            .iter()
            .filter(|(l, _)| *l <= log::Level::Warn)
            .map(|(_, m)| m)
            .collect();
        assert!(warns.is_empty(), "{warns:?}");
        for (_, line) in &records {
            assert!(!line.contains(ONE_TIME_USER), "{line}");
            assert!(!line.contains("QUID"), "{line}");
        }
    }

    #[test]
    fn a_refused_rdstls_sign_in_ends_the_login_before_mcs() {
        let script = Script {
            protocol: Some(PROTOCOL_RDSTLS),
            rdstls_result: 0x0000_052e,
            ..Script::default()
        };
        let (h, transport) = Harness::new(&script.complete());
        let err = login_error(transport, &with_rdstls());
        assert!(
            matches!(&err, RdpError::Auth(m) if m == "the server refused the RDSTLS sign-in: \
                RDSTLS_RESULT_LOGON_FAILURE (0x0000052e)"),
            "{err:?}"
        );
        assert_eq!(
            h.sent().len(),
            2,
            "the request and the Authentication Request"
        );
    }

    #[test]
    fn rdstls_capabilities_without_version_1_end_the_login() {
        let mut script = connection_confirm(Some(PROTOCOL_RDSTLS));
        script.extend_from_slice(&[1, 0, 1, 0, 1, 0, 2, 0]);
        let (h, transport) = Harness::new(&script);
        let err = login_error(transport, &with_rdstls());
        assert!(
            matches!(&err, RdpError::Protocol(m) if m.contains("lacks version 1")),
            "{err:?}"
        );
        assert_eq!(h.sent().len(), 1, "nothing goes out after the request");
    }

    /// The server may select CredSSP over a login that asked for RDSTLS too:
    /// it signs in with the person's own credential, a Windows NT client's
    /// (D1).
    #[test]
    fn a_login_with_rdstls_credentials_the_server_takes_over_credssp_signs_in_as_the_person() {
        let (h, transport) = Harness::new(&Script::with_nla().complete());
        login_ready(transport, &with_rdstls());
        let sent = h.sent();
        assert_eq!(&sent[0][sent[0].len() - 4..], &[7, 0, 0, 0]);
        assert!(sent[1..4].iter().all(|f| f[0] == 0x30), "TSRequests");
    }

    /// docs/design/2026-10-30-connect-progress.md: each phase of a login is
    /// reported as it begins, through the options' sink, in the order the
    /// phases come, and the Font Map's `ready` last; a login given no sink
    /// reports nowhere.
    #[test]
    fn a_login_reports_its_stages_in_order() {
        use std::cell::RefCell;
        use std::rc::Rc;
        let seen = Rc::new(RefCell::new(Vec::new()));
        let mut options = options();
        let sink = seen.clone();
        options.stage_sink = Some(Rc::new(move |stage: Stage| {
            sink.borrow_mut().push(stage.name())
        }));
        let (_h, transport) = Harness::new(&Script::with_nla().complete());
        login_ready(transport, &options);
        assert_eq!(
            seen.borrow().as_slice(),
            [
                "negotiating",
                "securing",
                "authenticating",
                "connecting",
                "licensing",
                "activating",
                "ready"
            ]
        );
        assert_eq!(
            &Stage::NAMES[..7],
            seen.borrow().as_slice(),
            "the names a frontend's words are held to"
        );
        let (_h, transport) = Harness::new(&Script::with_nla().complete());
        login_ready(transport, &options.rejoin(b"token".to_vec()));
        assert_eq!(seen.borrow().len(), 14, "a rejoin's options carry the sink");
    }

    /// D4: a rejoin is the person's login with the lost session's routing
    /// token in place of the cookie, asking for TLS and CredSSP alone.
    #[test]
    fn a_rejoin_carries_the_token_and_asks_for_tls_and_credssp_only() {
        let token = b"Cookie: msts=4242\r\n".to_vec();
        let rejoin = with_rdstls().rejoin(token.clone());
        let (h, transport) = Harness::new(&Script::with_nla().complete());
        login_ready(transport, &rejoin);
        let sent = h.sent();
        assert_eq!(
            sent[0],
            tpkt(
                &build_connection_request("alice", Some(&token), PROTOCOL_SSL | PROTOCOL_HYBRID)
                    .unwrap()
            )
        );
        assert!(!contains(&sent[0], b"mstshash"));
    }

    #[test]
    fn login_over_tls_starts_tls_before_the_mcs_connect() {
        let (h, transport) = Harness::new(&connection_confirm(Some(PROTOCOL_SSL)));
        login_pends(transport, &options());
        assert_eq!(h.tls_starts(), 1);
        let sent = h.sent();
        assert_eq!(sent.len(), 2);
        assert_eq!(
            &sent[1][4..9],
            &[0x02, 0xF0, 0x80, 0x7F, 0x65],
            "MCS Connect Initial"
        );
    }

    /// The Connect Initial of a login whose Connection Confirm carries
    /// `neg_flags` (MS-RDPBCGR 2.2.1.2.1), asking for `options`.
    fn connect_initial(neg_flags: u8, options: &LoginOptions) -> Vec<u8> {
        let mut confirm = connection_confirm(Some(PROTOCOL_SSL));
        confirm[12] = neg_flags; // TPKT(4) + the TPDU up to RDP_NEG_RSP's flags
        let (h, transport) = Harness::new(&confirm);
        login_pends(transport, options);
        h.sent()[1].clone()
    }

    /// Client Core Data's version and desktop size (2.2.1.3.2).
    fn core_size(width: u16, height: u16) -> Vec<u8> {
        let mut b = 0x0008_0007u32.to_le_bytes().to_vec();
        b.extend_from_slice(&width.to_le_bytes());
        b.extend_from_slice(&height.to_le_bytes());
        b
    }

    /// ECD-01 (docs/audit/2026-09-23-extended-client-data.md): Client
    /// Message Channel Data is an Extended Client Data Block too, under the
    /// same MUST NOT as the monitor data (MS-RDPBCGR 2.2.1.2.1).
    #[test]
    fn the_message_channel_block_goes_only_to_a_server_that_takes_it() {
        // CS_MCS_MSGCHANNEL's header, type 0xC006 and length 8, then its
        // flags of zero.
        let block = [0x06, 0xC0, 8, 0, 0, 0, 0, 0];
        assert!(contains(&connect_initial(0x01, &options()), &block));
        assert!(!contains(&connect_initial(0x00, &options()), &block));
    }

    #[test]
    fn a_monitor_layout_goes_out_at_login_to_a_server_that_takes_it() {
        use crate::protocol::rdpedisp::Monitor;
        use crate::protocol::t125::gcc::MonitorLayout;
        let mut o = options();
        o.monitors = Some(
            MonitorLayout::new(&[
                Monitor::primary(1600, 1000, None),
                Monitor {
                    left: 1600,
                    top: 0,
                    width: 1280,
                    height: 720,
                    primary: false,
                    scale: None,
                },
            ])
            .unwrap(),
        );
        // CS_MONITOR's header: type 0xC005, length 4 + 8 + 2 * 20.
        let cs_monitor = [0x05, 0xC0, 52, 0];

        // EXTENDED_CLIENT_DATA_SUPPORTED: the layout, and the desktop is
        // the monitors' union.
        let initial = connect_initial(0x01, &o);
        assert!(contains(&initial, &cs_monitor));
        assert!(contains(&initial, &core_size(2880, 1000)));

        // Without it the blocks MUST NOT be sent (2.2.1.3.6): the primary
        // alone, as a one-monitor client would ask.
        let initial = connect_initial(0x00, &o);
        assert!(!contains(&initial, &cs_monitor));
        assert!(contains(&initial, &core_size(1600, 1000)));

        // No layout asked for: the block this client always sent.
        let initial = connect_initial(0x01, &options());
        assert!(!contains(&initial, &cs_monitor));
    }

    /// A layout of `monitors` for a login's options.
    fn with_layout(monitors: &[crate::protocol::rdpedisp::Monitor]) -> LoginOptions {
        let mut o = options();
        o.monitors = Some(MonitorLayout::new(monitors).unwrap());
        o
    }

    /// A monitor that is not the primary.
    fn secondary(
        left: i32,
        top: i32,
        width: u32,
        height: u32,
    ) -> crate::protocol::rdpedisp::Monitor {
        crate::protocol::rdpedisp::Monitor {
            left,
            top,
            width,
            height,
            primary: false,
            scale: None,
        }
    }

    /// Client Core Data's desktop size as a Connect Initial carries it: the
    /// two UINT16s after CS_CORE's header and version (MS-RDPBCGR 2.2.1.3.2).
    fn sent_core_size(initial: &[u8]) -> (u16, u16) {
        let at = initial
            .windows(8)
            .position(|w| w[..2] == [0x01, 0xC0] && w[4..] == 0x0008_0007u32.to_le_bytes())
            .expect("a CS_CORE block");
        let size = &initial[at + 8..at + 12];
        (
            u16::from_le_bytes([size[0], size[1]]),
            u16::from_le_bytes([size[2], size[3]]),
        )
    }

    /// grd sharing a user's session in its `extend` mode reads one monitor
    /// and falls back to Client Core Data for more, closing the connection
    /// over a side past 8192 (`grd-session-rdp.c`), where MS-RDPBCGR
    /// 3.3.5.3.3 has a server take such a side as its maximum, 8,192 for
    /// Windows (notes <46> and <47>). So a union past it asks Core Data for
    /// the primary, and the layout still goes out whole beside it. This is
    /// the one case whose bytes changed: grd's system, headless and handover
    /// modes took these layouts with the union in Core Data, and read the
    /// monitors instead of it (`core_data_size`).
    #[test]
    fn a_union_past_8192_asks_client_core_data_for_the_primary() {
        use crate::protocol::rdpedisp::Monitor;
        // CS_MONITOR's header: type 0xC005, length 4 + 8 + 2 * 20.
        let cs_monitor = [0x05, 0xC0, 52, 0];

        // Two 5K displays side by side, a union of 10240x2880.
        let wide = with_layout(&[
            Monitor::primary(5120, 2880, None),
            secondary(5120, 0, 5120, 2880),
        ]);
        let initial = connect_initial(0x01, &wide);
        assert!(contains(&initial, &cs_monitor));
        assert!(contains(&initial, &core_size(5120, 2880)));
        assert!(!contains(&initial, &core_size(10240, 2880)));

        // Stacked, the other above the primary: 3000x8400.
        let tall = with_layout(&[
            secondary(0, -4200, 3000, 4200),
            Monitor::primary(3000, 4200, None),
        ]);
        let initial = connect_initial(0x01, &tall);
        assert!(contains(&initial, &cs_monitor));
        assert!(contains(&initial, &core_size(3000, 4200)));

        // A server that takes no monitor data is asked for the primary, as
        // it always was.
        assert!(contains(
            &connect_initial(0x00, &wide),
            &core_size(5120, 2880)
        ));
    }

    /// 8192 itself is a side a server takes, so a union of exactly 8192 is
    /// asked for as it always was, and one pixel more is the primary's.
    #[test]
    fn a_union_of_8192_is_kept_and_one_of_8193_is_the_primarys() {
        use crate::protocol::rdpedisp::Monitor;
        for (other, union) in [(4096, Some((8192, 2000))), (4097, None)] {
            let initial = connect_initial(
                0x01,
                &with_layout(&[
                    Monitor::primary(4096, 2000, None),
                    secondary(4096, 0, other, 2000),
                ]),
            );
            let (w, h) = union.unwrap_or((4096, 2000));
            assert!(contains(&initial, &core_size(w, h)), "{other} wide");
        }
        for (other, union) in [(4096, Some((2000, 8192))), (4097, None)] {
            let initial = connect_initial(
                0x01,
                &with_layout(&[
                    Monitor::primary(2000, 4096, None),
                    secondary(0, 4096, 2000, other),
                ]),
            );
            let (w, h) = union.unwrap_or((2000, 4096));
            assert!(contains(&initial, &core_size(w, h)), "{other} high");
        }
    }

    /// The session's desktop is the union whatever Core Data asked for,
    /// since a server that reads the monitors makes the desktop they span:
    /// the Confirm Active's Bitmap Capability Set and Suppress Output's
    /// rectangle carry it. Held here so the two sizes do not become one
    /// value again.
    #[test]
    fn the_session_keeps_the_union_where_client_core_data_asks_for_the_primary() {
        use crate::client::pdu::build_allow_display_updates;
        use crate::protocol::rdpedisp::Monitor;
        let script = Script::default();
        let mut bytes = script.complete();
        bytes[12] = 0x01; // EXTENDED_CLIENT_DATA_SUPPORTED, as in `connect_initial`
        let (h, transport) = Harness::new(&bytes);
        let session = login_ready(
            transport,
            &with_layout(&[
                Monitor::primary(5120, 2880, None),
                secondary(5120, 0, 5120, 2880),
            ]),
        );
        assert_eq!((session.width, session.height), (10240, 2880));
        let sent = h.sent();
        let confirm = sent
            .iter()
            .find(|f| {
                f.len() > 7 && f[7] >> 2 == 25 && share_control(f).0 == PDUTYPE_CONFIRMACTIVEPDU
            })
            .expect("a Confirm Active");
        let (caps, _) = build_all_capabilities(10240, 2880, 0x041d);
        assert!(confirm.ends_with(&caps), "the Bitmap set carries the union");
        let allow = build_allow_display_updates(script.share_id, USER_CHANNEL, 10240, 2880);
        assert!(sent.iter().any(|f| f.ends_with(&allow)), "Suppress Output");
        // Last, so that against a login that asked Core Data for the union
        // the session's assertions above are seen to pass first.
        assert_eq!(sent_core_size(&sent[1]), (5120, 2880));
    }

    proptest::proptest! {
        /// Every layout a frontend makes has monitors of 200..=8192 a side
        /// (`display_control_monitors`, the page's Two monitors), which grd takes; Client Core Data's size is then one
        /// too, the union while it fits and the primary past it.
        #[test]
        fn client_core_data_is_the_union_while_it_fits_and_else_the_primary(
            primary in (200u32..=8192, 200u32..=8192),
            others in proptest::collection::vec(
                (
                    proptest::prop_oneof![-2_000i32..=2_000, -12_000i32..=12_000],
                    proptest::prop_oneof![-2_000i32..=2_000, -12_000i32..=12_000],
                    proptest::prop_oneof![200u32..=3_000, 200u32..=8192],
                    proptest::prop_oneof![200u32..=3_000, 200u32..=8192],
                ),
                0..4,
            ),
            at in proptest::prelude::any::<proptest::sample::Index>(),
        ) {
            let mut monitors: Vec<_> = others
                .iter()
                .map(|&(left, top, width, height)| secondary(left, top, width, height))
                .collect();
            let first = crate::protocol::rdpedisp::Monitor::primary(primary.0, primary.1, None);
            monitors.insert(at.index(monitors.len() + 1), first);
            // Positions within 12,000 of the primary keep every union under
            // 32,766, so the layout is always one the spec allows.
            let o = with_layout(&monitors);
            let union = o.monitors.as_ref().map(MonitorLayout::size).unwrap();
            let (w, h) = sent_core_size(&connect_initial(0x01, &o));
            proptest::prop_assert!((200..=8192).contains(&w) && (200..=8192).contains(&h));
            if union.0 <= 8192 && union.1 <= 8192 {
                proptest::prop_assert_eq!((w, h), union);
            } else {
                proptest::prop_assert_eq!((w, h), (primary.0 as u16, primary.1 as u16));
            }
        }
    }

    #[test]
    fn login_refuses_a_confirm_without_a_neg_rsp() {
        // SEC-01: nothing but the Connection Request leaves the client.
        let (h, transport) = Harness::new(&connection_confirm(None));
        assert!(matches!(
            login_error(transport, &options()),
            RdpError::Protocol(m) if m.starts_with("X224 confirm carries no RDP_NEG_RSP")
        ));
        assert_eq!(h.tls_starts(), 0);
        assert_eq!(h.sent().len(), 1);
    }

    #[test]
    fn login_refuses_a_confirm_that_selects_standard_rdp() {
        let (h, transport) = Harness::new(&connection_confirm(Some(PROTOCOL_RDP)));
        assert!(matches!(
            login_error(transport, &options()),
            RdpError::Protocol(_)
        ));
        assert_eq!(h.tls_starts(), 0);
        assert_eq!(h.sent().len(), 1);
    }

    #[test]
    fn login_fails_on_a_refused_connect_response() {
        let mut script = connection_confirm(Some(PROTOCOL_SSL));
        script.extend(connect_response(1, &CHANNELS, None));
        let (_, transport) = Harness::new(&script);
        let err = login_error(transport, &options());
        assert_eq!(
            err.to_string(),
            "Protocol error: MCS Connect Response failed: 1"
        );
    }

    #[test]
    fn login_fails_on_a_foreign_attach_user_confirm() {
        let mut script = connection_confirm(Some(PROTOCOL_SSL));
        script.extend(connect_response(0, &CHANNELS, None));
        script.extend(channel_join_confirm(IO_CHANNEL));
        let (_, transport) = Harness::new(&script);
        let err = login_error(transport, &options());
        assert_eq!(
            err.to_string(),
            "Protocol error: Expected Attach User Confirm"
        );
    }

    #[test]
    fn login_joins_user_io_and_every_static_channel_then_sends_client_info() {
        let script = Script::default();
        let (h, transport) = Harness::new(&script.until_joined());
        login_pends(transport, &options());
        let sent = h.sent();
        // CR, Connect Initial, Erect Domain, Attach User, 4 joins, ClientInfo
        assert_eq!(sent.len(), 9);
        assert_eq!(sent[2][7] >> 2, 1, "Erect Domain Request");
        assert_eq!(sent[3][7] >> 2, 10, "Attach User Request");
        let joined: Vec<u16> = sent[4..8]
            .iter()
            .map(|f| {
                assert_eq!(f[7] >> 2, 14, "Channel Join Request");
                assert_eq!(&f[8..10], &3u16.to_be_bytes(), "initiator");
                u16::from_be_bytes([f[10], f[11]])
            })
            .collect();
        assert_eq!(joined, [USER_CHANNEL, IO_CHANNEL, 1005, 1006]);
        let info = &sent[8];
        assert_eq!(info[7] >> 2, 25, "Send Data Request");
        assert_eq!(&info[10..12], &IO_CHANNEL.to_be_bytes());
        // TLS without NLA: the Client Info goes out without the password.
        assert!(contains(
            info,
            &build_client_info("CORP", "alice", None, true, false, false)
        ));
    }

    /// WASM-11: CredSSP seals the credentials against the server's
    /// public key (MS-CSSP 3.1.5 pubKeyAuth), so an empty key means the
    /// binding that stops a MITM from relaying them is simply absent.
    /// The scripted server here binds to the same empty key, so without
    /// the refusal the exchange completes and the password goes out.
    #[test]
    fn login_over_nla_refuses_an_empty_server_public_key() {
        let script = Script {
            protocol: Some(PROTOCOL_HYBRID),
            ..Script::default()
        };
        let (h, transport) = Harness::with_pub_key(&script.until_joined(), &[]);
        let err = login_error(transport, &options());
        assert!(
            matches!(&err, RdpError::Protocol(m)
                if m == "server public key is missing, cannot bind CredSSP to the server certificate"),
            "unexpected error: {err:?}"
        );
        assert_eq!(h.tls_starts(), 1, "TLS ran before the refusal");
        let sent = h.sent();
        assert_eq!(
            sent.len(),
            1,
            "only the Connection Request went out: {sent:?}"
        );
        // Nothing that carries a credential: no NTLM message at all, and
        // no password in either encoding the client ever writes.
        assert!(!sent.iter().any(|f| contains(f, b"NTLMSSP\0")));
        assert!(!sent.iter().any(|f| contains(f, &to_utf16_le(PASSWORD))));
        assert!(!sent.iter().any(|f| contains(f, PASSWORD.as_bytes())));
    }

    #[test]
    fn login_over_nla_sends_the_password_in_client_info() {
        crate::test_log::install();
        let script = Script {
            protocol: Some(PROTOCOL_HYBRID),
            ..Script::default()
        };
        let (h, transport) = Harness::new(&script.until_joined());
        login_pends(transport, &options());
        let sent = h.sent();
        // CR, three TSRequests, Connect Initial, Erect Domain, Attach
        // User, 4 joins, ClientInfo
        assert_eq!(sent.len(), 12);
        assert_eq!(h.tls_starts(), 1);
        assert!(sent[1..4].iter().all(|f| f[0] == 0x30), "TSRequests");
        assert!(contains(
            &sent[11],
            &build_client_info("CORP", "alice", Some("secret"), true, false, false)
        ));
        let warns: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, _)| *l == log::Level::Warn)
            .map(|(_, m)| m)
            .collect();
        assert!(warns.is_empty(), "warnings during an NLA login: {warns:?}");
    }

    /// PROTO-003 through the whole login: the Client Info a login sends
    /// says INFO_NOAUDIOPLAYBACK (MS-RDPBCGR 2.2.1.11.1.1) exactly when it
    /// asks for no audio, and a redirected login, whose options `follow`
    /// made, keeps the person's choice.
    #[test]
    fn client_info_says_no_audio_playback_exactly_when_the_login_wants_no_audio() {
        for audio in [true, false] {
            let mut first = options();
            first.audio = audio;
            let redirected = first.follow(&crate::client::options::tests::redirect());
            // Audio off, the login names drdynvc alone.
            let channels = if audio {
                CHANNELS.to_vec()
            } else {
                vec![DRDYNVC_CHANNEL]
            };
            for (login, options) in [("first", &first), ("redirected", &redirected)] {
                let script = Script {
                    channels: channels.clone(),
                    ..Script::with_nla()
                };
                let (h, transport) = Harness::new(&script.until_joined());
                login_pends(transport, options);
                let sent = h.sent();
                let info = sent.last().expect("the Client Info");
                // TPKT 4, X.224 3, then the Send Data Request's 8 bytes of
                // header before its user data: TS_SECURITY_HEADER, CodePage,
                // flags.
                assert_eq!(info.get(15..17), Some(&[0x40, 0x00][..]), "SEC_INFO_PKT");
                let flags = u32::from_le_bytes([info[23], info[24], info[25], info[26]]);
                assert_eq!(
                    flags & 0x0008_0000 != 0,
                    !audio,
                    "{login} login, audio {audio}: flags 0x{flags:08x}"
                );
                assert_eq!(flags & 0x4000, 0, "no INFO_FORCE_ENCRYPTED_CS_PDU");
            }
        }
    }

    /// SEC-05 / WASM-01 end to end: the trace hex dumps in `Tpkt::send`
    /// and `X224::send` must not print the password that `login` puts in
    /// the Client Info PDU. This goes through `McsClient::send_data` and
    /// `build_client_info` for real, so it ties the byte layout that
    /// `sec::tpdu_carries_client_info` assumes to what they emit; the
    /// unit tests in `tpkt.rs` and `x224.rs` hand-build those bytes and
    /// would keep passing if `mcs.rs` changed its header.
    #[test]
    fn login_at_trace_never_dumps_the_password() {
        crate::test_log::install();
        let script = Script {
            protocol: Some(PROTOCOL_HYBRID),
            ..Script::default()
        };
        let (h, transport) = Harness::new(&script.until_joined());
        login_pends(transport, &options());
        // The password has to be on the wire for the assertion to mean
        // anything, and inside the 64-byte dump window: with CORP/alice
        // it starts at byte 55 of the X.224 dump.
        let password_utf16 = to_utf16_le("secret");
        let sent = h.sent();
        assert!(contains(&sent[11], &password_utf16));
        let password_hex: Vec<String> = password_utf16.iter().map(|b| format!("{b:02x}")).collect();
        let leading = password_hex[..6].join(" "); // "73 00 65 00 63 00"
        let records = crate::test_log::records();
        assert!(
            records.iter().any(|(l, _)| *l == log::Level::Trace),
            "the capture saw no trace lines"
        );
        let leaks: Vec<&String> = records
            .iter()
            .filter(|(_, m)| m.contains(&leading))
            .map(|(_, m)| m)
            .collect();
        assert!(leaks.is_empty(), "password bytes in the log: {leaks:?}");
        assert!(records
            .iter()
            .any(|(_, m)| m == "[X224] send MCS len=263 Client Info, hex redacted"));
        assert!(records
            .iter()
            .any(|(_, m)| m == "[TPKT] send total=267 Client Info, hex redacted"));
    }

    #[test]
    fn login_over_tls_without_nla_withholds_the_password_and_warns() {
        crate::test_log::install();
        let script = Script::default();
        let (h, transport) = Harness::new(&script.complete());
        login_ready(transport, &options());
        assert_eq!(h.tls_starts(), 1);
        assert!(h.sent().iter().any(|f| contains(
            f,
            &build_client_info("CORP", "alice", None, true, false, false)
        )));
        assert!(crate::test_log::records().iter().any(|(l, m)| *l == log::Level::Warn
            && m == "[client] selected_protocol=0x00000001 is not PROTOCOL_HYBRID: the password stays out of Client Info, log in on the remote logon screen"));
    }

    /// CL-20 (inventory 2026-10-17): every channel the session reads by id
    /// is refused an id another already has, not only cliprdr. `recv_event`
    /// checks the message channel, rdpsnd and drdynvc before the I/O
    /// channel, so one given the I/O channel's id took every share PDU.
    #[test]
    fn a_channel_given_an_id_in_use_is_taken_as_none() {
        crate::test_log::install();
        let script = Script {
            msg_channel: Some(IO_CHANNEL),
            channels: vec![IO_CHANNEL, crate::testing::USER_CHANNEL],
            ..Script::default()
        };
        let (_h, transport) = Harness::new(&script.complete());
        let session = login_ready(transport, &options());
        assert_eq!(session.msg_channel, None);
        assert_eq!(session.rdpsnd_channel, None);
        assert_eq!(session.drdynvc_channel, None);
        let warnings: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, _)| *l == log::Level::Warn)
            .map(|(_, m)| m)
            .collect();
        for expected in [
            format!("[client] the server assigned the message channel {IO_CHANNEL}, which is the I/O channel's, the session answers no auto-detect request"),
            format!("[client] the server assigned rdpsnd channel {IO_CHANNEL}, which is the I/O channel's, the session has no audio"),
            format!("[client] the server assigned drdynvc channel {}, which is the user channel's, the session has no dynamic virtual channels and so no RDPGFX", crate::testing::USER_CHANNEL),
        ] {
            assert!(warnings.contains(&expected), "{expected:?} not in {warnings:?}");
        }
    }

    /// CL-23 (inventory 2026-10-17), then DEC-REQ-003: MS-RDPBCGR 3.2.5.3.4
    /// has the client drop the connection when Server Core Data's
    /// clientRequestedProtocols is not what the RDP Negotiation Request
    /// sent. A block without the field passes (CLAUDE.md, Login).
    #[test]
    fn a_changed_requested_protocols_is_refused() {
        assert!(check_requested_protocols(None, 0x3).is_ok());
        assert!(check_requested_protocols(Some(0x3), 0x3).is_ok());
        assert!(check_requested_protocols(Some(0x7), 0x7).is_ok());
        for (echoed, requested) in [(0x3, 0x7), (PROTOCOL_SSL, 0x3), (0x7, 0x3), (0, 0x3)] {
            let Err(RdpError::Protocol(text)) = check_requested_protocols(Some(echoed), requested)
            else {
                panic!("0x{echoed:08x} taken for 0x{requested:08x}");
            };
            assert_eq!(
                text,
                format!(
                    "Server Core Data echoes requested protocols 0x{echoed:08x} where the X.224 \
                     Connection Request asked for 0x{requested:08x}, so the request was changed \
                     on the way (MS-RDPBCGR 3.2.5.3.4)"
                )
            );
        }
    }

    /// DEC-REQ-003 through the whole login: a Server Core Data echoing other
    /// protocols than the request's ends it before the MCS Erect Domain
    /// Request, on an ordinary login and on a redirected one that asked for
    /// RDSTLS too, whichever protocol the server selected.
    #[test]
    fn a_login_refuses_a_server_core_data_echoing_other_protocols() {
        let cases = [
            ("TLS", Script::default(), options(), PROTOCOL_SSL),
            ("CredSSP", Script::with_nla(), options(), PROTOCOL_SSL),
            (
                "RDSTLS",
                Script {
                    protocol: Some(PROTOCOL_RDSTLS),
                    ..Script::default()
                },
                with_rdstls(),
                PROTOCOL_SSL | PROTOCOL_HYBRID,
            ),
            (
                "CredSSP after asking for RDSTLS",
                Script::with_nla(),
                with_rdstls(),
                PROTOCOL_SSL | PROTOCOL_HYBRID,
            ),
        ];
        for (case, script, options, echoed) in cases {
            let script = Script {
                echoed_protocols: Some(echoed),
                ..script
            };
            let (h, transport) = Harness::new(&script.complete());
            let err = login_error(transport, &options);
            let asked = requested_protocols(options.rdstls.is_some());
            assert!(
                matches!(&err, RdpError::Protocol(m)
                    if m.contains(&format!("0x{echoed:08x}")) && m.contains(&format!("0x{asked:08x}"))),
                "{case}: {err:?}"
            );
            let sent = h.sent();
            assert_eq!(
                sent.last().map(|f| &f[4..9]),
                Some(&[0x02, 0xF0, 0x80, 0x7F, 0x65][..]),
                "{case}: nothing after the MCS Connect Initial"
            );
        }
    }

    /// A server that echoes what was asked, as FreeRDP's (grd's) does from
    /// the request it read, logs in on every path.
    #[test]
    fn a_login_takes_a_server_core_data_echoing_the_request() {
        let cases = [
            (Script::default(), options()),
            (Script::with_nla(), options()),
            (
                Script {
                    protocol: Some(PROTOCOL_RDSTLS),
                    ..Script::default()
                },
                with_rdstls(),
            ),
            (Script::with_nla(), with_rdstls()),
        ];
        for (script, options) in cases {
            let script = Script {
                echoed_protocols: Some(requested_protocols(options.rdstls.is_some())),
                ..script
            };
            let (_h, transport) = Harness::new(&script.complete());
            login_ready(transport, &options);
        }
    }

    #[test]
    fn login_joins_the_message_channel_when_the_server_assigns_one() {
        let script = Script {
            msg_channel: Some(MSG_CHANNEL),
            ..Script::default()
        };
        let (h, transport) = Harness::new(&script.until_joined());
        login_pends(transport, &options());
        let sent = h.sent();
        // One more join than without a message channel, and it is the last.
        assert_eq!(sent.len(), 10);
        assert_eq!(&sent[6][10..12], &MSG_CHANNEL.to_be_bytes());
    }

    #[test]
    fn login_completes_activation_and_allows_display_updates() {
        let script = Script::default();
        let (h, transport) = Harness::new(&script.complete());
        let session = login_ready(transport, &options());
        assert_eq!(session.share_id, 0x0003_0003);
        assert_eq!(session.io_channel, IO_CHANNEL);
        assert_eq!(session.user_channel, USER_CHANNEL);
        assert_eq!(
            (session.width, session.height, session.kbd_layout),
            (1280, 800, 0x041d)
        );
        assert_eq!(session.rdpsnd_channel, Some(1005));
        assert_eq!(session.drdynvc_channel, Some(1006));
        assert_eq!(session.msg_channel, None);
        assert!(!session.awaiting_fontmap);
        assert!(h.inbox.borrow().is_empty(), "the whole script was consumed");
        assert_eq!(
            kinds_after_join(&h.sent()),
            [
                (PDUTYPE_CONFIRMACTIVEPDU, None),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_SYNCHRONIZE)),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_CONTROL)),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_CONTROL)),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_FONTLIST)),
                (PDUTYPE_DATAPDU, Some(PDUTYPE2_SUPPRESS_OUTPUT)),
            ]
        );
    }

    /// Naming rdpsnd in the Client Network Data (MS-RDPBCGR 2.2.1.3.4) is
    /// what makes gnome-remote-desktop start capturing the session's audio,
    /// and a channel cannot be given back later, so a caller who wants
    /// silence has to be honoured before the request goes out.
    #[test]
    fn audio_off_leaves_rdpsnd_out_of_the_channel_request() {
        // One id for the one channel asked for: login joins only ids that
        // pair with a requested channel (CL-21).
        let script = Script {
            channels: vec![DRDYNVC_CHANNEL],
            ..Script::default()
        };
        let (server, transport) = Harness::new(&script.complete());
        let mut quiet = options();
        quiet.audio = false;
        crate::test_log::install();
        let session = login_ready(transport, &quiet);
        assert_eq!(session.rdpsnd_channel, None);
        // and it does not complain about the channel it chose not to ask for
        assert!(
            !crate::test_log::records()
                .into_iter()
                .any(|(level, m)| level == log::Level::Warn && m.contains("rdpsnd")),
            "warned about an rdpsnd channel this session never wanted"
        );
        let sent = server.sent().concat();
        assert!(!names(&sent, b"rdpsnd"), "the request still names rdpsnd");
        assert!(
            !names(&sent, b"rdpdr"),
            "nor rdpdr, which goes with the sound"
        );
        assert_eq!(session.rdpdr_channel, None);
        assert!(names(&sent, b"drdynvc"), "the other channels still go out");
    }

    /// A login that may print with the sound off names `rdpsnd` beside
    /// `rdpdr`, since a Windows server starts no device redirection without
    /// it, and has no sound: no channel is read as sound's.
    #[test]
    fn printing_without_sound_names_the_sounds_channel_and_has_none() {
        let script = Script {
            channels: vec![CHANNELS[0], CHANNELS[1], 1007],
            ..Script::default()
        };
        let (server, transport) = Harness::new(&script.complete());
        let mut printing = options();
        printing.audio = false;
        printing.printer = true;
        let session = login_ready(transport, &printing);
        assert_eq!(session.rdpdr_channel, Some(1007));
        let sent = server.sent().concat();
        assert!(names(&sent, b"rdpdr"));
        assert!(names(&sent, b"rdpsnd"));
        assert_eq!(session.rdpsnd_channel, None);
    }

    /// The default is what every caller got before there was a choice.
    #[test]
    fn audio_on_is_the_default_and_asks_for_rdpsnd() {
        let (server, transport) = Harness::new(&Script::default().complete());
        let session = login_ready(transport, &options());
        assert_eq!(session.rdpsnd_channel, Some(CHANNELS[0]));
        assert!(names(&server.sent().concat(), b"rdpsnd"));
        // With the sound goes `rdpdr`, named last: a Windows server sets no
        // sound up before its initialization (SC-19). This server assigned
        // ids to two channels, so the session runs without it, unsaid: a
        // server that takes two is no Windows server's refusal.
        assert!(names(&server.sent().concat(), b"rdpdr"));
        assert_eq!(session.rdpdr_channel, None);
    }

    #[test]
    fn rdpdr_takes_the_id_the_server_gives_the_last_channel_asked_for() {
        const RDPDR_CHANNEL: u16 = 1007;
        let script = Script {
            channels: vec![CHANNELS[0], CHANNELS[1], RDPDR_CHANNEL],
            ..Script::default()
        };
        let (_server, transport) = Harness::new(&script.complete());
        let session = login_ready(transport, &options());
        assert_eq!(session.rdpdr_channel, Some(RDPDR_CHANNEL));
        assert_eq!(session.rdpsnd_channel, Some(CHANNELS[0]));
    }

    /// Does any frame the client sent carry this channel name?
    fn names(sent: &[u8], name: &[u8]) -> bool {
        sent.windows(name.len()).any(|w| w == name)
    }

    /// MS-RDPBCGR 2.2.1.4.4 does not oblige the server to answer for every
    /// channel that was asked for, and a reply that stops short is read as
    /// what it is: the channels it does name are still the first ones
    /// requested, and the rest were assigned nothing. The session opens
    /// anyway, without the graphics channel, and says so.
    #[test]
    fn a_server_that_answers_for_fewer_channels_leaves_the_rest_unassigned() {
        crate::test_log::install();
        let script = Script::default();
        let mut bytes = connection_confirm(script.protocol);
        // rdpsnd only, the first of the two `ClientData::default` asks for;
        // drdynvc goes unanswered.
        bytes.extend(connect_response(0, &CHANNELS[..1], None));
        bytes.extend(attach_user_confirm(3));
        // user, io and the one static channel the server answered for.
        for channel in [USER_CHANNEL, IO_CHANNEL, CHANNELS[0]] {
            bytes.extend(channel_join_confirm(channel));
        }
        bytes.extend(license_valid_client());
        bytes.extend(mcs_indication(IO_CHANNEL, &demand_active(script.share_id)));
        bytes.extend(fontmap(script.share_id));
        let (_, transport) = Harness::new(&bytes);
        let session = login_ready(transport, &options());
        assert_eq!(session.rdpsnd_channel, Some(CHANNELS[0]));
        assert_eq!(session.drdynvc_channel, None);
        let warns: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, _)| *l == log::Level::Warn)
            .map(|(_, m)| m)
            .collect();
        assert!(
            warns.iter().any(|m| m
                == "[client] the server assigned no drdynvc channel, the session has no dynamic virtual channels and so no RDPGFX"),
            "no warning about the missing drdynvc channel: {warns:?}"
        );
    }

    /// Display control over a session with no dynamic channels at all can
    /// never come, which the frontend is told apart from "not opened yet"
    /// so it can stop waiting for it.
    #[test]
    fn a_session_without_dynamic_channels_can_never_have_display_control() {
        let script = Script::default();
        let mut bytes = connection_confirm(script.protocol);
        bytes.extend(connect_response(0, &CHANNELS[..1], None));
        bytes.extend(attach_user_confirm(3));
        for channel in [USER_CHANNEL, IO_CHANNEL, CHANNELS[0]] {
            bytes.extend(channel_join_confirm(channel));
        }
        bytes.extend(license_valid_client());
        bytes.extend(mcs_indication(IO_CHANNEL, &demand_active(script.share_id)));
        bytes.extend(fontmap(script.share_id));
        let (_, transport) = Harness::new(&bytes);
        let session = login_ready(transport, &options());
        assert_eq!(session.display_control(), DisplayControl::NoDynamicChannels);

        // The ordinary session has the channel for dynamic channels, and the
        // server has not opened display control on it yet.
        let (_, transport) = Harness::new(&script.complete());
        let session = login_ready(transport, &options());
        assert_eq!(session.display_control(), DisplayControl::NotOpened);
    }

    /// A Demand Active's Bitmap Capability Set names the desktop in the
    /// session (MS-RDPBCGR 2.2.7.1.2), the server's say over the size asked
    /// for, at the login as at every reactivation (D-12): the login's first
    /// Confirm Active echoes it, and the session takes it, Suppress
    /// Output's rectangle with it, said once at `info`. Only a
    /// reactivation's was taken, so a server that clamps the size asked
    /// for was confirmed the size it refused. A side of 0 is no desktop
    /// and leaves the size asked for (R1-60,
    /// docs/audit/2026-11-06-release-review/).
    #[test]
    fn the_logins_demand_active_names_the_sessions_desktop() {
        use crate::client::pdu::build_allow_display_updates;
        use crate::testing::demand_active_with_desktop;
        let script = Script::default();
        let login_at = |width: u16, height: u16| {
            crate::test_log::install();
            let mut bytes = script.until_joined();
            bytes.extend(license_valid_client());
            bytes.extend(mcs_indication(
                IO_CHANNEL,
                &demand_active_with_desktop(script.share_id, width, height),
            ));
            bytes.extend(fontmap(script.share_id));
            let (h, transport) = Harness::new(&bytes);
            let session = login_ready(transport, &options());
            ((session.width, session.height), h.sent())
        };
        let (size, sent) = login_at(1024, 768);
        assert_eq!(size, (1024, 768), "the session's desktop");
        assert_eq!(
            confirmed_desktop(&sent),
            Some((1024, 768)),
            "the Confirm Active's Bitmap set"
        );
        let allow = build_allow_display_updates(script.share_id, USER_CHANNEL, 1024, 768);
        assert!(sent.iter().any(|f| f.ends_with(&allow)), "Suppress Output");
        let said: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, m)| *l == log::Level::Info && m.contains("desktop is 1024x768"))
            .map(|(_, m)| m)
            .collect();
        assert_eq!(said.len(), 1, "{said:?}");

        let (size, sent) = login_at(0, 768);
        assert_eq!(size, (1280, 800), "a width of 0 is no desktop");
        assert_eq!(confirmed_desktop(&sent), Some((1280, 800)));
        assert!(
            crate::test_log::records()
                .iter()
                .any(|(l, m)| *l == log::Level::Warn && m.contains("names a 0x768 desktop")),
            "the warning"
        );
    }

    /// The rule both answers take a Demand Active's desktop by (D-12).
    #[test]
    fn a_demand_actives_desktop_is_the_sessions_unless_a_side_is_0() {
        let asked = (1280, 800);
        let desktop = |named| session_desktop(asked, named, "t", &mut PerMessage::default());
        assert_eq!(desktop(Some((1024, 768))), (1024, 768));
        assert_eq!(desktop(Some((2560, 1600))), (2560, 1600));
        assert_eq!(desktop(Some(asked)), asked);
        assert_eq!(desktop(None), asked, "no Bitmap set read");
        assert_eq!(desktop(Some((0, 768))), asked);
        assert_eq!(desktop(Some((1024, 0))), asked);
    }

    #[test]
    fn confirm_active_carries_the_share_id_and_the_capability_sets() {
        let script = Script::default();
        let (h, transport) = Harness::new(&script.complete());
        login_ready(transport, &options());
        let sent = h.sent();
        let confirm = sent
            .iter()
            .find(|f| {
                f.len() > 7 && f[7] >> 2 == 25 && share_control(f).0 == PDUTYPE_CONFIRMACTIVEPDU
            })
            .unwrap();
        let mut pos = 4 + 3 + 6;
        pos += if confirm[pos] & 0x80 != 0 { 2 } else { 1 };
        let sch = ShareControlHeader::parse(confirm, &mut pos).unwrap();
        assert_eq!(sch.pdu_source, USER_CHANNEL);
        // The largest PDU this client builds a share control header for;
        // ShareControlHeader::build's doc comment quotes this number.
        assert_eq!(sch.total_length, 497, "totalLength of the Confirm Active");
        assert_eq!(read_u32_le(confirm, &mut pos), 0x0003_0003, "shareId");
        assert_eq!(read_u16_le(confirm, &mut pos), 0x03EA, "originatorId");
        assert_eq!(read_u16_le(confirm, &mut pos), 4, "lengthSourceDescriptor");
        let (caps, num) = build_all_capabilities(1280, 800, 0x041d);
        assert_eq!(caps.len(), 473, "the capability sets");
        // numberCapabilities, pad2Octets and the sets (2.2.1.13.2.1), CL-48
        assert_eq!(
            read_u16_le(confirm, &mut pos),
            477,
            "lengthCombinedCapabilities"
        );
        assert_eq!(&confirm[pos..pos + 4], b"RDP\0");
        pos += 4;
        assert_eq!(read_u16_le(confirm, &mut pos), num);
        assert_eq!(read_u16_le(confirm, &mut pos), 0);
        assert_eq!(&confirm[pos..], &caps[..]);
    }

    #[test]
    fn login_waits_through_other_channels_empty_pdus_and_auto_detect() {
        crate::test_log::install();
        // Over NLA, so the channel warning below is the only one logged.
        let script = Script {
            protocol: Some(PROTOCOL_HYBRID),
            msg_channel: Some(MSG_CHANNEL),
            ..Script::default()
        };
        let mut bytes = script.until_joined();
        bytes.extend(mcs_indication(IO_CHANNEL, &[]));
        // A static channel this client does not speak, which login skips.
        bytes.extend(mcs_indication(DRDYNVC_CHANNEL, &[1, 2, 3, 4, 5, 6, 7, 8]));
        let mut rtt = SEC_AUTODETECT_REQ.to_le_bytes().to_vec();
        rtt.extend_from_slice(&[0, 0, 0x06, 0x00, 0x21, 0x00, 0x01, 0x00]);
        bytes.extend(mcs_indication(MSG_CHANNEL, &rtt));
        // a licensing PDU that is not the final one keeps the loop going: an
        // error alert with ST_NO_TRANSITION (MS-RDPELE 3.1.5.3)
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &[
                0x80, 0x00, 0x00, 0x00, 0xFF, 0x03, 0x10, 0x00, 0x08, 0x00, 0x00, 0x00, 0x02, 0x00,
                0x00, 0x00, 0x04, 0x00, 0x00, 0x00,
            ],
        ));
        // a ShareControlHeader that is not a Demand Active is skipped
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &build_data_pdu(1, IO_CHANNEL, PDUTYPE2_CONTROL, &[0; 8]),
        ));
        let (h, transport) = Harness::new(&bytes);
        // The login tells the network sink of its start and then of the
        // request as it answers it (docs/design/2026-11-04-monitor.md).
        use std::rc::Rc;
        let heard: Rc<std::cell::RefCell<Vec<crate::protocol::autodetect::NetworkSeen>>> =
            Rc::default();
        let mut opts = options();
        opts.network_sink = Some(Rc::new({
            let heard = heard.clone();
            move |seen| heard.borrow_mut().push(seen)
        }));
        login_pends(transport, &opts);
        let sent = h.sent();
        let last = sent.last().unwrap();
        assert_eq!(&last[10..12], &MSG_CHANNEL.to_be_bytes());
        assert!(last.ends_with(&crate::protocol::autodetect::build_rtt_response(0x21)));
        assert_eq!(
            heard
                .borrow()
                .iter()
                .map(|seen| (seen.results, seen.rtt_requests))
                .collect::<Vec<_>>(),
            vec![(0, 0), (0, 1)],
            "the login's start and its request, told"
        );
        let warnings: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, _)| *l == log::Level::Warn)
            .map(|(_, m)| m)
            .collect();
        assert_eq!(warnings.len(), 2, "got {warnings:?}");
        assert!(
            warnings[0].starts_with(&format!(
                "[client] ignoring 8 bytes on channel {DRDYNVC_CHANNEL} while waiting for Demand Active"
            )),
            "got {warnings:?}"
        );
        // CL-19: a channel's bytes (cliprdr's included) never reach the log
        assert!(!warnings[0].contains("head"), "got {warnings:?}");
        // the alert the phase survives is warned about by the licensing parser
        assert!(
            warnings[1].starts_with("[lic] server error alert"),
            "got {warnings:?}"
        );
    }

    /// Each login's counts start at 0 (`LoginOptions::network_sink`): a
    /// redirected or rejoined login's server has measured nothing yet, and
    /// the sink, which `follow` carries, is told so before the login reads
    /// anything. A frontend holds what it was told last, the earlier
    /// login's round trip and counts, and from a server that never measures
    /// held them for the whole session (R1-01,
    /// docs/audit/2026-11-06-release-review/).
    #[test]
    fn every_login_tells_the_network_sink_its_counts_start_at_0() {
        use crate::protocol::autodetect::NetworkSeen;
        use std::cell::RefCell;
        use std::rc::Rc;
        let heard: Rc<RefCell<Vec<NetworkSeen>>> = Rc::default();
        let mut first = options();
        first.network_sink = Some(Rc::new({
            let heard = heard.clone();
            move |seen| heard.borrow_mut().push(seen)
        }));
        // The first login's server asks for a round trip during activation.
        let script = Script {
            msg_channel: Some(MSG_CHANNEL),
            ..Script::default()
        };
        let mut bytes = script.until_demand_active();
        bytes.extend(mcs_indication(
            MSG_CHANNEL,
            &crate::testing::autodetect_request(0x21, 0x0001, None),
        ));
        bytes.extend(fontmap(script.share_id));
        let (_h, transport) = Harness::new(&bytes);
        login_ready(transport, &first);
        assert_eq!(
            heard.borrow().last().map(|seen| seen.rtt_requests),
            Some(1),
            "the first login's request"
        );
        // The redirect's login, whose server has said nothing yet.
        let redirected = first.follow(&crate::client::options::tests::redirect());
        let (_h, transport) = Harness::new(&[]);
        login_pends(transport, &redirected);
        assert_eq!(
            heard.borrow().last(),
            Some(&NetworkSeen::default()),
            "{:?}",
            heard.borrow()
        );
        assert_eq!(
            heard.borrow().first(),
            Some(&NetworkSeen::default()),
            "the first login started so too"
        );
    }

    #[test]
    fn a_one_byte_pdu_while_waiting_for_demand_active_is_skipped() {
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(mcs_indication(IO_CHANNEL, &[0x80]));
        bytes.extend(mcs_indication(IO_CHANNEL, &[0x01]));
        // CL-54: a security header cut short is said, not skipped silently
        bytes.extend(mcs_indication(IO_CHANNEL, &[0x80, 0x00, 0x00]));
        bytes.extend(mcs_indication(IO_CHANNEL, &demand_active(0x0003_0003)));
        bytes.extend(fontmap(0x0003_0003));
        crate::test_log::install();
        let (_, transport) = Harness::new(&bytes);
        let session = login_ready(transport, &options());
        assert_eq!(session.share_id, 0x0003_0003);
        assert!(crate::test_log::records().iter().any(|(l, m)| *l == log::Level::Warn
            && m == "[client] a licensing PDU of 3 bytes, too short for its security header, skipped"));
    }

    /// A SEC_LICENSE_PKT frame carrying a LICENSE_ERROR_MESSAGE
    /// (MS-RDPELE 2.2.2.8) with the given dwErrorCode and
    /// dwStateTransition.
    fn license_error_alert(error_code: u32, state_transition: u32) -> Vec<u8> {
        let mut pdu = vec![0x80, 0x00, 0x00, 0x00, 0xFF, 0x03, 0x10, 0x00];
        pdu.extend_from_slice(&error_code.to_le_bytes());
        pdu.extend_from_slice(&state_transition.to_le_bytes());
        pdu.extend_from_slice(&[0x04, 0x00, 0x00, 0x00]); // bbErrorInfo: empty BB_ERROR_BLOB
        pdu
    }

    #[test]
    fn login_fails_when_the_server_aborts_licensing() {
        // ST_TOTAL_ABORT: the server gave up on the licensing phase and
        // sends no Demand Active, so login must report its dwErrorCode
        // instead of waiting for the peer to hang up (SEC-14).
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(mcs_indication(IO_CHANNEL, &license_error_alert(6, 1)));
        let (_, transport) = Harness::new(&bytes);
        let err = login_error(transport, &options());
        assert_eq!(
            err.to_string(),
            "Protocol error: licensing failed: dwErrorCode=0x00000006 dwStateTransition=0x00000001"
        );
    }

    /// CL-13 (inventory 2026-10-17): a licensing PDU is told by the
    /// SEC_LICENSE_PKT bit of its security header, not by the exact bytes
    /// `80 00`, so an alert that also sets SEC_LICENSE_ENCRYPT_SC (0x0200)
    /// still ends the login rather than being dropped.
    #[test]
    fn a_licensing_pdu_with_more_security_flags_is_still_read() {
        let script = Script::default();
        let mut bytes = script.until_joined();
        let mut alert = license_error_alert(6, 1);
        alert[1] = 0x02;
        bytes.extend(mcs_indication(IO_CHANNEL, &alert));
        let (_, transport) = Harness::new(&bytes);
        let err = login_error(transport, &options());
        assert_eq!(
            err.to_string(),
            "Protocol error: licensing failed: dwErrorCode=0x00000006 dwStateTransition=0x00000001"
        );
    }

    /// CL-13: a share control PDU whose totalLength is 128 starts `80 00`
    /// too, and is read as the Demand Active it is.
    #[test]
    fn a_demand_active_of_128_bytes_is_not_taken_for_licensing() {
        let script = Script::default();
        let mut bytes = script.until_joined();
        let mut active = demand_active(0x0003_0003);
        assert!(active.len() < 128);
        active.resize(128, 0);
        active[..2].copy_from_slice(&128u16.to_le_bytes());
        bytes.extend(mcs_indication(IO_CHANNEL, &active));
        bytes.extend(fontmap(0x0003_0003));
        let (_, transport) = Harness::new(&bytes);
        let session = login_ready(transport, &options());
        assert_eq!(session.share_id, 0x0003_0003);
    }

    #[test]
    fn login_survives_a_licensing_error_alert_without_a_transition() {
        // ERR_NO_LICENSE_SERVER with ST_NO_TRANSITION leaves the phase
        // alive: the server still sends the Demand Active, so the login
        // must not treat the alert as fatal (SEC-14).
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(mcs_indication(IO_CHANNEL, &license_error_alert(6, 2)));
        bytes.extend(mcs_indication(IO_CHANNEL, &demand_active(0x0003_0003)));
        bytes.extend(fontmap(0x0003_0003));
        let (_, transport) = Harness::new(&bytes);
        let session = login_ready(transport, &options());
        assert_eq!(session.share_id, 0x0003_0003);
    }

    /// A licensing message of the server's on the I/O channel.
    fn licensing_message(message: &[u8]) -> Vec<u8> {
        mcs_indication(IO_CHANNEL, &secured(message))
    }

    /// The Server License Request of MS-RDPELE 4.1.
    const LICENSE_REQUEST: &[u8] =
        include_bytes!("../protocol/lic/spec/server_license_request.bin");

    fn licensed_options() -> LoginOptions {
        let mut options = options();
        options.license_device = Some(crate::LicenseDevice {
            hardware: *b"0123456789abcdef",
            name: "remo".into(),
        });
        options
    }

    /// The licensing messages among what the client sent, headers off.
    fn licensing_sent(h: &Harness) -> Vec<Vec<u8>> {
        h.sent()
            .iter()
            .filter_map(|frame| {
                let found = crate::protocol::sec::tpdu_send_data(frame.get(4..)?)?;
                let user_data = &frame[4 + found.user_data_at..];
                (found.channel == IO_CHANNEL && is_licensing_pdu(user_data))
                    .then(|| user_data[4..].to_vec())
            })
            .collect()
    }

    /// A Remote Desktop Session Host in its grace period: it asks, and the
    /// client's answer is all it wants before it lets the client in.
    #[test]
    fn a_login_answers_a_server_that_asks_for_a_licence() {
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(licensing_message(LICENSE_REQUEST));
        bytes.extend(license_valid_client());
        bytes.extend(mcs_indication(IO_CHANNEL, &demand_active(0x0003_0003)));
        bytes.extend(fontmap(0x0003_0003));
        let (h, transport) = Harness::new(&bytes);
        let options = licensed_options();
        let session = login_ready(transport, &options);
        assert_eq!(session.share_id, 0x0003_0003);
        let sent = licensing_sent(&h);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0][0], 0x13, "a Client New License Request");
        let name = [options.credentials.user.as_bytes(), b"\0\x10\0\x05\0remo\0"].concat();
        assert!(sent[0].ends_with(&name));
    }

    /// A frontend that made the device's identity up keeps it the moment a
    /// server asks, before the server has been told it, and hears nothing of
    /// a server that never asks.
    #[test]
    fn a_login_says_that_the_server_asks_before_it_answers() {
        use std::cell::RefCell;
        for asks in [true, false] {
            let script = Script::default();
            let mut bytes = script.until_joined();
            if asks {
                bytes.extend(licensing_message(LICENSE_REQUEST));
                // Asked again (ST_RESEND_LAST_MESSAGE), answered again.
                bytes.extend(licensing_message(&[
                    0xFF, 3, 16, 0, 1, 0, 0, 0, 4, 0, 0, 0, 4, 0, 0, 0,
                ]));
            }
            bytes.extend(license_valid_client());
            bytes.extend(mcs_indication(IO_CHANNEL, &demand_active(0x0003_0003)));
            bytes.extend(fontmap(0x0003_0003));
            let (h, transport) = Harness::new(&bytes);
            let h = std::rc::Rc::new(h);
            let heard = std::rc::Rc::new(RefCell::new(Vec::new()));
            let mut options = licensed_options();
            options.license_sink = Some(std::rc::Rc::new({
                let (h, heard) = (h.clone(), heard.clone());
                move |news| heard.borrow_mut().push((news, licensing_sent(&h).len()))
            }));
            login_ready(transport, &options);
            assert_eq!(licensing_sent(&h).len(), if asks { 2 } else { 0 });
            let expected = if asks {
                vec![(LicenseNews::Asked, 0)]
            } else {
                vec![]
            };
            assert_eq!(*heard.borrow(), expected);
        }
    }

    /// MS-RDPELE 3.3.5.1: the server is told before the login ends.
    #[test]
    fn a_login_refuses_a_licensing_certificate_with_no_key_and_says_so() {
        let script = Script::default();
        let mut bytes = script.until_joined();
        let mut request = LICENSE_REQUEST.to_vec();
        request[0x70] = 9;
        bytes.extend(licensing_message(&request));
        let (h, transport) = Harness::new(&bytes);
        let err = login_error(transport, &licensed_options());
        assert!(err.to_string().contains("no usable licensing certificate"));
        let sent = licensing_sent(&h);
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0][..12], [0xFF, 0x83, 16, 0, 1, 0, 0, 0, 1, 0, 0, 0]);
    }

    /// MS-RDPELE 3.3.5.8: after a malformed or unrecognized message, or one
    /// that is not the next, the client MUST disconnect. The login read on
    /// past them until this client had an end of the exchange of its own
    /// (SEC-14).
    #[test]
    fn a_login_ends_at_a_licensing_message_that_is_not_the_protocols() {
        for message in [
            &[][..],
            &[0xFF, 0x03, 0x10, 0x00, 0x06],
            &[0x02, 0x03, 0x04, 0x00],
            &[0x55, 0x03, 0x04, 0x00],
        ] {
            let script = Script::default();
            let mut bytes = script.until_joined();
            bytes.extend(licensing_message(message));
            bytes.extend(mcs_indication(IO_CHANNEL, &demand_active(0x0003_0003)));
            let (_, transport) = Harness::new(&bytes);
            let err = login_error(transport, &licensed_options()).to_string();
            assert!(err.starts_with("Protocol error: licensing: "), "{err}");
        }
    }

    /// The trace dumps show a licensing message's headers alone, sent or
    /// received: the request names the user, and what the client sends is
    /// this device's identity to a licence server.
    #[test]
    fn a_licensing_message_is_left_out_of_the_trace_dumps() {
        crate::test_log::install();
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(licensing_message(LICENSE_REQUEST));
        let (h, transport) = Harness::new(&bytes);
        login_pends(transport, &licensed_options());
        let message = &licensing_sent(&h)[0];
        let shown = format!(
            "80 00 00 00 13 83 {:02x} {:02x} channel=1003 licensing message {} bytes, redacted",
            message[2],
            message[3],
            message.len() - 4
        );
        let lines: Vec<String> = crate::test_log::records()
            .into_iter()
            .map(|(_, line)| line)
            .filter(|line| line.contains("licensing message"))
            .collect();
        for layer in ["[TPKT] send", "[X224] send MCS"] {
            assert!(
                lines
                    .iter()
                    .any(|l| l.starts_with(layer) && l.contains(&shown)),
                "{layer}: {lines:?}"
            );
        }
        assert!(
            lines
                .iter()
                .any(|l| l
                    .contains("80 00 00 00 01 03 98 08 channel=1003 licensing message 2196 bytes")),
            "{lines:?}"
        );
    }

    #[test]
    fn login_refuses_a_redirection_before_activation() {
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &ShareControlHeader::build(PDUTYPE_SERVER_REDIR_PKT, IO_CHANNEL, 0),
        ));
        let (_, transport) = Harness::new(&bytes);
        let err = login_error(transport, &options());
        assert_eq!(
            err.to_string(),
            "Unsupported: server redirection before activation"
        );
    }

    #[test]
    fn a_demand_active_without_a_share_id_is_not_answered() {
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &ShareControlHeader::build(PDUTYPE_DEMANDACTIVEPDU, IO_CHANNEL, 0),
        ));
        let (h, transport) = Harness::new(&bytes);
        login_pends(transport, &options());
        assert!(kinds_after_join(&h.sent()).is_empty());
    }

    #[test]
    fn activation_waits_for_the_fontmap_through_noise() {
        crate::test_log::install();
        let script = Script {
            msg_channel: Some(MSG_CHANNEL),
            ..Script::default()
        };
        let mut bytes = script.until_demand_active();
        // a FastPath update, an auto-detect request, an ERROR INFO, a
        // Deactivate All, a stray Data PDU, then the FontMap
        bytes.extend([0x00, 0x03, 0x00]);
        let mut rtt = SEC_AUTODETECT_REQ.to_le_bytes().to_vec();
        rtt.extend_from_slice(&[0, 0, 0x06, 0x00, 0x22, 0x00, 0x01, 0x00]);
        bytes.extend(mcs_indication(MSG_CHANNEL, &rtt));
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &build_data_pdu(3, IO_CHANNEL, 0x2F, &0x0000_1234u32.to_le_bytes()),
        ));
        bytes.extend(mcs_indication(IO_CHANNEL, &deactivate_all(3)));
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &build_data_pdu(3, IO_CHANNEL, PDUTYPE2_CONTROL, &[0; 8]),
        ));
        bytes.extend(mcs_indication(IO_CHANNEL, &[1, 2]));
        bytes.extend(fontmap(3));
        let (h, transport) = Harness::new(&bytes);
        let session = login_ready(transport, &options());
        assert_eq!(session.msg_channel, Some(MSG_CHANNEL));
        let sent = h.sent();
        let rtt_reply = sent
            .iter()
            .find(|f| f.len() > 12 && f[10..12] == MSG_CHANNEL.to_be_bytes())
            .expect("auto-detect answered during activation");
        assert!(rtt_reply.ends_with(&crate::protocol::autodetect::build_rtt_response(0x22)));
        // CH-50: a Set Error Info the session goes on after is a warning,
        // not an error; CL-4: a Deactivate All is a step of reactivation,
        // said at debug.
        let records = crate::test_log::records();
        assert!(records.iter().any(|(l, m)| *l == log::Level::Warn
            && m == "[client] Set Error Info PDU: errorInfo=0x00001234"));
        assert!(!records.iter().any(|(l, _)| *l == log::Level::Error));
        assert!(records.iter().any(|(l, m)| *l == log::Level::Debug
            && m == "[client] Deactivate All during activation, waiting for Demand Active"));
    }

    /// One MCS indication may carry several Share Control PDUs, each its
    /// `totalLength` long (MS-RDPBCGR 2.2.8.1.1.1.1), which `recv_event`
    /// walks since PROTO-004. Login read only the first, before the Demand
    /// Active and during activation alike, so a Demand Active or a FontMap
    /// after another PDU in the same indication was lost and the login
    /// hung to its deadline (audit 2026-10-22, REF-008).
    #[test]
    fn several_share_pdus_in_one_indication_are_each_read_at_login() {
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(crate::testing::license_valid_client());
        let error_info = build_data_pdu(0, IO_CHANNEL, 0x2F, &0x0000_1234u32.to_le_bytes());
        let active = crate::testing::demand_active_with_fastpath(script.share_id);
        bytes.extend(mcs_indication(IO_CHANNEL, &[error_info, active].concat()));
        let control = build_data_pdu(script.share_id, IO_CHANNEL, PDUTYPE2_CONTROL, &[0; 8]);
        let fontmap_pdu = crate::testing::data_pdu(script.share_id, PDUTYPE2_FONTMAP, &[0; 8]);
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &[control.clone(), control, fontmap_pdu].concat(),
        ));
        let (_, transport) = Harness::new(&bytes);
        let session = login_ready(transport, &options());
        assert!(
            session.fastpath_input,
            "the Demand Active after the Set Error Info"
        );
    }

    /// The login's two walks bound their lines as `recv_event`'s does
    /// (CLAUDE.md, Logging conventions): one indication of a hundred PDUs
    /// of a kind before the Demand Active, and another during activation,
    /// each write a kind's first 16 lines and one counting the rest, and
    /// every status still reaches the stage sink (R3-03,
    /// docs/audit/2026-11-06-release-review/).
    #[test]
    fn the_logins_share_pdus_write_a_bounded_number_of_lines() {
        use crate::protocol::pdu::PDUTYPE2_STATUS_INFO_PDU;
        use std::cell::RefCell;
        use std::rc::Rc;
        crate::test_log::install();
        let script = Script::default();
        let share = script.share_id;
        let status = build_data_pdu(share, IO_CHANNEL, PDUTYPE2_STATUS_INFO_PDU, &[1, 4, 0, 0]);
        let error_info = build_data_pdu(share, IO_CHANNEL, 0x2F, &0x1234u32.to_le_bytes());
        let noise = [
            status.repeat(100),
            error_info.repeat(100),
            deactivate_all(share).repeat(100),
        ]
        .concat();
        let mut bytes = script.until_joined();
        bytes.extend(license_valid_client());
        // Before the Demand Active, which ends that walk; then during
        // activation, before the Font Map.
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &[noise.clone(), demand_active(share)].concat(),
        ));
        bytes.extend(mcs_indication(IO_CHANNEL, &noise));
        bytes.extend(fontmap(share));
        let stages: Rc<RefCell<Vec<String>>> = Rc::default();
        let mut o = options();
        o.stage_sink = Some(Rc::new({
            let stages = stages.clone();
            move |stage: Stage| stages.borrow_mut().push(stage.name())
        }));
        let (_h, transport) = Harness::new(&bytes);
        login_ready(transport, &o);

        let records = crate::test_log::records();
        let lines = |level: log::Level, start: &str| {
            records
                .iter()
                .filter(|(l, m)| *l == level && m.starts_with(start))
                .count()
        };
        assert_eq!(lines(log::Level::Debug, "[client] server status 0x"), 32);
        assert_eq!(lines(log::Level::Warn, "[client] Set Error Info PDU"), 32);
        assert_eq!(
            lines(log::Level::Debug, "[client] Deactivate All before"),
            16
        );
        assert_eq!(
            lines(log::Level::Debug, "[client] Deactivate All during"),
            16
        );
        for (level, kind) in [
            (log::Level::Debug, "server status"),
            (log::Level::Warn, "Set Error Info"),
            (log::Level::Debug, "Deactivate All"),
        ] {
            let count = format!("[client] 84 more {kind} lines in this message, not written");
            assert_eq!(
                records
                    .iter()
                    .filter(|(l, m)| *l == level && *m == count)
                    .count(),
                2,
                "one for each walk: {count}"
            );
        }
        let heard = stages
            .borrow()
            .iter()
            .filter(|name| name.starts_with("status:"))
            .count();
        assert_eq!(heard, 200, "every status heard");
    }

    /// CL-4 (inventory 2026-10-17): a server that reactivates before the
    /// FontMap (MS-RDPBCGR 1.3.1.3) sends a second Demand Active, which
    /// activation answers with the new share id and then waits for the
    /// FontMap as before. It used to drop it and hang to the timeout.
    #[test]
    fn a_reactivation_before_the_fontmap_is_confirmed() {
        let script = Script::default();
        let mut bytes = script.until_demand_active();
        bytes.extend(mcs_indication(IO_CHANNEL, &deactivate_all(script.share_id)));
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &crate::testing::demand_active_with_fastpath(0x0004_0004),
        ));
        bytes.extend(fontmap(0x0004_0004));
        let (h, transport) = Harness::new(&bytes);
        let session = login_ready(transport, &options());
        assert_eq!(session.share_id, 0x0004_0004);
        assert!(
            session.fastpath_input,
            "the second Demand Active's input flags"
        );
        let confirms = kinds_after_join(&h.sent())
            .into_iter()
            .filter(|k| *k == (PDUTYPE_CONFIRMACTIVEPDU, None))
            .count();
        assert_eq!(confirms, 2);
    }

    /// CL-17: the client asks for Set Error Info (SUPPORT_ERRINFO_PDU), so a
    /// server refusing before its Demand Active says why in the log instead
    /// of leaving only the timeout.
    #[test]
    fn a_set_error_info_before_the_demand_active_is_logged() {
        crate::test_log::install();
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &build_data_pdu(0, IO_CHANNEL, 0x2F, &0x0000_0003u32.to_le_bytes()),
        ));
        let (_, transport) = Harness::new(&bytes);
        login_pends(transport, &options());
        assert!(crate::test_log::records()
            .iter()
            .any(|(l, m)| *l == log::Level::Warn
                && m == "[client] Set Error Info PDU: errorInfo=0x00000003: the idle session limit timer on the server has elapsed (ERRINFO_IDLE_TIMEOUT, 0x00000003)"));
    }

    /// A server that refuses the connection during the login says why in a
    /// Set Error Info PDU (MS-RDPBCGR 2.2.5.1.1) and then disconnects, as a
    /// Windows server does for an account without the right to sign in
    /// remotely, or for a licence it cannot grant: the login ends with that
    /// reason, as the session's read does (COR-006, D-11), whether it came
    /// in licensing or during activation. ERRINFO_NONE is no reason, and a
    /// hang-up after none is `Closed` as before (R1-61,
    /// docs/audit/2026-11-06-release-review/).
    #[test]
    fn a_set_error_info_before_the_disconnect_is_the_logins_end_reason() {
        use crate::protocol::pdu::error_info::ErrorInfo;
        let ultimatum = x224_data(&[0x21, 0x80]);
        let error_info = |code: u32| {
            mcs_indication(
                IO_CHANNEL,
                &build_data_pdu(0, IO_CHANNEL, 0x2F, &code.to_le_bytes()),
            )
        };
        let script = Script::default();
        let mut licensing = script.until_joined();
        licensing.extend(license_valid_client());
        let activating = script.until_demand_active();
        // ERRINFO_SERVER_INSUFFICIENT_PRIVILEGES, ERRINFO_LICENSE_NO_LICENSE.
        for (phase, start, code) in [
            ("licensing", &licensing, 0x09),
            ("activation", &activating, 0x102),
        ] {
            let mut bytes = start.clone();
            bytes.extend(error_info(code));
            bytes.extend(ultimatum.clone());
            let (_, transport) = Harness::new(&bytes);
            let err = login_error(transport, &options());
            assert!(
                matches!(err, RdpError::Disconnected(ErrorInfo(said)) if said == code),
                "{phase}: {err:?}"
            );
            assert_eq!(
                err.to_string(),
                format!("the server ended the session: {}", ErrorInfo(code)),
                "{phase}"
            );
        }
        for start in [&licensing, &activating] {
            for said in [vec![0u32], vec![]] {
                let mut bytes = start.clone();
                for code in &said {
                    bytes.extend(error_info(*code));
                }
                bytes.extend(ultimatum.clone());
                let (_, transport) = Harness::new(&bytes);
                let err = login_error(transport, &options());
                assert!(matches!(err, RdpError::Closed), "{said:?}: {err:?}");
            }
        }
    }

    /// The reason a login read stays the session's, as one read during the
    /// session would: the session ends with it at a later hang-up that came
    /// with no other (R1-61).
    #[test]
    fn a_reason_said_during_the_login_is_the_sessions() {
        use crate::protocol::pdu::error_info::ErrorInfo;
        let script = Script::default();
        let mut bytes = script.until_joined();
        bytes.extend(license_valid_client());
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &build_data_pdu(0, IO_CHANNEL, 0x2F, &0x0000_0007u32.to_le_bytes()),
        ));
        bytes.extend(mcs_indication(IO_CHANNEL, &demand_active(script.share_id)));
        bytes.extend(fontmap(script.share_id));
        let (h, transport) = Harness::new(&bytes);
        let mut session = login_ready(transport, &options());
        h.push(&x224_data(&[0x21, 0x80]));
        let mut ended = None;
        for _ in 0..4 {
            match block_on(session.recv_event()) {
                Ok(_) => {}
                Err(e) => {
                    ended = Some(e);
                    break;
                }
            }
        }
        assert!(
            matches!(ended, Some(RdpError::Disconnected(ErrorInfo(7)))),
            "{ended:?}"
        );
    }

    /// CL-17: a redirection during activation is refused as it is before
    /// the Demand Active, not dropped.
    #[test]
    fn login_refuses_a_redirection_during_activation() {
        let script = Script::default();
        let mut bytes = script.until_demand_active();
        bytes.extend(mcs_indication(
            IO_CHANNEL,
            &ShareControlHeader::build(PDUTYPE_SERVER_REDIR_PKT, IO_CHANNEL, 0),
        ));
        let (_, transport) = Harness::new(&bytes);
        let err = login_error(transport, &options());
        assert_eq!(
            err.to_string(),
            "Unsupported: server redirection before activation"
        );
    }

    /// Share-control PDUs come on the I/O channel alone, as `recv_event`
    /// already holds them to. `wait_for_fontmap` read every payload off the
    /// message channel as one, so a static channel's chunk that happened to
    /// read as a FontMap ended activation. It is dropped instead, with a
    /// warning naming its channel and its length and none of its bytes, so a
    /// server that sends channel data before the session is ready is seen in
    /// the log (docs/design/2026-09-28-clipboard.md, "Login").
    #[test]
    fn activation_reads_share_pdus_on_the_io_channel_alone() {
        crate::test_log::install();
        // Over NLA, so the warning below is the only one logged.
        let script = Script::with_nla();
        let mut bytes = script.until_demand_active();
        let lookalike = crate::testing::data_pdu(script.share_id, PDUTYPE2_FONTMAP, &[0; 8]);
        bytes.extend(mcs_indication(DRDYNVC_CHANNEL, &lookalike));
        let (_, transport) = Harness::new(&bytes);
        login_pends(transport, &options());
        let warnings: Vec<String> = crate::test_log::records()
            .into_iter()
            .filter(|(l, _)| *l == log::Level::Warn)
            .map(|(_, m)| m)
            .collect();
        assert_eq!(
            warnings,
            [format!(
                "[client] ignoring {} bytes on channel {DRDYNVC_CHANNEL} while waiting for FontMap",
                lookalike.len()
            )]
        );

        // and the FontMap on the I/O channel after it ends activation
        bytes.extend(fontmap(script.share_id));
        let (_, transport) = Harness::new(&bytes);
        login_ready(transport, &options());
    }

    #[test]
    fn login_fails_when_the_server_hangs_up() {
        let script = Script::default();
        let mut bytes = script.until_joined();
        let mut frame = vec![0x03, 0x00, 0x00, 0x0B, 0x02, 0xF0, 0x80];
        frame.extend_from_slice(&[8 << 2, 0x00, 0x00, 0x00]);
        bytes.extend(frame);
        let (_, transport) = Harness::new(&bytes);
        assert!(matches!(
            login_error(transport, &options()),
            RdpError::Closed
        ));
    }

    #[test]
    fn client_login_never_sends_password_without_nla() {
        // SEC-01: plain RDP and a missing RDP_NEG_RSP fail before TLS; a
        // TLS-only session completes but never carries the password.
        for protocol in [None, Some(PROTOCOL_RDP), Some(PROTOCOL_SSL)] {
            let script = Script {
                protocol,
                ..Script::default()
            };
            let (h, transport) = Harness::new(&script.complete());
            let _ = run_login(transport, &options());
            for frame in h.sent() {
                assert!(
                    !contains(&frame, &utf16("secret")),
                    "password on the wire with protocol {protocol:?}"
                );
            }
        }
    }
}
