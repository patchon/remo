//! The loop both connections with no I/O of their own run: `web::Client`,
//! the browser's, and `testing::FixtureServer`, the peer other crates' tests
//! drive it against. Written once, generic over rustls's connection, since
//! the two were copies line for line and a fix to one could miss the other
//! (BT-T9 of `docs/audit/2026-10-10-browser-tls.md`).

use rustls::ConnectionCommon;
use std::io::{self, Read};

/// Hands `bytes` to rustls and moves what they complete into `plain`. Any
/// size: part of a record or many records.
///
/// # Errors
///
/// What `read_tls` said, or rustls's refusal of what it read, as
/// `InvalidData`: a malformed record, the peer's certificate or signature,
/// an alert. The alert rustls answers with is waiting in [`take_outgoing`].
pub(crate) fn feed<D>(
    conn: &mut ConnectionCommon<D>,
    mut bytes: &[u8],
    plain: &mut Vec<u8>,
    peer_closed: &mut bool,
) -> io::Result<()> {
    while !bytes.is_empty() {
        // read_tls takes what its deframer has room for, and nothing at
        // all once a close_notify has arrived: bytes after that are
        // dropped as rustls drops them, and never a reason to spin here.
        let taken = conn.read_tls(&mut bytes)?;
        if taken == 0 {
            break;
        }
        conn.process_new_packets()
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        drain(conn, plain, peer_closed);
    }
    Ok(())
}

/// Every byte the connection has to send. Empty when there is nothing.
pub(crate) fn take_outgoing<D>(conn: &mut ConnectionCommon<D>) -> Vec<u8> {
    let mut out = Vec::new();
    while conn.wants_write() {
        // Writing into a Vec cannot fail; the arm keeps a surprise from
        // becoming a spin.
        if conn.write_tls(&mut out).is_err() {
            break;
        }
    }
    out
}

/// Moves what rustls has decrypted into `plain`, and notes the end of the
/// stream in `peer_closed`. rustls's reader gives `WouldBlock` with nothing
/// to read, `Ok(0)` once a close_notify has arrived and everything before it
/// has been read, and `UnexpectedEof` for a stream that ended without one,
/// which it can report only after `read_tls` has seen an EOF; [`feed`] is
/// given bytes and never an EOF, so the arm keeps the rule right rather
/// than meeting a case.
pub(crate) fn drain<D>(
    conn: &mut ConnectionCommon<D>,
    plain: &mut Vec<u8>,
    peer_closed: &mut bool,
) {
    let mut buf = [0u8; 4096];
    loop {
        match conn.reader().read(&mut buf) {
            Ok(0) => {
                *peer_closed = true;
                return;
            }
            Ok(n) => plain.extend_from_slice(&buf[..n]),
            Err(e) => {
                if e.kind() == io::ErrorKind::UnexpectedEof {
                    *peer_closed = true;
                }
                return;
            }
        }
    }
}
