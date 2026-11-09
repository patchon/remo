//! X25519MLKEM768 (RFC 10024, NamedGroup 0x11EC): ML-KEM-768 from `ml-kem`,
//! X25519 from rustls's ring group. Shares and secret put the post-quantum
//! half first (RFC 10024 sections 4.1 to 4.3), as rustls's aws-lc-rs hybrid
//! does (`crypto/aws_lc_rs/pq/hybrid.rs`), which is what `tests/hybrid.rs`
//! and the tests below interoperate with, in both directions.
//!
//! It exists because ring has no post-quantum group and gnome-remote-desktop
//! prefers this one: offered a key share for another group only, grd asks
//! for this one with a HelloRetryRequest (step P of
//! `docs/design/2026-09-30-proxy-tls.md`), and the browser's provider puts
//! it first, with a share, so its handshake costs no second round trip
//! (`docs/design/2026-10-09-browser-tls.md`, "The hybrid group"). It is the
//! one piece of cryptographic code this tree owns, and what it owns is the
//! concatenations: ML-KEM is RustCrypto's `ml-kem` (FIPS 203) and X25519 is
//! rustls's own ring group, held as the classical half and handed to rustls
//! through `hybrid_component`, so ring's `agreement` API is never called
//! here.
//!
//! Every secret this module holds, the ML-KEM seed, its shared key and the
//! concatenated secret, is in a `Zeroizing` buffer, on every path, and the
//! decapsulation key, which zeroizes itself on drop (`ml-kem`'s `zeroize`
//! feature), is boxed as soon as `ml-kem` hands it back and stays in that one
//! allocation until it is dropped there. That is best effort, as zeroization
//! in Rust is: a move copies, and a moved-from value is not dropped, so every
//! copy a move leaves behind is a copy nothing wipes. Three are forced by
//! `ml-kem`'s API and left where they fall: `from_seed` takes the seed by
//! value, so the 64 bytes under the `Zeroizing` are copied into its argument;
//! it returns the key by value, so the key crosses the stack before it is
//! boxed; and `decapsulate_slice` returns the shared key by value, so it
//! crosses the stack before it reaches the `Zeroizing` that holds it.
//!
//! The X25519 half is the exception. Its private key is ring's
//! `EphemeralPrivateKey`, inside rustls's group, and ring computes its shared
//! secret in a stack buffer; ring wipes neither, and says so ("a pretty
//! liberal interpretation of the NIST's spec's 'Destroy' that doesn't meet
//! the NSA requirement to 'zeroize'", ring 0.17.14, `agreement.rs`). Only its
//! copy in the concatenated secret is ours, and that one is in a `Zeroizing`.

use ml_kem::{Decapsulate, DecapsulationKey, KeyExport, MlKem768, Seed};
use ring::rand::{SecureRandom, SystemRandom};
use rustls::crypto::{ActiveKeyExchange, CompletedKeyExchange, SharedSecret, SupportedKxGroup};
use rustls::ffdhe_groups::FfdheGroup;
use rustls::{Error, NamedGroup, PeerMisbehaved, ProtocolVersion};
use zeroize::Zeroizing;

/// The group, for the browser's provider.
pub(crate) static X25519MLKEM768: &dyn SupportedKxGroup = &Hybrid;

/// The ML-KEM-768 encapsulation key, the first part of the client's share
/// (RFC 10024 section 4.1).
const ENCAP_LEN: usize = 1184;
/// The ML-KEM-768 ciphertext, the first part of the server's share (section
/// 4.2).
const CIPHERTEXT_LEN: usize = 1088;
/// An X25519 public key, the second part of either share.
const X25519_LEN: usize = 32;

#[derive(Debug)]
struct Hybrid;

impl SupportedKxGroup for Hybrid {
    fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
        let classical = rustls::crypto::ring::kx_group::X25519.start()?;
        // The seed is ML-KEM's private key in its shortest form (FIPS 203
        // section 7.1), drawn from ring so the wasm build has one source of
        // randomness, crypto.getRandomValues through ring's
        // wasm32_unknown_unknown_js.
        let mut seed = Zeroizing::new(Seed::default());
        SystemRandom::new()
            .fill(seed.as_mut_slice())
            .map_err(|_| Error::FailedToGetRandomBytes)?;
        let dk = DecapsulationKey::<MlKem768>::from_seed(*seed);
        let mut share = Vec::with_capacity(ENCAP_LEN + X25519_LEN);
        share.extend_from_slice(dk.encapsulation_key().to_bytes().as_slice());
        share.extend_from_slice(classical.pub_key());
        Ok(Box::new(Active {
            classical,
            dk: Box::new(dk),
            share,
        }))
    }

    /// The server's side: encapsulate to the client's key (RFC 10024
    /// section 4.2). rustls calls it on the server side alone, and this
    /// crate's client never is one; it is here, under `testing`, so that a
    /// test's peer can be our own group and the bytes are proven against
    /// aws-lc-rs in both directions, without the code reaching a binary.
    ///
    /// The 32 bytes FIPS 203 Algorithm 20 draws come from ring, through
    /// `ml-kem`'s `encapsulate_deterministic`, rather than through a
    /// `rand_core` adapter over ring: one more thing to get right, for a
    /// test-only path. That entry is public but `doc(hidden)` without
    /// ml-kem's `hazmat` feature, and its doc says not to use it unless every
    /// byte handed to it is uniform randomness, since a reused or biased `m`
    /// is "catastrophic security failure"; read, and met: each call draws a
    /// fresh 32 bytes from ring's `SystemRandom`, which is what
    /// `encapsulate_with_rng` would draw, and nothing here keeps or reuses
    /// them.
    #[cfg(feature = "testing")]
    fn start_and_complete(&self, client_share: &[u8]) -> Result<CompletedKeyExchange, Error> {
        use ml_kem::{EncapsulationKey, Key, B32};
        let invalid = || Error::from(PeerMisbehaved::InvalidKeyShare);
        if client_share.len() != ENCAP_LEN + X25519_LEN {
            return Err(invalid());
        }
        let (encapsulation_key, x25519) = client_share.split_at(ENCAP_LEN);
        let encapsulation_key = Key::<EncapsulationKey<MlKem768>>::try_from(encapsulation_key)
            .map_err(|_| invalid())?;
        let encapsulation_key =
            EncapsulationKey::<MlKem768>::new(&encapsulation_key).map_err(|_| invalid())?;
        let mut randomness = Zeroizing::new(B32::default());
        SystemRandom::new()
            .fill(randomness.as_mut_slice())
            .map_err(|_| Error::FailedToGetRandomBytes)?;
        let (ciphertext, post_quantum) = encapsulation_key.encapsulate_deterministic(&randomness);
        let post_quantum = Zeroizing::new(post_quantum);
        let classical = rustls::crypto::ring::kx_group::X25519.start_and_complete(x25519)?;
        let mut pub_key = Vec::with_capacity(CIPHERTEXT_LEN + X25519_LEN);
        pub_key.extend_from_slice(ciphertext.as_slice());
        pub_key.extend_from_slice(&classical.pub_key);
        Ok(CompletedKeyExchange {
            group: NamedGroup::X25519MLKEM768,
            pub_key,
            secret: combined(post_quantum.as_slice(), classical.secret.secret_bytes()),
        })
    }

    /// A client never encapsulates: rustls calls this on the server side
    /// alone, and the browser is never one.
    ///
    /// No test runs this stub: the crate's own dev-dependency turns
    /// `testing` on for every `cargo test -p remo-tls`, which swaps in
    /// the server half above (PX-49). It is compiled by `make check_wasm`'s
    /// wasm32 build of the browser crate, which ships it, and it has no
    /// behaviour beyond the refusal.
    #[cfg(not(feature = "testing"))]
    fn start_and_complete(&self, _client_share: &[u8]) -> Result<CompletedKeyExchange, Error> {
        Err(Error::General(
            "X25519MLKEM768 is a client group here".to_string(),
        ))
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn name(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }

    /// RFC 10024 is for TLS 1.3 alone; TLS 1.2 takes the next group.
    fn usable_for_version(&self, version: ProtocolVersion) -> bool {
        version == ProtocolVersion::TLSv1_3
    }
}

/// A key exchange under way: both halves' private state and the share that
/// went into the ClientHello.
struct Active {
    classical: Box<dyn ActiveKeyExchange>,
    /// Boxed so that `complete`'s destructure of `*self` moves a pointer:
    /// inline, the key's few KiB would be copied out of the `Box<Active>`
    /// and that allocation freed with the copy left in it, unwiped, since a
    /// moved-from field is not dropped.
    dk: Box<DecapsulationKey<MlKem768>>,
    share: Vec<u8>,
}

impl ActiveKeyExchange for Active {
    fn complete(self: Box<Self>, peer_pub_key: &[u8]) -> Result<SharedSecret, Error> {
        if peer_pub_key.len() != CIPHERTEXT_LEN + X25519_LEN {
            return Err(PeerMisbehaved::InvalidKeyShare.into());
        }
        let Active { classical, dk, .. } = *self;
        let (ciphertext, x25519) = peer_pub_key.split_at(CIPHERTEXT_LEN);
        // The length was checked above, so this error cannot come. A
        // ciphertext of the right length but wrong bytes is no error here:
        // ML-KEM rejects it implicitly (FIPS 203 section 6.3), giving
        // another secret, and the handshake then fails at its Finished.
        let post_quantum = Zeroizing::new(
            dk.decapsulate_slice(ciphertext)
                .map_err(|_| Error::from(PeerMisbehaved::InvalidKeyShare))?,
        );
        let classical = classical.complete(x25519)?;
        Ok(combined(post_quantum.as_slice(), classical.secret_bytes()))
    }

    /// The X25519 half on its own, which rustls sends as a second key share
    /// for a server that does not take the hybrid.
    fn hybrid_component(&self) -> Option<(NamedGroup, &[u8])> {
        Some((self.classical.group(), self.classical.pub_key()))
    }

    fn complete_hybrid_component(
        self: Box<Self>,
        peer_pub_key: &[u8],
    ) -> Result<SharedSecret, Error> {
        self.classical.complete(peer_pub_key)
    }

    fn pub_key(&self) -> &[u8] {
        &self.share
    }

    fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
        None
    }

    fn group(&self) -> NamedGroup {
        NamedGroup::X25519MLKEM768
    }
}

/// The hybrid's shared secret: ML-KEM's then X25519's (RFC 10024 section
/// 4.3), concatenated in a buffer that is zeroized when it goes.
fn combined(post_quantum: &[u8], classical: &[u8]) -> SharedSecret {
    let mut secret = Zeroizing::new(Vec::with_capacity(post_quantum.len() + classical.len()));
    secret.extend_from_slice(post_quantum);
    secret.extend_from_slice(classical);
    SharedSecret::from(&secret[..])
}

#[cfg(test)]
mod tests {
    use super::{CIPHERTEXT_LEN, ENCAP_LEN, X25519MLKEM768, X25519_LEN};
    use rustls::{NamedGroup, ProtocolVersion};

    /// RFC 10024 section 4.1: the encapsulation key, then the X25519 share,
    /// 1,216 bytes; and the X25519 share is what rustls may send on its own.
    #[test]
    fn the_client_share_is_the_encapsulation_key_then_the_x25519_share() {
        let active = X25519MLKEM768.start().unwrap();
        assert_eq!(active.pub_key().len(), ENCAP_LEN + X25519_LEN);
        assert_eq!(active.pub_key().len(), 1216);
        let (group, classical) = active.hybrid_component().unwrap();
        assert_eq!(group, NamedGroup::X25519);
        assert_eq!(classical.len(), X25519_LEN);
        assert_eq!(&active.pub_key()[ENCAP_LEN..], classical);
        assert_eq!(active.group(), NamedGroup::X25519MLKEM768);
    }

    #[test]
    fn the_group_is_named_for_tls13_alone() {
        assert_eq!(X25519MLKEM768.name(), NamedGroup::X25519MLKEM768);
        assert!(X25519MLKEM768.usable_for_version(ProtocolVersion::TLSv1_3));
        assert!(!X25519MLKEM768.usable_for_version(ProtocolVersion::TLSv1_2));
        assert!(X25519MLKEM768.ffdhe_group().is_none());
    }

    /// Section 4.2 gives the server's share as 1,120 bytes; one more or
    /// less is a share of another shape, refused as rustls's own hybrid
    /// refuses it.
    #[test]
    fn a_server_share_of_the_wrong_length_is_refused() {
        for len in [
            0,
            CIPHERTEXT_LEN + X25519_LEN - 1,
            CIPHERTEXT_LEN + X25519_LEN + 1,
        ] {
            let active = X25519MLKEM768.start().unwrap();
            // `.err()` rather than `unwrap_err`: a secret has no `Debug`.
            let err = active.complete(&vec![0u8; len]).err().unwrap();
            assert_eq!(
                err,
                rustls::Error::PeerMisbehaved(rustls::PeerMisbehaved::InvalidKeyShare),
                "{len}"
            );
        }
    }

    /// The server side exists only with `testing`, and so do the tests that
    /// need a peer: our own group on both sides, and a client on the native
    /// provider (aws-lc-rs, through `crate::native::provider()`, the one
    /// place that names it) against our server side.
    #[cfg(feature = "testing")]
    mod with_a_peer {
        use super::super::{CIPHERTEXT_LEN, ENCAP_LEN, X25519MLKEM768, X25519_LEN};
        use crate::verify::{client_config, Check};
        use rustls::crypto::{
            ActiveKeyExchange, CompletedKeyExchange, CryptoProvider, SupportedKxGroup,
        };
        use rustls::ffdhe_groups::FfdheGroup;
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
        use rustls::{
            ClientConnection, Error, HandshakeKind, NamedGroup, ProtocolVersion, ServerConfig,
            ServerConnection,
        };
        use std::io::{Read, Write};
        use std::sync::Arc;

        /// Two sides of our own group agree: the KEM is wired to the right
        /// halves of the right shares, and the secret is section 4.3's 64
        /// bytes.
        #[test]
        fn both_sides_of_the_group_agree_on_the_secret() {
            let client = X25519MLKEM768.start().unwrap();
            let server = X25519MLKEM768.start_and_complete(client.pub_key()).unwrap();
            assert_eq!(server.group, NamedGroup::X25519MLKEM768);
            assert_eq!(server.pub_key.len(), CIPHERTEXT_LEN + X25519_LEN);
            assert_eq!(server.pub_key.len(), 1120);
            let secret = client.complete(&server.pub_key).unwrap();
            assert_eq!(secret.secret_bytes().len(), 64);
            assert_eq!(secret.secret_bytes(), server.secret.secret_bytes());
        }

        #[test]
        fn a_client_share_of_the_wrong_length_is_refused_by_the_server_side() {
            for len in [0, ENCAP_LEN + X25519_LEN - 1, ENCAP_LEN + X25519_LEN + 1] {
                let err = X25519MLKEM768
                    .start_and_complete(&vec![0u8; len])
                    .err()
                    .unwrap();
                assert_eq!(
                    err,
                    Error::PeerMisbehaved(rustls::PeerMisbehaved::InvalidKeyShare),
                    "{len}"
                );
            }
        }

        /// FIPS 203 section 6.3: a ciphertext of the right length that is
        /// not the one encapsulated is implicitly rejected, which is a
        /// different shared key and not an error. So at the group the two
        /// sides disagree, and nothing says so until the handshake's keys
        /// are used; the test after this one shows the handshake failing
        /// there.
        #[test]
        fn a_tampered_ciphertext_gives_another_secret_and_no_error() {
            let client = X25519MLKEM768.start().unwrap();
            let server = X25519MLKEM768.start_and_complete(client.pub_key()).unwrap();
            let mut tampered = server.pub_key.clone();
            tampered[0] ^= 1;
            let secret = client.complete(&tampered).unwrap();
            assert_ne!(secret.secret_bytes(), server.secret.secret_bytes());
        }

        /// Moves bytes between the two until neither has any to send, or
        /// until one of them refuses what it read.
        fn try_pump(
            client: &mut ClientConnection,
            server: &mut ServerConnection,
        ) -> Result<(), Error> {
            loop {
                let mut to_server = Vec::new();
                while client.wants_write() {
                    client.write_tls(&mut to_server).unwrap();
                }
                let mut rd = &to_server[..];
                while !rd.is_empty() {
                    server.read_tls(&mut rd).unwrap();
                    server.process_new_packets()?;
                }
                let mut to_client = Vec::new();
                while server.wants_write() {
                    server.write_tls(&mut to_client).unwrap();
                }
                let mut rd = &to_client[..];
                while !rd.is_empty() {
                    client.read_tls(&mut rd).unwrap();
                    client.process_new_packets()?;
                }
                if to_server.is_empty() && to_client.is_empty() {
                    return Ok(());
                }
            }
        }

        fn pump(client: &mut ClientConnection, server: &mut ServerConnection) {
            try_pump(client, server).unwrap();
        }

        /// A TLS 1.3 server on the native provider's suites and signatures,
        /// taking `group` alone, presenting `server_cert.der` with its key.
        fn server_taking(group: &'static dyn SupportedKxGroup) -> ServerConnection {
            let cert = CertificateDer::from(
                include_bytes!("../../tests/fixtures/server_cert.der").to_vec(),
            );
            let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(
                include_bytes!("../../tests/fixtures/server_key_pkcs8.der").to_vec(),
            ));
            let provider = CryptoProvider {
                kx_groups: vec![group],
                ..crate::native::provider()
            };
            let config = ServerConfig::builder_with_provider(Arc::new(provider))
                .with_protocol_versions(&[&rustls::version::TLS13])
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![cert], key)
                .unwrap();
            ServerConnection::new(Arc::new(config)).unwrap()
        }

        /// A client on `provider` that checks no certificate, for 127.0.0.1.
        fn client_on(provider: CryptoProvider) -> ClientConnection {
            let (config, _) = client_config(Check::Insecure, Arc::new(provider)).unwrap();
            ClientConnection::new(Arc::new(config), ServerName::try_from("127.0.0.1").unwrap())
                .unwrap()
        }

        /// The server's side against a client on the native provider, sans
        /// I/O: the proof that our bytes are what aws-lc's own hybrid
        /// expects in the direction `tests/hybrid.rs` cannot drive, since
        /// the group is crate-private (the public API names no rustls type).
        /// That provider offers X25519MLKEM768 first, with a key share
        /// (`tests/key_exchange.rs`), so a Full handshake here means our
        /// server side took that share.
        #[test]
        fn the_group_encapsulates_for_a_client_on_the_native_provider() {
            let mut server = server_taking(X25519MLKEM768);
            let mut client = client_on(crate::native::provider());

            pump(&mut client, &mut server);
            assert!(!client.is_handshaking() && !server.is_handshaking());
            assert_eq!(client.handshake_kind(), Some(HandshakeKind::Full));
            assert_eq!(
                server.negotiated_key_exchange_group().map(|g| g.name()),
                Some(NamedGroup::X25519MLKEM768)
            );
            assert_eq!(
                client.negotiated_key_exchange_group().map(|g| g.name()),
                Some(NamedGroup::X25519MLKEM768)
            );

            // Data both ways, under keys derived from the secret both
            // computed.
            client.writer().write_all(b"from the client").unwrap();
            pump(&mut client, &mut server);
            let mut got = Vec::new();
            server.reader().read_to_end(&mut got).unwrap_or_default();
            assert_eq!(got, b"from the client");
            server.writer().write_all(b"from the server").unwrap();
            pump(&mut client, &mut server);
            let mut got = Vec::new();
            client.reader().read_to_end(&mut got).unwrap_or_default();
            assert_eq!(got, b"from the server");
        }

        /// Our group's server side with one byte of the ML-KEM ciphertext
        /// flipped on its way out: a share of the right length that
        /// decapsulates to another secret.
        #[derive(Debug)]
        struct TamperedCiphertext;

        impl SupportedKxGroup for TamperedCiphertext {
            fn start(&self) -> Result<Box<dyn ActiveKeyExchange>, Error> {
                X25519MLKEM768.start()
            }

            fn start_and_complete(
                &self,
                client_share: &[u8],
            ) -> Result<CompletedKeyExchange, Error> {
                let mut done = X25519MLKEM768.start_and_complete(client_share)?;
                done.pub_key[0] ^= 1;
                Ok(done)
            }

            fn ffdhe_group(&self) -> Option<FfdheGroup<'static>> {
                None
            }

            fn name(&self) -> NamedGroup {
                NamedGroup::X25519MLKEM768
            }

            fn usable_for_version(&self, version: ProtocolVersion) -> bool {
                version == ProtocolVersion::TLSv1_3
            }
        }

        static TAMPERED: &dyn SupportedKxGroup = &TamperedCiphertext;

        /// Implicit rejection reaches the handshake: our client, on the
        /// browser's provider, decapsulates the tampered ciphertext to a
        /// secret the server does not have, derives other handshake keys
        /// from it, and the server's first encrypted record does not
        /// decrypt (RFC 8446 section 7.1 derives the keys from the shared
        /// secret, so nothing before that record can tell). The handshake
        /// fails rather than completing on a secret the peer never had.
        #[test]
        fn a_tampered_ciphertext_fails_the_handshake() {
            let mut server = server_taking(TAMPERED);
            let mut client = client_on(crate::web::provider());
            let err = try_pump(&mut client, &mut server).err().unwrap();
            assert_eq!(err, Error::DecryptError);
            assert!(client.is_handshaking(), "the client never completed");
        }
    }
}
