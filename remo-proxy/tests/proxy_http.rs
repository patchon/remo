//! The router as the binary serves it: embedded assets, the `--static`
//! fallback, the access-log layer and the websocket route's pre-upgrade
//! checks.
// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

mod common;

// The build script as a module, for its list of the files the binary
// embeds (ASSETS): each is served, and a route the list lacks is a file
// the page loads without. `#[path]` as in `build_script.rs`.
#[allow(dead_code)]
#[path = "../build.rs"]
mod build_script;

use common::*;
use remo_proxy::{
    build_router, ConcurrencyLimit, Origin, OriginPolicy, SessionLimits, TargetPolicy,
};
use std::net::SocketAddr;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[tokio::test]
async fn index_is_served_as_html_with_no_cache() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/").await;
    assert_eq!(resp.status, 200);
    assert_eq!(
        resp.header("content-type"),
        Some("text/html; charset=utf-8")
    );
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn every_embedded_file_is_served_no_store_and_forbids_sniffing_and_framing() {
    // PX-2 (inventory 2026-10-17): --tls-cert is a mode with no gateway in
    // front, so the proxy's own responses are the only ones the browser
    // sees. Framed by another origin, the page would take clicks and keys
    // meant for that origin into the remote desktop; the Origin check does
    // not help, since the framed page's websocket is same-origin.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    for asset in build_script::ASSETS {
        let path = if asset == "index.html" {
            "/".to_string()
        } else {
            format!("/{asset}")
        };
        let path = path.as_str();
        let resp = http_get(addr, path).await;
        assert_eq!(resp.status, 200, "{path}");
        // CLAUDE.md: every file the proxy embeds is served no-store.
        assert_eq!(resp.header("cache-control"), Some("no-store"), "{path}");
        assert_eq!(
            resp.header("x-content-type-options"),
            Some("nosniff"),
            "{path}"
        );
        // The page carries its own policy (D-2), every other file the
        // framing clause alone.
        let policy = if path == "/" {
            build_script::page_policy(&resp.body)
        } else {
            "frame-ancestors 'none'".to_string()
        };
        assert_eq!(
            resp.header("content-security-policy"),
            Some(policy.as_str()),
            "{path}"
        );
    }
}

/// D-2 (WEB-001): the page goes out with the policy build.rs made from it,
/// which the body of the same response reproduces, so a header that drifted
/// from the page it describes fails here; and the policy names no
/// `'unsafe-inline'` or `'unsafe-eval'`, which is the point of hashing. Its
/// `form-action 'none'` (RD-17 of docs/audit/2026-11-06-release-review/)
/// refuses the navigation of a form submitted before the page's script
/// takes it, in a browser that reads `method="dialog"` as GET and would put
/// the password in the address.
#[tokio::test]
async fn the_page_is_served_with_the_policy_made_from_it() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/").await;
    assert_eq!(resp.status, 200);
    let policy = resp
        .header("content-security-policy")
        .expect("the page has a policy");
    assert_eq!(policy, build_script::page_policy(&resp.body));
    assert!(policy.starts_with("default-src 'self'; script-src 'self' 'wasm-unsafe-eval'"));
    assert!(policy.ends_with("; form-action 'none'; frame-ancestors 'none'"));
    assert!(!policy.contains("unsafe-inline") && !policy.contains("'unsafe-eval'"));
}

#[tokio::test]
async fn every_script_is_served_as_javascript_with_no_store() {
    // sw.js among them: the service worker a streamed Save goes through
    // (docs/design/2026-10-24-large-files-stream-to-disk.md, 2), which a
    // browser registers only from a JavaScript MIME type (Service Workers,
    // "Update", step 9.7) and, served beside the page, may take the page's
    // directory as its scope with no Service-Worker-Allowed header.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    for path in [
        "/input.mjs",
        "/store.mjs",
        "/sw.js",
        "/video-worker.mjs",
        "/devices.mjs",
        "/mic-worklet.mjs",
        "/pkg/rdp_wasm.js",
    ] {
        let resp = http_get(addr, path).await;
        assert_eq!(resp.status, 200, "{path}");
        assert_eq!(
            resp.header("content-type"),
            Some("text/javascript; charset=utf-8"),
            "{path}"
        );
        assert_eq!(resp.header("cache-control"), Some("no-store"), "{path}");
    }
}

#[tokio::test]
async fn the_version_is_served_as_json_with_no_store() {
    // What the page is (CLAUDE.md, Browser page): the commit the Makefile
    // wrote at build time, read by the page at load, never a cached one.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/version.json").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("application/json"));
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn the_pages_icon_is_served_as_an_icon_with_no_store() {
    // The page's own icon (the maintainer's, 2026-11-02), at the path a
    // browser asks for unbidden; image/vnd.microsoft.icon is the type IANA
    // registers for the ICO format.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/favicon.ico").await;
    assert_eq!(resp.status, 200);
    assert_eq!(
        resp.header("content-type"),
        Some("image/vnd.microsoft.icon")
    );
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn the_robot_on_the_login_card_is_served_as_webp_with_no_store() {
    // remo peeking over the login card
    // (docs/design/2026-11-11-robot-on-the-card.md), served as every
    // embedded file is; image/webp is the type IANA registers for WebP
    // (RFC 9649).
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/robot-at-laptop.webp").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("image/webp"));
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn the_flying_robot_of_the_loading_view_is_served_as_webp_with_no_store() {
    // remo flying while the page connects
    // (docs/design/2026-11-11-remo-flying-while-connecting.md).
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/robot-flying.webp").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("image/webp"));
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn the_reconnecting_robot_of_the_loading_view_is_served_as_webp_with_no_store() {
    // remo standing by while a reconnect is under way
    // (docs/design/2026-11-11-remo-flying-while-connecting.md).
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/robot-reconnecting.webp").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("image/webp"));
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn the_robot_of_an_empty_saved_list_is_served_as_webp_with_no_store() {
    // remo holding an empty folder, Saved with nothing saved
    // (docs/design/2026-11-12-remo-saved-error-head.md).
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/robot-saved.webp").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("image/webp"));
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn the_robot_of_a_page_that_cannot_start_is_served_as_webp_with_no_store() {
    // remo by a warning sign, in the box of a page that cannot start
    // (docs/design/2026-11-12-remo-saved-error-head.md).
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/robot-error.webp").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("image/webp"));
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn the_robot_peeking_over_the_windows_corner_is_served_as_webp_with_no_store() {
    // remo peeking over the one window's corner
    // (docs/design/2026-11-12-remo-saved-error-head.md).
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/robot-peeking.webp").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("image/webp"));
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

#[tokio::test]
async fn the_third_party_notices_are_served_as_text_with_no_store() {
    // RD-1 of docs/audit/2026-11-06-release-review/: the notices of every
    // crate the proxy and the bundle compile in, which their licences ask
    // to go with the binary, served beside the page as every embedded file
    // is (tools/third_party_notices.py writes them; make check holds them
    // to Cargo.lock).
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/third-party-notices.txt").await;
    assert_eq!(resp.status, 200);
    assert_eq!(
        resp.header("content-type"),
        Some("text/plain; charset=utf-8")
    );
    assert_eq!(resp.header("cache-control"), Some("no-store"));
    assert_eq!(resp.header("x-content-type-options"), Some("nosniff"));
    assert_eq!(
        resp.header("content-security-policy"),
        Some("frame-ancestors 'none'")
    );
    assert!(
        build_script::ASSETS.contains(&"third-party-notices.txt"),
        "the notices are one of the files the build embeds"
    );
}

#[tokio::test]
async fn the_proxy_tells_the_page_whether_it_takes_debug_lines() {
    // The page shows the buttons that send its debug lines only where this
    // proxy logs them (CLAUDE.md, the proxy section, decided 2026-11-02):
    // /proxy.json says so, whatever the flags, and with --static too.
    let dir = tempfile::tempdir().unwrap();
    for (static_dir, debug, body) in [
        (None, false, "{\"debugLines\":false}"),
        (None, true, "{\"debugLines\":true}"),
        (
            Some(dir.path().display().to_string()),
            true,
            "{\"debugLines\":true}",
        ),
    ] {
        let limits = SessionLimits {
            log_browser_debug: debug,
            ..SessionLimits::default()
        };
        let addr = serve(build_router(
            static_dir,
            TargetPolicy::default(),
            OriginPolicy::default(),
            limits,
        ))
        .await;
        let resp = http_get(addr, "/proxy.json").await;
        assert_eq!(resp.status, 200);
        assert_eq!(resp.header("content-type"), Some("application/json"));
        assert_eq!(resp.header("cache-control"), Some("no-store"));
        assert_eq!(resp.header("x-content-type-options"), Some("nosniff"));
        assert_eq!(
            resp.header("content-security-policy"),
            Some("frame-ancestors 'none'")
        );
        assert_eq!(String::from_utf8_lossy(&resp.body), body);
    }
}

#[tokio::test]
async fn the_wasm_module_is_served_with_the_wasm_media_type() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/pkg/rdp_wasm_bg.wasm").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.header("content-type"), Some("application/wasm"));
    assert_eq!(resp.header("cache-control"), Some("no-store"));
}

/// The path `asset`, one of `build_script::ASSETS`, is served at.
fn asset_path(asset: &str) -> String {
    if asset == "index.html" {
        "/".to_string()
    } else {
        format!("/{asset}")
    }
}

/// A GET of `path` whose Accept-Encoding field value is `accept_encoding`.
async fn http_get_encoded(addr: SocketAddr, path: &str, accept_encoding: &str) -> HttpResponse {
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    http_get_over_with(&mut stream, path, &[("Accept-Encoding", accept_encoding)]).await
}

/// What a compressed copy keeps of the file's own response: every header
/// but the length, which is the copy's, and Content-Encoding, which names
/// it.
fn assert_headers_kept(plain: &HttpResponse, coded: &HttpResponse, path: &str) {
    for name in [
        "content-type",
        "cache-control",
        "x-content-type-options",
        "content-security-policy",
        "vary",
    ] {
        assert_eq!(coded.header(name), plain.header(name), "{path}: {name}");
    }
    assert_eq!(
        coded.header("content-length"),
        Some(coded.body.len().to_string().as_str()),
        "{path}"
    );
}

#[tokio::test]
async fn every_embedded_file_goes_as_it_is_to_a_request_without_accept_encoding() {
    // RFC 9110 12.5.3: a request without Accept-Encoding allows any coding
    // but does not say the client can decode one, so it gets the file. Vary
    // on every embedded response, this one included (RFC 9110 12.5.5): what
    // comes back depends on the field whether or not it was sent.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    for asset in build_script::ASSETS {
        let path = asset_path(asset);
        let resp = http_get(addr, &path).await;
        assert_eq!(resp.status, 200, "{path}");
        assert_eq!(resp.header("content-encoding"), None, "{path}");
        assert_eq!(resp.header("vary"), Some("accept-encoding"), "{path}");
    }
}

#[tokio::test]
async fn a_browsers_accept_encoding_gets_every_embedded_file_as_brotli() {
    // The field value Chrome 157 sends (its net log, 2026-10-30). Brotli is
    // the smaller of the two copies build.rs stores, so it goes whenever it
    // is taken.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    for asset in build_script::ASSETS {
        let path = asset_path(asset);
        let plain = http_get(addr, &path).await;
        let resp = http_get_encoded(addr, &path, "gzip, deflate, br, zstd").await;
        assert_eq!(resp.status, 200, "{path}");
        assert_eq!(resp.header("content-encoding"), Some("br"), "{path}");
        assert_headers_kept(&plain, &resp, &path);
        assert_eq!(brotli_decoded(&resp.body), plain.body, "{path}");
    }
}

#[tokio::test]
async fn a_client_that_takes_only_gzip_gets_every_embedded_file_as_gzip() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    for asset in build_script::ASSETS {
        let path = asset_path(asset);
        let plain = http_get(addr, &path).await;
        let resp = http_get_encoded(addr, &path, "gzip").await;
        assert_eq!(resp.status, 200, "{path}");
        assert_eq!(resp.header("content-encoding"), Some("gzip"), "{path}");
        assert_headers_kept(&plain, &resp, &path);
        assert_eq!(gzip_decoded(&resp.body), plain.body, "{path}");
    }
}

#[tokio::test]
async fn brotli_refused_with_a_zero_weight_gets_gzip() {
    // RFC 9110 12.4.2: a weight of 0 means "not acceptable", however early
    // the coding is named.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    for asset in build_script::ASSETS {
        let path = asset_path(asset);
        let plain = http_get(addr, &path).await;
        let resp = http_get_encoded(addr, &path, "br;q=0, gzip").await;
        assert_eq!(resp.status, 200, "{path}");
        assert_eq!(resp.header("content-encoding"), Some("gzip"), "{path}");
        assert_eq!(gzip_decoded(&resp.body), plain.body, "{path}");
    }
}

#[tokio::test]
async fn a_client_that_takes_only_identity_gets_every_embedded_file_as_it_is() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    for asset in build_script::ASSETS {
        let path = asset_path(asset);
        let plain = http_get(addr, &path).await;
        let resp = http_get_encoded(addr, &path, "identity").await;
        assert_eq!(resp.status, 200, "{path}");
        assert_eq!(resp.header("content-encoding"), None, "{path}");
        assert_eq!(resp.header("vary"), Some("accept-encoding"), "{path}");
        assert_eq!(resp.body, plain.body, "{path}");
    }
}

#[tokio::test]
async fn unknown_paths_are_404_without_a_static_dir() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    assert_eq!(http_get(addr, "/nope").await.status, 404);
    assert_eq!(http_get(addr, "/pkg/other.wasm").await.status, 404);
    assert_eq!(http_get(addr, "/index.html").await.status, 404);
}

#[tokio::test]
async fn embedded_routes_only_answer_get() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(
        &mut stream,
        b"POST / HTTP/1.1\r\nHost: test\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
    )
    .await
    .unwrap();
    let mut raw = Vec::new();
    tokio::io::AsyncReadExt::read_to_end(&mut stream, &mut raw)
        .await
        .unwrap();
    assert_eq!(parse_http(&raw).status, 405);
}

/// R3-04 (docs/audit/2026-11-06-release-review/): the access line wrote a
/// request's method and path whole, on every route, a 404 and a 405
/// included, so a request no check had passed wrote a line as long as its
/// head, which may be 64 KiB. Each goes into the line as every text a
/// client chose does: quoted as `Debug` writes it, at most 300 bytes of
/// it, with its whole length after the cut. The query stays out.
#[tokio::test]
async fn a_long_method_or_path_is_quoted_cut_in_the_access_line() {
    captured_log::watch_this_thread();
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let path = format!("/{}", "p".repeat(60_000));
    let resp = http_get(addr, &format!("{path}?query=kept-out")).await;
    assert_eq!(resp.status, 404);
    let method = "M".repeat(30_000);
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    let head = format!("{method} / HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n");
    stream.write_all(head.as_bytes()).await.unwrap();
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).await.unwrap();
    assert_eq!(parse_http(&raw).status, 405);

    let lines: Vec<String> = captured_log::lines_of_this_thread()
        .into_iter()
        .filter(|line| line.starts_with("INFO remo_proxy: http "))
        .collect();
    let heads: Vec<String> = lines
        .iter()
        .map(|line| line.chars().take(120).collect())
        .collect();
    assert_eq!(lines.len(), 2, "{heads:?}");
    for line in &lines {
        assert!(line.len() < 1024, "a line of {} bytes", line.len());
        assert!(!line.contains("kept-out"), "{line}");
    }
    let cut = |text: &str| format!("{:?} (the first 300 of {} bytes)", &text[..300], text.len());
    let path_line = format!("INFO remo_proxy: http \"GET\" {} -> 404 for ", cut(&path));
    assert!(lines[0].starts_with(&path_line), "{}", lines[0]);
    let method_line = format!("INFO remo_proxy: http {} \"/\" -> 405 for ", cut(&method));
    assert!(lines[1].starts_with(&method_line), "{}", lines[1]);
}

#[tokio::test]
async fn static_dir_serves_any_file_in_the_directory() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("extra.txt"), b"hello from disk").unwrap();
    let addr = serve(build_router(
        Some(dir.path().display().to_string()),
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/extra.txt").await;
    assert_eq!(resp.status, 200);
    assert_eq!(resp.body, b"hello from disk");
    assert_eq!(http_get(addr, "/missing.txt").await.status, 404);
}

#[tokio::test]
async fn static_dir_overrides_embedded_index() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), b"override").unwrap();
    std::fs::write(dir.path().join("input.mjs"), b"override").unwrap();
    let addr = serve(build_router(
        Some(dir.path().display().to_string()),
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    assert_eq!(http_get(addr, "/").await.body, b"override");
    assert_eq!(http_get(addr, "/index.html").await.body, b"override");
    assert_eq!(http_get(addr, "/input.mjs").await.body, b"override");
}

#[tokio::test]
async fn static_dir_disables_the_embedded_assets_it_does_not_replace() {
    // The flag disables the embedded copies rather than backing them up,
    // so a file the directory lacks is a 404 (PRX-16).
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("index.html"), b"override").unwrap();
    let addr = serve(build_router(
        Some(dir.path().display().to_string()),
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    assert_eq!(http_get(addr, "/input.mjs").await.status, 404);
    assert_eq!(http_get(addr, "/pkg/rdp_wasm.js").await.status, 404);
    assert_eq!(http_get(addr, "/pkg/rdp_wasm_bg.wasm").await.status, 404);
}

#[tokio::test]
async fn the_websocket_route_survives_a_static_dir() {
    // --static replaces the page, never the relay.
    let dir = tempfile::tempdir().unwrap();
    let addr = serve(build_router(
        Some(dir.path().display().to_string()),
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    assert_eq!(http_get(addr, "/ws?target=x").await.status, 400);
}

#[tokio::test]
async fn ws_route_without_upgrade_headers_is_a_client_error() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let resp = http_get(addr, "/ws?target=x").await;
    assert_eq!(resp.status, 400);
}

#[tokio::test]
async fn ws_handler_rejects_foreign_origin() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    assert_eq!(
        raw_upgrade_status(
            addr,
            "/ws?target=x",
            &[("Origin", "https://attacker.example")]
        )
        .await,
        403
    );
}

#[tokio::test]
async fn ws_handler_rejects_missing_origin() {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    assert_eq!(raw_upgrade_status(addr, "/ws?target=x", &[]).await, 403);
}

#[tokio::test]
async fn ws_handler_accepts_configured_origin() {
    // With no --allowed-origin the page's own Host is the allowed origin.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    assert_eq!(
        raw_upgrade_status(addr, "/ws?target=x", &[("Origin", "http://test")]).await,
        101
    );
}

#[tokio::test]
async fn allowed_origin_replaces_the_host_rule() {
    // --allowed-origin names the page's origin when it is served from
    // somewhere else than the name the browser reaches the relay by; the
    // relay's own Host is then no longer implied.
    let origins = OriginPolicy::new(vec![Origin::parse("https://console.example").unwrap()]);
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        origins,
        SessionLimits::default(),
    ))
    .await;
    assert_eq!(
        raw_upgrade_status(
            addr,
            "/ws?target=x",
            &[("Origin", "https://console.example")]
        )
        .await,
        101
    );
    assert_eq!(
        raw_upgrade_status(addr, "/ws?target=x", &[("Origin", "http://test")]).await,
        403
    );
}

#[tokio::test]
async fn ws_upgrade_without_a_target_is_still_accepted() {
    // The missing target is reported after the upgrade (see proxy_relay.rs),
    // not with an HTTP status.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    assert_eq!(
        raw_upgrade_status(addr, "/ws", &[("Origin", "http://test")]).await,
        101
    );
}

/// A connection to a listener that serves the default router, with `probe`
/// written to it and the clock paused, so the listener's 30 s deadline is
/// reached without waiting for it. The clock is paused only once the
/// connection is up and the probe written, and the test's patience is
/// `assert_closed_within`'s real time, so the one timer the paused clock can
/// reach is the listener's (MAC-06), and the clock's reading once the
/// connection has closed is how long that deadline was.
async fn paused_listener_connection(probe: &[u8]) -> (tokio::net::TcpStream, PausedClock) {
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream.write_all(probe).await.unwrap();
    (stream, PausedClock::pause())
}

#[tokio::test]
async fn http_listener_drops_client_that_sends_no_request() {
    let (mut stream, clock) = paused_listener_connection(b"GET / HTTP/1.1\r\n").await;
    assert_closed_within(
        &mut stream,
        &clock,
        REQUEST_HEAD_DEADLINE,
        "half a request line",
    )
    .await;
}

#[tokio::test]
async fn http_listener_drops_client_that_says_nothing_at_all() {
    // PRX-10: the deadline has to cover the first byte, or a client that
    // opens TCP and never writes keeps the connection and its slot of the
    // ceiling.
    let (mut stream, clock) = paused_listener_connection(b"").await;
    assert_closed_within(
        &mut stream,
        &clock,
        REQUEST_HEAD_DEADLINE,
        "silent connection",
    )
    .await;
}

#[tokio::test]
async fn http_listener_drops_client_that_sends_an_h2_preface_prefix() {
    // PRX-10: three bytes that could still become the HTTP/2 preface are
    // the cheapest way to hold a connection, since a deadline that ends at
    // the first byte read is already gone by the time the sniff blocks
    // again.
    let (mut stream, clock) = paused_listener_connection(&H2_PREFACE[..3]).await;
    assert_closed_within(
        &mut stream,
        &clock,
        REQUEST_HEAD_DEADLINE,
        "h2 preface prefix",
    )
    .await;
}

#[tokio::test]
async fn http_listener_drops_client_that_sends_the_whole_h2_preface() {
    // PRX-10: the preface is reachable by prior knowledge with no ALPN
    // (curl --http2-prior-knowledge). The listener speaks HTTP/1.1 only, so
    // this is a request head like any other and stands under the same
    // deadline; what it must not do is hold the connection.
    let (mut stream, clock) = paused_listener_connection(H2_PREFACE).await;
    assert_closed_within(&mut stream, &clock, REQUEST_HEAD_DEADLINE, "h2 preface").await;
}

/// The status a listener answers `head` with, and whether the connection
/// then ended. The head is written by a task of its own while the answer
/// is read, since a refusal may come, and the connection close, before the
/// whole head is written.
async fn answer_to_head(addr: SocketAddr, head: Vec<u8>) -> (u16, bool) {
    let (mut rx, mut tx) = tokio::net::TcpStream::connect(addr)
        .await
        .unwrap()
        .into_split();
    let writer = tokio::spawn(async move {
        let _ = tx.write_all(&head).await;
        tx
    });
    let mut raw = Vec::new();
    let mut buf = vec![0u8; 64 * 1024];
    let ended = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            match rx.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => raw.extend_from_slice(&buf[..n]),
            }
        }
    })
    .await
    .is_ok();
    writer.abort();
    (parse_http(&raw).status, ended)
}

#[tokio::test]
async fn a_request_head_over_the_cap_is_refused() {
    // R2-17 (docs/audit/2026-11-06-release-review/): the only bound on a
    // request head was hyper's ~408 KB read buffer, which a client could
    // hold for the 30 s head deadline on every connection it opened. A
    // head past 64 KiB is answered 431 and the connection closed, while a
    // browser's, cookies of a gateway's single sign-on included, is far
    // under it.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let head = |pad: usize| {
        format!(
            "GET / HTTP/1.1\r\nHost: test\r\nConnection: close\r\nX-Pad: {}\r\n\r\n",
            "x".repeat(pad)
        )
        .into_bytes()
    };
    for (pad, status) in [
        (16 * 1024, 200),
        (60 * 1024, 200),
        (70 * 1024, 431),
        (400 * 1000, 431),
    ] {
        let (answer, ended) = answer_to_head(addr, head(pad)).await;
        assert_eq!(answer, status, "a head with {pad} bytes of one header");
        assert!(ended, "the connection of a {pad}-byte header stayed open");
    }
}

#[tokio::test]
async fn a_request_head_refused_431_is_logged_naming_the_peer() {
    // Q2-03 (docs/audit/2026-11-06-release-review/): the web server answers
    // a head over the bound before the router sees it, so the access line
    // never came, and the refusal R2-17 added left nothing at the default
    // level: a browser whose cookies passed 64 KiB got 431 with no trace in
    // the journal. It is written at info, as every request answered is,
    // naming the peer alone, since the head that would name a forwarded
    // client was not read.
    captured_log::watch_this_thread();
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let long = format!(
        "GET / HTTP/1.1\r\nHost: test\r\nX-Pad: {}\r\n\r\n",
        "x".repeat(70 * 1024)
    );
    // A head of more than 100 headers, hyper's own bound, a few KB long,
    // is refused the same way.
    let many = format!(
        "GET / HTTP/1.1\r\nHost: test\r\n{}\r\n",
        (0..101)
            .map(|i| format!("X-{i}: x\r\n"))
            .collect::<String>()
    );
    assert!(many.len() < 2048, "{} bytes", many.len());
    for head in [long, many] {
        let (answer, _) = answer_to_head(addr, head.into_bytes()).await;
        assert_eq!(answer, 431);
    }
    let lines = captured_log::lines_of_this_thread();
    let refused: Vec<&String> = lines
        .iter()
        .filter(|line| line.starts_with("INFO remo_proxy: http ") && line.contains(" -> 431 "))
        .collect();
    assert_eq!(refused.len(), 2, "{lines:#?}");
    for line in refused {
        assert!(
            line.starts_with("INFO remo_proxy: http request head too large -> 431 for 127.0.0.1:"),
            "{line}"
        );
    }
}

#[tokio::test]
async fn http_stops_accepting_past_the_connection_limit() {
    // PRX-05: connections, not just sessions, are what the file descriptor
    // table runs out of, and a client that opens TCP and says nothing keeps
    // one for as long as it likes (PRX-10). With the ceiling at one, the
    // second connection waits in the kernel's backlog.
    let addr = serve_limited(loopback_router(), ConcurrencyLimit::new(1)).await;
    let held = tokio::net::TcpStream::connect(addr).await.unwrap();
    let mut second = tokio::net::TcpStream::connect(addr).await.unwrap();
    tokio::io::AsyncWriteExt::write_all(
        &mut second,
        b"GET / HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n",
    )
    .await
    .unwrap();
    let mut peek = [0u8; 16];
    assert!(
        tokio::time::timeout(
            std::time::Duration::from_millis(300),
            tokio::io::AsyncReadExt::read(&mut second, &mut peek),
        )
        .await
        .is_err(),
        "a second connection was served past the ceiling"
    );
    drop(held);
    // The queued connection is served once the slot comes back, request and all.
    let mut raw = Vec::new();
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::io::AsyncReadExt::read_to_end(&mut second, &mut raw),
    )
    .await
    .expect("the slot was never freed")
    .unwrap();
    assert_eq!(parse_http(&raw).status, 200);
}

#[tokio::test]
async fn a_client_that_reads_no_response_gives_its_slot_back() {
    // PX-1 (inventory 2026-10-17): once a request head is read nothing bounded
    // the response, so a client that asks for a file and never reads held its
    // slot of the connection ceiling for as long as it acked window probes.
    // The file is far larger than both loopback buffers, so the response
    // stalls rather than finishing into them and meeting the keep-alive
    // deadline instead.
    const BODY: usize = 32 * 1024 * 1024;
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("big.bin"), vec![0u8; BODY]).unwrap();
    std::fs::write(dir.path().join("index.html"), "<p>queued</p>").unwrap();
    let app = build_router(
        Some(dir.path().to_str().unwrap().to_owned()),
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    );
    let addr = serve_limited(app, ConcurrencyLimit::new(1)).await;

    let socket = tokio::net::TcpSocket::new_v4().unwrap();
    socket.set_recv_buffer_size(4096).unwrap();
    let mut stalled = socket.connect(addr).await.unwrap();
    stalled
        .write_all(b"GET /big.bin HTTP/1.1\r\nHost: test\r\n\r\n")
        .await
        .unwrap();
    // The response has stalled only once the kernel has moved every byte it
    // will: each one it still moves lets the proxy write more, which restarts
    // the stall clock as progress should, and a test that paused before that
    // read two or three stalls as one (MAC-11).
    settle_unread(&mut stalled).await;
    // The queued connection's request is written now, while the clock still
    // runs, so that the last loopback step comes before the pause (MAC-06):
    // the kernel holds it in the backlog until the slot comes back.
    let mut queued = tokio::net::TcpStream::connect(addr).await.unwrap();
    queued
        .write_all(b"GET / HTTP/1.1\r\nHost: test\r\nConnection: close\r\n\r\n")
        .await
        .unwrap();
    let clock = PausedClock::pause();

    let mut raw = Vec::new();
    let served = within_real(REAL_PATIENCE, queued.read_to_end(&mut raw)).await;
    assert!(
        served.is_ok(),
        "the stalled response kept the only slot for {REAL_PATIENCE:?} of real time"
    );
    assert_eq!(parse_http(&raw).status, 200);
    clock.assert_within(RESPONSE_STALL_DEADLINE, "stalled response");

    // The stalled connection was cut short, not finished: had it finished,
    // the slot would have come back by the keep-alive deadline and this test
    // would prove nothing.
    let mut taken = 0usize;
    let mut buf = vec![0u8; 64 * 1024];
    while let Ok(n) = stalled.read(&mut buf).await {
        if n == 0 {
            break;
        }
        taken += n;
    }
    assert!(taken < BODY, "the whole {BODY}-byte response arrived");
}

#[tokio::test]
async fn a_kept_alive_connection_has_the_head_deadline_for_its_next_request() {
    // PX-24 (inventory 2026-10-17): HEADER_READ_TIMEOUT's doc says it bounds
    // every request head on a kept-alive connection, not only the first, so
    // a client that takes one response and then says nothing does not keep
    // its slot.
    let addr = serve(build_router(
        None,
        TargetPolicy::default(),
        OriginPolicy::default(),
        SessionLimits::default(),
    ))
    .await;
    let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
    stream
        .write_all(b"GET /no-such-page HTTP/1.1\r\nHost: test\r\n\r\n")
        .await
        .unwrap();
    // The whole response, read before the pause, so that nothing crosses
    // loopback after it (MAC-06).
    let mut raw = Vec::new();
    let mut buf = [0u8; 1024];
    let body_len = loop {
        let n = stream.read(&mut buf).await.unwrap();
        assert!(n > 0, "the connection closed after its first response");
        raw.extend_from_slice(&buf[..n]);
        if let Some(end) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = parse_http(&raw[..end + 4]);
            let len: usize = head.header("content-length").unwrap().parse().unwrap();
            if raw.len() >= end + 4 + len {
                assert_eq!(head.status, 404);
                break len;
            }
        }
    };
    assert_eq!(
        raw.len() - body_len,
        raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4
    );
    let clock = PausedClock::pause();
    let paused = tokio::time::Instant::now();
    assert_closed_within(
        &mut stream,
        &clock,
        REQUEST_HEAD_DEADLINE,
        "a kept-alive connection after its response",
    )
    .await;
    // And it was that deadline: the connection was not simply closed after
    // its response. The deadline was armed before the pause, by the real
    // time the read above took, so a second's slack.
    assert!(
        paused.elapsed() >= REQUEST_HEAD_DEADLINE - std::time::Duration::from_secs(1),
        "closed {:?} after the pause, before the head deadline",
        paused.elapsed()
    );
}
