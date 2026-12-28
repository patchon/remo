//! The checks against a real RDP server: `make live_login` and
//! `make live_clipboard` (`tests/live_login.rs`, `tests/live_clipboard.rs`),
//! which `make check` compiles and never runs, since the gate works on a
//! machine without a server (`docs/testing/test-server.md`).
//!
//! A native harness, not a client: it reads the `RDP_*` variables
//! ([`LiveConfig`]), dials with [`connect`] over [`NativeTransport`], and
//! hands the checks an `RdpSession` to drive. It draws nothing and decodes
//! no video: it is here because core needs a native transport to meet a
//! real server outside a browser. Not published.

#![warn(missing_docs)]
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![cfg_attr(
    test,
    allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        clippy::cast_possible_wrap
    )
)]

mod transport;

pub use transport::{
    connect, dial, login_options, server_tls, NativeTransport, ServerTls,
    INSECURE_SERVER_TLS_WARNING,
};

use remo_core::{ClipboardControls, ClipboardDirection, LicenseDevice};
use std::env;
use std::path::PathBuf;
use zeroize::Zeroizing;

/// What one run of a check needs to reach a server and log in.
///
/// Its [`Debug`] is written by hand and redacts `password`, so a `{cfg:?}`
/// in a panic message is safe, and dropping it wipes the strings it holds,
/// as core's `Credentials` does (SEC-18).
#[derive(Clone)]
pub struct LiveConfig {
    /// `RDP_HOST`: the name or address to connect to, and the name the
    /// certificate is checked against.
    pub host: String,
    /// `RDP_PORT`. Required: a missing variable is an error, not a guess.
    pub port: u16,
    /// `RDP_USER`: the account to log in as, without a domain prefix.
    pub username: String,
    /// `RDP_PASSWORD`, held for the whole run because every followed
    /// redirection logs in again. It stays in the process environment too,
    /// which no `Drop` can reach.
    pub password: String,
    /// `RDP_DOMAIN`, empty when unset, which is what a local account wants.
    pub domain: String,
    /// `RDP_WINDOW_SIZE`'s `W` of `WxH`: the desktop width asked for at
    /// every login. Default 1280.
    pub width: u16,
    /// `RDP_WINDOW_SIZE`'s `H`. Default 800.
    pub height: u16,
    /// `RDP_SERVER_CA`, a `:`-separated list of PEM files or directories
    /// trusted on top of the system roots.
    pub server_ca: Vec<PathBuf>,
    /// `RDP_INSECURE_SERVER_TLS`: check only the handshake signature, with a
    /// warning on every connection.
    pub insecure_server_tls: bool,
    /// `RDP_SERVER_PIN`, a `:`-separated list of `sha256//<base64>` pins or
    /// PEM certificate files, which are then the only keys accepted.
    pub server_pin: Vec<String>,
    /// The clipboard's direction, `None` not to ask for the channel. Not read
    /// from the environment: a check sets what it tests.
    pub clipboard: Option<ClipboardDirection>,
    /// The control-character mode the clipboard logs in with.
    pub clipboard_controls: ClipboardControls,
    /// The largest text the clipboard carries either way, in bytes on the
    /// wire (`LoginOptions::clipboard_text_limit`): core's 2 MiB unless a
    /// check sets another, as the clipboard check does to keep the sizes it
    /// was written with.
    pub clipboard_text_limit: usize,
    /// `RDP_LICENSE_DEVICE`, 32 hexadecimal digits: what this machine is to
    /// the licence server of a Remote Desktop Session Host
    /// (`LoginOptions::license_device`). Unset, such a server is refused: one
    /// made up for a run would use a licence up at every run.
    pub license_device: Option<LicenseDevice>,
    /// `RDP_LICENSE_FILE`: where the licence a session host issues is kept
    /// and read from at the next login, as a client's own store would. Unset,
    /// none is kept.
    pub license_file: Option<PathBuf>,
}

// Written by hand so a `{:?}` can never print `RDP_PASSWORD`.
impl std::fmt::Debug for LiveConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveConfig")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .field("domain", &self.domain)
            .field("width", &self.width)
            .field("height", &self.height)
            .field("server_ca", &self.server_ca)
            .field("insecure_server_tls", &self.insecure_server_tls)
            .field("server_pin", &self.server_pin)
            .field("clipboard", &self.clipboard)
            .field("clipboard_controls", &self.clipboard_controls)
            .field("clipboard_text_limit", &self.clipboard_text_limit)
            .field("license_device", &self.license_device)
            .field("license_file", &self.license_file)
            .finish()
    }
}

impl zeroize::Zeroize for LiveConfig {
    fn zeroize(&mut self) {
        zeroize::Zeroize::zeroize(&mut self.host);
        zeroize::Zeroize::zeroize(&mut self.username);
        zeroize::Zeroize::zeroize(&mut self.password);
        zeroize::Zeroize::zeroize(&mut self.domain);
    }
}

impl Drop for LiveConfig {
    fn drop(&mut self) {
        zeroize::Zeroize::zeroize(self);
    }
}

// The `Drop` above wipes every field that can hold a secret.
impl zeroize::ZeroizeOnDrop for LiveConfig {}

impl LiveConfig {
    /// The configuration from the process environment.
    ///
    /// # Errors
    ///
    /// As [`from_sources`](Self::from_sources).
    pub fn from_env() -> Result<Self, String> {
        Self::from_sources(|key| env::var(key))
    }

    /// The configuration from a variable lookup shaped like [`env::var`],
    /// so the rules can be tested without touching the environment. The
    /// clipboard is off; a check turns it on.
    ///
    /// `RDP_INSECURE_SERVER_TLS` is true for exactly `1` or `true` in any
    /// case.
    ///
    /// # Errors
    ///
    /// A message naming the first missing variable among `RDP_HOST`,
    /// `RDP_PORT`, `RDP_USER` and `RDP_PASSWORD`, in that order; one naming
    /// `RDP_PORT` when it is not a number in `0..=65535`, and
    /// `RDP_WINDOW_SIZE` when it is not `WxH`; and one naming two certificate
    /// policies asked for at once: a pin beside a CA or no check, or a CA
    /// beside no check. No file is opened until [`server_tls`] reads them.
    pub fn from_sources<F>(var: F) -> Result<Self, String>
    where
        F: Fn(&str) -> Result<String, env::VarError>,
    {
        let required = |key: &str| match var(key) {
            Ok(value) => Ok(value),
            Err(env::VarError::NotPresent) => Err(format!("{key} is not set")),
            Err(env::VarError::NotUnicode(_)) => Err(format!("{key} is not valid unicode")),
        };
        let host = required("RDP_HOST")?;
        let port = required("RDP_PORT")?;
        let port = port
            .parse::<u16>()
            .map_err(|_| format!("RDP_PORT must be a port number, 0 to 65535, not {port:?}"))?;
        let username = required("RDP_USER")?;
        // Wiped if a later setting is refused, before any `LiveConfig`
        // exists to wipe it.
        let mut password = Zeroizing::new(required("RDP_PASSWORD")?);
        let domain = var("RDP_DOMAIN").unwrap_or_default();

        let window_size = var("RDP_WINDOW_SIZE").unwrap_or_else(|_| "1280x800".to_string());
        let (width, height) = parse_window_size(&window_size)
            .ok_or_else(|| format!("RDP_WINDOW_SIZE must be WxH, not {window_size:?}"))?;

        let license_device = match var("RDP_LICENSE_DEVICE") {
            Ok(digits) => Some(LicenseDevice {
                hardware: parse_device(&digits)
                    .ok_or("RDP_LICENSE_DEVICE must be 32 hexadecimal digits")?,
                name: "remo-live".into(),
            }),
            Err(_) => None,
        };

        let insecure_server_tls = var("RDP_INSECURE_SERVER_TLS")
            .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"));
        let list = |key: &str| -> Vec<String> {
            var(key)
                .unwrap_or_default()
                .split(':')
                .filter(|entry| !entry.is_empty())
                .map(str::to_string)
                .collect()
        };
        let server_pin = list("RDP_SERVER_PIN");
        let server_ca: Vec<PathBuf> = list("RDP_SERVER_CA")
            .into_iter()
            .map(PathBuf::from)
            .collect();

        // Pins leave nothing else to be accepted (DANE), so a CA or no check
        // beside them contradicts them; a CA asks for the very check the
        // insecure mode leaves out.
        if !server_pin.is_empty() && (!server_ca.is_empty() || insecure_server_tls) {
            return Err(
                "RDP_SERVER_PIN cannot be combined with RDP_SERVER_CA or \
                        RDP_INSECURE_SERVER_TLS: with a pin given, only the pinned key is accepted"
                    .into(),
            );
        }
        if !server_ca.is_empty() && insecure_server_tls {
            return Err(
                "RDP_SERVER_CA cannot be combined with RDP_INSECURE_SERVER_TLS: one asks \
                        for the certificate to be checked, the other for no check"
                    .into(),
            );
        }

        Ok(LiveConfig {
            host,
            port,
            username,
            // Moved out, its buffer unchanged, leaving an empty `String` to
            // the `Zeroizing`.
            password: std::mem::take(&mut *password),
            domain,
            width,
            height,
            server_ca,
            insecure_server_tls,
            server_pin,
            clipboard: None,
            clipboard_controls: ClipboardControls::Strip,
            clipboard_text_limit: remo_core::DEFAULT_CLIPBOARD_TEXT_BYTES,
            license_device,
            license_file: var("RDP_LICENSE_FILE").ok().map(PathBuf::from),
        })
    }
}

/// `WxH` as two `u16`s, with a lowercase `x`.
fn parse_window_size(size: &str) -> Option<(u16, u16)> {
    let (w, h) = size.split_once('x')?;
    Some((w.parse().ok()?, h.parse().ok()?))
}

/// 16 bytes as 32 hexadecimal digits.
fn parse_device(digits: &str) -> Option<[u8; 16]> {
    if digits.len() != 32 || !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u128::from_str_radix(digits, 16).ok().map(u128::to_be_bytes)
}

#[cfg(test)]
mod tests {
    use super::{parse_window_size, LiveConfig};
    use std::env::VarError;

    fn lookup<'a>(
        vars: &'a [(&'a str, &'a str)],
    ) -> impl Fn(&str) -> Result<String, VarError> + 'a {
        move |key| {
            vars.iter()
                .find(|(k, _)| *k == key)
                .map(|(_, v)| (*v).to_string())
                .ok_or(VarError::NotPresent)
        }
    }

    const REQUIRED: [(&str, &str); 4] = [
        ("RDP_HOST", "rdp.example"),
        ("RDP_PORT", "3389"),
        ("RDP_USER", "alice"),
        ("RDP_PASSWORD", "hunter2"),
    ];

    fn with(extra: &[(&'static str, &'static str)]) -> Result<LiveConfig, String> {
        let mut vars = REQUIRED.to_vec();
        vars.extend_from_slice(extra);
        LiveConfig::from_sources(lookup(&vars))
    }

    #[test]
    fn the_required_variables_give_the_defaults_for_the_rest() {
        let cfg = with(&[]).unwrap();
        assert_eq!((cfg.host.as_str(), cfg.port), ("rdp.example", 3389));
        assert_eq!(
            (cfg.username.as_str(), cfg.password.as_str()),
            ("alice", "hunter2")
        );
        assert_eq!(cfg.domain, "");
        assert_eq!((cfg.width, cfg.height), (1280, 800));
        assert!(cfg.server_ca.is_empty() && cfg.server_pin.is_empty());
        assert!(!cfg.insecure_server_tls, "the certificate is checked");
        assert_eq!(cfg.clipboard, None, "a check turns the clipboard on");
        assert!(!format!("{cfg:?}").contains("hunter2"));
    }

    #[test]
    fn the_first_missing_variable_is_named_in_order() {
        for (i, (key, _)) in REQUIRED.iter().enumerate() {
            let vars: Vec<_> = REQUIRED[..i].to_vec();
            let err = LiveConfig::from_sources(lookup(&vars)).unwrap_err();
            assert_eq!(err, format!("{key} is not set"));
        }
    }

    #[test]
    fn a_bad_port_or_window_size_is_named() {
        let mut vars = REQUIRED.to_vec();
        vars[1] = ("RDP_PORT", "70000");
        let err = LiveConfig::from_sources(lookup(&vars)).unwrap_err();
        assert!(err.starts_with("RDP_PORT"), "{err}");
        let err = with(&[("RDP_WINDOW_SIZE", "800X600")]).unwrap_err();
        assert!(err.starts_with("RDP_WINDOW_SIZE"), "{err}");
        assert_eq!(parse_window_size("1920x1080"), Some((1920, 1080)));
        assert_eq!(parse_window_size("1920x"), None);
    }

    #[test]
    fn a_licence_device_is_16_bytes_or_none() {
        assert_eq!(with(&[]).unwrap().license_device, None);
        let cfg = with(&[("RDP_LICENSE_DEVICE", "000102030405060708090A0b0c0d0e0f")]).unwrap();
        assert_eq!(
            cfg.license_device.as_ref().unwrap().hardware,
            std::array::from_fn(|i| u8::try_from(i).unwrap())
        );
        for bad in [
            "",
            "00",
            "+00102030405060708090a0b0c0d0e0f",
            "0001\u{e5}2030405060708090a0b0c0d0e",
        ] {
            let err = with(&[("RDP_LICENSE_DEVICE", bad)]).unwrap_err();
            assert_eq!(err, "RDP_LICENSE_DEVICE must be 32 hexadecimal digits");
        }
    }

    #[test]
    fn the_certificate_lists_split_on_colons() {
        let cfg = with(&[("RDP_SERVER_PIN", "sha256//a:sha256//b:")]).unwrap();
        assert_eq!(cfg.server_pin, ["sha256//a", "sha256//b"]);
        let cfg = with(&[("RDP_SERVER_CA", "/a.pem::/b")]).unwrap();
        assert_eq!(cfg.server_ca.len(), 2);
        for yes in ["1", "true", "TRUE"] {
            assert!(
                with(&[("RDP_INSECURE_SERVER_TLS", yes)])
                    .unwrap()
                    .insecure_server_tls
            );
        }
        for no in ["0", "yes", ""] {
            assert!(
                !with(&[("RDP_INSECURE_SERVER_TLS", no)])
                    .unwrap()
                    .insecure_server_tls
            );
        }
    }

    #[test]
    fn two_certificate_policies_at_once_are_refused() {
        for extra in [
            [("RDP_SERVER_PIN", "sha256//a"), ("RDP_SERVER_CA", "/a.pem")],
            [
                ("RDP_SERVER_PIN", "sha256//a"),
                ("RDP_INSECURE_SERVER_TLS", "1"),
            ],
            [
                ("RDP_SERVER_CA", "/a.pem"),
                ("RDP_INSECURE_SERVER_TLS", "1"),
            ],
        ] {
            assert!(with(&extra).is_err(), "{extra:?}");
        }
    }
}
