//! A sign-in typed after the login, for a server that shows a window of its
//! own first (`docs/design/2026-11-17-the-test-suite.md`, 18).
//!
//! A Windows server signs a client in at the login. xrdp, which takes no
//! password in the login without CredSSP, and gnome-remote-desktop, whose
//! login is the daemon's and whose desktop is a person's, each show a
//! window that wants a password typed. The recorder types it from a short
//! script, `SESSION_RECORD_SIGN_IN`, steps parted by spaces:
//!
//! - `wait:MS`: let that long pass;
//! - `key:NAME`: press and release `enter`, `tab`, `escape`, `space`,
//!   `up` or `down`;
//! - `type-env:NAME`: type the value of the environment variable `NAME`,
//!   a key a character, as a US keyboard has them;
//! - `redirect`: the server ends this connection with a redirect here, and
//!   the steps after it are for the connection that follows.
//!   gnome-remote-desktop redirects twice: from its daemon to GNOME's
//!   sign-in window, as soon as the login is done, and from there to the
//!   desktop once a person has signed in. A redirect the script does not
//!   say, or one it says that does not come, ends the recording as failed.
//!
//! What is typed is a password: a step names the variable, never its
//! value, and nothing here prints either. A recording holds what a server
//! sent and nothing a client did, so no key of it is in one.

/// One step of a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Let this many milliseconds pass.
    Wait(u64),
    /// Press and release the key of this scancode, extended or not.
    Key {
        /// Its set 1 make code.
        scancode: u8,
        /// Whether it is behind an E0 prefix (`KBDFLAGS_EXTENDED`).
        extended: bool,
    },
    /// Type the value of this environment variable.
    TypeEnv(String),
    /// The connection ends here with a redirect; what follows is for the
    /// next.
    Redirect,
}

/// A script's steps.
///
/// # Errors
///
/// The step that is none, for the person who wrote the script.
pub fn steps(script: &str) -> Result<Vec<Step>, String> {
    let mut steps = Vec::new();
    for word in script.split_whitespace() {
        let (kind, value) = word.split_once(':').unwrap_or((word, ""));
        let step = match (kind, value) {
            ("wait", ms) => Step::Wait(
                ms.parse()
                    .map_err(|_| format!("{word}: wait takes milliseconds"))?,
            ),
            ("key", name) => {
                let (scancode, extended) = match name {
                    "enter" => (0x1C, false),
                    "tab" => (0x0F, false),
                    "escape" => (0x01, false),
                    "space" => (0x39, false),
                    "up" => (0x48, true),
                    "down" => (0x50, true),
                    _ => {
                        return Err(format!(
                            "{word}: a key is enter, tab, escape, space, up or down"
                        ))
                    }
                };
                Step::Key { scancode, extended }
            }
            ("type-env", name)
                if !name.is_empty()
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
            {
                Step::TypeEnv(name.to_owned())
            }
            ("redirect", "") => Step::Redirect,
            _ => {
                return Err(format!(
                    "{word}: a step is wait:MS, key:NAME, type-env:NAME or redirect"
                ))
            }
        };
        steps.push(step);
    }
    Ok(steps)
}

/// The keys that type `text` on a US keyboard: each its set 1 make code
/// and whether Shift is held. (MS-RDPBCGR 2.2.8.1.1.3.1.1.1 carries a
/// scancode; which character it is, is the server's layout's to say.)
///
/// # Errors
///
/// The place of the first character that keyboard has no key for, counted
/// from 0. Never the character: what is typed is a password.
pub fn keys_for(text: &str) -> Result<Vec<(u8, bool)>, usize> {
    // The rows of a US keyboard, unshifted and shifted, by scancode.
    const ROWS: [(u8, &str, &str); 4] = [
        (0x02, "1234567890-=", "!@#$%^&*()_+"),
        (0x10, "qwertyuiop[]", "QWERTYUIOP{}"),
        (0x1E, "asdfghjkl;'", "ASDFGHJKL:\""),
        (0x2C, "zxcvbnm,./", "ZXCVBNM<>?"),
    ];
    text.chars()
        .enumerate()
        .map(|(at, c)| {
            if c == ' ' {
                return Ok((0x39, false));
            }
            if c == '`' || c == '~' {
                return Ok((0x29, c == '~'));
            }
            if c == '\\' || c == '|' {
                return Ok((0x2B, c == '|'));
            }
            for (first, plain, shifted) in ROWS {
                for (row, shift) in [(plain, false), (shifted, true)] {
                    if let Some(i) = row.chars().position(|k| k == c) {
                        // A row is at most twelve keys.
                        return Ok((first + u8::try_from(i).unwrap_or(0), shift));
                    }
                }
            }
            Err(at)
        })
        .collect()
}
