//! SEC-18: every buffer that holds the password or a session key wipes itself
//! when it is dropped, and none of them can be printed into a log line.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use remo_core::client::Credentials;
use remo_core::protocol::nla::ntlm::{Ntlm, NtlmSecurity, Rc4Cipher};
use remo_core::ServerRedirection;
use zeroize::{Zeroize, ZeroizeOnDrop};

fn assert_zeroize_on_drop<T: ZeroizeOnDrop>() {}

/// `static_assertions::assert_not_impl_any!(T: Debug)` without the extra
/// dev-dependency: the two blanket impls below only stay unambiguous while
/// `T` does not implement `Debug`, so naming `assert` for a type stops
/// compiling the day someone derives `Debug` on a struct that holds a
/// password or a key.
trait NotDebug<A> {
    fn assert() {}
}
impl<T: ?Sized> NotDebug<[(); 0]> for T {}
impl<T: ?Sized + core::fmt::Debug> NotDebug<[(); 1]> for T {}

#[test]
fn credentials_do_not_implement_debug_and_zeroize_on_drop() {
    <Credentials as NotDebug<_>>::assert();
    assert_zeroize_on_drop::<Credentials>();

    let mut credentials = Credentials {
        domain: "CORP".to_string(),
        user: "alice".to_string(),
        password: "hunter2".to_string(),
    };
    credentials.zeroize();
    assert_eq!(credentials.domain, "");
    assert_eq!(credentials.user, "");
    assert_eq!(credentials.password, "");
}

#[test]
fn ntlm_keys_do_not_implement_debug_and_zeroize_on_drop() {
    <Ntlm as NotDebug<_>>::assert();
    <NtlmSecurity as NotDebug<_>>::assert();
    <Rc4Cipher as NotDebug<_>>::assert();
    assert_zeroize_on_drop::<Ntlm>();
    assert_zeroize_on_drop::<NtlmSecurity>();
    assert_zeroize_on_drop::<Rc4Cipher>();
}

/// SEC-022 (docs/audit/2026-10-30-full-review/): the redirection carries
/// grd's one-time credential, the generated user name and its password in
/// text and in the bytes RDSTLS hands back, and the routing token a rejoin
/// routes by. `RdstlsCredentials` wiped its copy; the box they were copied
/// from freed them readable.
#[test]
fn a_server_redirection_zeroizes_on_drop() {
    assert_zeroize_on_drop::<ServerRedirection>();
    let mut r = ServerRedirection::default();
    r.username = Some("grd-123".to_string());
    r.password = Some("one-time".to_string());
    r.password_blob = Some(b"o\0n\0e\0".to_vec());
    r.load_balance_info = Some(b"Cookie: msts=1\r\n".to_vec());
    r.redirection_guid = Some(vec![9; 16]);
    r.zeroize();
    assert!(r.username.is_none() && r.password.is_none() && r.password_blob.is_none());
    assert!(r.load_balance_info.is_none() && r.redirection_guid.is_none());
}
