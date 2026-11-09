//! A reader of the ClientHello a client wrote, for the tests that hold what
//! either client offers: its cipher suites (RFC 8446 section 4.1.2), its
//! supported groups and key shares (sections 4.2.7 and 4.2.8) and its SNI
//! (RFC 6066 section 3), each in the client's order. Test-side only, and
//! sized to its one input: the ClientHello this crate's own clients write,
//! about 1.3 KB with its two key shares, which fills one record as anything
//! under 16 KiB does (RFC 8446 section 5.1), so the reader takes the first
//! record as the whole message. A hello of another shape, or input cut
//! short, panics by design: the bytes are the client under test's, never a
//! peer's, so a surprise is a test to fix and not a case to report. The
//! proxy's `tests/common/mod.rs` read the same fields off a socket until the
//! proxy stopped dialing the server's TLS.

/// What a ClientHello offered, as the code points the wire carries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClientHello {
    pub cipher_suites: Vec<u16>,
    pub groups: Vec<u16>,
    /// Each key share's group and the length of its key_exchange bytes.
    pub key_shares: Vec<(u16, usize)>,
    pub sni: Option<String>,
}

/// The ClientHello in `bytes`, the first bytes a client wrote: one handshake
/// record (RFC 8446 section 5.1) holding one ClientHello message (4.1.2).
pub fn client_hello(bytes: &[u8]) -> ClientHello {
    assert_eq!(bytes.first(), Some(&0x16), "a handshake record");
    let record_len = usize::from(be16(bytes, 3));
    let record = &bytes[5..5 + record_len];
    assert_eq!(record.first(), Some(&0x01), "a ClientHello");
    let message_len = (usize::from(record[1]) << 16) | usize::from(be16(record, 2));
    let hello = &record[4..4 + message_len];

    let mut pos = 2 + 32; // legacy_version, random
    pos += 1 + usize::from(hello[pos]); // legacy_session_id
    let suites_len = usize::from(be16(hello, pos));
    let cipher_suites = pairs(&hello[pos + 2..pos + 2 + suites_len]);
    pos += 2 + suites_len;
    pos += 1 + usize::from(hello[pos]); // legacy_compression_methods
    let extensions_len = usize::from(be16(hello, pos));
    let extensions = &hello[pos + 2..pos + 2 + extensions_len];

    let mut groups = Vec::new();
    let mut key_shares = Vec::new();
    let mut sni = None;
    let mut pos = 0;
    while pos + 4 <= extensions.len() {
        let kind = be16(extensions, pos);
        let len = usize::from(be16(extensions, pos + 2));
        let body = &extensions[pos + 4..pos + 4 + len];
        pos += 4 + len;
        match kind {
            // server_name: list length (2), name_type 0 = host_name (1),
            // name length (2), the name.
            0x0000 => {
                assert_eq!(body[2], 0, "a host_name");
                let name_len = usize::from(be16(body, 3));
                sni = Some(String::from_utf8(body[5..5 + name_len].to_vec()).unwrap());
            }
            // supported_groups: list length (2), then NamedGroups.
            0x000a => {
                let n = usize::from(be16(body, 0));
                groups = pairs(&body[2..2 + n]);
            }
            // key_share: list length (2), then entries of group (2),
            // key_exchange length (2) and the key_exchange bytes.
            0x0033 => {
                let n = usize::from(be16(body, 0));
                let mut at = 2;
                while at < 2 + n {
                    let group = be16(body, at);
                    let len = usize::from(be16(body, at + 2));
                    key_shares.push((group, len));
                    at += 4 + len;
                }
            }
            _ => {}
        }
    }
    ClientHello {
        cipher_suites,
        groups,
        key_shares,
        sni,
    }
}

fn pairs(bytes: &[u8]) -> Vec<u16> {
    assert_eq!(bytes.len() % 2, 0, "a list of 16-bit values");
    bytes.chunks(2).map(|pair| be16(pair, 0)).collect()
}

fn be16(bytes: &[u8], at: usize) -> u16 {
    u16::from_be_bytes([bytes[at], bytes[at + 1]])
}
