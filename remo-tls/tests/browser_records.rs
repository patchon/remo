//! The server's records decrypted by the browser
//! (`docs/design/2026-11-20-records-decrypted-by-the-browser.md`): the web
//! client against fixture servers that take AES-GCM alone, as Windows does,
//! under TLS 1.3 and 1.2, driven as the page drives it. Records are cut as
//! they arrive (`web::Records`), opened ahead by a stand-in for the
//! browser's AES-GCM with the nonce and the additional data the framer made
//! (`web::stand_in`, ring's AES over those alone, against aws-lc-rs's
//! server), offered, and fed; rustls must read the same plaintext as it
//! reads with ring alone, and the browser must have opened what it could.

use remo_tls::testing::{FixtureServer, ServerSuite};
use remo_tls::web::{self, stand_in, Opened, ReadKey, Records};
use remo_tls::ServerTls;
use std::collections::VecDeque;

/// The page's side of one connection: the client, the framer, the keys
/// the browser imported, the chunks that arrived and are not yet fed, and
/// what the browser opened of them, each by where its record ends.
struct Page {
    client: web::Client,
    records: Records,
    keys: Vec<ReadKey>,
    arrived: VecDeque<Vec<u8>>,
    opened: VecDeque<(u64, Opened)>,
    fed: u64,
    /// Whether the browser opens anything: off, the page is today's.
    browser: bool,
}

impl Page {
    fn new(browser: bool) -> Self {
        let policy = ServerTls::pinning(&[FixtureServer::pin().to_string()]).unwrap();
        let frame = policy.policy_frame("127.0.0.1").unwrap().bytes;
        Self {
            client: web::Client::new(&frame).unwrap(),
            records: Records::new(),
            keys: Vec::new(),
            arrived: VecDeque::new(),
            opened: VecDeque::new(),
            fed: 0,
            browser,
        }
    }

    /// A websocket message from the server, as `onmessage` takes it: its
    /// records cut, and those the browser can open opened at once.
    fn arrive(&mut self, chunk: &[u8]) {
        for sealed in self.records.push(chunk) {
            let Some(key) = self.keys.iter().find(|k| k.id() == sealed.key()) else {
                continue;
            };
            if !self.browser {
                continue;
            }
            if let Some(plain) = stand_in::open(key, &sealed) {
                self.opened.push_back((sealed.end(), sealed.opened(plain)));
            }
        }
        self.arrived.push_back(chunk.to_vec());
    }

    /// The read's turn with the oldest message: the plaintexts of the
    /// records it completes offered, the message fed, and then the keys
    /// rustls installed and where it reads.
    fn feed_next(&mut self) -> Result<(), String> {
        let Some(chunk) = self.arrived.pop_front() else {
            return Ok(());
        };
        let upto = self.fed + u64::try_from(chunk.len()).unwrap();
        while self.opened.front().is_some_and(|(end, _)| *end <= upto) {
            let (_, opened) = self.opened.pop_front().unwrap();
            self.client.offer(opened);
        }
        self.client.feed(&chunk).map_err(|e| e.to_string())?;
        self.fed = upto;
        for key in self.client.installed_keys() {
            self.records.installed(&key);
            self.keys.push(key);
        }
        self.records.fed(self.fed, self.client.read_position());
        Ok(())
    }

    fn feed_all(&mut self) -> Result<(), String> {
        while !self.arrived.is_empty() {
            self.feed_next()?;
        }
        Ok(())
    }

    fn plain(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        self.client.read_plain(&mut out);
        out
    }
}

/// A page and a server through their handshake, each of the server's
/// flights fed as it came.
fn connected(suite: ServerSuite, browser: bool) -> (Page, FixtureServer) {
    let mut page = Page::new(browser);
    let mut server = FixtureServer::choosing(suite);
    let mut rounds = 0;
    while page.client.is_handshaking() || server.is_handshaking() {
        rounds += 1;
        assert!(rounds <= 4, "the handshake does not settle");
        server.feed(&page.client.take_outgoing()).unwrap();
        page.arrive(&server.take_outgoing());
        page.feed_all().unwrap();
    }
    (page, server)
}

/// The bytes of `n` records' worth of data, each byte its own index.
fn data(n: usize) -> Vec<u8> {
    (0..n).map(|i| u8::try_from(i % 251).unwrap()).collect()
}

const ALL: [ServerSuite; 4] = [
    ServerSuite::Aes256Gcm13,
    ServerSuite::Aes128Gcm13,
    ServerSuite::Aes256Gcm12,
    ServerSuite::Aes128Gcm12,
];

#[test]
fn every_aes_gcm_suite_hands_the_browser_its_keys_and_the_browser_opens_its_records() {
    for suite in ALL {
        let (mut page, mut server) = connected(suite, true);
        assert!(!page.keys.is_empty(), "{suite:?}: no key installed");
        assert!(page.client.read_position().is_some(), "{suite:?}");
        let before = page.client.decrypted();
        // A PDU of 40,000 bytes is three records, and one of a byte, one.
        let sent = data(40_001);
        server.write_plain(&sent[..40_000]);
        server.write_plain(&sent[40_000..]);
        page.arrive(&server.take_outgoing());
        page.feed_all().unwrap();
        assert_eq!(page.plain(), sent, "{suite:?}");
        let after = page.client.decrypted();
        assert_eq!(after.by_browser - before.by_browser, 4, "{suite:?}");
        assert_eq!(after.by_ring, before.by_ring, "{suite:?}");
    }
}

/// The page's message boundaries are the proxy's reads, not records: a
/// record cut across messages is opened once whole, and every record the
/// browser opened is handed to rustls.
#[test]
fn records_split_across_messages_are_opened_whole() {
    for suite in ALL {
        let (mut page, mut server) = connected(suite, true);
        let before = page.client.decrypted();
        let sent = data(70_000);
        server.write_plain(&sent);
        let stream = server.take_outgoing();
        for chunk in stream.chunks(997) {
            page.arrive(chunk);
            page.feed_next().unwrap();
        }
        assert_eq!(page.plain(), sent, "{suite:?}");
        let after = page.client.decrypted();
        assert_eq!(after.by_browser - before.by_browser, 5, "{suite:?}");
        assert_eq!(after.by_ring, before.by_ring, "{suite:?}");
    }
}

/// Messages that arrive before the read takes the one in front are cut and
/// opened at once, ahead of rustls, under the key and numbers rustls will
/// read them with.
#[test]
fn records_in_flight_are_opened_ahead_of_the_read() {
    let (mut page, mut server) = connected(ServerSuite::Aes256Gcm13, true);
    let before = page.client.decrypted();
    let mut sent = Vec::new();
    for n in 0..10 {
        let pdu = data(3000 + n);
        server.write_plain(&pdu);
        sent.extend_from_slice(&pdu);
        page.arrive(&server.take_outgoing());
    }
    assert_eq!(
        page.opened.len(),
        10,
        "every record opened before any is fed"
    );
    page.feed_all().unwrap();
    assert_eq!(page.plain(), sent);
    assert_eq!(page.client.decrypted().by_browser - before.by_browser, 10);
}

/// A KeyUpdate (RFC 8446 section 4.6.3): the records after it in the same
/// message were cut under the old key, find no match and are ring's; the
/// new key is the browser's from the next message on.
#[test]
fn after_a_key_update_the_browser_opens_with_the_new_key() {
    for suite in [ServerSuite::Aes256Gcm13, ServerSuite::Aes128Gcm13] {
        let (mut page, mut server) = connected(suite, true);
        let keys_before = page.keys.len();
        server.write_plain(b"before");
        server.request_key_update().unwrap();
        server.write_plain(b"right after");
        page.arrive(&server.take_outgoing());
        page.feed_all().unwrap();
        assert_eq!(page.keys.len(), keys_before + 1, "{suite:?}: the new key");
        let middle = page.client.decrypted();
        server.write_plain(b"later");
        page.arrive(&server.take_outgoing());
        page.feed_all().unwrap();
        assert_eq!(
            page.plain(),
            b"beforeright afterlater".to_vec(),
            "{suite:?}"
        );
        let after = page.client.decrypted();
        assert_eq!(after.by_browser - middle.by_browser, 1, "{suite:?}");
        assert_eq!(after.by_ring, middle.by_ring, "{suite:?}");
        // The client's own KeyUpdate answer goes with its next record, as
        // before: the server reads the client under its new key.
        page.client.write_plain(b"answer").unwrap();
        server.feed(&page.client.take_outgoing()).unwrap();
        let mut got = Vec::new();
        server.read_plain(&mut got);
        assert_eq!(got, b"answer", "{suite:?}");
    }
}

/// With nothing opened by the browser the client is today's: every record
/// ring's, the same plaintext.
#[test]
fn a_page_whose_browser_opens_nothing_reads_the_same_through_ring() {
    for suite in ALL {
        let (mut page, mut server) = connected(suite, false);
        let sent = data(20_000);
        server.write_plain(&sent);
        page.arrive(&server.take_outgoing());
        page.feed_all().unwrap();
        assert_eq!(page.plain(), sent, "{suite:?}");
        assert_eq!(page.client.decrypted().by_browser, 0, "{suite:?}");
    }
}

/// ChaCha20-Poly1305, which grd takes from the client's order: no key goes
/// to the browser and nothing is cut under one.
#[test]
fn chacha20_installs_no_key_for_the_browser() {
    let mut page = Page::new(true);
    let mut server = FixtureServer::new();
    while page.client.is_handshaking() || server.is_handshaking() {
        server.feed(&page.client.take_outgoing()).unwrap();
        page.arrive(&server.take_outgoing());
        page.feed_all().unwrap();
    }
    assert!(page.client.negotiated().to_string().contains("CHACHA20"));
    assert!(page.keys.is_empty());
    assert_eq!(page.client.read_position(), None);
    server.write_plain(b"grd");
    page.arrive(&server.take_outgoing());
    assert!(page.opened.is_empty());
    page.feed_all().unwrap();
    assert_eq!(page.plain(), b"grd");
    assert_eq!(page.client.decrypted(), web::Decrypted::default());
}

/// A record changed on the way opens for neither: the browser's AES-GCM
/// refuses its tag, so nothing is offered, and ring refuses it as it always
/// did, in the same words.
#[test]
fn a_record_changed_on_the_way_is_refused_in_the_same_words_either_way() {
    for suite in ALL {
        let mut said = Vec::new();
        for browser in [true, false] {
            let (mut page, mut server) = connected(suite, browser);
            server.write_plain(b"intact");
            let mut record = server.take_outgoing();
            let last = record.len() - 1;
            record[last] ^= 0x01;
            page.arrive(&record);
            assert!(page.opened.is_empty(), "{suite:?}");
            said.push(page.feed_next().unwrap_err());
        }
        assert_eq!(said[0], said[1], "{suite:?}");
    }
}
