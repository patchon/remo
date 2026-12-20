# Records decrypted by the browser

2026-11-20. The maintainer's ask, after the page's own keeping of a Windows
video's pictures (SC-34 of `docs/audit/2026-11-16-server-compatibility.md`):
a Windows server's records are AES-GCM, which ring decrypts in software on
wasm32, and that is now the largest part of what a Windows video costs the
page's main thread. Proposed; the spike (section 6) comes before any of it
is built.

## 1. What a Windows server chooses

Every lab Windows guest, asked for its suites in its own order
(`Get-TlsCipherSuite`, 2026-11-20): Windows 10 22H2, Windows 11, Server
2016, 2019 and 2025 offer no ChaCha20-Poly1305 at all, and put AES-256-GCM
first and AES-128-GCM second, under TLS 1.3 (`TLS_AES_256_GCM_SHA384`) and
under TLS 1.2 (`TLS_ECDHE_*_WITH_AES_256_GCM_SHA384`). Schannel takes its
own order, where GNOME Remote Desktop takes the client's, so the browser's
ChaCha20 first (S2 and S3 of `docs/design/2026-10-09-browser-tls.md`)
changes nothing there. Windows 11 and Server 2025 speak TLS 1.3; Windows
10, Server 2016 and 2019 TLS 1.2 alone (the compatibility round's table).

## 2. What it costs

ring has no AES instructions on wasm32: it decrypts AES-GCM bitsliced in C
(`aes_nohw`) with a software GHASH (`gcm_mul64_nohw`), five to seven times
slower than ChaCha20 in every engine S3 measured (headless Chrome on a Mac:
61 MB/s for AES-256-GCM, 77 for AES-128-GCM, 404 for ChaCha20; node's V8 on
testhost: 37, 46 and 356).

The page signed in live from headless Chrome on testhost to Server 2025 with
`DWMFRAMEINTERVAL` at 60 frames a second, playing the suite's `fullvideo`
scene, after SC-34: in each second of the video, ring's AES functions took
105 to 133 ms of the main thread's 186 to 244 ms busy, and with Chrome's CPU
throttled four times 155 to 214 ms of 319 to 449. Half of what the page
does while a Windows video plays is decrypting it.

## 3. The browser's own AES

The Web Cryptography API has AES-GCM (W3C, "AES-GCM": a 12-byte `iv`,
`additionalData`, a 128-bit `tagLength`; `decrypt` rejects with an
`OperationError` where the tag does not verify), which a browser runs in
its own native code with the processor's AES instructions: in node's V8 on
testhost 206 to 230 MB/s for 16 KiB records, five to six times ring's. It is
asynchronous: `crypto.subtle.decrypt` returns a promise. How much of its
work stays on the main thread in Chrome is the spike's first question.

## 4. The design: rustls keeps the protocol, the browser does the AES

**rustls stays the TLS client**: the handshake, the one verifier, the
record layer's sequence numbers and content types, alerts, KeyUpdate,
close_notify. What changes is the one step of it rustls already takes
from a provider: a record's decryption. The browser's provider in
`remo-tls`'s `web` gets AES-GCM suites whose decrypter answers each record
with the plaintext the browser made of it ahead of time, and decrypts it
with ring where there is none.

1. **The suites.** The four AES-GCM suites the client offers are ring's,
   with their AEAD wrapped: encryption, the key length and the keys'
   extraction stay ring's (what the client sends is a few bytes of input
   at a time); `decrypter(key, iv)` returns a decrypter holding ring's
   decrypter for the same key and a store of plaintexts made ahead.
   ChaCha20 stays ring's and first in the offer.
2. **A record decrypted ahead.** Bytes from the socket are cut into TLS
   records (RFC 8446 5.1, RFC 5246 6.2: a 5-byte header, a record split
   across WebSocket messages kept until whole). For each record of the
   current key, the record's nonce and additional data are made as the
   version has them: under TLS 1.3 the nonce is the key's iv XOR the
   sequence number and the additional data the record's header (RFC 8446
   5.2, 5.3); under TLS 1.2 the nonce is the key's 4-byte salt and the
   record's 8-byte explicit nonce, and the additional data the sequence
   number, type, version and the plaintext's length (RFC 5288 3, RFC 5246
   6.2.3.3). That is `remo-tls`'s, pure, and tested natively against
   ring's own decryption of the fixture servers' records.
3. **The pipeline in the page.** The socket's message handler cuts the
   records and starts the browser's decrypt of each, in order, while the
   records wait in the inbound queue with their decrypts. The transport's
   read takes the record at the queue's front once its decrypt has
   settled, and feeds the record and its plaintext to the client with no
   await between, so a read dropped mid-way loses nothing (`WsTransport`'s
   contract, `docs/design/2026-10-09-browser-tls.md`).
4. **Matching.** The store keys a plaintext by the key it was made under
   and the record's sequence number, and keeps the record it was made of.
   The decrypter uses a plaintext only for the identical record at the
   identical sequence number under the identical key; anything else, a
   record that came with no plaintext or a decrypt that failed, is
   decrypted by ring, as today. So the plaintext rustls is handed is
   always what AES-GCM with its tag checked made of that exact record, by
   the browser or by ring, and a record that fails both is the
   bad_record_mac it is today.
5. **Keys.** rustls hands a decrypter each key as it makes it: the
   server's traffic key at the handshake's end, and a new one at each
   KeyUpdate (RFC 8446 4.6.3). The client collects the keys its feed
   installed, and the page imports each into the Web Cryptography API as
   a non-extractable key and zeroes its own copy. Records the pipeline
   decrypted under a key that a KeyUpdate has replaced find no match and
   are decrypted by ring, until the pipeline has started under the new
   key.
6. **What does not change.** The one verifier, and rustls's handshake and
   protocol; the public API names no rustls type; no plaintext reaches core
   before its tag has been checked; ChaCha20, where a server takes it,
   stays ring's, which is fast there.

## 5. What it would cost

The record framing and the nonce and additional data in `remo-tls`; a
wrapped AEAD and a decrypter with a store; the pipeline in the socket's
message handler and the read's wait for a settled decrypt in the wasm. The
crypto itself is the browser's and ring's: nothing of AES or GCM is
written here (CLAUDE.md's rule against hand-rolled primitives).

## 6. The spike, first

1. **The Web Cryptography API's AES-GCM in Chrome**, in a page of its own
   in the suite's headless Chrome on testhost: 16 KiB records decrypted one
   after another and many at once, the main thread's busy time and the
   throughput, and how long a record waits for its promise. If the main
   thread pays more than half of what ring costs it, the design stops
   here.
2. **A decrypter answering from a store**, in `remo-tls`'s tests against
   the fixture servers under TLS 1.3 and 1.2: rustls takes the plaintext
   written in place and unpads it, a record with no plaintext is ring's,
   and the client collects the keys rustls installed.
3. **Whether a Windows server sends KeyUpdate** in a long session: the
   decrypter counts the keys rustls hands it.

Then the rule goes into CLAUDE.md, then the steps of section 4 with their
tests, then the measurement: the page live on Server 2025 at 60 frames a
second, and the suite's live checks, the latency check among them.

### What the spike found (2026-11-20)

1. **The browser's AES-GCM leaves the main thread nearly idle.** A page
   of its own in the suite's headless Chrome on testhost, 16 KiB records,
   AES-256-GCM, ring built as the bundle is (vector instructions on):
   ring decrypts 36 MB/s; the Web Cryptography API 435 to 490 MB/s one
   record awaited at a time and 300 to 420 started 4 or 32 at once, each
   record's promise settled within 0.1 ms. Decrypting a stream paced as a
   server sends one, records arriving four to a message, the main thread
   was busy (DevTools' CPU profile, the same for both):

   | stream | ring | the browser's |
   |---|---|---|
   | 2 MB/s | 160 ms a second | 21.5 ms a second |
   | 4 MB/s | 320 ms a second | 26 ms a second |
   | 8 MB/s | 560 ms a second, behind | 59 ms a second |

   Seven to twelve times less, where the design stops at two.
2. **rustls gives a provider what the decrypter needs**, read in rustls
   0.23.46: `Tls13AeadAlgorithm::decrypter(key, iv)` and
   `Tls12AeadAlgorithm::decrypter(key, salt)` at each key, a key's bytes
   (`AeadKey: AsRef<[u8]>`) before it moves on to ring's decrypter, the
   record's type, version and payload writable in place (`truncate`), and
   `into_tls13_unpadded_message` for the inner content type; the TLS 1.3
   nonce is rustls's own `Nonce::new(iv, seq)`. The decrypter is `Send +
   Sync`, so its store is an `Arc<Mutex<_>>`, which costs nothing on the
   wasm's one thread. Not yet run against the fixture servers: that is
   the implementation's first test.
3. **KeyUpdate**: rustls logs no line for one received, so the count
   waits for the decrypter, which sees each key. Nothing depends on the
   answer but speed: a record under a replaced key is ring's.

## 7. What was built (2026-11-20)

As section 4 has it, with the pipeline in the socket's queue rather than
beside it:

- **`remo-tls`** (`src/web/aes.rs`, `src/web/records.rs`): the six AES-GCM
  suites are ring's with their AEAD wrapped, each made once for the process.
  The decrypter for a key takes, for each record, the plaintext offered at
  that key and sequence number, used only where the record's type, version
  and bytes are the ones it was made of and its length is what AES-GCM
  makes of them, and ring's decryption otherwise; a TLS 1.2 plaintext past
  2^14 bytes is left to ring, which refuses it. rustls hands a decrypter its
  key with no word of the connection, so `Client::feed` names its client in
  a thread-local for the length of the feed, and a decrypter made outside
  one is ring's alone. The framer is `Records`: the server's stream in, the
  records it completes out, each numbered from what `Client::read_position`
  said after the last feed, past the records still in flight, and each with
  its nonce and additional data made by rustls's own `Nonce::new`,
  `make_tls13_aad` and `make_tls12_aad`. Keys go out through
  `Client::installed_keys` as `ReadKey`s, wiped when let go, printing their
  number and length alone; plaintexts are `Zeroizing` too.
- **`remo-wasm`** (`src/ahead.rs`, `src/webcrypto.rs`, `src/socket.rs`,
  `src/tls_io.rs`): the socket's queue holds an `Ahead`. Its sender cuts
  each binary message as `onmessage` queues it, from the first byte of TLS
  on (`Inbound::start_opening`, at `start_tls` before the hello, refused
  where anything of the stream is queued already), and has the opener start
  each record. Its receiver, `Inbound::recv_opened`, hands the read a chunk
  once every record the chunk completes has been opened or refused, the
  awaits taking nothing, so a read dropped mid-way leaves the chunk and its
  openings where they were; the read offers the plaintexts, feeds the chunk,
  and tells the queue the keys rustls installed and where it reads, with no
  await between. The opener is the Web Cryptography API: each key imported
  as a non-extractable AES-GCM key for decryption alone, the page's copy of
  its bytes zeroed once `importKey` has returned with its own, and a
  record's `decrypt` started as it is cut, or as soon as its key's import
  has settled.
- **What it says**: a `debug` line once a connection, at its first key,
  saying whether the browser decrypts or ring does, and one at its end
  counting the records each decrypted.

Held by: the framer and the decrypter's unit tests, RFC 8448's records
among them (section 3's server application data at its key, IV and
sequence numbers) and a TLS 1.2 record sealed by Python's `cryptography`;
`remo-tls/tests/browser_records.rs` against fixture servers that take each
AES-GCM suite alone (`testing::FixtureServer::choosing`), the browser stood
in for by ring's AES over the framer's nonce and additional data
(`web::stand_in`, feature `testing`), a KeyUpdate and a record changed on
the way included; `remo-wasm/tests/wasm_page_tls_io.rs` through the queue,
a read dropped while openings are pending among them; and
`remo-wasm/tests/webcrypto_browser.rs`, the Web Cryptography API in Firefox
against the same records of fixed bytes.

The replay server takes AES-256-GCM alone with `--suite`
(`session_replay`; `replay.py run|lag|cost|motion --server-suite`), as a
Windows server does, so that every recording at hand can be played through
the browser's AES-GCM, and `replay.py cost` is the benchmark.

## 8. Measured (2026-11-20)

**The benchmark**: `replay.py cost --server-suite aes-256-gcm`, the replay
server taking AES-256-GCM as Windows Server 2025 does, on its recording of
the `fullvideo` scene at 60 frames a second (first its tiles, then AVC420);
master's page, built from a tree with the benchmark alone, against the
browser's AES-GCM, alternated, headless Chrome on testhost; the page's main
thread sampled, and ring's AES and GHASH functions named from each bundle
built with its names kept:

| | master (ring) | the browser's AES-GCM |
|---|---|---|
| ring's AES-GCM over the run | 1,611 to 1,737 ms, four runs | 12 to 26 ms |
| the video's seconds, busy a second at the median | 133 to 175 ms, ring's AES 61 to 103 of it | 98 and 108 ms |
| the same recording under ChaCha20, for the floor | 92 ms, ChaCha20 11 of it | |
| with Chrome's CPU throttled four times, ring's AES-GCM over the run | 4,835 and 4,796 ms | 37 and 44 ms |
| Windows 10's scroll recording under TLS 1.2 (`aes-256-gcm-tls12`), ring's AES-GCM over the run | 1,463 ms | 12 ms |

**Live**: the page signed in from headless Chrome on testhost to Windows
Server 2025 at 60 frames a second playing the same scene at 1,920 x 1,080,
master's page against the browser's AES-GCM, alternated, two runs each, in
the seconds the video came as H.264 at 40 pictures or more:

| | master (ring) | the browser's AES-GCM |
|---|---|---|
| pictures a second | 59 to 64 | 63 and 64 |
| the main thread busy a second | 218 to 227 ms, ring's AES 119 to 127 of it | 155 and 157 ms |
| with Chrome's CPU throttled four times: pictures a second | 51 and 52 | 55 to 59 |
| and busy a second | 381 and 392 ms, ring's AES 199 to 215 of it | 280 and 288 ms |

Each session said at its end that the browser had decrypted 16,568 to
26,842 of the server's records and ring 1, the first under the session's
key, which arrived before the key was installed.

So ring's AES has left the main thread, and a Windows server's AES-GCM now
costs the page about what GNOME Remote Desktop's ChaCha20 does. The browser's path costs some
of the main thread in its own right: in the live runs about 35 ms a second
is `decrypt` itself, the call and its binding, about 29 µs a record. The
spike's 16 KiB records promised less, but Windows sends about 1,200 records
a second, mostly one a WebSocket message of about 1.5 KB (the proxy relayed
22,736 messages for 35 MB in one session), each its own decrypt, so a batch
a message would gain nothing. The rest is the decrypter's comparison and
copy, the futures' glue and the collector. Handing `decrypt` views of the
page's memory rather than copies, which it copies itself as it runs, took
15 to 20 ms a second off it: the live video's seconds were 168 to 181 ms
busy a second with copies, 155 to 157 with views.

In the tiles' seconds, where the main thread is saturated, ring's AES took
80 to 120 ms of each second; that time is the tiles' now. The 12 to 44 ms
of ring's AES-GCM left in a benchmark run are the page's own encryption of
what it sends, acknowledgements and input, which stays ring's, and the few
records that arrive before their key is installed, which ring decrypts: the
profile cannot tell the two apart, since sealing and opening run through
the same AES and GHASH.

What was checked besides: every Windows recording at hand replayed through
the browser's AES-GCM, its pictures equal to FreeRDP's at every hold (`make
suite_replay`'s `replay.py run --server-suite`, 13 of 13 under TLS 1.3 and 7
of 7 under TLS 1.2); `live.py input` through it on Server 2025 (TLS 1.3) and
Server 2016 (TLS 1.2), 0 faults.
