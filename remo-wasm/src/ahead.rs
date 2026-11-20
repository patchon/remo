//! The server's records opened by the browser as they arrive, ahead of the
//! read that feeds them to rustls
//! (`docs/design/2026-11-20-records-decrypted-by-the-browser.md`, section 4,
//! step 3). The socket's queue holds one of these: its sender cuts every
//! message `onmessage` hands it ([`Ahead::arrived`]) and starts the
//! browser's decrypt of each record it can open; its receiver hands the read
//! each chunk once every record the chunk completes has been opened or has
//! failed ([`Ahead::poll_opened`], [`Ahead::take_opened`]), and after the
//! read has fed it, tells the framer what rustls read it with
//! ([`Ahead::fed`]). Pure, over an [`Opener`]: the Web Cryptography API in
//! the page (`webcrypto.rs`), a stand-in in the native tests.
//!
//! Whatever is opened here only ever reaches rustls as an offer its
//! decrypter checks against the record it reads (`remo_tls::web`), so a
//! record opened under the wrong key or number, or not opened at all, is
//! ring's, never wrong.

use remo_tls::web::{Opened, Position, ReadKey, Records, Sealed};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};

/// A record's opening under way: its plaintext once done, or `None` where
/// the browser refused it, its tag not checking out under the key and
/// numbers it was cut under.
pub type Opening = Pin<Box<dyn Future<Output = Option<Vec<u8>>>>>;

/// The browser's AES-GCM as the pipeline uses it.
pub trait Opener {
    /// Imports a key rustls installed for the server's records; `false`
    /// where the browser cannot, whose records are then ring's.
    fn import(&mut self, key: &ReadKey) -> bool;

    /// Starts opening `sealed` under the key it was cut under, imported
    /// before; `None` where that key is not one this opener holds or the
    /// opening cannot start.
    fn open(&mut self, sealed: &Sealed) -> Option<Opening>;
}

/// An opener that opens nothing: every record is ring's, as before the
/// browser opened any. The socket queue's default, and the tests'.
pub struct NoBrowser;

impl Opener for NoBrowser {
    fn import(&mut self, _: &ReadKey) -> bool {
        false
    }

    fn open(&mut self, _: &Sealed) -> Option<Opening> {
        None
    }
}

/// A record handed to the opener, and what became of it.
struct Job {
    sealed: Sealed,
    /// Until it settles.
    opening: Option<Opening>,
    /// Its plaintext, once opened.
    plain: Option<Vec<u8>>,
}

/// One socket's pipeline: the framer, the opener, and the records opening.
pub struct Ahead {
    opener: Box<dyn Opener>,
    records: Records,
    /// In the order their records end in the stream.
    jobs: VecDeque<Job>,
    /// Bytes of the stream fed to rustls.
    fed: u64,
    /// Whether the stream is being cut: from the first byte of TLS on, and
    /// never before, when the socket carries the X.224 exchange.
    cutting: bool,
    /// Whether the line saying who decrypts the server's records was
    /// written, once a socket.
    said: bool,
}

impl Ahead {
    /// A pipeline that cuts nothing until [`Ahead::start`].
    pub fn new(opener: Box<dyn Opener>) -> Self {
        Self {
            opener,
            records: Records::new(),
            jobs: VecDeque::new(),
            fed: 0,
            cutting: false,
            said: false,
        }
    }

    /// From here on every byte the socket hands over is the server's TLS
    /// stream, from its first.
    pub fn start(&mut self) {
        self.cutting = true;
    }

    /// Whether the stream is being cut.
    pub fn is_cutting(&self) -> bool {
        self.cutting
    }

    /// A message from the socket: its records cut, and each the browser can
    /// open handed to it at once.
    pub fn arrived(&mut self, bytes: &[u8]) {
        if !self.cutting {
            return;
        }
        for sealed in self.records.push(bytes) {
            if let Some(opening) = self.opener.open(&sealed) {
                self.jobs.push_back(Job {
                    sealed,
                    opening: Some(opening),
                    plain: None,
                });
            }
        }
    }

    /// Ready once every record ending within the next `len` bytes of the
    /// stream has been opened or refused.
    pub fn poll_opened(&mut self, cx: &mut Context<'_>, len: usize) -> Poll<()> {
        let upto = self.fed.saturating_add(as_u64(len));
        for job in &mut self.jobs {
            if job.sealed.end() > upto {
                break;
            }
            if let Some(opening) = job.opening.as_mut() {
                match opening.as_mut().poll(cx) {
                    Poll::Ready(plain) => {
                        job.plain = plain;
                        job.opening = None;
                    }
                    Poll::Pending => return Poll::Pending,
                }
            }
        }
        Poll::Ready(())
    }

    /// The records ending within the next `len` bytes, with what the
    /// browser opened them to, for the client before it is fed them. A
    /// record still opening, which a caller that did not wait leaves, or
    /// one the browser refused, is left to ring.
    pub fn take_opened(&mut self, len: usize) -> Vec<Opened> {
        let upto = self.fed.saturating_add(as_u64(len));
        let mut opened = Vec::new();
        while self
            .jobs
            .front()
            .is_some_and(|job| job.sealed.end() <= upto)
        {
            let Some(job) = self.jobs.pop_front() else {
                break;
            };
            if let Some(plain) = job.plain {
                opened.push(job.sealed.opened(plain));
            }
        }
        opened
    }

    /// After rustls was fed the next `len` bytes: the keys it installed
    /// imported, and the framer told where rustls reads, so the records
    /// still to come are cut under the right key and numbers.
    pub fn fed(&mut self, len: usize, keys: Vec<ReadKey>, position: Option<Position>) {
        if !self.cutting {
            return;
        }
        self.fed = self.fed.saturating_add(as_u64(len));
        for key in keys {
            self.records.installed(&key);
            let imported = self.opener.import(&key);
            if !self.said {
                self.said = true;
                if imported {
                    log::debug!("the browser decrypts the server's AES-GCM records itself");
                } else {
                    log::debug!(
                        "the browser cannot decrypt the server's AES-GCM records itself, ring does"
                    );
                }
            }
        }
        self.records.fed(self.fed, position);
    }
}

/// A count of bytes as the stream's offsets keep them.
fn as_u64(n: usize) -> u64 {
    u64::try_from(n).unwrap_or(u64::MAX)
}
