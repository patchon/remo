//! Command-line entry point. Everything testable lives in the library
//! (`remo_proxy`); this file only parses the flags and picks the listener.
#![forbid(unsafe_code)]

use clap::Parser;
use remo_proxy::{
    bind_listener, build_router_with, load_identity, resolve_tls, serve_http, serve_https,
    startup_line, tls_acceptor, unspecified_bind_warning, within_deadline, Args, Dialer,
    FrameError, TlsChoice,
};
use std::sync::mpsc::RecvTimeoutError;

#[tokio::main]
async fn main() {
    remo_log::init();
    let args = Args::parse();
    if args.version {
        println!("{}", env!("REMO_VERSION_LINE"));
        return;
    }
    if args.help {
        // `-h` and `--help` are one flag, so which one the user typed is only
        // on the command line. clap renders the page; `narrow` takes the four
        // columns clap pads long-only flags with back out of it.
        let long = std::env::args().any(|a| a == "--help");
        let mut cmd = <Args as clap::CommandFactory>::command();
        let page = if long {
            cmd.render_long_help()
        } else {
            cmd.render_help()
        };
        print!("{}", remo_log::cli::help_page(&page.to_string()));
        return;
    }

    let policy = args.target_policy();
    for rule in policy.rules() {
        log::info!("allowing target {rule}");
        if let Some(warning) = rule.any_port_warning() {
            log::warn!("{warning}");
        }
    }
    if let Some(warning) = policy.empty_warning() {
        log::warn!("{warning}");
    }
    let origins = args.origin_policy();
    for origin in origins.allowed() {
        log::info!("allowing origin {origin}");
    }
    if origins.allowed().is_empty() {
        // What the rule actually is, not what it is hoped to prove: Host
        // is the client's header too, so a matching pair does not say this
        // proxy served the page, and an operator told that it does would
        // skip pinning Host at the gateway (PRX-03).
        let origin = if origins.requires_https() {
            "an https Origin"
        } else {
            "an Origin"
        };
        log::info!(
            "no --allowed-origin given: /ws accepts only {origin} equal to the Host the request \
             was sent to"
        );
    }
    let limits = args.session_limits();
    let connections = args.connection_limit();
    log::info!("{}", startup_line(&connections, &limits));
    // Before the listener binds: a --server-ca that is not there or is not
    // a certificate is an operator's typo, and the proxy that ran on
    // anyway would be checking less than the operator asked for (PRX-09).
    // Both reads below, the --server-ca files and the system bundle the
    // frame takes, are given --connect-timeout on a thread of their own: a
    // file that never answers, a FIFO or a hung mount, held the proxy
    // before it listened with nothing in its log pointing at the bundle.
    // Only the names of the places to look are said, not the paths.
    let flags = args.clone();
    let read = within_deadline(limits.connect_timeout, move || {
        let server_tls = flags.server_tls()?;
        let probe = server_tls
            .policy_frame(&remo_tls::longest_frame_name())
            .map(drop);
        Ok::<_, String>((server_tls, probe))
    });
    let (server_tls, probe) = match read {
        Ok(Ok(read)) => read,
        Ok(Err(e)) => {
            log::error!("{e}");
            std::process::exit(2);
        }
        Err(RecvTimeoutError::Timeout) => {
            log::error!(
                "the RDP server's roots were not read within {:?}: --server-ca, SSL_CERT_FILE or \
                 SSL_CERT_DIR names a file that does not answer, such as a FIFO or a hung mount",
                limits.connect_timeout
            );
            std::process::exit(2);
        }
        Err(RecvTimeoutError::Disconnected) => {
            log::error!("reading the RDP server's roots failed");
            std::process::exit(2);
        }
    };
    for ca in &args.server_ca {
        log::info!("trusting CA certificates from {}", ca.display());
    }
    // The frame every session will be sent, written once now, so that a
    // policy it cannot carry (more than 64 pins, a --server-ca bundle past
    // 1,024 anchors or 1 MiB with the system roots) stops the proxy here,
    // as a --server-ca that is not there does, rather than failing every
    // session (BT-P5). The caps are the frame's, so this is where they are
    // checked, and not in `ServerTls::pinning`: a native caller sends no
    // frame and has no reason to refuse a 65th pin. The name is the longest
    // a frame carries, so that a policy that fits it fits every session's
    // name: probed with `localhost`, a bundle near 1 MiB passed start-up
    // and failed every session to a long name. It is one the frame takes,
    // so only the policy can be refused. No root at all is not a reason to
    // stop, since the system bundle is read again for every session and
    // may gain one, but the operator learns it now.
    match probe {
        Ok(()) => {}
        Err(FrameError::NoRoots(why)) => {
            log::warn!("{why}: until one loads, every session closes 1011 no root certificates");
        }
        Err(e) => {
            log::error!("{e}");
            std::process::exit(2);
        }
    }
    if !server_tls.verifies() {
        log::warn!(
            "--insecure-server-tls: the browser is told not to check the RDP server's \
             certificate, so anything that answers on its address reads the credentials it \
             sends"
        );
    }
    // Naming the proxies is what makes the header readable at all; with
    // none the peer is the only thing the log can say (PRX-12).
    for proxy in &args.trusted_proxy {
        log::info!("believing X-Forwarded-For from {proxy}");
    }
    let connect_timeout = limits.connect_timeout;
    let app = build_router_with(
        args.static_dir,
        policy,
        origins,
        limits,
        Dialer::tcp(connect_timeout),
        server_tls,
        args.trusted_proxy,
    );

    let tls = match resolve_tls(args.tls_cert, args.tls_key) {
        Ok(tls) => tls,
        Err(e) => {
            log::error!("{e}");
            std::process::exit(2);
        }
    };

    // A port already in use, a bad identity: an operator's mistake reads as
    // the one line the flag and file errors above print, not as a panic
    // (PRX-19). The acceptor is built before the listener is bound so a
    // certificate rustls refuses, or a key that is not the certificate's,
    // costs nothing and says so first.
    let acceptor = match tls {
        TlsChoice::Http => None,
        // Read as the roots are, on a thread of its own under the same
        // deadline: a FIFO or a hung mount named by either flag held the
        // proxy before it listened, with no line (COR-003,
        // docs/audit/2026-10-30-full-review/).
        TlsChoice::Https(cert, key) => match within_deadline(connect_timeout, move || {
            load_identity(&cert, &key).and_then(tls_acceptor)
        }) {
            Ok(Ok(acceptor)) => Some(acceptor),
            Ok(Err(e)) => {
                log::error!("{e}");
                std::process::exit(2);
            }
            Err(RecvTimeoutError::Timeout) => {
                log::error!(
                    "the HTTPS listener's certificate and key were not read within {connect_timeout:?}: \
                     --tls-cert or --tls-key names a file that does not answer, such as a FIFO or a \
                     hung mount"
                );
                std::process::exit(2);
            }
            Err(RecvTimeoutError::Disconnected) => {
                log::error!("reading the HTTPS listener's certificate and key failed");
                std::process::exit(2);
            }
        },
    };
    let listener = match bind_listener(args.listen).await {
        Ok(listener) => listener,
        Err(e) => {
            log::error!("{e}");
            std::process::exit(2);
        }
    };
    // What the listener really has, which is what --listen ...:0 makes worth
    // saying: the port is the kernel's choice and the flag value has a 0
    // where it is. `local_addr` reads the socket, which is bound by now, so
    // the flag value is a fallback that should not be reachable. Both lines
    // below name this address, and so does the warning about a wildcard
    // bind: the port it tells the operator to think about is this one.
    let bound = listener.local_addr().unwrap_or(args.listen);
    if let Some(warning) = unspecified_bind_warning(bound) {
        log::warn!("{warning}");
    }
    // Registered before the listening line, so a signal sent once that line
    // is out is never missed (CLAUDE.md, "SIGTERM and SIGINT end the proxy").
    let stop = Stop::register();
    let serve = async {
        match acceptor {
            None => {
                log::info!("listening on http://{bound}");
                serve_http(listener, app, connections).await;
            }
            Some(acceptor) => {
                log::info!("listening on https://{bound}");
                serve_https(listener, app, acceptor, connections).await;
            }
        }
    };
    tokio::select! {
        () = serve => {}
        name = stop.received() => {
            log::info!("stopping on {name}: open sessions end with the process");
        }
    }
}

/// SIGTERM and SIGINT, handled: in a container the proxy is PID 1, which an
/// unhandled SIGTERM leaves running until it is killed. A signal that cannot
/// be registered is logged and never arrives, which leaves its default
/// action where there is one.
struct Stop {
    #[cfg(unix)]
    term: Option<tokio::signal::unix::Signal>,
    #[cfg(unix)]
    int: Option<tokio::signal::unix::Signal>,
}

impl Stop {
    fn register() -> Self {
        #[cfg(unix)]
        {
            use tokio::signal::unix::{signal, SignalKind};
            let take = |kind: SignalKind, name: &str| match signal(kind) {
                Ok(s) => Some(s),
                Err(e) => {
                    log::warn!("{name} cannot be handled: {e}");
                    None
                }
            };
            Self {
                term: take(SignalKind::terminate(), "SIGTERM"),
                int: take(SignalKind::interrupt(), "SIGINT"),
            }
        }
        #[cfg(not(unix))]
        {
            Self {}
        }
    }

    /// The name of the first signal that arrives.
    async fn received(mut self) -> &'static str {
        #[cfg(unix)]
        {
            async fn next(s: &mut Option<tokio::signal::unix::Signal>) {
                match s {
                    Some(s) => {
                        s.recv().await;
                    }
                    None => std::future::pending::<()>().await,
                }
            }
            tokio::select! {
                () = next(&mut self.term) => "SIGTERM",
                () = next(&mut self.int) => "SIGINT",
            }
        }
        #[cfg(not(unix))]
        {
            let _ = tokio::signal::ctrl_c().await;
            "Ctrl+C"
        }
    }
}
