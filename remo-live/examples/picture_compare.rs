//! Compare two pictures of one screen, pixel by pixel: the test suite's
//! verdict on a hold (`docs/design/2026-11-17-the-test-suite.md`, 5; the
//! work is `support/pictures.rs`).
//!
//!   cargo run -p remo-live --example picture_compare -- OURS REFERENCE WIDTH HEIGHT
//!       [--bound LUMA,CHROMA] [--marks FILE]
//!
//! Each file is `WIDTH` x `HEIGHT` pixels of four bytes, red first for a
//! name ending `.rgba` (a canvas's) and blue first for one ending `.bgrx`
//! (FreeRDP's). Without `--bound` the two have to be equal; with it, a
//! pixel may differ by what two correct clients' H.264 does.
//!
//! One line on standard output, `key=value` pairs: `differ`, `failed`,
//! `differ_in` and `failed_in` (left,top,right,bottom, or `-`),
//! `worst_luma`, `worst_chroma`. `--marks FILE` writes a byte a pixel: 0
//! equal, 1 within the bound, 2 failed. Exit status 0 when the picture
//! passes, 1 when it does not, 2 for anything else.

#[path = "support/pictures.rs"]
mod pictures;

use pictures::{compare, rgb_first, Area, Bound, Picture};

fn fail(why: &str) -> ! {
    eprintln!("picture_compare: {why}");
    std::process::exit(2);
}

/// A picture file's pixels, red first.
fn read(path: &str) -> Vec<u8> {
    let bytes = std::fs::read(path).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    if path.ends_with(".bgrx") {
        rgb_first(&bytes)
    } else if path.ends_with(".rgba") {
        bytes
    } else {
        fail(&format!("{path}: neither .rgba nor .bgrx"))
    }
}

fn area(area: Option<Area>) -> String {
    area.map_or_else(
        || "-".to_owned(),
        |(left, top, right, bottom)| format!("{left},{top},{right},{bottom}"),
    )
}

fn main() {
    let mut args = std::env::args().skip(1);
    let mut plain = Vec::new();
    let mut bound = None;
    let mut marks_to = None;
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bound" => {
                let value = args
                    .next()
                    .unwrap_or_else(|| fail("--bound needs LUMA,CHROMA"));
                let parsed = value
                    .split_once(',')
                    .and_then(|(luma, chroma)| Some((luma.parse().ok()?, chroma.parse().ok()?)));
                let Some((luma, chroma)) = parsed else {
                    fail("--bound needs LUMA,CHROMA, two numbers");
                };
                bound = Some(Bound { luma, chroma });
            }
            "--marks" => {
                marks_to = Some(args.next().unwrap_or_else(|| fail("--marks needs a file")))
            }
            _ => plain.push(arg),
        }
    }
    let [ours, reference, width, height] = plain.as_slice() else {
        fail("usage: picture_compare OURS REFERENCE WIDTH HEIGHT [--bound LUMA,CHROMA] [--marks FILE]");
    };
    let size = |text: &str| {
        text.parse::<usize>()
            .unwrap_or_else(|_| fail(&format!("{text}: not a size")))
    };
    let (width, height) = (size(width), size(height));
    let (ours, reference) = (read(ours), read(reference));
    let mut marks = Vec::new();
    let verdict = compare(
        Picture {
            width,
            height,
            pixels: &ours,
        },
        Picture {
            width,
            height,
            pixels: &reference,
        },
        bound,
        marks_to.is_some().then_some(&mut marks),
    )
    .unwrap_or_else(|e| fail(&e));
    if let Some(path) = marks_to {
        std::fs::write(&path, &marks).unwrap_or_else(|e| fail(&format!("{path}: {e}")));
    }
    println!(
        "differ={} failed={} differ_in={} failed_in={} worst_luma={} worst_chroma={}",
        verdict.differ,
        verdict.failed,
        area(verdict.differ_in),
        area(verdict.failed_in),
        verdict.worst_luma,
        verdict.worst_chroma
    );
    std::process::exit(i32::from(!verdict.passed()));
}
