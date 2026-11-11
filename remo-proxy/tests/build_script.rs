//! What the build script decides before anything is embedded.
//!
//! `build.rs` picks the directory whose files (`ASSETS`) `src/lib.rs` embeds with
//! `include_bytes!`, and that choice is the difference between a binary that
//! serves the real browser client and one that serves empty pages. The script
//! itself is compiled into this test, so the code exercised here is the code
//! cargo runs; only the environment is supplied by the tests.

// Test code builds its wire fixtures from literals it owns, so a truncating or
// sign-losing cast here cannot be driven by a peer. The three cast lints stay on
// for library code, which is where the 2026-09 audit found five real defects.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    clippy::cast_possible_wrap
)]

use std::fs;
use std::path::Path;

// The build script is compiled in as a module rather than linked: it is its
// own crate with its own `main`, and nothing here calls that entry point.
// `#[path]` and not `include!`, so the file stays a module file and keeps
// the inner attributes and crate documentation a build script needs.
#[allow(dead_code)]
#[path = "../build.rs"]
mod build_script;

use build_script::{
    asset_dir, comment_only_lines, inline_blocks, page_policy, strip_comment_lines, version_line,
    write_compressed, write_served, AssetDir, Language, ASSETS, STRIPPED,
};

// For its decoders, which read the compressed copies back.
mod common;
use common::{brotli_decoded, gzip_decoded};

/// An `assets` directory holding every asset but the ones named.
fn assets_without(dir: &Path, missing: &[&str]) {
    for asset in ASSETS {
        if missing.contains(&asset) {
            continue;
        }
        let path = dir.join(asset);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("temp dir is writable");
        }
        fs::write(&path, b"real asset").expect("temp dir is writable");
    }
}

#[test]
fn a_complete_assets_dir_is_embedded_as_is() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let assets = tmp.path().join("assets");
    assets_without(&assets, &[]);
    let placeholders = tmp.path().join("out/assets");

    let chosen = asset_dir(&assets, Some(&placeholders)).expect("complete assets dir is accepted");
    let AssetDir::Assets(dir) = chosen else {
        panic!("a complete assets dir must not fall back to placeholders");
    };
    // Cargo runs the script with the crate root as its working directory, so
    // the embedded path has to be absolute to survive `include_bytes!`.
    assert!(dir.is_absolute(), "{} is not absolute", dir.display());
    assert_eq!(
        fs::read(dir.join("index.html")).expect("asset is readable"),
        b"real asset"
    );
    assert!(!placeholders.exists(), "placeholders were written anyway");
}

#[test]
fn one_missing_asset_falls_back_to_placeholders() {
    for missing in ASSETS {
        let tmp = tempfile::tempdir().expect("temp dir");
        let assets = tmp.path().join("assets");
        assets_without(&assets, &[missing]);
        let placeholders = tmp.path().join("out/assets");

        let chosen =
            asset_dir(&assets, Some(&placeholders)).expect("placeholders are allowed here");
        let AssetDir::Placeholders(dir) = chosen else {
            panic!("{missing} is absent, so the assets dir must not be embedded");
        };
        assert_eq!(dir, placeholders);
        for asset in ASSETS {
            let path = dir.join(asset);
            assert_eq!(
                fs::read(&path).expect("placeholder is readable"),
                b"",
                "{} is not empty",
                path.display()
            );
        }
        // The placeholders must never reach `assets/`, or a real build
        // would embed empty pages as if they were the client.
        assert!(
            !assets.join(missing).exists(),
            "{missing} was written into the assets dir"
        );
    }
}

#[test]
fn an_incomplete_assets_dir_without_placeholders_is_refused() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let assets = tmp.path().join("assets");
    assets_without(&assets, &["pkg/rdp_wasm_bg.wasm"]);

    let refused = asset_dir(&assets, None).expect_err("incomplete assets must not build");
    // The message is what a `cargo build -p remo-proxy` on a clean tree
    // shows, so it has to name the way out.
    assert!(
        refused.contains("make proxy") && refused.contains("REMO_ALLOW_MISSING_ASSETS"),
        "unhelpful refusal: {refused}"
    );
    assert!(!assets.join("pkg/rdp_wasm_bg.wasm").exists());
}

#[test]
fn a_missing_assets_dir_falls_back_to_placeholders() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let placeholders = tmp.path().join("out/assets");

    let chosen = asset_dir(&tmp.path().join("assets"), Some(&placeholders))
        .expect("placeholders are allowed here");
    let AssetDir::Placeholders(dir) = chosen else {
        panic!("there is no assets dir to embed");
    };
    assert_eq!(dir, placeholders);
}

#[test]
fn every_asset_is_written_brotli_and_gzip_compressed() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let assets = tmp.path().join("assets");
    // Each file its own bytes, repeated so there is something to compress:
    // a copy written under another file's name decodes to the wrong one.
    for asset in ASSETS {
        let path = assets.join(asset);
        fs::create_dir_all(path.parent().expect("an asset has a directory"))
            .expect("temp dir is writable");
        fs::write(&path, format!("{asset}\n").repeat(500)).expect("temp dir is writable");
    }
    let out = tmp.path().join("out/compressed");

    write_compressed(&assets, &out).expect("the assets compress");
    for asset in ASSETS {
        let identity = fs::read(assets.join(asset)).expect("asset is readable");
        let br = fs::read(out.join(format!("{asset}.br"))).expect("the brotli copy is written");
        let gz = fs::read(out.join(format!("{asset}.gz"))).expect("the gzip copy is written");
        assert_eq!(brotli_decoded(&br), identity, "{asset}.br");
        assert_eq!(gzip_decoded(&gz), identity, "{asset}.gz");
        assert!(
            br.len() < identity.len() / 10 && gz.len() < identity.len() / 10,
            "{asset}: {} bytes compressed to {} (br) and {} (gzip)",
            identity.len(),
            br.len(),
            gz.len()
        );
    }
}

#[test]
fn placeholders_are_compressed_like_the_real_files() {
    // A build with REMO_ALLOW_MISSING_ASSETS embeds empty files. Their
    // copies have to exist too, or `include_bytes!` fails the build, and
    // decode to nothing.
    let tmp = tempfile::tempdir().expect("temp dir");
    let placeholders = tmp.path().join("out/assets");
    let AssetDir::Placeholders(dir) = asset_dir(&tmp.path().join("assets"), Some(&placeholders))
        .expect("placeholders are allowed here")
    else {
        panic!("there is no assets dir to embed");
    };
    let out = tmp.path().join("out/compressed");

    write_compressed(&dir, &out).expect("the placeholders compress");
    for asset in ASSETS {
        let br = fs::read(out.join(format!("{asset}.br"))).expect("the brotli copy is written");
        let gz = fs::read(out.join(format!("{asset}.gz"))).expect("the gzip copy is written");
        assert_eq!(brotli_decoded(&br), b"", "{asset}.br");
        assert_eq!(gzip_decoded(&gz), b"", "{asset}.gz");
    }
}

#[test]
fn an_asset_that_cannot_be_read_is_named() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let assets = tmp.path().join("assets");
    assets_without(&assets, &["sw.js"]);

    let refused = write_compressed(&assets, &tmp.path().join("out/compressed"))
        .expect_err("a missing asset cannot be compressed");
    assert!(refused.contains("sw.js"), "{refused}");
}

#[test]
fn every_asset_is_embedded_with_its_own_compressed_copies() {
    // build.rs writes a brotli and a gzip copy of every file of ASSETS, and
    // src/lib.rs pairs each file with its copies in one `Codings`, beside
    // the file's own embed, which its route serves. A pair naming another
    // file's copies sends a browser the wrong file whenever it takes brotli
    // or gzip, and the HTTP tests cannot see that in a build with the empty
    // placeholders, where every file is the same.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let lib = fs::read_to_string(root.join("src/lib.rs")).expect("src/lib.rs is readable");
    for asset in ASSETS {
        let embed = format!("include_bytes!(concat!(env!(\"REMO_ASSET_DIR\"), \"/{asset}\"))");
        // The const before the embed, on its line or, where rustfmt wraps a
        // long one, the line before.
        let name = lib
            .find(&embed)
            .map(|at| &lib[..at])
            .and_then(|before| {
                before
                    .rfind("const ")
                    .map(|from| &before[from + "const ".len()..])
            })
            .and_then(|decl| decl.split_once(": &[u8] ="))
            .filter(|(_, between)| between.trim().is_empty())
            .map(|(name, _)| name)
            .unwrap_or_else(|| panic!("src/lib.rs does not embed {asset} as a const"));
        let pair = format!("const {name}_CODINGS: Codings = codings!({name}, \"{asset}\");");
        assert_eq!(
            lib.matches(&pair).count(),
            1,
            "src/lib.rs does not pair {asset} with its own copies as `{pair}`"
        );
        // Handed to `serve_embedded` once: as its last argument, or before
        // the policy that follows the page's (D-2).
        assert_eq!(
            lib.matches(&format!("{name}_CODINGS)")).count()
                + lib.matches(&format!("{name}_CODINGS,")).count(),
            1,
            "src/lib.rs does not serve {name}_CODINGS once"
        );
    }
    assert_eq!(
        lib.matches("codings!(").count(),
        ASSETS.len(),
        "src/lib.rs embeds copies of a file ASSETS does not name"
    );
}

/// The files the Makefile's `PROXY_ASSETS` names, in order, as paths inside
/// the asset directory: the variable's words, its continuation lines
/// included, each `$(PROXY_ASSETS_DIR)/` stripped.
fn proxy_assets(makefile: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut lines = makefile
        .lines()
        .skip_while(|l| !l.split_whitespace().take(2).eq(["PROXY_ASSETS", ":="]));
    let Some(first) = lines.next() else {
        return words;
    };
    let mut line = first.split_once(":=").map_or("", |(_, rest)| rest);
    loop {
        let more = line.trim_end().ends_with('\\');
        words.extend(
            line.trim_end()
                .trim_end_matches('\\')
                .split_whitespace()
                .map(|w| w.trim_start_matches("$(PROXY_ASSETS_DIR)/").to_string()),
        );
        match lines.next() {
            Some(next) if more => line = next,
            _ => return words,
        }
    }
}

#[test]
fn every_asset_has_its_copy_rule_its_embed_and_its_route() {
    // CLAUDE.md, "A new static file needs four edits together": the
    // Makefile's copy rule and its line in PROXY_ASSETS, the name in
    // ASSETS here, and a route with its serve function in src/lib.rs. Each
    // is a list of its own, so a file named in three of them builds and
    // serves a page without it, or with a stale copy. Held here to ASSETS,
    // which the build script refuses to build without.
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let makefile = fs::read_to_string(root.join("../Makefile")).expect("the Makefile is readable");
    let lib = fs::read_to_string(root.join("src/lib.rs")).expect("src/lib.rs is readable");
    assert_eq!(
        proxy_assets(&makefile),
        ASSETS,
        "the Makefile's PROXY_ASSETS and build.rs's ASSETS name the same files"
    );
    for asset in ASSETS {
        assert!(
            makefile.contains(&format!("\n$(PROXY_ASSETS_DIR)/{asset}:")),
            "the Makefile has no rule that copies {asset} into the assets directory"
        );
        assert!(
            lib.contains(&format!("env!(\"REMO_ASSET_DIR\"), \"/{asset}\"))")),
            "src/lib.rs does not embed {asset}"
        );
        let path = if asset == "index.html" {
            "/".to_string()
        } else {
            format!("/{asset}")
        };
        assert!(
            lib.contains(&format!(".route(\"{path}\", get(serve_")),
            "src/lib.rs has no route serving {asset} at {path}"
        );
    }
    // Nothing embedded or routed that the list does not name: the
    // websocket and /proxy.json, which says what this proxy takes, are the
    // routes that serve no file.
    assert_eq!(
        lib.matches("include_bytes!(concat!(env!(\"REMO_ASSET_DIR\")")
            .count(),
        ASSETS.len(),
        "src/lib.rs embeds a file ASSETS does not name"
    );
    assert_eq!(
        lib.matches(".route(\"").count(),
        ASSETS.len() + 2,
        "src/lib.rs routes a path that is neither an asset nor /ws or /proxy.json"
    );
}

#[test]
fn proxy_assets_reads_the_variable_across_its_continuation_lines() {
    let makefile = "X := 1\nPROXY_ASSETS     := $(PROXY_ASSETS_DIR)/a \\\n    $(PROXY_ASSETS_DIR)/pkg/b \\\n    $(PROXY_ASSETS_DIR)/c\nother: a\n";
    assert_eq!(proxy_assets(makefile), ["a", "pkg/b", "c"]);
    assert_eq!(
        proxy_assets("PROXY_ASSETS_DIR := x\n"),
        Vec::<String>::new()
    );
}

/// D-2: the page's policy hashes each inline script and style block as the
/// browser does (CSP3 6.7.1.2: the element's text, byte for byte, SHA-256 in
/// base64), allows the page's own origin and its WebAssembly, and nothing
/// inline it does not name; a script with a `src` is the origin's to allow
/// and gets no hash. A form's submission may navigate nowhere (RD-17 of
/// docs/audit/2026-11-06-release-review/), which a `method="dialog"`
/// submission never asks to.
#[test]
fn the_pages_policy_hashes_its_inline_script_and_style() {
    use sha2::Digest as _;
    let page = b"<!DOCTYPE html><html><head>\n  <script>\n    first();\n  </script>\n  <style>\n  body { margin: 0 }\n  </style>\n  <script src=\"./pkg/rdp_wasm.js\"></script>\n  <script type=\"module\">\n    import x from './input.mjs';\n  </script>\n</head><body></body></html>";
    let scripts = inline_blocks(page, "script");
    assert_eq!(
        scripts,
        [
            &b"\n    first();\n  "[..],
            &b"\n    import x from './input.mjs';\n  "[..]
        ],
        "the inline blocks, byte for byte; the one with a src skipped"
    );
    assert_eq!(
        inline_blocks(page, "style"),
        [&b"\n  body { margin: 0 }\n  "[..]]
    );
    let hash = |block: &[u8]| {
        format!(
            "'sha256-{}'",
            remo_spki::base64(&sha2::Sha256::digest(block))
        )
    };
    assert_eq!(
        page_policy(page),
        format!(
            "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' {} {}; style-src {}; img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
            hash(scripts[0]),
            hash(scripts[1]),
            hash(b"\n  body { margin: 0 }\n  ")
        )
    );
    // The known digest of one block, so the hashing is held to SHA-256 and
    // not to whatever `Digest` is: echo -n 'a' | sha256sum.
    assert_eq!(
        hash(b"a"),
        "'sha256-ypeBEsobvcr6wjGzmiPcTaeG7/gUfE5yuYB3ha/uSLs='"
    );
}

/// The browser hashes a block's text as the parser has it, after HTML's
/// input preprocessing (13.2.3.5) made every CR LF and every lone CR a LF,
/// so a page with CR LF line ends (a Windows checkout's) is hashed so too,
/// or its policy blocks its own scripts (T1-13 of
/// docs/audit/2026-11-06-release-review/).
#[test]
fn the_pages_policy_hashes_its_blocks_with_the_parsers_line_ends() {
    use sha2::Digest as _;
    let hash = |block: &[u8]| remo_spki::base64(&sha2::Sha256::digest(block));
    let policy = page_policy(b"<script>\r\nx();\r\n</script>\r\n<style>\rp {}\r</style>\r\n");
    assert!(policy.contains(&hash(b"\nx();\n")), "{policy}");
    assert!(policy.contains(&hash(b"\np {}\n")), "{policy}");
    assert_eq!(
        policy,
        page_policy(b"<script>\nx();\n</script>\n<style>\np {}\n</style>\n")
    );
}

/// An empty page (the placeholder build) hashes nothing: no inline source
/// is allowed, and the rest of the policy stands. A block never closed is
/// not a block, and `<scripts>` is not `<script>`.
#[test]
fn a_page_without_inline_blocks_allows_no_inline_source() {
    assert_eq!(
        page_policy(b""),
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; style-src 'none'; img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'"
    );
    assert!(inline_blocks(b"<script>never closed", "script").is_empty());
    assert!(inline_blocks(b"<scripts>x</scripts>", "script").is_empty());
    assert_eq!(
        inline_blocks(b"<script\n>x</script>", "script"),
        [&b"x"[..]]
    );
}

/// The lines of `text`, split at LF, as the stripper counts them: a last
/// line without its LF is a line too.
fn lines(text: &[u8]) -> Vec<&[u8]> {
    text.split(|&b| b == b'\n').collect()
}

/// `source`, the text file `name` in `language`, keeps every line when
/// stripped, every line the same or blank where it was only a comment, no
/// line that is only a comment is left, and something was taken.
fn assert_stripped_as_served(name: &str, source: &[u8], language: Language) {
    let stripped = strip_comment_lines(source, language)
        .unwrap_or_else(|e| panic!("{name} cannot be stripped: {e}"));
    let (before, after) = (lines(source), lines(&stripped));
    assert_eq!(before.len(), after.len(), "{name}: the number of lines");
    let only_comment = comment_only_lines(source, language).expect("the source lexes");
    assert_eq!(only_comment.len(), before.len(), "{name}: a verdict a line");
    let mut blanked = 0;
    for (n, (was, is)) in before.iter().zip(&after).enumerate() {
        if was == is {
            continue;
        }
        assert!(
            is.is_empty() && only_comment[n],
            "{name}:{}: changed, and not blanked from a comment-only line",
            n + 1
        );
        blanked += 1;
    }
    let left = comment_only_lines(&stripped, language).expect("the stripped file lexes");
    if let Some(n) = left.iter().position(|&only| only) {
        panic!("{name}:{}: a line that is only a comment is left", n + 1);
    }
    assert!(blanked > 0, "{name}: no comment line was blanked");
    assert!(stripped.len() < source.len(), "{name}");
}

/// RD-2 of docs/audit/2026-11-06-release-review/, over the files as they
/// are. `static/pkg/rdp_wasm.js` is wasm-pack's, so it is read where a
/// bundle was built (`make wasm`) and passed over in a clean checkout, where
/// the committed copy below stands in for it.
#[test]
fn the_served_text_files_keep_every_line_and_lose_their_comment_lines() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../static");
    let mut read = 0;
    for (name, language) in STRIPPED {
        let path = root.join(name);
        if name.starts_with("pkg/") && !path.exists() {
            continue;
        }
        let source = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        read += 1;
        assert_stripped_as_served(name, &source, language);
    }
    assert!(
        read >= STRIPPED.len() - 1,
        "the page's own files are all read"
    );
}

/// wasm-bindgen's glue as `make wasm` last wrote it here, committed, so that
/// every gate strips it, `make ci`'s clean checkout without wasm-pack
/// included (T2-02 of docs/audit/2026-11-06-release-review/):
/// a change of the stripper that refused a construct of the glue would
/// otherwise pass the gate and fail the next real build. After a change of
/// wasm-bindgen, copy `static/pkg/rdp_wasm.js` over it once `make wasm` has
/// built it.
#[test]
fn wasm_bindgens_glue_strips_as_served() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../tools/fixtures/rdp_wasm.js");
    let glue = fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let language = STRIPPED
        .iter()
        .find(|(name, _)| *name == "pkg/rdp_wasm.js")
        .map(|&(_, language)| language)
        .expect("the glue is stripped");
    assert_stripped_as_served("tools/fixtures/rdp_wasm.js", &glue, language);
}

/// The page's policy hashes the inline blocks as served: the stripped ones,
/// which differ from the source's, since both blocks hold comment lines.
#[test]
fn the_pages_policy_hashes_its_stripped_blocks() {
    let page = fs::read(Path::new(env!("CARGO_MANIFEST_DIR")).join("../static/index.html"))
        .expect("the page is readable");
    let stripped = strip_comment_lines(&page, Language::Html).expect("the page strips");
    let blocks = inline_blocks(&stripped, "script")
        .into_iter()
        .chain(inline_blocks(&stripped, "style"));
    let policy = page_policy(&stripped);
    for block in blocks {
        use sha2::Digest as _;
        let hash = remo_spki::base64(&sha2::Sha256::digest(block));
        assert!(policy.contains(&hash), "{hash} is not in {policy}");
    }
    assert_ne!(
        policy,
        page_policy(&page),
        "the blocks lost their comment lines"
    );
}

/// What is served is what the stripper made: the text files stripped, every
/// other file as it is, under its own name.
#[test]
fn the_served_files_are_written_stripped_and_the_others_as_they_are() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let assets = tmp.path().join("assets");
    for asset in ASSETS {
        let path = assets.join(asset);
        fs::create_dir_all(path.parent().expect("an asset has a directory")).expect("writable");
        let body: &[u8] = if asset.ends_with(".html") {
            b"<!DOCTYPE html>\n  <!-- a comment line -->\n<p>kept</p> <!-- and a trailing one -->\n"
        } else if asset.ends_with(".js") || asset.ends_with(".mjs") {
            b"// a comment line\nconst a = 1; // kept\n/* a block\n   over lines */\nexport { a };\n"
        } else {
            b"// not a script: as it is\n"
        };
        fs::write(&path, body).expect("writable");
    }
    let served = tmp.path().join("served");
    write_served(&assets, &served).expect("the fixtures strip");
    for asset in ASSETS {
        let written = fs::read(served.join(asset)).expect("every asset is written");
        let expected: &[u8] = if asset.ends_with(".html") {
            b"<!DOCTYPE html>\n\n<p>kept</p> <!-- and a trailing one -->\n"
        } else if asset.ends_with(".js") || asset.ends_with(".mjs") {
            b"\nconst a = 1; // kept\n\n\nexport { a };\n"
        } else {
            b"// not a script: as it is\n"
        };
        assert_eq!(
            String::from_utf8_lossy(&written),
            String::from_utf8_lossy(expected),
            "{asset}"
        );
    }
    let stripped_names: Vec<&str> = STRIPPED.iter().map(|(name, _)| *name).collect();
    for name in &stripped_names {
        assert!(ASSETS.contains(name), "{name} is one of the assets");
    }
}

/// A file the stripper cannot read for certain fails the build, named.
#[test]
fn a_file_the_stripper_refuses_fails_the_build_named() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let assets = tmp.path().join("assets");
    assets_without(&assets, &[]);
    fs::write(
        assets.join("store.mjs"),
        b"// fine\nconst t = `two\nlines`;\n",
    )
    .expect("writable");
    let refused = write_served(&assets, &tmp.path().join("served")).expect_err("refused");
    assert!(
        refused.contains("store.mjs") && refused.contains("line 2"),
        "{refused}"
    );
}

/// A refusal in wasm-bindgen's glue says the file is generated and what to
/// do instead of telling the person to rewrite a line of it (T2-02).
#[test]
fn a_refusal_in_the_glue_names_wasm_bindgen() {
    let tmp = tempfile::tempdir().expect("temp dir");
    let assets = tmp.path().join("assets");
    assets_without(&assets, &[]);
    fs::write(assets.join("pkg/rdp_wasm.js"), b"x();\nconst t = `a\nb`;\n").expect("writable");
    let refused = write_served(&assets, &tmp.path().join("served")).expect_err("refused");
    assert!(
        refused.contains("pkg/rdp_wasm.js") && refused.contains("line 2"),
        "{refused}"
    );
    assert!(refused.contains("wasm-bindgen"), "{refused}");
    assert!(
        !refused.contains("write that line another way"),
        "{refused}"
    );
}

/// Each case: the source, then what the stripper makes of it.
fn assert_strips(language: Language, cases: &[(&str, &str)]) {
    for (source, expected) in cases {
        let stripped = strip_comment_lines(source.as_bytes(), language)
            .unwrap_or_else(|e| panic!("{source:?} refused: {e}"));
        assert_eq!(
            String::from_utf8(stripped).expect("UTF-8 in, UTF-8 out"),
            *expected,
            "{source:?}"
        );
    }
}

#[test]
fn a_script_loses_its_whole_comment_lines_and_keeps_the_rest() {
    assert_strips(
        Language::Js,
        &[
            // A line comment and a block comment, each alone on its lines.
            ("// one\n  /* two\n   three */\nx();\n", "\n\n\nx();\n"),
            // Code with a comment after it stays whole.
            ("x(); // why\n", "x(); // why\n"),
            ("x(); /* why */\n", "x(); /* why */\n"),
            // A block comment that starts or ends on a code line stays whole,
            // its lines alone included, and so does one sharing a line with it.
            ("x(); /* a\n b\n */\n", "x(); /* a\n b\n */\n"),
            ("/* a\n b */ x();\n", "/* a\n b */ x();\n"),
            (
                "x(); /* a\n */ /* b\n c */\n// d\n",
                "x(); /* a\n */ /* b\n c */\n\n",
            ),
            // Two comments alone on a line go together.
            ("/* a */ // b\n", "\n"),
            // What looks like a comment inside a string, a template or a
            // regular expression is not one.
            (
                "s = '// no';\nt = \"/* no */\";\n",
                "s = '// no';\nt = \"/* no */\";\n",
            ),
            (
                "u = `// no ${a /* yes, but on a code line */} no`;\n",
                "u = `// no ${a /* yes, but on a code line */} no`;\n",
            ),
            (
                "r = /\\/\\/ no [/*] no/g;\n// yes\n",
                "r = /\\/\\/ no [/*] no/g;\n\n",
            ),
            // Division, not a regular expression, after a value.
            ("a = b / c; // d / e\n// f\n", "a = b / c; // d / e\n\n"),
            (
                "a = f(x) / 2 / g[1] / 3;\n// f\n",
                "a = f(x) / 2 / g[1] / 3;\n\n",
            ),
            ("a = x.return / 2;\n// f\n", "a = x.return / 2;\n\n"),
            // A regular expression after `export default` or `extends`
            // (T1-10), whose backtick opens no template.
            (
                "export default /`/.source;\n// f\n",
                "export default /`/.source;\n\n",
            ),
            (
                "class A extends /`/.constructor {}\n// f\n",
                "class A extends /`/.constructor {}\n\n",
            ),
            // A division on the line it continues stays one.
            ("a = b /\n  c;\n// f\n", "a = b /\n  c;\n\n"),
            // A regular expression after a keyword that begins an expression.
            (
                "return /a\\/b/.test(s);\n// f\n",
                "return /a\\/b/.test(s);\n\n",
            ),
            // Indentation and blank lines stay as they are; CR LF stays CR LF.
            ("  // a\r\n\r\n  x();\r\n", "\r\n\r\n  x();\r\n"),
            // A file without its last line feed.
            ("x();\n// a", "x();\n"),
            // A comment-only line keeps nothing of its indentation.
            ("\t  // a  \n", "\n"),
            // An empty line inside a comment holds no code, so it does not
            // keep the comment (T1-12 of
            // docs/audit/2026-11-06-release-review/), with
            // LF or CR LF; a comment touching code still stays whole.
            ("/* a\n\n   b */\nx();\n", "\n\n\nx();\n"),
            ("/* a\r\n\r\n   b */\r\nx();\r\n", "\r\n\r\n\r\nx();\r\n"),
            ("x(); /* a\n\n b */\n", "x(); /* a\n\n b */\n"),
        ],
    );
}

#[test]
fn the_page_loses_its_comment_lines_in_markup_style_and_script() {
    assert_strips(
        Language::Html,
        &[
            (
                "<!DOCTYPE html>\n<!-- a\n  b -->\n<p>x</p> <!-- c -->\n",
                "<!DOCTYPE html>\n\n\n<p>x</p> <!-- c -->\n",
            ),
            (
                "<style>\n  /* a */\n  p { color: red; } /* b */\n  q::before { content: \"/* no */\"; }\n</style>\n",
                "<style>\n\n  p { color: red; } /* b */\n  q::before { content: \"/* no */\"; }\n</style>\n",
            ),
            (
                "<script>\n  // a\n  x();\n</script>\n<script type=\"module\">\n  /* b */\n  import y from './y.mjs';\n</script>\n",
                "<script>\n\n  x();\n</script>\n<script type=\"module\">\n\n  import y from './y.mjs';\n</script>\n",
            ),
            // A comment inside an attribute, a textarea or a title is text.
            (
                "<p title=\"<!-- no -->\">x</p>\n<textarea>\n<!-- no -->\n</textarea>\n<title>\n<!-- no -->\n</title>\n",
                "<p title=\"<!-- no -->\">x</p>\n<textarea>\n<!-- no -->\n</textarea>\n<title>\n<!-- no -->\n</title>\n",
            ),
            // The comment that closes on the line a tag opens stays.
            ("<!-- a\n --><p>x</p>\n", "<!-- a\n --><p>x</p>\n"),
            // `</>` is dropped by the parser, and starts no comment (T1-11).
            ("<p>a</></p>\n<!-- c -->\n", "<p>a</></p>\n\n"),
            // A script's language names JavaScript, or its type wins.
            (
                "<script language=\"JavaScript\">\n// d\nx();\n</script>\n",
                "<script language=\"JavaScript\">\n\nx();\n</script>\n",
            ),
            (
                "<script type=\"\" language=\"x\">\n// d\nx();\n</script>\n",
                "<script type=\"\" language=\"x\">\n\nx();\n</script>\n",
            ),
            // In <pre> and <listing> a line's white space is text, so a
            // comment beside it keeps its line; one alone on it goes.
            (
                "<pre>a\n   <!-- c -->\nb</pre>\n",
                "<pre>a\n   <!-- c -->\nb</pre>\n",
            ),
            (
                "<listing>a\n<!-- c -->\nb</listing>\n<!-- d -->\n",
                "<listing>a\n\nb</listing>\n\n",
            ),
            // An empty line inside a comment or a style's comment (T1-12).
            (
                "<!--\n a\n\n b\n-->\n<p>x</p>\n",
                "\n\n\n\n\n<p>x</p>\n",
            ),
            (
                "<style>\n/* a\n\n b */\np { color: red; }\n</style>\n",
                "<style>\n\n\n\np { color: red; }\n</style>\n",
            ),
        ],
    );
}

#[test]
fn what_the_stripper_cannot_classify_for_certain_is_refused() {
    for (language, source, line, what) in [
        (Language::Js, "x();\nt = `a\nb`;\n", 2, "template"),
        (Language::Js, "s = 'a\\\nb';\n", 1, "string"),
        (Language::Js, "s = 'a\nb';\n", 1, "string"),
        (Language::Js, "if (x) {}\n/a/.test(s);\n", 2, "after `}`"),
        (Language::Js, "if (x) /a/.test(s);\n", 1, "after the `)`"),
        (Language::Js, "x = y++ / 2;\n", 1, "after `++`"),
        (Language::Js, "x = await / 2;\n", 1, "after `await`"),
        // T1-10 of docs/audit/2026-11-06-release-review/:
        // after `export default` a `/` begins a regular expression, here
        // one whose backtick then opens a template over two lines.
        (
            Language::Js,
            "export default /`/.source + `\n// x\n` + /`/.source;\n",
            1,
            "template",
        ),
        // A line break may end a statement (ECMA-262 12.10), and a `/`
        // first on the next line then begins a regular expression.
        (
            Language::Js,
            "var x\n/`/.test(y) + `\n// x\n` + /`/.source;\n",
            2,
            "first on its line",
        ),
        (
            Language::Js,
            "for (;;) {\n  break\n  /x/.test(y);\n}\n",
            3,
            "after `break`",
        ),
        (
            Language::Js,
            "for (;;) {\n  continue /x/;\n}\n",
            2,
            "after `continue`",
        ),
        (Language::Js, "debugger /x/;\n", 1, "after `debugger`"),
        // `for await (` is for's: its `)` is a statement's start.
        (
            Language::Js,
            "async function f() {\n  for await (const a of b) /`/.test(a) + `\n// x\n`;\n}\n",
            2,
            "after the `)`",
        ),
        // A block comment over lines is a line break too.
        (
            Language::Js,
            "var x /* a\n */ /`/.test(y);\n",
            2,
            "first on its line",
        ),
        (
            Language::Js,
            "x = 1;\n/* never closed\n",
            2,
            "unterminated comment",
        ),
        (Language::Js, "x = /never closed\n", 1, "regular expression"),
        (Language::Js, "x = 1; <!-- y\n", 1, "<!--"),
        (Language::Js, "x();\n--> y\n", 2, "-->"),
        (Language::Js, "x = a\u{a0}b;\n", 1, "outside ASCII"),
        (Language::Js, "s = 'a\u{2028}b';\n", 1, "U+2028"),
        (Language::Js, "x();\ry();\n", 1, "carriage return"),
        (Language::Js, "x = (1;\n", 1, "never closed"),
        (Language::Js, "x = 1);\n", 1, "`)`"),
        (
            Language::Html,
            "<p>x</p>\n<![CDATA[ y ]]>\n",
            2,
            "markup declaration",
        ),
        (Language::Html, "<?xml y ?>\n", 1, "<?"),
        (Language::Html, "<!--> a -->\n", 1, "comment"),
        (Language::Html, "<!-- a --!>\n", 1, "--!>"),
        (
            Language::Html,
            "<!-- never closed\n",
            1,
            "unterminated comment",
        ),
        (
            Language::Html,
            "<script type=\"importmap\">{}</script>\n",
            1,
            "importmap",
        ),
        (
            Language::Html,
            "<script>\nx = '<!--';\n</script>\n",
            2,
            "<!--",
        ),
        (Language::Html, "<xmp>\n<!-- a -->\n</xmp>\n", 1, "xmp"),
        (
            Language::Html,
            "<svg><style>/* a */</style></svg>\n",
            1,
            "svg",
        ),
        (
            Language::Html,
            "<style>\np { background: url(a/*b*/c); }\n</style>\n",
            2,
            "url(",
        ),
        (
            Language::Html,
            "<style>\np::before { content: 'a\\\nb'; }\n</style>\n",
            2,
            "string",
        ),
        (Language::Html, "<script>\nx();\n", 1, "<script>"),
        // T1-11 of docs/audit/2026-11-06-release-review/:
        // `</` before anything but a letter or `>` opens a bogus comment
        // (HTML 13.2.5.7), which runs to the next `>`.
        (
            Language::Html,
            "<p>a</\n<!-- ></p>\n<p>b</p>\n<!-- c -->\n",
            1,
            "`</`",
        ),
        (Language::Html, "<p>a</ p>\n", 1, "`</`"),
        // White space may stand around an attribute's `=` (13.2.5.34-36).
        (
            Language::Html,
            "<script type = \"text/plain\">\n// d\n</script>\n",
            1,
            "text/plain",
        ),
        // Without a type, a script's language gives it one (4.12.1.1).
        (
            Language::Html,
            "<script language=\"x\">\n// d\n</script>\n",
            1,
            "language",
        ),
        // A tag's name runs to white space, `/` or `>` (13.2.5.8).
        (
            Language::Html,
            "<script.x>\n// d\n</script>\n",
            1,
            "tag name",
        ),
    ] {
        let refused = strip_comment_lines(source.as_bytes(), language)
            .expect_err(&format!("{source:?} must be refused"));
        let said = refused.to_string();
        assert_eq!(refused.line, line, "{source:?}: {said}");
        assert!(
            said.contains(what),
            "{source:?}: {said} does not name {what:?}"
        );
    }
}

/// What the build hands `src/lib.rs` is the stripped files, and the same
/// files are compressed and the page's policy hashed from them: `main` is
/// the one part of the script no test can call, so its source is read.
/// Embedding `assets/` again would serve the comments and test nothing of
/// it, since make check builds with empty placeholders.
#[test]
fn the_build_embeds_compresses_and_hashes_the_files_as_served() {
    let script = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("build.rs"))
        .expect("build.rs is readable");
    let main = &script[script.find("\nfn main()").expect("build.rs has a main")..];
    for step in [
        "write_served(&dir, &served)",
        "cargo:rustc-env=REMO_ASSET_DIR={}\", served.display()",
        "write_compressed(&served, &compressed)",
        "fs::read(served.join(\"index.html\"))",
    ] {
        assert!(main.contains(step), "build.rs's main does not do `{step}`");
    }
    assert_eq!(
        main.matches("REMO_ASSET_DIR").count(),
        1,
        "one directory is embedded"
    );
}

/// `--version`'s line, made from the version.json the Makefile writes
/// (`{"commit":…,"date":…,"dirty":…}`), as rustc's own line is: the
/// package's version, then the commit's first 8 hex digits and its day.
#[test]
fn the_version_line_names_the_commit_and_its_day() {
    let sha = "5eed1e550a1b2c3d4e5f60718293a4b5c6d7e8f9";
    let json = format!(
        "{{\"commit\":\"{sha}\",\"date\":\"2026-11-07T22:03:46+01:00\",\"dirty\":false}}\n"
    );
    assert_eq!(
        version_line("0.1.0", json.as_bytes()),
        "remo-proxy 0.1.0 (5eed1e55 2026-11-07)"
    );
    let dirty = json.replace("false", "true");
    assert_eq!(
        version_line("0.1.0", dirty.as_bytes()),
        "remo-proxy 0.1.0 (5eed1e55 2026-11-07, with local changes)"
    );
}

/// A build with no commit (a tree outside its repository, the placeholder
/// assets' empty file, anything unreadable) names none: nothing is claimed.
#[test]
fn the_version_line_claims_no_commit_it_was_not_given() {
    for json in [
        "",
        "{\"commit\":null,\"date\":null,\"dirty\":false}\n",
        "{\"commit\":\"5eed1e55\",\"date\":\"2026-11-07T22:03:46+01:00\",\"dirty\":false}",
        "{\"commit\":\"zz1da939df5fe734d80ae81edab265e4cdcd6fb1\",\"date\":\"2026-11-07\",\"dirty\":false}",
        "not json",
    ] {
        assert_eq!(version_line("0.1.0", json.as_bytes()), "remo-proxy 0.1.0", "{json:?}");
    }
    // A commit with no readable day still names the commit.
    let no_day =
        "{\"commit\":\"5eed1e550a1b2c3d4e5f60718293a4b5c6d7e8f9\",\"date\":null,\"dirty\":false}";
    assert_eq!(
        version_line("0.1.0", no_day.as_bytes()),
        "remo-proxy 0.1.0 (5eed1e55)"
    );
}
