#!/usr/bin/env python3
"""Where the bytes of a .wasm go: its sections, then its code by crate and by
function, and the per-crate difference against another bundle.

    python3 tools/wasm_size.py static/pkg/rdp_wasm_bg.wasm
    python3 tools/wasm_size.py new.wasm --compare old.wasm
    python3 tools/wasm_size.py --self-test

Code is attributed by the custom "name" section, which wasm-pack's release
build strips (wasm-bindgen drops it, then wasm-opt). To keep it, finish the
cargo output by hand as wasm-pack would, with names kept at each step, from
the repository's root:

    cargo build -p remo-wasm --lib --release --target wasm32-unknown-unknown \\
        --config "target.wasm32-unknown-unknown.rustflags=[ \\
        '-Ctarget-feature=+simd128', \\
        '--remap-path-prefix=$PWD=.', \\
        '--remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}/registry/src=/cargo/registry/src']"
    wasm-bindgen --target web --keep-debug --out-dir /tmp/bg --out-name rdp_wasm \\
        target/wasm32-unknown-unknown/release/remo_wasm.wasm
    wasm-opt -O -g /tmp/bg/rdp_wasm_bg.wasm -o /tmp/named.wasm

(wasm-pack keeps both tools under its cache, ~/Library/Caches/.wasm-pack or
~/.cache/.wasm-pack; the wasm-bindgen must be the version Cargo.lock names.)
The flags are the Makefile's (the bundle's recipe): wasm's vector
instructions, which the shipped bundle is built with, and the remap (RD-7
and T1-09 of docs/audit/2026-11-06-release-review/), so that the build names
no path of this machine, as the shipped one names none;
tools/makefile_test.py holds the two to the same flags. Its TOML strings are literal ones, which take a
path with spaces, quotes or backslashes but not one with a ' (the Makefile
escapes every path). A RUSTFLAGS in the environment drops them, and a
CARGO_BUILD_RUSTFLAGS or a config file's [build] rustflags does not reach
this build, which the Makefile's recipe keeps only for the first: give such
flags in the array, or under [target.wasm32-unknown-unknown].
The named bundle's code and data sections are byte for byte the shipped
bundle's; only the name section is added. Without it the tool still prints
the sections and says so.

Format: WebAssembly Core Specification 1.0, section 5 (binary format). A
module is a magic, a version and sections, each an id byte and a LEB128
size; the code section (5.5.13) is a vector of function bodies with their
own sizes; the name section (5.4.4 and appendix) maps function indices to
names, imports first in the index space. wasm-bindgen demangles the names
it keeps (`crate[disambiguator]::path`); a bare cargo output has rustc's
mangled ones, legacy `_ZN<len><ident>...E` or v0 `_R...C<len><crate>`; ring's
C and wasm-bindgen's shims have neither and are grouped by their prefixes.
"""

import argparse
import re
import sys
from collections import defaultdict

SECTION_NAMES = {
    0: "custom",
    1: "type",
    2: "import",
    3: "function",
    4: "table",
    5: "memory",
    6: "global",
    7: "export",
    8: "start",
    9: "element",
    10: "code",
    11: "data",
    12: "data count",
}


def leb(buf, pos):
    """An unsigned LEB128 at `pos`: (value, position after it)."""
    result = shift = 0
    while True:
        byte = buf[pos]
        pos += 1
        result |= (byte & 0x7F) << shift
        if not byte & 0x80:
            return result, pos
        shift += 7


def sections(buf):
    """Every section as (id, body bytes, total bytes including its header)."""
    if buf[:8] != b"\0asm\x01\0\0\0":
        raise ValueError("not a WebAssembly 1.0 binary")
    pos = 8
    while pos < len(buf):
        sid = buf[pos]
        size, body = leb(buf, pos + 1)
        yield sid, buf[body : body + size], body - pos + size
        pos = body + size


def custom_name(body):
    """A custom section's name and the body after it."""
    n, pos = leb(body, 0)
    return body[pos : pos + n].decode("utf-8", "replace"), body[pos + n :]


def code_sizes(body):
    """Each function body's size in the code section, its own size prefix included."""
    count, pos = leb(body, 0)
    sizes = []
    for _ in range(count):
        size, start = leb(body, pos)
        sizes.append(size + start - pos)
        pos = start + size
    return sizes


def imported_functions(body):
    """How many imports are functions: they come first in the function index space."""
    count, pos = leb(body, 0)
    functions = 0
    for _ in range(count):
        for _ in range(2):  # module name, field name
            n, pos = leb(body, pos)
            pos += n
        kind = body[pos]
        pos += 1
        if kind == 0:  # func: a type index
            _, pos = leb(body, pos)
            functions += 1
        elif kind == 1:  # table: elemtype, then limits
            pos += 1
            pos = limits(body, pos)
        elif kind == 2:  # memory: limits
            pos = limits(body, pos)
        elif kind == 3:  # global: valtype, mutability
            pos += 2
        else:
            raise ValueError(f"unknown import kind {kind}")
    return functions


def limits(body, pos):
    flags = body[pos]
    _, pos = leb(body, pos + 1)
    if flags & 1:
        _, pos = leb(body, pos)
    return pos


def function_names(body):
    """The name section's function names by index, or None for another custom section."""
    name, rest = custom_name(body)
    if name != "name":
        return None
    names = {}
    pos = 0
    while pos < len(rest):
        subsection = rest[pos]
        size, pos = leb(rest, pos + 1)
        end = pos + size
        if subsection == 1:  # function names
            count, p = leb(rest, pos)
            for _ in range(count):
                index, p = leb(rest, p)
                n, p = leb(rest, p)
                names[index] = rest[p : p + n].decode("utf-8", "replace")
                p += n
        pos = end
    return names


DEMANGLED = re.compile(r"([A-Za-z_][A-Za-z0-9_]*)\[[0-9a-f]+\]")
LEGACY = re.compile(r"^_ZN(\d+)")
V0_CRATE = re.compile(r"C(?:s[0-9A-Za-z]+_)?(\d+)")
RING_C = re.compile(
    r"^(ring_core|fiat_|ChaCha|aes_|GFp_|bn_|ecp_|x25519|poly1305|sha|p256|p384|nistz|"
    r"ge_|fe_|limbs|LIMBS|OPENSSL|CRYPTO|openssl|x25519)"
)


def crate_of(symbol):
    """The crate a function name belongs to, or a group for names without one."""
    match = DEMANGLED.search(symbol)
    if match:
        return match.group(1)
    match = LEGACY.match(symbol)
    if match:
        pos = match.end()
        first = symbol[pos : pos + int(match.group(1))]
        if first.startswith("_$LT$"):  # <Type as Trait>::f is the type's crate
            first = first[5:].split("..")[0]
        return first.split("$")[0] or "?"
    if symbol.startswith("_R"):
        match = V0_CRATE.search(symbol)
        if match:
            pos = match.end()
            if symbol[pos : pos + 1] == "_":
                pos += 1
            return symbol[pos : pos + int(match.group(1))]
        return "?v0"
    if (
        "externref shim" in symbol
        or "multivalue shim" in symbol
        or symbol.startswith("__wb")
    ):
        return "wasm-bindgen shims"
    if symbol.startswith(("__rust", "__rdl", "__rg_", "rust_")):
        return "rust runtime"
    if "::" in symbol:
        return symbol.split("::")[0].lstrip("<&")
    if RING_C.match(symbol):
        return "ring (C)"
    return "other (C, compiler-rt, unnamed)"


class Module:
    def __init__(self, path):
        self.path = path
        with open(path, "rb") as f:
            self.buf = f.read()
        self.sections = []  # (label, total bytes)
        self.names = None
        self.code = None
        self.data = 0
        imports = 0
        for sid, body, total in sections(self.buf):
            label = SECTION_NAMES.get(sid, f"id {sid}")
            if sid == 0:
                name, _ = custom_name(body)
                label = f"custom {name!r}"
                names = function_names(body)
                if names is not None:
                    self.names = names
            elif sid == 2:
                imports = imported_functions(body)
            elif sid == 10:
                self.code = code_sizes(body)
            elif sid == 11:
                self.data = total
            self.sections.append((label, total))
        self.imports = imports

    def by_crate(self):
        """Code bytes per crate, and each function's (size, name)."""
        crates = defaultdict(int)
        functions = []
        for i, size in enumerate(self.code or []):
            symbol = (self.names or {}).get(self.imports + i, "<unnamed>")
            crates[crate_of(symbol)] += size
            functions.append((size, symbol))
        return crates, functions


def report(module, compare=None, top=25):
    print(f"{module.path}: {len(module.buf):,} bytes")
    print("\nsections")
    for label, total in module.sections:
        print(f"  {label:<36} {total:>10,}")
    if module.code is None:
        return
    total = sum(module.code)
    print(f"\ncode: {len(module.code):,} functions, {total:,} bytes of bodies")
    if not module.names:
        print(
            "no name section, so no crates: see the docstring for keeping it"
        )
        return
    crates, functions = module.by_crate()
    if compare is None:
        print("\nby crate (code bytes)")
        for crate, size in sorted(crates.items(), key=lambda kv: -kv[1])[:30]:
            print(f"  {crate:<36} {size:>10,}  {100 * size / total:5.1f}%")
    else:
        before, _ = compare.by_crate()
        print(f"\nby crate (code bytes): {compare.path} -> {module.path}")
        print(f"  {'crate':<36} {'before':>10} {'after':>10} {'delta':>10}")
        every = set(before) | set(crates)
        for crate in sorted(
            every, key=lambda c: -(crates.get(c, 0) - before.get(c, 0))
        ):
            b, a = before.get(crate, 0), crates.get(crate, 0)
            if abs(a - b) >= 1000 or a >= 20000:
                print(f"  {crate:<36} {b:>10,} {a:>10,} {a - b:>+10,}")
        print(
            f"  {'code':<36} {sum(compare.code):>10,} {total:>10,} {total - sum(compare.code):>+10,}"
        )
        print(
            f"  {'data section':<36} {compare.data:>10,} {module.data:>10,} {module.data - compare.data:>+10,}"
        )
    print(f"\nlargest functions ({top})")
    for size, symbol in sorted(functions, reverse=True)[:top]:
        print(f"  {size:>8,}  {symbol[:120]}")


def self_test():
    """A module built by hand: two imports (one a function), two functions,
    a name section naming them from two crates, and a data section."""

    def u(n):
        out = bytearray()
        while True:
            byte = n & 0x7F
            n >>= 7
            if n:
                out.append(byte | 0x80)
            else:
                out.append(byte)
                return bytes(out)

    def section(sid, body):
        return bytes([sid]) + u(len(body)) + body

    def name(s):
        b = s.encode()
        return u(len(b)) + b

    types = section(1, u(1) + b"\x60" + u(0) + u(0))  # one type: () -> ()
    imports = section(
        2,
        u(2)
        + name("env")
        + name("f")
        + b"\x00"
        + u(0)  # a function import
        + name("env")
        + name("m")
        + b"\x02"
        + b"\x01"
        + u(1)
        + u(2),
    )  # a memory with a max
    funcs = section(3, u(2) + u(0) + u(0))
    body_a = u(0) + b"\x0b"  # no locals, end: 2 bytes, 1 of size
    body_b = u(0) + b"\x01\x01\x01\x0b"  # 5 bytes, 1 of size
    code = section(
        10, u(2) + u(len(body_a)) + body_a + u(len(body_b)) + body_b
    )
    data = section(11, u(1) + u(0) + b"\x41\x00\x0b" + u(3) + b"abc")
    fn_names = (
        u(2)
        + u(1)
        + name("remo_core[abc123]::parse")
        + u(2)
        + name("_ZN6rustls3fmt17h0123456789abcdefE")
    )
    names = section(0, name("name") + bytes([1]) + u(len(fn_names)) + fn_names)
    module = b"\0asm\x01\0\0\0" + types + imports + funcs + code + data + names

    import os
    import tempfile

    with tempfile.NamedTemporaryFile(suffix=".wasm", delete=False) as f:
        f.write(module)
    try:
        m = Module(f.name)
    finally:
        os.unlink(f.name)
    assert m.imports == 1, m.imports
    assert m.code == [3, 6], m.code
    assert m.data == len(data), (m.data, len(data))
    crates, functions = m.by_crate()
    assert crates == {"remo_core": 3, "rustls": 6}, dict(crates)
    assert [s for s, _ in functions] == [3, 6]
    assert crate_of("_RNvCs1234_6webpki5parse") == "webpki"
    assert (
        crate_of(
            "_ZN60_$LT$alloc..vec..Vec$LT$T$GT$$u20$as$u20$core..fmt..Debug$GT$3fmt17h0E"
        )
        == "alloc"
    )
    assert crate_of("fiat_p256_mul") == "ring (C)"
    assert (
        crate_of("desk_new externref shim multivalue shim")
        == "wasm-bindgen shims"
    )
    assert crate_of("__divti3") == "other (C, compiler-rt, unnamed)"
    print("self-test ok")


def main(argv):
    parser = argparse.ArgumentParser(
        description=" ".join(__doc__.split("\n\n")[0].split())
    )
    parser.add_argument("wasm", nargs="?", help="the bundle to measure")
    parser.add_argument(
        "--compare",
        metavar="OLD",
        help="an earlier bundle, for the per-crate delta",
    )
    parser.add_argument(
        "--top",
        type=int,
        default=25,
        help="how many of the largest functions to list",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="check the parser on a module built here",
    )
    args = parser.parse_args(argv)
    if args.self_test:
        self_test()
        return 0
    if not args.wasm:
        parser.error("a .wasm file is needed")
    report(
        Module(args.wasm),
        Module(args.compare) if args.compare else None,
        args.top,
    )
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
