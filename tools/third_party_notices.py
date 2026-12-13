#!/usr/bin/env python3
"""The third-party notices that ship with remo: static/third-party-notices.txt.

The proxy binary and the WebAssembly bundle it serves compile in other
people's crates, whose licences (MIT, Apache-2.0, ISC, BSD and others) ask
that their notices go with a binary. This lists every one of them with its
version, where it is compiled in, the licence its package declares (the SPDX
expression of its Cargo.toml) and the texts of the licence and notice files
its own package ships, and writes the list into static/, from where the
proxy serves it at /third-party-notices.txt like any other file (RD-1 of
docs/audit/2026-11-06-release-review/).

    python3 tools/third_party_notices.py            write the file
    python3 tools/third_party_notices.py --check    fail unless it is up to date

`make check` runs the second (check_notices), so a change of Cargo.lock or of
a crate's features that adds, drops or moves a crate fails the gate until the
file is written again and committed.

What is compiled in is what `cargo tree -e normal` resolves for remo-proxy on
each of PROXY_TARGETS and for remo-wasm on WASM_TARGET: the normal
dependencies, with the features a build of that package alone turns on. Never
a dev-dependency, which only the tests link, nor a build-dependency, which
runs on the builder and ships nothing. A proc-macro is a normal dependency and
is listed: it runs while the crate is compiled, but the code it writes is in
the binary. remo's own crates are left out; they are the repository's, under
its LICENSE (AGPL-3.0-or-later) and, for the original work's parts,
LICENSE-GPL-3.0.

The texts come from each crate's source as cargo unpacked it from the
registry: every file at the package's root whose name begins LICENSE,
LICENCE, COPYING or NOTICE, in any case, and the file its `license-file`
names. Their line breaks are made LF and the spaces at their lines' ends and
the blank lines around them go; nothing else of them changes. A text that
several packages ship alike is printed once, after the list.

Every Rust program also compiles in the standard library, and with it the
crates rust-lang/rust's library/Cargo.lock vendors, which Cargo.lock never
names. Their part of the file is fixed (T1-14 of
docs/audit/2026-11-06-release-review/): STD_NOTICES/std.json
lists them as the Rust release it names has them, for the targets above,
with their licences, and the directory keeps their texts, copied from that
release's sources and from the crates' packages on crates.io, since a
toolchain need not ship its library's sources (testhost's has none) and the
file must come out the same wherever it is made. At a new Rust release,
compare its library/Cargo.lock and copy the texts again.

Some of remo's own code follows another work closely enough to carry that
work's notices: a decoder written here from a specification, whose
arithmetic is another implementation's where the specification leaves it
open. Such a work is no crate and no lock names it, so its part of the file
is fixed too: ADAPTED_NOTICES/adapted.json lists each work, the version it
was followed at, what of remo follows it and its licence, and the directory
keeps its licence text and the copyright notices of the files followed,
copied from its source.

cargo is run with --locked, so the lock is never written. Where a crate's
source is not on this machine cargo fetches it; where it cannot (no network,
or CARGO_NET_OFFLINE), the tool says so and names `cargo fetch --locked`,
which make ci runs before the gate.
"""

import argparse
import difflib
import json
import os
import re
import subprocess
import sys
import textwrap

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
NOTICES = os.path.join(ROOT, "static", "third-party-notices.txt")

# Where the proxy is built: testhost's x86_64 Linux and a Mac, Apple's
# silicon and Intel, and ARM Linux. One list for every builder, so that the
# file is the same wherever it is made; a crate one of them alone links is
# listed for all, which costs a reader a few lines and leaves no binary
# without its notices.
PROXY_TARGETS = (
    "x86_64-unknown-linux-gnu",
    "aarch64-unknown-linux-gnu",
    "x86_64-apple-darwin",
    "aarch64-apple-darwin",
)
WASM_TARGET = "wasm32-unknown-unknown"

# The two things that ship, the package each is built from, the targets it is
# built for and the words the file uses for it.
PARTS = (
    ("remo-proxy", PROXY_TARGETS, "the proxy"),
    ("remo-wasm", (WASM_TARGET,), "the browser's bundle"),
)

WIDTH = 78

STD_NOTICES = os.path.join(ROOT, "tools", "rust-std-notices")
ADAPTED_NOTICES = os.path.join(ROOT, "tools", "adapted-notices")


class Refusal(Exception):
    """What stops the file being made, worded for the person at the gate."""


def licence_file_names(names):
    """The names among `names` (a directory's files) that are a licence or
    notice text: they begin LICENSE, LICENCE, COPYING or NOTICE, in any case,
    sorted as the file lists them.

    >>> licence_file_names(['src', 'LICENSE-MIT', 'Cargo.toml', 'COPYING', 'license.txt',
    ...                     'NOTICE', 'LICENSE-APACHE', 'README.md', 'licenced.md'])
    ['COPYING', 'LICENSE-APACHE', 'LICENSE-MIT', 'NOTICE', 'licenced.md', 'license.txt']
    >>> licence_file_names(['Cargo.toml', 'src', 'COPYRIGHT'])
    []
    """
    return sorted(
        n for n in names if re.match(r"(licen[cs]e|copying|notice)", n, re.I)
    )


def normalised(raw, where):
    """A licence file's bytes as the notices print them: UTF-8 (a byte-order
    mark dropped), LF line breaks, no spaces at a line's end and no blank
    lines before or after, one line break at the end. `where` names the file
    in a refusal.

    >>> normalised(b'\\xef\\xbb\\xbf\\r\\n  Apache License  \\r\\n\\r\\nText\\rmore\\n\\n\\n', 'x')
    '  Apache License\\n\\nText\\nmore\\n'
    >>> normalised(b'\\xff not text', 'LICENSE of a 1.0')
    Traceback (most recent call last):
    ...
    third_party_notices.Refusal: LICENSE of a 1.0 is not UTF-8 text
    """
    try:
        text = raw.decode("utf-8")
    except UnicodeDecodeError:
        raise Refusal(f"{where} is not UTF-8 text") from None
    text = text.removeprefix("﻿").replace("\r\n", "\n").replace("\r", "\n")
    return (
        "\n".join(line.rstrip() for line in text.split("\n")).strip("\n")
        + "\n"
    )


def tree_crates(output):
    """The (name, version) pairs of `cargo tree --prefix none -f '{p}'`'s
    output: one a line, the version after a `v`, whatever cargo writes after
    it (a path, `(proc-macro)`, `(*)` for one already shown).

    >>> sorted(tree_crates('remo-proxy v0.1.0 (/src/remo-proxy)\\nclap_derive v4.6.7 (proc-macro)\\n'
    ...                    'tokio v1.53.3\\ntokio v1.53.3 (*)\\n\\n'))
    [('clap_derive', '4.6.7'), ('remo-proxy', '0.1.0'), ('tokio', '1.53.3')]
    """
    crates = set()
    for line in output.splitlines():
        match = re.match(r"(\S+) v(\S+)", line)
        if match:
            crates.add((match.group(1), match.group(2)))
    return crates


def version_key(version):
    """A version as it sorts: its numbers as numbers, a pre-release before
    its release.

    >>> sorted(['0.10.1', '0.9.5', '1.0.0', '1.0.0-rc.1', '0.2.17'], key=version_key)
    ['0.2.17', '0.9.5', '0.10.1', '1.0.0-rc.1', '1.0.0']
    """
    release, _, pre = version.partition("+")[0].partition("-")
    numbers = tuple(int(n) if n.isdigit() else 0 for n in release.split("."))
    return numbers, (0, pre) if pre else (1, "")


def compiled_into(parts):
    """The words for where a crate is compiled in, `parts` the PARTS words.

    >>> compiled_into(['the proxy'])
    'the proxy'
    >>> compiled_into(["the browser's bundle", 'the proxy'])
    "the proxy and the browser's bundle"
    """
    ordered = [words for _, _, words in PARTS if words in parts]
    return " and ".join(ordered)


def wrapped(text, first, rest):
    """`text` wrapped at the file's width, its first line indented by
    `first` spaces and the others by `rest`; a word never broken, nor at a
    hyphen, and a crate's name never parted from its version (they are
    joined by a no-break space here, which the result spells as a space).

    >>> print(wrapped('Licence: ' + ' OR '.join(['Apache-2.0'] * 9), 4, 8))
        Licence: Apache-2.0 OR Apache-2.0 OR Apache-2.0 OR Apache-2.0 OR
            Apache-2.0 OR Apache-2.0 OR Apache-2.0 OR Apache-2.0 OR Apache-2.0
    >>> print(wrapped('[3] LICENSE-APACHE of ' + ', '.join(['anstyle-query\u00a01.1.5'] * 5), 0, 4))
    [3] LICENSE-APACHE of anstyle-query 1.1.5, anstyle-query 1.1.5,
        anstyle-query 1.1.5, anstyle-query 1.1.5, anstyle-query 1.1.5
    """
    return textwrap.fill(
        text,
        WIDTH,
        initial_indent=" " * first,
        subsequent_indent=" " * rest,
        break_long_words=False,
        break_on_hyphens=False,
    ).replace("\u00a0", " ")


def shipped(entries):
    """A text's heading: each file name it is shipped as, with the crates
    whose package ships it so, `entries` [(file name, crate)] in the
    crates' order.

    >>> shipped([('LICENSE-APACHE', 'a 1.0'), ('LICENSE', 'c 0.1'), ('LICENSE-APACHE', 'b 2.0')])
    'LICENSE-APACHE of a 1.0, b 2.0; LICENSE of c 0.1'
    """
    names = {}
    for name, crate in entries:
        names.setdefault(name, []).append(crate)
    return "; ".join(
        f"{name} of {', '.join(crates)}" for name, crates in names.items()
    )


def cargo(*args):
    """cargo's standard output for `args` over the workspace, never writing
    its lock; a failure is a Refusal that says what to do."""
    command = [
        "cargo",
        *args,
        "--locked",
        "--manifest-path",
        os.path.join(ROOT, "Cargo.toml"),
    ]
    try:
        result = subprocess.run(
            command, cwd=ROOT, capture_output=True, text=True
        )
    except FileNotFoundError:
        raise Refusal("cargo is not on PATH") from None
    if result.returncode != 0:
        said = result.stderr.strip()
        hint = ""
        if re.search(
            r"offline|download|failed to (get|load|read)|unable to get packages",
            said,
            re.I,
        ):
            hint = (
                "\nA crate's source is not on this machine and cargo could not fetch it: "
                "run `cargo fetch --locked` with the network, then this again."
            )
        elif "lock file" in said or "Cargo.lock" in said:
            hint = "\nCargo.lock is out of step with the manifests: run cargo update, then this again."
        raise Refusal(f"`{' '.join(command[:-2])}` failed:\n{said}{hint}")
    return result.stdout


def compiled_in():
    """{(name, version): set of PARTS words} for every third-party crate
    the proxy and the bundle compile in, and the metadata of those crates."""
    platforms = [
        flag
        for _, targets, _ in PARTS
        for target in targets
        for flag in ("--filter-platform", target)
    ]
    metadata = json.loads(
        cargo("metadata", "--format-version", "1", *platforms)
    )
    own = set(metadata["workspace_members"])
    packages = {}
    for package in metadata["packages"]:
        if package["id"] in own:
            continue
        packages.setdefault((package["name"], package["version"]), []).append(
            package
        )
    crates = {}
    for package, targets, words in PARTS:
        for target in targets:
            listed = tree_crates(
                cargo(
                    "tree",
                    "-p",
                    package,
                    "-e",
                    "normal",
                    "--target",
                    target,
                    "--prefix",
                    "none",
                    "-f",
                    "{p}",
                )
            )
            for key in listed:
                if key in packages:
                    crates.setdefault(key, set()).add(words)
                elif not key[0].startswith("remo-"):
                    raise Refusal(
                        f"cargo tree lists {key[0]} {key[1]}, which cargo metadata does not"
                    )
    for key in crates:
        if len(packages[key]) != 1:
            raise Refusal(
                f"{key[0]} {key[1]} comes from more than one source: "
                + ", ".join(p["id"] for p in packages[key])
            )
    return crates, {key: packages[key][0] for key in crates}


def package_texts(package):
    """[(file name, text)] of the licence and notice files `package` (one of
    cargo metadata's packages) ships, sorted by name."""
    root = os.path.dirname(package["manifest_path"])
    where = f"{package['name']} {package['version']}"
    if not os.path.isdir(root):
        raise Refusal(
            f"the source of {where} is missing ({root}): run `cargo fetch --locked`, "
            "then this again"
        )
    names = [
        n
        for n in licence_file_names(os.listdir(root))
        if os.path.isfile(os.path.join(root, n))
    ]
    named = package.get("license_file")
    if named and os.path.normpath(named) not in names:
        names.append(os.path.normpath(named))
    texts = []
    for name in names:
        path = os.path.join(root, name)
        try:
            with open(path, "rb") as f:
                raw = f.read()
        except OSError as e:
            raise Refusal(f"{name} of {where} cannot be read: {e}") from None
        texts.append((name, normalised(raw, f"{name} of {where}")))
    return texts


def standard_library(directory=STD_NOTICES):
    """(Rust release, crates, packages, texts) of the standard library and
    the crates it vendors, from `directory`'s std.json and texts, shaped as
    notices() takes them: the order std.json gives, each crate's PARTS
    words, its licence (and what it includes) as `license`, and its
    [(file name, text)], the files std.json names or else every licence or
    notice file of its directory.

    >>> rust, crates, packages, texts = standard_library()
    >>> sorted(crates[('Rust standard library', rust)])
    ["the browser's bundle", 'the proxy']
    >>> [names for (name, _), names in crates.items() if name == 'dlmalloc']
    [{"the browser's bundle"}]
    >>> [name for name, _ in texts[('Rust standard library', rust)]]
    ['COPYRIGHT', 'LICENSE-APACHE', 'LICENSE-MIT']
    """
    listed, crates, packages, texts = fixed_list(
        directory, "std.json", "crates"
    )
    return listed["rust"], crates, packages, texts


def adapted(directory=ADAPTED_NOTICES):
    """(works, packages, texts) of the works parts of remo's own code follow,
    from `directory`'s adapted.json and texts, shaped as standard_library()'s
    crates are, each with what of remo follows it as `adapted`.

    >>> works, packages, texts = adapted()
    >>> [(name, sorted(into)) for (name, _), into in works.items()]
    [('FreeRDP', ["the browser's bundle"])]
    >>> key = next(iter(works))
    >>> packages[key]['license'], 'progressive.c' in packages[key]['adapted']
    ('Apache-2.0', True)
    >>> [name for name, _ in texts[key]]
    ['LICENSE', 'copyright-notices']
    >>> 'Copyright 2011 Vic Lee' in texts[key][1][1]
    True
    """
    _, works, packages, texts = fixed_list(directory, "adapted.json", "works")
    return works, packages, texts


def fixed_list(directory, file, listed_as):
    """(the JSON, crates, packages, texts) of a list this tool keeps rather
    than reads from cargo: `directory`'s `file`, whose `listed_as` entries each
    name a `dir` of texts beside it."""
    path = os.path.join(directory, file)
    try:
        with open(path, encoding="utf-8") as f:
            listed = json.load(f)
    except (OSError, ValueError) as e:
        raise Refusal(
            f"{os.path.relpath(path, ROOT)} cannot be read: {e}"
        ) from None
    words = [words for _, _, words in PARTS]
    crates, packages, texts = {}, {}, {}
    for entry in listed[listed_as]:
        key = (entry["name"], entry["version"])
        where = f"{key[0]} {key[1]}"
        unknown = [part for part in entry["into"] if part not in words]
        if unknown:
            raise Refusal(
                f"{file} compiles {where} into {unknown}, which is none of {words}"
            )
        crates[key] = set(entry["into"])
        packages[key] = {
            "license": entry["licence"],
            "includes": entry.get("includes"),
            "adapted": entry.get("adapted"),
        }
        root = os.path.join(directory, entry["dir"])
        try:
            names = entry.get("files") or licence_file_names(os.listdir(root))
        except OSError as e:
            raise Refusal(
                f"the texts of {where} cannot be read: {e}"
            ) from None
        texts[key] = []
        for name in names:
            try:
                with open(os.path.join(root, name), "rb") as f:
                    raw = f.read()
            except OSError as e:
                raise Refusal(
                    f"{name} of {where} cannot be read: {e}"
                ) from None
            texts[key].append((name, normalised(raw, f"{name} of {where}")))
    return listed, crates, packages, texts


HEADER = """\
Third-party notices
===================

remo's proxy, and the WebAssembly bundle it serves to the browser, are built
from remo's own crates, under the GNU Affero General Public License version 3
or later (the LICENSE file of remo's source) with the parts of the original
work, rustrdp, under the GNU General Public License version 3 (its file
LICENSE-GPL-3.0; the container image keeps both in /usr/share/licenses/remo/),
and from the third-party crates and the Rust standard library listed below,
which they compile in. Each crate is listed with its version, where it is
compiled in, the licence its package declares and the licence and notice
files the package ships. Their texts follow the lists, each printed once,
with every package that ships it. After the crates come the works that parts
of remo's own code follow, with their licences and copyright notices.

The crates are what Cargo.lock resolves: the normal dependencies of the proxy
for x86_64 and ARM Linux and macOS, and of the bundle for WebAssembly. The
file is written by tools/third_party_notices.py from the crates' own files,
and from the texts it keeps in tools/rust-std-notices/ for the standard
library and in tools/adapted-notices/ for the works remo's code follows.
"""


def std_heading(rust):
    """The words over the standard library's list, `rust` the release it is
    listed as.

    >>> print(std_heading('1.99.1'))
    Every Rust program compiles in the Rust standard library, and with it the
    crates the library's own Cargo.lock names for the targets above. They are
    listed as Rust 1.99.1 has them, from its sources and the crates' packages.
    """
    return wrapped(
        "Every Rust program compiles in the Rust standard library, and with it the "
        "crates the library's own Cargo.lock names for the targets above. They are "
        f"listed as Rust {rust} has them, from its sources and the crates' packages.",
        0,
        0,
    )


ADAPTED_HEADING = wrapped(
    "Parts of remo's own code are written after another work: no code of it is compiled "
    "in as a crate, and what is listed here follows it closely enough to carry its "
    "notices. Each is listed with the version followed, what of remo follows it, where "
    "that is compiled in, its licence and its texts.",
    0,
    0,
)


def notices(crates, packages, texts, std=None, works=None):
    """The file: HEADER, the crates, the standard library, the works remo's
    code follows and the texts. `crates` maps each (name, version) to its
    PARTS words, `packages` to its cargo metadata and `texts` to its [(file
    name, text)]; `std` is standard_library()'s answer and `works` adapted()'s,
    or None for no such list.

    >>> one = ({('W', '2.0'): {'the proxy'}},
    ...        {('W', '2.0'): {'license': 'MIT', 'adapted': 'the decoder follows w.c'}},
    ...        {('W', '2.0'): [('LICENSE', 'Copyright W\\n')]})
    >>> print(notices({}, {}, {}, None, one)[len(HEADER):])
    <BLANKLINE>
    Crates (0)
    ----------
    <BLANKLINE>
    <BLANKLINE>
    Adapted code (1)
    ----------------
    <BLANKLINE>
    Parts of remo's own code are written after another work: no code of it is
    compiled in as a crate, and what is listed here follows it closely enough to
    carry its notices. Each is listed with the version followed, what of remo
    follows it, where that is compiled in, its licence and its texts.
    <BLANKLINE>
    W 2.0
        Adapted in: the decoder follows w.c
        Compiled into: the proxy
        Licence: MIT
        Files: LICENSE [1]
    <BLANKLINE>
    <BLANKLINE>
    Texts (1)
    ---------
    <BLANKLINE>
    ==============================================================================
    [1] LICENSE of W 2.0
    ==============================================================================
    <BLANKLINE>
    Copyright W
    <BLANKLINE>

    >>> crates = {('b', '0.10.0'): {'the proxy'}, ('b', '0.9.0'): {"the browser's bundle"},
    ...           ('a', '1.0.0'): {'the proxy', "the browser's bundle"}}
    >>> packages = {k: {'license': 'MIT'} for k in crates}
    >>> texts = {('a', '1.0.0'): [('LICENSE', 'Copyright A\\n')],
    ...          ('b', '0.9.0'): [('LICENSE-MIT', 'Copyright A\\n'), ('NOTICE', 'B\\n')],
    ...          ('b', '0.10.0'): []}
    >>> std = ('9.9', {('Rust standard library', '9.9'): {'the proxy'}},
    ...        {('Rust standard library', '9.9'): {'license': 'MIT', 'includes': 'core'}},
    ...        {('Rust standard library', '9.9'): [('COPYRIGHT', 'Rust\\n'), ('LICENSE-MIT', 'Copyright A\\n')]})
    >>> print(notices(crates, packages, texts, std)[len(HEADER):])
    <BLANKLINE>
    Crates (3)
    ----------
    <BLANKLINE>
    a 1.0.0
        Compiled into: the proxy and the browser's bundle
        Licence: MIT
        Files: LICENSE [1]
    <BLANKLINE>
    b 0.9.0
        Compiled into: the browser's bundle
        Licence: MIT
        Files: LICENSE-MIT [1], NOTICE [2]
    <BLANKLINE>
    b 0.10.0
        Compiled into: the proxy
        Licence: MIT
        Files: none; the package ships no licence or notice file
    <BLANKLINE>
    <BLANKLINE>
    Rust standard library (1)
    -------------------------
    <BLANKLINE>
    Every Rust program compiles in the Rust standard library, and with it the
    crates the library's own Cargo.lock names for the targets above. They are
    listed as Rust 9.9 has them, from its sources and the crates' packages.
    <BLANKLINE>
    Rust standard library 9.9
        Includes: core
        Compiled into: the proxy
        Licence: MIT
        Files: COPYRIGHT [3], LICENSE-MIT [1]
    <BLANKLINE>
    <BLANKLINE>
    Texts (3)
    ---------
    <BLANKLINE>
    ==============================================================================
    [1] LICENSE of a 1.0.0; LICENSE-MIT of b 0.9.0, Rust standard library 9.9
    ==============================================================================
    <BLANKLINE>
    Copyright A
    <BLANKLINE>
    ==============================================================================
    [2] NOTICE of b 0.9.0
    ==============================================================================
    <BLANKLINE>
    B
    <BLANKLINE>
    ==============================================================================
    [3] COPYRIGHT of Rust standard library 9.9
    ==============================================================================
    <BLANKLINE>
    Rust
    <BLANKLINE>
    """
    order = sorted(crates, key=lambda key: (key[0], version_key(key[1])))
    rust, std_crates, std_packages, std_texts = std or (None, {}, {}, {})
    work_crates, work_packages, work_texts = works or ({}, {}, {})
    numbers = {}
    shipped_as = {}
    for key, files in (
        [(key, texts[key]) for key in order]
        + list(std_texts.items())
        + list(work_texts.items())
    ):
        for name, text in files:
            numbers.setdefault(text, len(numbers) + 1)
            shipped_as.setdefault(text, []).append(
                (name, f"{key[0]}\u00a0{key[1]}")
            )

    def listed(key, crates, packages, texts):
        files = ", ".join(
            f"{name} [{numbers[text]}]" for name, text in texts[key]
        )
        lines = [f"{key[0]} {key[1]}"]
        if packages[key].get("includes"):
            lines.append(
                wrapped(f"Includes: {packages[key]['includes']}", 4, 8)
            )
        if packages[key].get("adapted"):
            lines.append(
                wrapped(f"Adapted in: {packages[key]['adapted']}", 4, 8)
            )
        lines.append(
            wrapped(f"Compiled into: {compiled_into(crates[key])}", 4, 8)
        )
        lines.append(
            wrapped(
                f"Licence: {packages[key].get('license') or 'none declared'}",
                4,
                8,
            )
        )
        lines.append(
            wrapped(
                f"Files: {files}"
                if files
                else "Files: none; the package ships no licence or notice file",
                4,
                8,
            )
        )
        return lines + [""]

    title = f"Crates ({len(order)})"
    out = [HEADER.rstrip("\n"), "", title, "-" * len(title), ""]
    for key in order:
        out += listed(key, crates, packages, texts)
    if std:
        title = f"Rust standard library ({len(std_crates)})"
        out += ["", title, "-" * len(title), "", std_heading(rust), ""]
        for key in std_crates:
            out += listed(key, std_crates, std_packages, std_texts)
    if works:
        title = f"Adapted code ({len(work_crates)})"
        out += ["", title, "-" * len(title), "", ADAPTED_HEADING, ""]
        for key in work_crates:
            out += listed(key, work_crates, work_packages, work_texts)
    title = f"Texts ({len(numbers)})"
    out += ["", title, "-" * len(title), ""]
    for text, number in sorted(numbers.items(), key=lambda item: item[1]):
        out.append("=" * WIDTH)
        out.append(wrapped(f"[{number}] {shipped(shipped_as[text])}", 0, 4))
        out.append("=" * WIDTH)
        out.append("")
        out.append(text)
    return "\n".join(out)


def made():
    """The notices as this tree's Cargo.lock and the crates' sources make
    them."""
    crates, packages = compiled_in()
    texts = {key: package_texts(package) for key, package in packages.items()}
    without = sorted(
        f"{name} {version}"
        for (name, version), files in texts.items()
        if not files
    )
    if without:
        print(
            "third_party_notices: no licence or notice file in the package of "
            + ", ".join(without)
            + "; the file says so",
            file=sys.stderr,
        )
    return notices(crates, packages, texts, standard_library(), adapted())


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    parser.add_argument(
        "--check",
        action="store_true",
        help="fail unless static/third-party-notices.txt is what the tree makes",
    )
    args = parser.parse_args(argv)
    try:
        text = made()
    except Refusal as refusal:
        print(f"third_party_notices: {refusal}", file=sys.stderr)
        return 2
    relative = os.path.relpath(NOTICES, ROOT)
    if args.check:
        try:
            with open(NOTICES, encoding="utf-8") as f:
                committed = f.read()
        except FileNotFoundError:
            committed = ""
        if committed == text:
            print(f"third_party_notices: {relative} is up to date")
            return 0
        diff = list(
            difflib.unified_diff(
                committed.splitlines(),
                text.splitlines(),
                f"{relative} (in the tree)",
                f"{relative} (made)",
                lineterm="",
                n=1,
            )
        )
        shown = diff[:40] + (
            [f"... and {len(diff) - 40} more lines of difference"]
            if len(diff) > 40
            else []
        )
        print("\n".join(shown), file=sys.stderr)
        print(
            f"third_party_notices: {relative} is not what Cargo.lock and the crates make: run "
            "python3 tools/third_party_notices.py and commit the file",
            file=sys.stderr,
        )
        return 1
    with open(NOTICES, "w", encoding="utf-8") as f:
        f.write(text)
    print(f"third_party_notices: wrote {relative}")
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
