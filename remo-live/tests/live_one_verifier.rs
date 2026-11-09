//! Guard: the check of the RDP server's certificate is `remo-tls`'s, and
//! this crate keeps no copy of it.
//!
//! The verifiers live in `remo-tls` so that every client applies one check:
//! the browser and this crate's native transport
//! (`docs/design/2026-09-30-proxy-tls.md`, then
//! `docs/design/2026-10-09-browser-tls.md`). A second copy drifts: the
//! X.509 walker (SEC-11), the pointer AND/XOR converter and the GCC Connect
//! Response parser each did, and each time the tests pointed at the copy the
//! live path did not use. This scans `src/` the way
//! `mod one_walker` in `remo-proxy/src/tests.rs` does, and fails if it implements a certificate verifier, installs one, or
//! builds a rustls client configuration of its own: any of the three is a
//! check `remo-tls` does not see.
//!
//! It keys on code, not comments, so a comment may still name what moved.
//! A text scan cannot see through an alias, so the manifest is read as
//! well, as cargo reads it: `rustls` and `tokio-rustls` are dev-dependencies only, which keeps
//! them out of `src/` outside `#[cfg(test)]` under any name.

use std::fs;
use std::path::{Path, PathBuf};

#[path = "../../remo-tls/tests/support/manifests.rs"]
mod manifests;

use manifests::{manifest_text, mirrored, mutated, package, workspace, Kind, Package};

/// Every `.rs` file under `src/`, with its text.
fn crate_sources() -> Vec<(PathBuf, String)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut pending = vec![root];
    let mut out = Vec::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(&dir).expect("readable source dir") {
            let path = entry.expect("dir entry").path();
            if path.is_dir() {
                pending.push(path);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let text = fs::read_to_string(&path).expect("readable source file");
                out.push((path, text));
            }
        }
    }
    assert!(!out.is_empty(), "no sources found to scan");
    out
}

/// What a second check would have to write: rustls's verifier trait
/// implemented for a type (under any path to it), the call that installs a
/// verifier, and a client configuration built here rather than by
/// `remo-tls`.
const FORBIDDEN: &[&str] = &[
    "ServerCertVerifier for",
    "with_custom_certificate_verifier",
    "ClientConfig::builder",
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// `text` without its comment lines, so that a comment naming an item is
/// not taken for the item.
fn code(text: &str) -> String {
    text.lines()
        .filter(|line| !line.trim_start().starts_with("//"))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The forbidden words `text` has in code, each starting a word, so that
/// `danger::ServerCertVerifier for` is found and a type named
/// `MyServerCertVerifier` is not.
fn second_checks(text: &str) -> Vec<&'static str> {
    let code = code(text);
    FORBIDDEN
        .iter()
        .filter(|words| {
            code.match_indices(*words)
                .any(|(at, _)| !code[..at].chars().next_back().is_some_and(is_word))
        })
        .copied()
        .collect()
}

#[test]
fn the_server_certificate_check_is_not_defined_here() {
    let mut found = Vec::new();
    for (path, text) in crate_sources() {
        for words in second_checks(&text) {
            found.push(format!("{} has `{words}`", path.display()));
        }
    }
    assert!(
        found.is_empty(),
        "the server certificate check lives in remo-tls: {}",
        found.join(", ")
    );
}

/// The body of `start_tls` in `source`, outside its test module, as code
/// with comment lines and whitespace taken out, or `None` when there is none.
fn start_tls_body(source: &str) -> Option<String> {
    let live = source.split("#[cfg(test)]\nmod tests").next()?;
    let code: String = code(live).chars().filter(|c| !c.is_whitespace()).collect();
    let start = code.find("asyncfnstart_tls(")?;
    let open = start + code[start..].find('{')?;
    let mut depth = 0usize;
    for (i, c) in code[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(code[open..=open + i].to_string());
                }
            }
            _ => {}
        }
    }
    None
}

/// What `start_tls` must call: the transport's `ServerTls`, whose `connect`
/// is `remo-tls`'s handshake and check.
const DIALS: &str = "self.server_tls.connect(";

/// The other half of the guard: with no check here, the transport has to be
/// dialling through `remo-tls`, or it would dial through nothing. A
/// `use` of the crate is not that (SD-40): `start_tls`, outside the tests,
/// calls the transport's `ServerTls::connect`, and the field is one.
#[test]
fn the_native_transport_dials_through_remo_tls() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/transport.rs");
    let source = fs::read_to_string(&path).expect("readable transport.rs");
    let body = start_tls_body(&source).expect("transport.rs has a start_tls");
    assert!(body.contains(DIALS), "start_tls does not call {DIALS}..)");
    let code: String = source.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(
        code.contains("server_tls:ServerTls,"),
        "the transport's server_tls is not a ServerTls"
    );
}

/// The reader finds the call in the body, and only there: a `use`, a call
/// in a test module or a comment does not count.
#[test]
fn start_tls_body_reads_the_live_body_alone() {
    let live = "use remo_tls::ServerTls;\n\
        async fn start_tls(&mut self) -> R {\n\
            if x { y(); }\n\
            let s = self\n.server_tls\n.connect(&self.host, plain)\n.await;\n\
        }\n";
    assert!(start_tls_body(live).unwrap().contains(DIALS));
    let gone = "use remo_tls::ServerTls;\n\
        async fn start_tls(&mut self) -> R {\n\
            // self.server_tls.connect(&self.host, plain)\n\
            let s = handshake(plain).await;\n\
        }\n\
        #[cfg(test)]\nmod tests {\n\
            async fn start_tls(&mut self) { self.server_tls.connect(h, p); }\n\
        }\n";
    assert!(!start_tls_body(gone).unwrap().contains(DIALS));
}

/// The TLS crates a second check would be written with.
const TLS_CRATES: &[&str] = &["rustls", "tokio-rustls"];

/// Where this crate gives one of [`TLS_CRATES`] to a build other than the
/// tests': an entry in any table but a dev-dependency one, build and target
/// tables included, under any name. Read by cargo (`manifests`), since the
/// line reader this replaced missed a header with a trailing comment,
/// dotted keys and spaced headers (BT-D3).
fn tls_crates_outside_the_tests(members: &[Package]) -> Vec<String> {
    package(members, "remo-live")
        .dependencies
        .iter()
        .filter(|d| d.kind != Kind::Dev && TLS_CRATES.contains(&d.package.as_str()))
        .map(|d| d.at())
        .collect()
}

/// With `rustls` and `tokio-rustls` for the tests alone, `src/` outside
/// `#[cfg(test)]` cannot name them under any alias, which the text scan
/// above could not rule out (`use rustls::ClientConfig as C`).
#[test]
fn the_tls_crates_are_the_tests_alone() {
    assert_eq!(
        tls_crates_outside_the_tests(&workspace()),
        Vec::<String>::new(),
        "rustls and tokio-rustls belong to remo-tls; here they are for the \
         tests' fixture servers only"
    );
}

/// The reading is shown to find each way a dependency is given, the forms
/// a line reader missed included, and to leave the tests' own alone: the
/// real manifest has both crates in `[dev-dependencies]`.
#[test]
fn the_manifest_reading_finds_each_way_of_naming_a_dependency() {
    let real = manifest_text("remo-live");
    let each = |text: String| tls_crates_outside_the_tests(&mirrored(&[("remo-live", &text)]));
    assert_eq!(
        each(mutated(
            &real,
            "[dependencies]\n",
            "[dependencies]\nrustls = { version = \"0.23\", default-features = false }\n"
        )),
        ["rustls in [dependencies]"]
    );
    assert_eq!(
        each(format!(
            "{real}\n[target.'cfg(unix)'.dependencies] # unix only\ntls.package = 'rustls'\ntls.version = '0.23'\n"
        )),
        ["tls (rustls) in [target.cfg(unix).dependencies]"]
    );
    assert_eq!(
        each(format!(
            "{real}\n[ build-dependencies . tokio-rustls ]\nversion = \"0.26\"\n"
        )),
        ["tokio-rustls in [build-dependencies]"]
    );
    assert_eq!(each(real), Vec::<String>::new());
}

/// A guard that passes on a copy it cannot see is worse than none, so the
/// scan is shown to name each thing it refuses, and to leave comments and
/// look-alike names alone.
#[test]
fn the_scan_names_a_second_check_and_nothing_else() {
    let copy = r#"
        #[derive(Debug)]
        struct AnyCert;
        impl rustls::client::danger::ServerCertVerifier for AnyCert {}
        fn config() -> rustls::ClientConfig {
            rustls::ClientConfig::builder()
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AnyCert))
                .with_no_client_auth()
        }
    "#;
    assert_eq!(second_checks(copy), FORBIDDEN.to_vec());

    let innocent = r#"
        // The ServerCertVerifier for --server-pin moved to remo-tls, and
        // so did with_custom_certificate_verifier and ClientConfig::builder.
        trait MyServerCertVerifier {}
        impl MyServerCertVerifier for Thing {}
        let config = ServerTls::default();
    "#;
    assert_eq!(second_checks(innocent), Vec::<&str>::new());
}
