//! Where the binary's web assets come from, and their compressed copies.
//!
//! `src/lib.rs` embeds the browser client with `include_bytes!`, so the
//! files have to exist at compile time and their directory has to be known
//! then too. This picks that directory and hands it over as
//! `REMO_ASSET_DIR`, and fails the build with an explanation when the
//! assets are not there, because the alternative is a relay that serves a
//! page it cannot render.
//!
//! It writes each file as it is served under `OUT_DIR` and hands that
//! directory over as `REMO_ASSET_DIR`: the page, its modules, the workers
//! and the wasm's glue with every whole line that is only a comment blanked
//! (`strip_comment_lines`, RD-2 of docs/audit/2026-11-06-release-review/),
//! every other file as it is. Then a brotli and a gzip copy of each, under
//! `OUT_DIR` too, handed over as `REMO_COMPRESSED_DIR`, for the proxy to
//! send whichever a request's Accept-Encoding takes. Compressed here, once
//! a build, they cost a request nothing, so they can be compressed as small
//! as the encoders go. The page's policy is made from the page as served.
//!
//! A build script is its own crate root, so `lib.rs`'s lint attributes do
//! not reach here; `missing_docs` is repeated below rather than assumed.
#![warn(missing_docs)]

use std::env;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

/// The files `src/lib.rs` embeds, as paths inside the asset directory.
///
/// `make` copies them from `static/` into `assets/`, and the names are the
/// ones wasm-pack is given with `--out-name rdp_wasm`. A new static file
/// needs the four edits CLAUDE.md lists ("Browser page"): an entry here, a
/// copy rule in the Makefile plus the file in `PROXY_ASSETS`, and a route
/// with its `serve_*` function in `src/lib.rs`; all four, or the page loads
/// without it.
pub const ASSETS: [&str; 18] = [
    "index.html",
    "input.mjs",
    "store.mjs",
    "sw.js",
    "video-worker.mjs",
    "devices.mjs",
    "mic-worklet.mjs",
    "version.json",
    "favicon.ico",
    "robot-at-laptop.webp",
    "robot-flying.webp",
    "robot-reconnecting.webp",
    "robot-saved.webp",
    "robot-error.webp",
    "robot-peeking.webp",
    "third-party-notices.txt",
    "pkg/rdp_wasm.js",
    "pkg/rdp_wasm_bg.wasm",
];

/// The directory `src/lib.rs` embeds the web assets from.
#[derive(Debug)]
pub enum AssetDir {
    /// The real client, built by `make` from wasm-pack's output.
    Assets(PathBuf),
    /// Empty stand-ins, so the crate compiles without wasm-pack.
    Placeholders(PathBuf),
}

/// Choose the directory the binary embeds its web assets from.
///
/// Normal case: `assets/`, produced by `make` from the wasm-pack build.
/// When one of them is missing and `placeholders` is given (that is, with
/// `REMO_ALLOW_MISSING_ASSETS=1`, used by `make lint` / `make test`), empty
/// files are written there instead. `placeholders` is under `OUT_DIR`, so they
/// never touch `assets/` and nothing built from that directory can carry them.
pub fn asset_dir(assets: &Path, placeholders: Option<&Path>) -> Result<AssetDir, String> {
    if ASSETS.iter().all(|a| assets.join(a).exists()) {
        let dir = fs::canonicalize(assets)
            .map_err(|e| format!("cannot read {}: {e}", assets.display()))?;
        return Ok(AssetDir::Assets(dir));
    }

    let Some(placeholders) = placeholders else {
        return Err("\n\nERROR: remo-proxy/assets is incomplete.\n\
             Do not run `cargo build -p remo-proxy` directly.\n\
             Use `make proxy` or `make install`, which build the WASM assets first,\n\
             or set REMO_ALLOW_MISSING_ASSETS=1 for lint/test-only builds.\n"
            .to_string());
    };
    for asset in ASSETS {
        write_file(&placeholders.join(asset), b"")?;
    }
    Ok(AssetDir::Placeholders(placeholders.to_path_buf()))
}

/// Write a brotli and a gzip copy of each of `ASSETS` in `dir` into `out`,
/// as `<asset>.br` and `<asset>.gz`: what `src/lib.rs` embeds from
/// `REMO_COMPRESSED_DIR` beside each file. Placeholders are compressed
/// like the real files, so a build that embeds them needs nothing more.
pub fn write_compressed(dir: &Path, out: &Path) -> Result<(), String> {
    for asset in ASSETS {
        let path = dir.join(asset);
        let file = fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        write_file(&out.join(format!("{asset}.br")), &brotli_compressed(&file)?)?;
        write_file(&out.join(format!("{asset}.gz")), &gzip_compressed(&file)?)?;
    }
    Ok(())
}

/// Brotli (RFC 7932) at its smallest: quality 11, the encoder's slowest,
/// and a 4 MiB window (lgwin 22, the brotli library's default), which every
/// browser decodes. The file is in memory, so the encoder's reads and
/// writes cannot fail; the error is mapped rather than unwrapped all the
/// same.
fn brotli_compressed(file: &[u8]) -> Result<Vec<u8>, String> {
    let params = brotli::enc::BrotliEncoderParams {
        quality: 11,
        lgwin: 22,
        ..Default::default()
    };
    let mut out = Vec::new();
    brotli::BrotliCompress(&mut &file[..], &mut out, &params)
        .map_err(|e| format!("brotli: {e}"))?;
    Ok(out)
}

/// gzip (RFC 1952) at level 9, for a client that takes gzip but not
/// brotli. flate2 writes no file name and a zero modification time, so the
/// copy depends on the file alone.
fn gzip_compressed(file: &[u8]) -> Result<Vec<u8>, String> {
    let mut encoder = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::best());
    encoder.write_all(file).map_err(|e| format!("gzip: {e}"))?;
    encoder.finish().map_err(|e| format!("gzip: {e}"))
}

fn write_file(path: &Path, contents: &[u8]) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    }
    fs::write(path, contents).map_err(|e| format!("cannot write {}: {e}", path.display()))
}

/// The bodies of every `<tag>...</tag>` in `html` whose opening tag names
/// no `src`: the page's inline script and style, byte for byte, which
/// `hash_source` hashes as the browser does (CSP3 section 6.7.1.2: the
/// element's text, its line ends the parser's). A block without its closing
/// tag is not a block.
pub fn inline_blocks<'a>(html: &'a [u8], tag: &str) -> Vec<&'a [u8]> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut blocks = Vec::new();
    let mut from = 0;
    while let Some(at) = find(html, from, open.as_bytes()) {
        let tag_start = at + open.len();
        // `<script` and not `<scripts`: the name ends the tag or an attribute follows.
        match html.get(tag_start) {
            Some(b'>') | Some(b' ') | Some(b'\n') | Some(b'\t') => {}
            _ => {
                from = tag_start;
                continue;
            }
        }
        let Some(tag_end) = find(html, tag_start, b">") else {
            break;
        };
        let body_start = tag_end + 1;
        let Some(end) = find(html, body_start, close.as_bytes()) else {
            break;
        };
        if !has_src(&html[tag_start..tag_end]) {
            blocks.push(&html[body_start..end]);
        }
        from = end + close.len();
    }
    blocks
}

/// Whether an opening tag's attributes name a `src`: a script fetched by URL,
/// which `'self'` allows and no hash describes.
fn has_src(attributes: &[u8]) -> bool {
    attributes
        .split(|&b| b == b' ' || b == b'\n' || b == b'\t')
        .any(|word| word.starts_with(b"src="))
}

fn find(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window == needle)
        .map(|at| from + at)
}

/// `'sha256-<base64>'`, the CSP3 hash source of `block` (section 6.7.1.2),
/// whose text is the element's as the parser has it: HTML's input
/// preprocessing (13.2.3.5) makes every CR LF and every lone CR a LF before
/// the tokenizer runs, so a page with CR LF line ends is hashed with LF
/// ones, or its policy blocks its own scripts (T1-13 of
/// docs/audit/2026-11-06-release-review/).
fn hash_source(block: &[u8]) -> String {
    use sha2::Digest as _;
    let mut text = Vec::with_capacity(block.len());
    let mut bytes = block.iter().peekable();
    while let Some(&b) = bytes.next() {
        if b == b'\r' {
            bytes.next_if_eq(&&b'\n');
            text.push(b'\n');
        } else {
            text.push(b);
        }
    }
    format!(
        "'sha256-{}'",
        remo_spki::base64(&sha2::Sha256::digest(&text))
    )
}

/// The page's Content-Security-Policy, from the page itself (D-2,
/// docs/audit/2026-10-30-full-review/): its own origin for everything it
/// loads (the modules, the worker, the service worker, the WebSocket and the
/// version file), its inline script and style by their hashes, so an edit
/// of the page changes the policy with it, `'wasm-unsafe-eval'` for the
/// module's WebAssembly, `data:` images for the cursors it draws, and no
/// plugins, no base, no form submission that navigates and no framing. An
/// `'unsafe-inline'` would let a line of script injected into the page run;
/// a hash lets only the page's own.
///
/// `form-action 'none'` (RD-17 of docs/audit/2026-11-06-release-review/):
/// the card's form says `method="dialog"`, so a press of Connect or Enter
/// before the page's script has taken the form navigates nowhere, but a
/// browser that does not know the method (Safari before 15.4, Firefox
/// before 98) submits it as a GET, the password in the address. CSP 2's
/// directive refuses that navigation there, and leaves alone a dialog
/// submission, which is no navigation (HTML's form submission algorithm
/// returns for it before it plans one).
pub fn page_policy(html: &[u8]) -> String {
    let scripts: Vec<String> = inline_blocks(html, "script")
        .into_iter()
        .map(hash_source)
        .collect();
    let styles: Vec<String> = inline_blocks(html, "style")
        .into_iter()
        .map(hash_source)
        .collect();
    let sources = |hashes: &[String], fallback: &str| {
        if hashes.is_empty() {
            fallback.to_string()
        } else {
            hashes.join(" ")
        }
    };
    format!(
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval' {}; style-src {}; img-src 'self' data:; object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        sources(&scripts, "'none'").replace("'none'", "").trim(),
        sources(&styles, "'none'"),
    )
    .replace("'wasm-unsafe-eval' ;", "'wasm-unsafe-eval';")
}

/// The files served with their comment lines blanked (RD-2 of
/// docs/audit/2026-11-06-release-review/, P-17), and
/// what each is written in: the page, its two modules, the service worker,
/// the video worker and wasm-bindgen's glue, whose comments were 52 to 66 %
/// of their brotli bytes, sent on every visit (`Cache-Control: no-store`),
/// and the device engines and the microphone's worklet
/// (docs/design/2026-12-03-camera-microphone-and-usb.md), written the same
/// way.
pub const STRIPPED: [(&str, Language); 8] = [
    ("index.html", Language::Html),
    ("input.mjs", Language::Js),
    ("store.mjs", Language::Js),
    ("sw.js", Language::Js),
    ("video-worker.mjs", Language::Js),
    ("devices.mjs", Language::Js),
    ("mic-worklet.mjs", Language::Js),
    ("pkg/rdp_wasm.js", Language::Js),
];

/// What a served text file is written in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    /// HTML, with its inline scripts in JavaScript and its styles in CSS.
    Html,
    /// JavaScript, a module or a classic script.
    Js,
}

/// Why a file's comment lines cannot be blanked: something the stripper
/// cannot classify for certain, where it is, which fails the build.
#[derive(Debug)]
pub struct StripError {
    /// The line, from 1.
    pub line: usize,
    /// The byte in the line, from 1.
    pub column: usize,
    /// What was found, in words.
    pub what: String,
}

impl std::fmt::Display for StripError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "line {}, column {}: {}",
            self.line, self.column, self.what
        )
    }
}

/// What a byte of a served text file is: part of a comment, white space
/// outside one, or anything else (code, markup, text, a literal).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Class {
    Space,
    Comment,
    Code,
}

/// A file's bytes, each classified, and its comments as byte ranges.
struct Classified {
    classes: Vec<Class>,
    comments: Vec<(usize, usize)>,
}

/// A refusal at a byte offset, before its line and column are worked out.
struct Refusal {
    at: usize,
    what: String,
}

fn refuse<T>(at: usize, what: impl Into<String>) -> Result<T, Refusal> {
    Err(Refusal {
        at,
        what: what.into(),
    })
}

impl Classified {
    fn mark(&mut self, from: usize, to: usize, class: Class) {
        for c in &mut self.classes[from..to] {
            *c = class;
        }
    }

    fn comment(&mut self, from: usize, to: usize) {
        self.mark(from, to, Class::Comment);
        self.comments.push((from, to));
    }
}

/// `source` with every whole line that is only a comment made empty, its
/// line break kept, and nothing else changed: a line with code and a
/// comment stays whole, and so does every line a comment touches where
/// one of them holds code, since blanking part of a comment would leave
/// the rest of it as code. So the file keeps its line numbers, and a line a
/// browser reports is the source's.
///
/// The lexers refuse rather than guess: anything they cannot classify for
/// certain (a string or template over more than one line, a `/` that may be
/// a division or begin a regular expression, an HTML construct whose
/// comments the parser reads otherwise) is a `StripError` naming where it
/// is, and the build fails on it.
pub fn strip_comment_lines(source: &[u8], language: Language) -> Result<Vec<u8>, StripError> {
    let classified = classify(source, language).map_err(|r| located(source, r))?;
    let lines = line_ranges(source);
    let blank = blankable(&lines, &classified);
    let mut out = Vec::with_capacity(source.len());
    for (n, &(from, to, next)) in lines.iter().enumerate() {
        if !blank[n] {
            out.extend_from_slice(&source[from..to]);
        }
        out.extend_from_slice(&source[to..next]);
    }
    Ok(out)
}

/// For each line of `source`, whether it holds a comment and nothing but
/// white space beside it: what `strip_comment_lines` blanks, but for a line
/// a comment ties to a line of code.
pub fn comment_only_lines(source: &[u8], language: Language) -> Result<Vec<bool>, StripError> {
    let classified = classify(source, language).map_err(|r| located(source, r))?;
    Ok(comment_only(&line_ranges(source), &classified))
}

/// Each line as (its first byte, the end of its text, the start of the next
/// line): the text ends before its LF, and before the CR of a CR LF.
fn line_ranges(source: &[u8]) -> Vec<(usize, usize, usize)> {
    let mut lines = Vec::new();
    let mut from = 0;
    loop {
        match source[from..].iter().position(|&b| b == b'\n') {
            Some(lf) => {
                let lf = from + lf;
                let to = if lf > from && source[lf - 1] == b'\r' {
                    lf - 1
                } else {
                    lf
                };
                lines.push((from, to, lf + 1));
                from = lf + 1;
            }
            None => {
                lines.push((from, source.len(), source.len()));
                return lines;
            }
        }
    }
}

fn comment_only(lines: &[(usize, usize, usize)], classified: &Classified) -> Vec<bool> {
    lines
        .iter()
        .map(|&(from, to, _)| {
            let text = &classified.classes[from..to];
            text.contains(&Class::Comment) && !text.contains(&Class::Code)
        })
        .collect()
}

/// The lines to blank: the comment-only ones, less every line of a comment
/// that touches a line kept, until no more change. A line is kept for
/// holding code, or for a comment kept that it shares; an empty line inside
/// a comment holds neither, so it keeps nothing (T1-12 of
/// docs/audit/2026-11-06-release-review/).
fn blankable(lines: &[(usize, usize, usize)], classified: &Classified) -> Vec<bool> {
    let mut blank = comment_only(lines, classified);
    let mut kept: Vec<bool> = lines
        .iter()
        .map(|&(from, to, _)| classified.classes[from..to].contains(&Class::Code))
        .collect();
    let line_of = |at: usize| lines.partition_point(|&(_, _, next)| next <= at);
    let spans: Vec<(usize, usize)> = classified
        .comments
        .iter()
        .map(|&(from, to)| (line_of(from), line_of(to.saturating_sub(1).max(from))))
        .collect();
    loop {
        let mut changed = false;
        for &(first, last) in &spans {
            if (first..=last).any(|n| kept[n]) && (first..=last).any(|n| blank[n]) {
                for n in first..=last {
                    blank[n] = false;
                    kept[n] = true;
                }
                changed = true;
            }
        }
        if !changed {
            return blank;
        }
    }
}

fn located(source: &[u8], refusal: Refusal) -> StripError {
    let before = &source[..refusal.at.min(source.len())];
    let line_start = before
        .iter()
        .rposition(|&b| b == b'\n')
        .map_or(0, |lf| lf + 1);
    StripError {
        line: before.iter().filter(|&&b| b == b'\n').count() + 1,
        column: before.len() - line_start + 1,
        what: refusal.what,
    }
}

fn classify(source: &[u8], language: Language) -> Result<Classified, Refusal> {
    let mut classified = Classified {
        classes: vec![Class::Code; source.len()],
        comments: Vec::new(),
    };
    match language {
        Language::Js => {
            if source.starts_with(b"#!") {
                return refuse(0, "a hashbang line");
            }
            lex_js(source, 0, source.len(), &mut classified)?;
        }
        Language::Html => lex_html(source, &mut classified)?,
    }
    Ok(classified)
}

/// Marks white space at `at` as such and says how long it is: a space,
/// tab, vertical tab, form feed or line feed, or a CR LF. A CR alone is a
/// line break to JavaScript and to HTML but not to the line count here.
fn white_space(src: &[u8], at: usize, out: &mut Classified) -> Result<Option<usize>, Refusal> {
    let n = match src[at] {
        b' ' | b'\t' | b'\n' | 0x0b | 0x0c => 1,
        b'\r' if src.get(at + 1) == Some(&b'\n') => 2,
        b'\r' => return refuse(at, "a carriage return not followed by a line feed"),
        _ => return Ok(None),
    };
    out.mark(at, at + n, Class::Space);
    Ok(Some(n))
}

fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_' || b == b'$'
}

fn is_ident_part(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_' || b == b'$'
}

/// What came before, as much as tells a `/` that divides from one that
/// begins a regular expression.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Prev {
    /// The start of the script: an expression may begin.
    Start,
    /// A value ends here: a number, a string, a template, a regular
    /// expression, a name, a `]`, or a `)` of a call or a group.
    Value,
    /// A punctuator after which an expression begins.
    Operator,
    /// A keyword after which an expression begins (`return`, `typeof`).
    Keyword,
    /// `if`, `while`, `for` or `with`, whose `(` is then remembered.
    ParenKeyword,
    /// A `)` closing what `if`, `while`, `for` or `with` opened, after which
    /// a statement, a regular expression among them, may begin.
    KeywordParen,
    /// A `}`: the end of a block, after which a regular expression may
    /// begin, or of an object or a function expression, after which `/`
    /// divides; only a parser tells which.
    Brace,
    /// A `++` or `--`: after a value a `/` then divides, and before one it
    /// begins no valid script, but only a parser tells which.
    Increment,
    /// A `.` or `?.`: a property's name follows.
    Dot,
    /// A word that is a keyword in some places and a name in others
    /// (`of`, `yield`, `await`, `let`, `async`, `get`, `set`, `static`),
    /// at the byte range given.
    Contextual(usize, usize),
    /// `break`, `continue` or `debugger`, at the byte range given: a label
    /// or the statement's end follows, and a `/` after one begins no valid
    /// script on its line and a regular expression after a line break.
    Ends(usize, usize),
}

/// What a bracket opened, and where.
#[derive(Debug, Clone, Copy)]
enum Open {
    Paren { keyword: bool, at: usize },
    Bracket { at: usize },
    Brace { at: usize },
    Template { at: usize },
}

/// Lexes the JavaScript in `src[from..to]` into `out`: its comments as such,
/// its white space as such, everything else as code.
fn lex_js(src: &[u8], from: usize, to: usize, out: &mut Classified) -> Result<(), Refusal> {
    if let Some(at) = (from..to).find(|&i| {
        src[i..to].starts_with("\u{2028}".as_bytes())
            || src[i..to].starts_with("\u{2029}".as_bytes())
    }) {
        return refuse(at, "a line or paragraph separator (U+2028, U+2029), which JavaScript counts as a line break");
    }
    let mut pos = from;
    let mut prev = Prev::Start;
    let mut stack: Vec<Open> = Vec::new();
    let mut line_has_code = false;
    while pos < to {
        let b = src[pos];
        if let Some(n) = white_space(&src[..to], pos, out)? {
            if b == b'\n' || b == b'\r' {
                if stack.iter().any(|o| matches!(o, Open::Template { .. })) {
                    return refuse(pos, "a template literal over more than one line");
                }
                line_has_code = false;
            }
            pos += n;
            continue;
        }
        if src[pos..to].starts_with(b"//") {
            let end = src[pos..to]
                .iter()
                .position(|&c| c == b'\n')
                .map_or(to, |n| pos + n);
            let end = if end > pos && src[end - 1] == b'\r' {
                end - 1
            } else {
                end
            };
            if let Some(cr) = src[pos..end].iter().position(|&c| c == b'\r') {
                return refuse(pos + cr, "a carriage return not followed by a line feed");
            }
            out.comment(pos, end);
            pos = end;
            continue;
        }
        if src[pos..to].starts_with(b"/*") {
            let Some(close) = find(&src[..to], pos + 2, b"*/") else {
                return refuse(pos, "an unterminated comment");
            };
            // A comment over lines is a line break (ECMA-262 12.4), for
            // what may follow one as for `-->`.
            if src[pos..close].contains(&b'\n') {
                line_has_code = false;
            }
            out.comment(pos, close + 2);
            pos = close + 2;
            continue;
        }
        if src[pos..to].starts_with(b"<!--") {
            return refuse(
                pos,
                "`<!--` in a script, where an old browser reads an HTML comment",
            );
        }
        if !line_has_code && src[pos..to].starts_with(b"-->") {
            return refuse(
                pos,
                "`-->` at a line's start in a script, where an old browser reads an HTML comment",
            );
        }
        let first_on_line = !line_has_code;
        line_has_code = true;
        let start = pos;
        match b {
            b'\'' | b'"' => {
                pos += 1;
                loop {
                    match src.get(pos).filter(|_| pos < to) {
                        None | Some(b'\n') | Some(b'\r') => {
                            return refuse(start, "a string not closed on its line");
                        }
                        Some(b'\\') => {
                            if matches!(src.get(pos + 1), Some(b'\n') | Some(b'\r'))
                                || pos + 1 >= to
                            {
                                return refuse(start, "a line continuation in a string");
                            }
                            pos += 2;
                        }
                        Some(&c) if c == b => {
                            pos += 1;
                            break;
                        }
                        Some(_) => pos += 1,
                    }
                }
                prev = Prev::Value;
            }
            b'`' => {
                pos = template_part(src, pos + 1, to, start, &mut stack, &mut prev)?;
            }
            b'/' => {
                let regex = match prev {
                    Prev::Start | Prev::Operator | Prev::Keyword => true,
                    // A line break may end the statement a value ends
                    // (ECMA-262 12.10), and the `/` then begins a regular
                    // expression: only a parser tells (T1-10 of
                    // docs/audit/2026-11-06-release-review/).
                    Prev::Value if first_on_line => {
                        return refuse(pos, "a `/` first on its line after a value, which may divide or, the line break ending a statement, begin a regular expression: put a division's `/` at the end of the line before");
                    }
                    Prev::Value | Prev::ParenKeyword => false,
                    Prev::KeywordParen => {
                        return refuse(pos, "a `/` after the `)` of if, while, for or with, which may divide or begin a regular expression");
                    }
                    Prev::Brace => {
                        return refuse(
                            pos,
                            "a `/` after `}`, which may divide or begin a regular expression",
                        );
                    }
                    Prev::Increment => {
                        return refuse(pos, "a `/` after `++` or `--`, which may divide or begin a regular expression");
                    }
                    Prev::Dot => return refuse(pos, "a `/` after `.`"),
                    Prev::Contextual(a, z) => {
                        return refuse(
                            pos,
                            format!(
                                "a `/` after `{}`, which may be a name or a keyword",
                                String::from_utf8_lossy(&src[a..z])
                            ),
                        );
                    }
                    Prev::Ends(a, z) => {
                        return refuse(
                            pos,
                            format!(
                                "a `/` after `{}`, which ends its statement",
                                String::from_utf8_lossy(&src[a..z])
                            ),
                        );
                    }
                };
                if regex {
                    pos += 1;
                    let mut class = false;
                    loop {
                        match src.get(pos).filter(|_| pos < to) {
                            None | Some(b'\n') | Some(b'\r') => {
                                return refuse(start, "an unterminated regular expression");
                            }
                            Some(b'\\') => {
                                if matches!(src.get(pos + 1), Some(b'\n') | Some(b'\r'))
                                    || pos + 1 >= to
                                {
                                    return refuse(start, "an unterminated regular expression");
                                }
                                pos += 2;
                            }
                            Some(b'[') => {
                                class = true;
                                pos += 1;
                            }
                            Some(b']') => {
                                class = false;
                                pos += 1;
                            }
                            Some(b'/') if !class => {
                                pos += 1;
                                break;
                            }
                            Some(_) => pos += 1,
                        }
                    }
                    while pos < to && src[pos].is_ascii_alphabetic() {
                        pos += 1;
                    }
                    prev = Prev::Value;
                } else {
                    pos += if src.get(pos + 1) == Some(&b'=') && pos + 1 < to {
                        2
                    } else {
                        1
                    };
                    prev = Prev::Operator;
                }
            }
            b'0'..=b'9' => {
                pos = number_end(src, pos, to);
                prev = Prev::Value;
            }
            b'.' if src.get(pos + 1).is_some_and(u8::is_ascii_digit) && pos + 1 < to => {
                pos = number_end(src, pos, to);
                prev = Prev::Value;
            }
            b'#' if src.get(pos + 1).is_some_and(|&c| is_ident_start(c)) && pos + 1 < to => {
                pos += 1;
                while pos < to && is_ident_part(src[pos]) {
                    pos += 1;
                }
                prev = Prev::Value;
            }
            c if is_ident_start(c) => {
                while pos < to && is_ident_part(src[pos]) {
                    pos += 1;
                }
                prev = if prev == Prev::Dot {
                    Prev::Value
                } else {
                    match &src[start..pos] {
                        b"return" | b"typeof" | b"instanceof" | b"in" | b"new" | b"delete"
                        | b"void" | b"throw" | b"case" | b"do" | b"else" | b"default"
                        | b"extends" => Prev::Keyword,
                        b"if" | b"while" | b"for" | b"with" => Prev::ParenKeyword,
                        // `for await (`: the `(` is still for's.
                        b"await" if prev == Prev::ParenKeyword => Prev::ParenKeyword,
                        b"break" | b"continue" | b"debugger" => Prev::Ends(start, pos),
                        b"of" | b"yield" | b"await" | b"let" | b"async" | b"get" | b"set"
                        | b"static" => Prev::Contextual(start, pos),
                        _ => Prev::Value,
                    }
                };
            }
            b'\\' => return refuse(pos, "an escape in a name"),
            c if !c.is_ascii() => return refuse(pos, "a character outside ASCII in code"),
            b'(' => {
                stack.push(Open::Paren {
                    keyword: prev == Prev::ParenKeyword,
                    at: pos,
                });
                pos += 1;
                prev = Prev::Operator;
            }
            b')' => {
                let Some(Open::Paren { keyword, .. }) = stack.pop() else {
                    return refuse(pos, "a `)` that closes no `(`");
                };
                pos += 1;
                prev = if keyword {
                    Prev::KeywordParen
                } else {
                    Prev::Value
                };
            }
            b'[' => {
                stack.push(Open::Bracket { at: pos });
                pos += 1;
                prev = Prev::Operator;
            }
            b']' => {
                let Some(Open::Bracket { .. }) = stack.pop() else {
                    return refuse(pos, "a `]` that closes no `[`");
                };
                pos += 1;
                prev = Prev::Value;
            }
            b'{' => {
                stack.push(Open::Brace { at: pos });
                pos += 1;
                prev = Prev::Operator;
            }
            b'}' => match stack.pop() {
                Some(Open::Brace { .. }) => {
                    pos += 1;
                    prev = Prev::Brace;
                }
                Some(Open::Template { at }) => {
                    pos = template_part(src, pos + 1, to, at, &mut stack, &mut prev)?;
                }
                _ => return refuse(pos, "a `}` that closes no `{`"),
            },
            // The other punctuators, a byte at a time but for the four whose
            // reading tells what a `/` after them is: every other one, `=>`
            // and `>>>=` and the rest, is followed by an expression.
            c if b";,<>+-*%&|^!~?:=.@".contains(&c) => {
                let rest = &src[pos..to];
                let (n, after) = if rest.starts_with(b"++") || rest.starts_with(b"--") {
                    (2, Prev::Increment)
                } else if rest.starts_with(b"...") {
                    (3, Prev::Operator)
                } else if rest.starts_with(b"?.") && !rest.get(2).is_some_and(u8::is_ascii_digit) {
                    (2, Prev::Dot)
                } else if c == b'.' {
                    (1, Prev::Dot)
                } else {
                    (1, Prev::Operator)
                };
                pos += n;
                prev = after;
            }
            _ => {
                return refuse(
                    pos,
                    format!("a `{}` this cannot place", char::from(b).escape_default()),
                );
            }
        }
        out.mark(start, pos, Class::Code);
    }
    match stack.last() {
        None => Ok(()),
        Some(Open::Paren { at, .. }) => refuse(*at, "a `(` never closed"),
        Some(Open::Bracket { at }) => refuse(*at, "a `[` never closed"),
        Some(Open::Brace { at }) => refuse(*at, "a `{` never closed"),
        Some(Open::Template { at }) => refuse(*at, "a template literal never closed"),
    }
}

/// Scans a template literal's text from `pos` to its end or its next `${`,
/// which it pushes; `start` is where the literal began, for a refusal.
fn template_part(
    src: &[u8],
    mut pos: usize,
    to: usize,
    start: usize,
    stack: &mut Vec<Open>,
    prev: &mut Prev,
) -> Result<usize, Refusal> {
    loop {
        match src.get(pos).filter(|_| pos < to) {
            None => return refuse(start, "a template literal never closed"),
            Some(b'\n') | Some(b'\r') => {
                return refuse(pos, "a template literal over more than one line");
            }
            Some(b'\\') => {
                if matches!(src.get(pos + 1), Some(b'\n') | Some(b'\r')) || pos + 1 >= to {
                    return refuse(pos, "a template literal over more than one line");
                }
                pos += 2;
            }
            Some(b'`') => {
                *prev = Prev::Value;
                return Ok(pos + 1);
            }
            Some(b'$') if src.get(pos + 1) == Some(&b'{') && pos + 1 < to => {
                stack.push(Open::Template { at: start });
                *prev = Prev::Operator;
                return Ok(pos + 2);
            }
            Some(_) => pos += 1,
        }
    }
}

/// The end of the number at `pos`: digits, letters (a radix, an exponent,
/// a BigInt's `n`), `_`, `.`, and the sign of a decimal exponent.
fn number_end(src: &[u8], mut pos: usize, to: usize) -> usize {
    let hex = src[pos..to].len() > 1 && src[pos] == b'0' && matches!(src[pos + 1], b'x' | b'X');
    while pos < to {
        let c = src[pos];
        if c.is_ascii_alphanumeric() || c == b'_' || c == b'.' {
            pos += 1;
            if !hex && matches!(c, b'e' | b'E') && pos < to && matches!(src[pos], b'+' | b'-') {
                pos += 1;
            }
        } else {
            break;
        }
    }
    pos
}

/// Lexes the CSS in `src[from..to]`, an inline style's text, into `out`.
fn lex_css(src: &[u8], from: usize, to: usize, out: &mut Classified) -> Result<(), Refusal> {
    let mut pos = from;
    while pos < to {
        if let Some(n) = white_space(&src[..to], pos, out)? {
            pos += n;
            continue;
        }
        if src[pos..to].starts_with(b"/*") {
            let Some(close) = find(&src[..to], pos + 2, b"*/") else {
                return refuse(pos, "an unterminated comment");
            };
            out.comment(pos, close + 2);
            pos = close + 2;
            continue;
        }
        let start = pos;
        match src[pos] {
            quote @ (b'"' | b'\'') => {
                pos += 1;
                loop {
                    match src.get(pos).filter(|_| pos < to) {
                        None | Some(b'\n') | Some(b'\r') | Some(0x0c) => {
                            return refuse(start, "a string not closed on its line");
                        }
                        Some(b'\\') => {
                            if matches!(src.get(pos + 1), Some(b'\n') | Some(b'\r') | Some(0x0c))
                                || pos + 1 >= to
                            {
                                return refuse(start, "a line continuation in a string");
                            }
                            pos += 2;
                        }
                        Some(&c) if c == quote => {
                            pos += 1;
                            break;
                        }
                        Some(_) => pos += 1,
                    }
                }
            }
            b'\\' => {
                if matches!(src.get(pos + 1), Some(b'\n') | Some(b'\r') | Some(0x0c))
                    || pos + 1 >= to
                {
                    return refuse(pos, "an escape before a line break");
                }
                pos += 2;
            }
            b'u' | b'U'
                if src[pos..to].len() >= 4
                    && src[pos..pos + 4].eq_ignore_ascii_case(b"url(")
                    && (pos == from
                        || !(src[pos - 1].is_ascii_alphanumeric()
                            || src[pos - 1] == b'-'
                            || src[pos - 1] == b'_')) =>
            {
                pos += 4;
                while pos < to && matches!(src[pos], b' ' | b'\t') {
                    pos += 1;
                }
                if pos < to && !matches!(src[pos], b'"' | b'\'') {
                    // An unquoted URL is one token, comments and all, to
                    // its `)`.
                    loop {
                        match src.get(pos).filter(|_| pos < to) {
                            None | Some(b'\n') | Some(b'\r') => {
                                return refuse(start, "a line break inside an unquoted url(");
                            }
                            Some(b'\\') => pos += 2,
                            Some(b')') => {
                                pos += 1;
                                break;
                            }
                            Some(_) if src[pos..to].starts_with(b"/*") => {
                                return refuse(start, "a `/*` inside an unquoted url(");
                            }
                            Some(_) => pos += 1,
                        }
                    }
                }
            }
            _ => pos += 1,
        }
        out.mark(start, pos.min(to), Class::Code);
    }
    Ok(())
}

/// Where `needle` starts at or after `from`, its case aside.
fn find_ci(haystack: &[u8], from: usize, needle: &[u8]) -> Option<usize> {
    haystack
        .get(from..)?
        .windows(needle.len())
        .position(|window| window.eq_ignore_ascii_case(needle))
        .map(|at| from + at)
}

/// A start or end tag, as `tag` reads it.
struct Tag {
    /// The byte after its `>`.
    end: usize,
    /// Its name, in lower case.
    name: String,
    /// Its attributes, their names in lower case.
    attributes: Vec<(String, String)>,
    /// Whether it ends `/>`.
    closes_itself: bool,
}

/// The start or end tag at `pos`, its `<`.
fn tag(src: &[u8], pos: usize) -> Result<Tag, Refusal> {
    let mut i = pos + 1;
    if src.get(i) == Some(&b'/') {
        i += 1;
    }
    // The name runs to white space, `/` or `>` (HTML 13.2.5.8), so that
    // `<script.x>` is no <script>; a name of anything but letters, digits
    // and `-` is refused rather than placed (T1-11 of
    // docs/audit/2026-11-06-release-review/).
    let name_start = i;
    while i < src.len() && !matches!(src[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c | b'/' | b'>') {
        if !(src[i].is_ascii_alphanumeric() || src[i] == b'-') {
            return refuse(
                i,
                "a tag name with a character other than a letter, a digit or `-`",
            );
        }
        i += 1;
    }
    let name = String::from_utf8_lossy(&src[name_start..i]).to_ascii_lowercase();
    let mut attributes = Vec::new();
    loop {
        while i < src.len() && matches!(src[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
            i += 1;
        }
        match src.get(i) {
            None => return refuse(pos, format!("a <{name}> tag never closed")),
            Some(b'>') => {
                return Ok(Tag {
                    end: i + 1,
                    name,
                    attributes,
                    closes_itself: false,
                })
            }
            Some(b'/') if src.get(i + 1) == Some(&b'>') => {
                return Ok(Tag {
                    end: i + 2,
                    name,
                    attributes,
                    closes_itself: true,
                })
            }
            Some(b'/') => i += 1,
            Some(_) => {
                let attr_start = i;
                while i < src.len()
                    && !matches!(
                        src[i],
                        b' ' | b'\t' | b'\n' | b'\r' | 0x0c | b'=' | b'>' | b'/'
                    )
                {
                    if matches!(src[i], b'"' | b'\'' | b'<') {
                        return refuse(i, "a quote or `<` in an attribute's name");
                    }
                    i += 1;
                }
                let attr = String::from_utf8_lossy(&src[attr_start..i]).to_ascii_lowercase();
                let mut value = String::new();
                // White space may stand before the `=` (13.2.5.34) as after it.
                while i < src.len() && matches!(src[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                    i += 1;
                }
                if src.get(i) == Some(&b'=') {
                    i += 1;
                    while i < src.len() && matches!(src[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c) {
                        i += 1;
                    }
                    match src.get(i) {
                        Some(&q @ (b'"' | b'\'')) => {
                            let Some(close) = src[i + 1..].iter().position(|&c| c == q) else {
                                return refuse(i, "an attribute's value never closed");
                            };
                            value =
                                String::from_utf8_lossy(&src[i + 1..i + 1 + close]).into_owned();
                            i += close + 2;
                        }
                        _ => {
                            let value_start = i;
                            while i < src.len()
                                && !matches!(src[i], b' ' | b'\t' | b'\n' | b'\r' | 0x0c | b'>')
                            {
                                if matches!(src[i], b'"' | b'\'' | b'<' | b'=' | b'`') {
                                    return refuse(i, "a quote, `<`, `=` or backtick in an unquoted attribute value");
                                }
                                i += 1;
                            }
                            value = String::from_utf8_lossy(&src[value_start..i]).into_owned();
                        }
                    }
                }
                attributes.push((attr, value));
            }
        }
    }
}

/// Lexes an HTML page into `out`: its comments, its inline scripts as
/// JavaScript and its styles as CSS; tags, text and the text of a
/// `<textarea>` or `<title>` as code, and so the white space inside a
/// `<pre>` or `<listing>`, which is text there.
fn lex_html(src: &[u8], out: &mut Classified) -> Result<(), Refusal> {
    let mut pos = 0;
    let mut foreign = 0usize;
    let mut preformatted = 0usize;
    while pos < src.len() {
        if let Some(n) = white_space(src, pos, out)? {
            if preformatted > 0 {
                out.mark(pos, pos + n, Class::Code);
            }
            pos += n;
            continue;
        }
        let rest = &src[pos..];
        if rest.starts_with(b"<!--") {
            let after = pos + 4;
            if src[after..].starts_with(b">") || src[after..].starts_with(b"->") {
                return refuse(pos, "a comment closed as it opens (`<!-->` or `<!--->`)");
            }
            // `--!>` closes a comment too (HTML 13.2.5.52), wherever it
            // comes before the first `-->`.
            let close = find(src, after, b"-->");
            if let Some(bang) = find(src, after, b"--!>") {
                if close.is_none_or(|close| bang < close) {
                    return refuse(bang, "a comment closed by `--!>`");
                }
            }
            let Some(close) = close else {
                return refuse(pos, "an unterminated comment");
            };
            out.comment(pos, close + 3);
            pos = close + 3;
            continue;
        }
        if rest.len() >= 9 && rest[..9].eq_ignore_ascii_case(b"<!doctype") {
            let Some(end) = find(src, pos, b">") else {
                return refuse(pos, "a doctype never closed");
            };
            pos = end + 1;
            continue;
        }
        if rest.starts_with(b"<!") {
            return refuse(
                pos,
                "a markup declaration other than a comment or the doctype",
            );
        }
        if rest.starts_with(b"<?") {
            return refuse(pos, "`<?`, which HTML reads as a bogus comment");
        }
        // `</>` is dropped (13.2.5.7); `</` before anything but a letter
        // opens a bogus comment that runs to the next `>`.
        if rest.starts_with(b"</>") {
            pos += 3;
            continue;
        }
        if rest.starts_with(b"</") && !rest.get(2).is_some_and(u8::is_ascii_alphabetic) {
            return refuse(
                pos,
                "`</` before something other than a letter or `>`, which HTML reads as a bogus comment",
            );
        }
        let end_tag = rest.starts_with(b"</");
        let start_tag =
            rest.first() == Some(&b'<') && rest.get(1).is_some_and(u8::is_ascii_alphabetic);
        if !end_tag && !start_tag {
            pos += 1;
            continue;
        }
        let Tag {
            end: tag_end,
            name,
            attributes,
            closes_itself,
        } = tag(src, pos)?;
        if end_tag {
            match name.as_str() {
                "svg" | "math" => foreign = foreign.saturating_sub(1),
                "pre" | "listing" => preformatted = preformatted.saturating_sub(1),
                _ => {}
            }
            pos = tag_end;
            continue;
        }
        match name.as_str() {
            "script" | "style" | "textarea" | "title" => {
                if foreign > 0 && matches!(name.as_str(), "script" | "style") {
                    return refuse(
                        pos,
                        format!("a <{name}> inside <svg> or <math>, which HTML parses as markup"),
                    );
                }
                let close_tag = format!("</{name}");
                let mut from = tag_end;
                let close = loop {
                    let Some(at) = find_ci(src, from, close_tag.as_bytes()) else {
                        return refuse(pos, format!("a <{name}> never closed"));
                    };
                    if matches!(
                        src.get(at + close_tag.len()),
                        Some(b' ' | b'\t' | b'\n' | b'\r' | 0x0c | b'/' | b'>')
                    ) {
                        break at;
                    }
                    from = at + 1;
                };
                match name.as_str() {
                    "script" => {
                        // The type, else `text/` and the language, else
                        // JavaScript (HTML 4.12.1.1, its first of each
                        // attribute as the parser keeps it).
                        let attribute =
                            |n: &str| attributes.iter().find(|(a, _)| a == n).map(|(_, v)| v);
                        let (kind, said) = match (attribute("type"), attribute("language")) {
                            (Some(kind), _) => (kind.trim().to_ascii_lowercase(), ""),
                            (None, Some(language)) if !language.is_empty() => (
                                format!("text/{}", language.to_ascii_lowercase()),
                                " from its language attribute",
                            ),
                            _ => (String::new(), ""),
                        };
                        if !matches!(
                            kind.as_str(),
                            "" | "module"
                                | "text/javascript"
                                | "application/javascript"
                                | "text/ecmascript"
                                | "application/ecmascript"
                        ) {
                            return refuse(
                                pos,
                                format!("a <script> of type {kind}{said}, which is not JavaScript"),
                            );
                        }
                        if let Some(at) = find(&src[..close], tag_end, b"<!--") {
                            return refuse(at, "`<!--` inside a <script>, which changes where the HTML parser ends it");
                        }
                        lex_js(src, tag_end, close, out)?;
                    }
                    "style" => lex_css(src, tag_end, close, out)?,
                    _ => {}
                }
                pos = close;
            }
            "xmp" | "iframe" | "noembed" | "noframes" | "noscript" | "plaintext" => {
                return refuse(
                    pos,
                    format!("a <{name}>, whose text this cannot read for certain"),
                );
            }
            "svg" | "math" => {
                if !closes_itself {
                    foreign += 1;
                }
                pos = tag_end;
            }
            "pre" | "listing" => {
                preformatted += 1;
                pos = tag_end;
            }
            _ => pos = tag_end,
        }
    }
    Ok(())
}

/// Write every file of `ASSETS` from `dir` into `out` as the proxy serves
/// it: the files of `STRIPPED` with their comment lines blanked, the others
/// as they are. A file the stripper refuses fails the build, named.
pub fn write_served(dir: &Path, out: &Path) -> Result<(), String> {
    for asset in ASSETS {
        let path = dir.join(asset);
        let file = fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let served = match STRIPPED.iter().find(|(name, _)| *name == asset) {
            Some(&(_, language)) => strip_comment_lines(&file, language).map_err(|e| {
                // The glue is wasm-bindgen's output, written again by every
                // `make wasm`, so no line of it can be written another way
                // (T2-02 of docs/audit/2026-11-06-release-review/).
                let remedy = if asset == "pkg/rdp_wasm.js" {
                    "this file is wasm-bindgen's output, written again by every make wasm:\n\
                     teach strip_comment_lines the construct, with a case in\n\
                     remo-proxy/tests/build_script.rs and the new glue copied to\n\
                     tools/fixtures/rdp_wasm.js, or go back to the wasm-bindgen\n\
                     Cargo.lock had before."
                } else {
                    "write that line another way."
                };
                format!(
                    "\n\nERROR: cannot blank the comment lines of {asset} ({}): {e}.\n\
                     build.rs's strip_comment_lines refuses what it cannot read for certain\n\
                     (RD-2, docs/audit/2026-11-06-release-review/): {remedy}\n",
                    path.display()
                )
            })?,
            None => file,
        };
        write_file(&out.join(asset), &served)?;
    }
    Ok(())
}

/// `--version`'s line, as rustc's own is: `remo-proxy <version>`, then the
/// commit's first 8 hex digits and its day when version.json names them,
/// and whether the build had local changes. version.json is the Makefile's
/// own one-line object (`{"commit":…,"date":…,"dirty":…}`, the commit a
/// full hash or null), so a value is read up to its comma or brace; a
/// commit that is not 40 hex digits, or a file that is no such object,
/// names no commit, so nothing is claimed that the build was not given.
pub fn version_line(package_version: &str, version_json: &[u8]) -> String {
    let line = format!("remo-proxy {package_version}");
    let Ok(json) = std::str::from_utf8(version_json) else {
        return line;
    };
    let field = |name: &str| -> Option<&str> {
        let key = format!("\"{name}\":");
        let rest = &json[json.find(&key)? + key.len()..];
        Some(rest[..rest.find([',', '}'])?].trim())
    };
    let quoted = |value: &str| {
        value
            .strip_prefix('"')?
            .strip_suffix('"')
            .map(str::to_owned)
    };
    let Some(commit) = field("commit").and_then(quoted) else {
        return line;
    };
    if commit.len() != 40 || !commit.bytes().all(|b| b.is_ascii_hexdigit()) {
        return line;
    }
    let short = &commit[..8];
    let day = field("date")
        .and_then(quoted)
        .and_then(|date| date.get(..10).map(str::to_owned))
        .filter(|day| day.bytes().all(|b| b.is_ascii_digit() || b == b'-'));
    let dirty = field("dirty") == Some("true");
    let mut said = match day {
        Some(day) => format!("{short} {day}"),
        None => short.to_owned(),
    };
    if dirty {
        said.push_str(", with local changes");
    }
    format!("{line} ({said})")
}

fn main() {
    println!("cargo:rerun-if-env-changed=REMO_ALLOW_MISSING_ASSETS");
    let assets_dir = PathBuf::from("assets");
    for asset in ASSETS {
        println!(
            "cargo:rerun-if-changed={}",
            assets_dir.join(asset).display()
        );
    }

    let out_dir = PathBuf::from(env::var_os("OUT_DIR").expect("OUT_DIR set by cargo"));
    let placeholders = env::var_os("REMO_ALLOW_MISSING_ASSETS").map(|_| out_dir.join("assets"));
    let dir = match asset_dir(&assets_dir, placeholders.as_deref()) {
        Ok(AssetDir::Assets(dir)) => dir,
        Ok(AssetDir::Placeholders(dir)) => {
            println!("cargo:warning=remo-proxy: embedding empty placeholder assets (REMO_ALLOW_MISSING_ASSETS is set)");
            dir
        }
        Err(message) => panic!("{message}"),
    };

    // The files as served, their comment lines blanked, under OUT_DIR,
    // which is absolute, as `include_bytes!` needs it to be.
    let served = out_dir.join("served");
    if let Err(message) = write_served(&dir, &served) {
        panic!("{message}");
    }
    println!("cargo:rustc-env=REMO_ASSET_DIR={}", served.display());

    let compressed = out_dir.join("compressed");
    if let Err(message) = write_compressed(&served, &compressed) {
        panic!("{message}");
    }
    println!(
        "cargo:rustc-env=REMO_COMPRESSED_DIR={}",
        compressed.display()
    );
    // The page's policy, from the page as served (its placeholder, an
    // empty file, hashes nothing and gets a policy with no inline source).
    let index = fs::read(served.join("index.html")).expect("index.html was written above");
    println!("cargo:rustc-env=REMO_PAGE_CSP={}", page_policy(&index));
    let version = fs::read(served.join("version.json")).expect("version.json was written above");
    let package = env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION set by cargo");
    println!(
        "cargo:rustc-env=REMO_VERSION_LINE={}",
        version_line(&package, &version)
    );
}
