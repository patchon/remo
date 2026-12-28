#!/usr/bin/env python3
"""The Makefile's own recipes, run (docs/audit/2026-11-06-release-review/).

`make check` builds through the Makefile but runs none of its other recipes,
so what the serve targets stopped had drifted from what every comment said,
unseen. Each test here copies the Makefile into a scratch directory and runs
one of its targets there, the programs the recipe calls replaced by stubs on
PATH that write what they were asked into a log: nothing is built, installed
or swept, and nothing is stopped but what the test started itself.

`make test_tools` runs it; on its own, `python3 tools/makefile_test.py`.
"""

import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

# All a make run or a git command here takes from the environment it is
# started in (with every LC_*): where the programs are, cargo's and rustup's
# homes, the home directory, the scratch space and the locale. Anything more
# can change what a recipe does: the gate's make hands its recipes the job
# server and its command-line variables (check_timed's STEP, a SWEEP_DAYS
# given to make check), the Makefile's knobs read the environment
# (SWEEP_DAYS ?= 3), MAKEFILES adds a makefile, the CI job's
# CARGO_TARGET_DIR points cargo at the real target directory, and a GIT_DIR
# from a hook points every git call at another repository (Q1-14,
# docs/audit/2026-11-06-release-review/).
KEPT = ("PATH", "HOME", "TMPDIR", "LANG", "CARGO_HOME", "RUSTUP_HOME")


def clean_env():
    """The environment a make run or a git command here gets: what KEPT
    names, and none of this user's git configuration."""
    env = {
        k: v for k, v in os.environ.items() if k in KEPT or k.startswith("LC_")
    }
    env["GIT_CONFIG_NOSYSTEM"] = "1"
    env["GIT_CONFIG_GLOBAL"] = os.devnull
    return env


def git(cwd, *args):
    """git in `cwd`, as a throwaway repository's: an author of its own, and
    no signing, which would need a key."""
    return subprocess.run(
        [
            "git",
            "-c",
            "user.name=remo test",
            "-c",
            "user.email=test@example.invalid",
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ]
        + list(args),
        cwd=cwd,
        env=clean_env(),
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()


class Scratch:
    """A scratch directory holding a copy of the Makefile in `tree`, a
    directory of stubs put first on PATH and the log they write, removed when
    the test ends."""

    def __init__(self, test, tree_name="tree"):
        self.base = tempfile.mkdtemp(prefix="remo-make-")
        test.addCleanup(shutil.rmtree, self.base, True)
        self.tree = os.path.join(self.base, tree_name)
        self.bin = os.path.join(self.base, "bin")
        self.log = os.path.join(self.base, "stubs.log")
        os.mkdir(self.tree)
        os.mkdir(self.bin)
        shutil.copy(os.path.join(ROOT, "Makefile"), self.tree)

    def stub(self, name, then=""):
        """A program called `name` on PATH that writes its name and arguments
        to the log, then runs `then`, a line of sh."""
        path = os.path.join(self.bin, name)
        with open(path, "w") as f:
            f.write(
                '#!/bin/sh\necho "%s $*" >> "%s"\n%s\n'
                % (name, self.log, then)
            )
        os.chmod(path, 0o755)
        return path

    def file(self, name):
        """An empty file beside the tree, standing for a build output."""
        path = os.path.join(self.base, name)
        open(path, "w").close()
        return path

    def built(self):
        """Command-line variables that stand files in for the bundle, the
        proxies and the certificate, so that every prerequisite of a serve
        target or of install is there and nothing is built."""
        return [
            "WASM_OUT=" + self.file("rdp_wasm_bg.wasm"),
            "PROXY_OUT=" + self.stub("remo-proxy"),
            "PROXY_DEBUG_OUT=" + self.stub("remo-proxy-debug"),
            "CERT_CRT=" + self.file("cert.pem"),
            "WASM_SRCS=",
            "PROXY_SRCS=",
            "PROXY_ASSETS=",
            "WASM_CC_PROBE=true",
        ]

    def make(self, *args, tree=None, stubs_alone=False):
        """make in the tree, or in `tree`, the stubs first on PATH, or with
        `stubs_alone` the stubs alone, so that a program no stub stands for
        is not there."""
        env = clean_env()
        env["PATH"] = self.bin
        if not stubs_alone:
            env["PATH"] += os.pathsep + clean_env().get("PATH", "")
        return subprocess.run(
            [
                shutil.which("make") or "make",
                "--no-print-directory",
                "-C",
                tree or self.tree,
            ]
            + list(args),
            env=env,
            capture_output=True,
            text=True,
            timeout=120,
        )

    def logged(self):
        """The stubs' log, a line a call."""
        try:
            with open(self.log) as f:
                return f.read().splitlines()
        except FileNotFoundError:
            return []


# A listener on a free port of loopback that accepts one connection and
# holds it, and a client that connects and holds its end, neither reading so
# that neither ends when the other does. With `ignore-term` the listener
# ignores SIGTERM.
LISTENER = r"""
import signal, socket, sys, time
if sys.argv[1:] == ['ignore-term']:
    signal.signal(signal.SIGTERM, signal.SIG_IGN)
s = socket.socket()
s.bind(('127.0.0.1', 0))
s.listen()
print(s.getsockname()[1], flush=True)
held, _ = s.accept()
print('accepted', flush=True)
while True:
    time.sleep(60)
"""

CLIENT = r"""
import socket, sys, time
c = socket.create_connection(('127.0.0.1', int(sys.argv[1])))
print('connected', flush=True)
while True:
    time.sleep(60)
"""


def spawn(test, code, *args):
    process = subprocess.Popen(
        [sys.executable, "-c", code] + list(args),
        stdout=subprocess.PIPE,
        text=True,
    )

    def end():
        if process.poll() is None:
            process.kill()
        process.wait()
        process.stdout.close()

    test.addCleanup(end)
    return process


def alive_after(process, seconds):
    """Whether `process` is still running `seconds` from now."""
    try:
        process.wait(timeout=seconds)
        return False
    except subprocess.TimeoutExpired:
        return True


# Where the stop line's two tests must run rather than skip: make ci's image
# and the workflow's jobs install lsof and say so with REMO_REQUIRE_LSOF=1
# (tools/ci/Containerfile, .github/workflows/check.yml), so a job without it
# fails rather than passing two tests short, as make ci did unseen (Q1-18,
# docs/audit/2026-11-06-release-review/).
LSOF_REQUIRED = os.environ.get("REMO_REQUIRE_LSOF") == "1"


def lsof_pids(*args):
    out = subprocess.run(
        ["lsof", "-nP", "-t"] + list(args), capture_output=True, text=True
    ).stdout
    return {int(pid) for pid in out.split()}


class ScratchEnvironment(unittest.TestCase):
    """Q1-14: a make run here takes nothing from the environment that could
    change what a recipe does. The Makefile's knobs read the environment
    (`SWEEP_DAYS ?= 3`), and make hands a recipe the variables given on its
    own command line, so `make check SWEEP_DAYS=7`, or an exported
    SWEEP_DAYS, reached the scratch makes through test_tools and failed the
    gate before its sweep."""

    def test_a_knob_given_to_the_gate_does_not_reach_a_scratch_make(self):
        with mock.patch.dict(os.environ, {"SWEEP_DAYS": "7"}):
            s = Scratch(self)
            s.stub("cargo-sweep")
            result = s.make("sweep", "SWEEP_ATIME_MOVES=true")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(s.logged(), ["cargo-sweep sweep --time 3 ."])

    def test_the_environment_keeps_what_finds_the_programs_and_nothing_else(
        self,
    ):
        with mock.patch.dict(
            os.environ,
            {
                "SWEEP_DAYS": "7",
                "INSTALL_ROOT": "/elsewhere",
                "MAKEFILES": "/elsewhere/extra.mk",
                "GIT_DIR": "/elsewhere/.git",
                "LC_ALL": "C",
            },
        ):
            env = clean_env()
        # Names only: a failure here must not print the environment, which
        # may hold a secret.
        self.assertTrue(
            env.get("PATH") == os.environ.get("PATH")
            and env.get("LC_ALL") == "C",
            "PATH or LC_ALL is not kept",
        )
        leaked = {"SWEEP_DAYS", "INSTALL_ROOT", "MAKEFILES", "GIT_DIR"} & set(
            env
        )
        self.assertEqual(sorted(leaked), [])


class ServeStop(unittest.TestCase):
    """R1-13: the serve targets stop what listens on their port before
    binding it, and nothing else. `lsof -ti :PORT` alone also lists every
    process with a connection to or from that port, so the old stop line
    killed a browser connected to the page, or the sshd carrying a tunnel to
    it, as well as the old proxy."""

    def listener_and_client(self, *listener_args):
        """A listener and a client of it, on a port no other process has a
        socket on: the stop line under test is run for real, and an old one
        that killed whatever lsof named must reach nothing but these two."""
        self.assertTrue(
            shutil.which("lsof"),
            "no lsof, which REMO_REQUIRE_LSOF=1 says is here",
        )
        for _ in range(5):
            listener = spawn(self, LISTENER, *listener_args)
            port = int(listener.stdout.readline())
            client = spawn(self, CLIENT, str(port))
            self.assertEqual(client.stdout.readline().strip(), "connected")
            self.assertEqual(listener.stdout.readline().strip(), "accepted")
            if lsof_pids("-i", ":%d" % port) == {listener.pid, client.pid}:
                return port, listener, client
        self.skipTest("every free port tried had another process on it")

    def stop(self, port, *variables):
        """`make serve_tls` on `port`, the one serve target whose port is a
        variable, with stubs for what it would build and run."""
        s = Scratch(self)
        result = s.make(
            "serve_tls",
            "LISTEN=127.0.0.1",
            "TLS_PORT=%d" % port,
            *s.built(),
            *variables,
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        started = [
            line
            for line in s.logged()
            if line.startswith("remo-proxy --listen 127.0.0.1:%d " % port)
        ]
        self.assertEqual(
            len(started), 1, "the proxy is started once the port is free"
        )

    @unittest.skipUnless(
        shutil.which("lsof") or LSOF_REQUIRED,
        "no lsof: the stop line stops nothing, by design",
    )
    def test_the_listener_is_stopped_and_its_client_is_not(self):
        port, listener, client = self.listener_and_client()
        self.stop(port)
        # A client the stop line killed is dead by the time make returns: the
        # kill is the line's own, before the proxy starts.
        self.assertTrue(alive_after(client, 0.1), "the client was killed")
        self.assertFalse(
            alive_after(listener, 5), "the listener is still there"
        )

    @unittest.skipUnless(
        shutil.which("lsof") or LSOF_REQUIRED,
        "no lsof: the stop line stops nothing, by design",
    )
    def test_a_listener_that_ignores_term_is_killed(self):
        port, listener, client = self.listener_and_client("ignore-term")
        # One look is enough to show KILL follows a TERM that did nothing;
        # the Makefile's ten each scan every process (0.15 s on testhost).
        self.stop(port, "STOP_LOOKS=1")
        self.assertFalse(
            alive_after(listener, 5), "the listener is still there"
        )
        self.assertTrue(alive_after(client, 0.1), "the client was killed")

    def test_every_serve_target_asks_lsof_for_the_listeners_on_its_port_alone(
        self,
    ):
        for target, port in (
            ("serve", 8081),
            ("serve_debug", 8081),
            ("serve_tls", 9443),
        ):
            with self.subTest(target=target):
                s = Scratch(self)
                # Nothing listens: the real port 8081 is never looked at.
                s.stub("lsof", "exit 1")
                result = s.make(
                    target, "LISTEN=127.0.0.1", "TLS_PORT=9443", *s.built()
                )
                self.assertEqual(
                    result.returncode, 0, result.stdout + result.stderr
                )
                asked = [
                    line.split()[1:]
                    for line in s.logged()
                    if line.startswith("lsof ")
                ]
                self.assertTrue(asked, "lsof was never asked")
                for args in asked:
                    self.assertIn("-sTCP:LISTEN", args)
                    self.assertTrue(
                        any(a.upper().endswith("TCP:%d" % port) for a in args),
                        args,
                    )


class Install(unittest.TestCase):
    """R1-14: `make install` builds the proxy from the committed Cargo.lock.
    `cargo install` ignores a package's lock unless it is given --locked, so
    the install resolved every dependency again to the newest release that
    day rather than the set `make check` tested (CLAUDE.md, Working rules:
    the lock is committed so that a pinned commit builds what it was tested
    with)."""

    def test_install_hands_cargo_the_committed_lock(self):
        s = Scratch(self)
        s.stub("cargo")
        s.stub("ld.lld")  # preflight's look for the linker on x86_64 Linux
        result = s.make(
            "install",
            "INSTALL_ROOT=" + os.path.join(s.base, "root"),
            *s.built(),
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        installs = [
            line.split()[1:]
            for line in s.logged()
            if line.startswith("cargo install")
        ]
        self.assertEqual(len(installs), 1, s.logged())
        self.assertIn("--locked", installs[0])

    def install_building_the_bundle(self, s):
        """`make install` in a tree whose bundle is not built yet, as in a
        fresh clone (static/pkg is not committed), so that the stub
        wasm-pack runs."""
        s.stub("ld.lld")
        return s.make(
            "install",
            "INSTALL_ROOT=" + os.path.join(s.base, "root"),
            "WASM_OUT=" + os.path.join(s.base, "pkg", "rdp_wasm_bg.wasm"),
            "WASM_SRCS=",
            "PROXY_SRCS=",
            "PROXY_ASSETS=",
            "WASM_CC_PROBE=true",
        )

    def test_a_lock_out_of_step_stops_the_install_before_anything_can_write_it(
        self,
    ):
        """Q1-13: wasm-pack has no --locked, and its cargo runs write a new
        lock over one out of step with the manifests, so the install's own
        --locked, coming after the bundle, found the lock in step and built
        a dependency set resolved that day."""
        s = Scratch(self)
        stale = s.file("the-lock-is-stale")
        # cargo refuses a locked run while the lock is out of step, as cargo
        # does; wasm-pack's unlocked runs bring it in step, as cargo's do.
        s.stub(
            "cargo",
            'if [ -e "%s" ]; then case " $* " in *" --locked "*) exit 101;; esac; fi'
            % stale,
        )
        s.stub("wasm-pack", 'rm -f "%s"' % stale)
        result = self.install_building_the_bundle(s)
        self.assertNotEqual(
            result.returncode, 0, result.stdout + result.stderr
        )
        self.assertTrue(
            os.path.exists(stale), "the lock was written: %s" % s.logged()
        )
        self.assertEqual(
            [
                line
                for line in s.logged()
                if not line.startswith("cargo fetch ")
            ],
            [],
        )

    def test_the_lock_is_checked_before_the_bundle_is_built(self):
        s = Scratch(self)
        s.stub("cargo")
        s.stub("wasm-pack")
        result = self.install_building_the_bundle(s)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        calls = [
            line.split()[:2]
            for line in s.logged()
            if not line.startswith("ld.lld")
        ]
        self.assertEqual(
            calls,
            [["cargo", "fetch"], ["wasm-pack", "build"], ["cargo", "install"]],
            s.logged(),
        )
        self.assertIn("--locked", s.logged()[0].split())


class Ci(unittest.TestCase):
    """Q1-13: make ci, and the workflow's Fedora job it is, refuse a commit
    whose Cargo.lock is out of step with its manifests. Every cargo run of
    the gate is unlocked, so on the clean checkout such a lock was resolved
    again and written back unseen, and the commit passed with a dependency
    set of the day's."""

    def test_make_ci_checks_the_commits_lock_before_the_gate(self):
        s = Scratch(self)
        git(s.tree, "init", "-q")
        git(s.tree, "add", "Makefile")
        git(s.tree, "commit", "-q", "-m", "the tree")
        script = os.path.join(s.base, "script")
        # podman, standing for the image, keeps the script the container
        # would run, its last argument.
        s.stub(
            "podman",
            'if [ "$1" = run ]; then for a; do last=$a; done; printf "%%s" "$last" > "%s"; fi'
            % script,
        )
        result = s.make("ci")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        with open(script) as f:
            steps = [
                step.strip()
                for step in f.read().replace("\\\n", " ").split(";")
            ]
        checkout = [
            i
            for i, step in enumerate(steps)
            if step.startswith("git checkout ")
        ]
        self.assertEqual(len(checkout), 1, steps)
        self.assertIn("cargo fetch --locked", steps)
        self.assertLess(
            checkout[0], steps.index("cargo fetch --locked"), steps
        )
        self.assertLess(
            steps.index("cargo fetch --locked"),
            steps.index("make check_timed"),
            steps,
        )
        # The fuzz crate is outside the workspace and has a lock of its own,
        # which the gate's check_fuzz builds from (Q1-13's leftover).
        fuzz = "cargo fetch --locked --manifest-path fuzz/Cargo.toml"
        self.assertIn(fuzz, steps)
        self.assertLess(checkout[0], steps.index(fuzz), steps)
        self.assertLess(
            steps.index(fuzz), steps.index("make check_timed"), steps
        )

    def test_the_workflows_fedora_job_checks_the_lock_before_the_gate(self):
        with open(
            os.path.join(ROOT, ".github", "workflows", "check.yml")
        ) as f:
            fedora = (
                f.read()
                .split("\n  fedora:\n", 1)[1]
                .split("\n  macos:\n", 1)[0]
            )
        runs = [
            line.split("run:", 1)[1].strip()
            for line in fedora.splitlines()
            if line.strip().startswith(("run:", "- run:"))
        ]
        self.assertIn("cargo fetch --locked", runs)
        self.assertLess(
            runs.index("cargo fetch --locked"),
            runs.index("make check_timed"),
            runs,
        )
        # And the fuzz crate's own lock, as make ci checks it.
        fuzz = "cargo fetch --locked --manifest-path fuzz/Cargo.toml"
        self.assertIn(fuzz, runs)
        self.assertLess(runs.index(fuzz), runs.index("make check_timed"), runs)


class VersionJson(unittest.TestCase):
    """R1-77: version.json names this tree's own commit and no other
    repository's. git looks for a repository in every directory above the
    one it is asked in, so a tree unpacked without its .git inside another
    repository (a home directory kept in git, a monorepo, a deploy
    repository) took that repository's commit and its changes, and the page
    said so on its card and in About."""

    def version(self, s, tree=None):
        result = s.make("remo-proxy/assets/version.json", tree=tree)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        with open(
            os.path.join(
                tree or s.tree, "remo-proxy", "assets", "version.json"
            )
        ) as f:
            return json.load(f)

    def commit_the_tree(self, s):
        git(s.tree, "init", "-q")
        git(s.tree, "add", "Makefile")
        git(s.tree, "commit", "-q", "-m", "the tree")
        return git(s.tree, "rev-parse", "HEAD")

    def test_a_tree_inside_another_repository_names_no_commit(self):
        s = Scratch(self)
        # The scratch directory is the other repository, a change in it
        # uncommitted; the tree is a plain directory inside it.
        notes = os.path.join(s.base, "notes")
        with open(notes, "w") as f:
            f.write("one\n")
        git(s.base, "init", "-q")
        git(s.base, "add", "notes")
        git(s.base, "commit", "-q", "-m", "notes")
        with open(notes, "a") as f:
            f.write("two\n")
        self.assertEqual(
            self.version(s), {"commit": None, "date": None, "dirty": False}
        )

    def test_a_checkout_names_its_commit_and_its_changes(self):
        s = Scratch(self)
        head = self.commit_the_tree(s)
        v = self.version(s)
        self.assertEqual((v["commit"], v["dirty"]), (head, False))
        self.assertTrue(v["date"])
        with open(os.path.join(s.tree, "Makefile"), "a") as f:
            f.write("\n# a change not yet committed\n")
        self.assertEqual(self.version(s)["dirty"], True)

    def test_a_commit_given_is_written_as_given(self):
        # The container's build has no .git: make image passes the commit
        # and its date (CLAUDE.md, The container).
        s = Scratch(self)
        self.commit_the_tree(s)
        sha = "ba5eba11a1b2c3d4e5f60718293a4b5c6d7e8f90"
        result = s.make(
            "remo-proxy/assets/version.json",
            "REMO_COMMIT=" + sha,
            "REMO_COMMIT_DATE=2026-11-07T15:12:43+01:00",
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        with open(
            os.path.join(s.tree, "remo-proxy", "assets", "version.json")
        ) as f:
            self.assertEqual(
                json.load(f),
                {
                    "commit": sha,
                    "date": "2026-11-07T15:12:43+01:00",
                    "dirty": False,
                },
            )

    def test_a_commit_given_that_is_no_commit_hash_stops_the_build(self):
        s = Scratch(self)
        for bad in (
            "ba5eba11",
            "not-a-commit",
            'ba5eba11a1b2c3d4e5f60718293a4b5c6d7e8f90"x',
        ):
            result = s.make(
                "remo-proxy/assets/version.json",
                "REMO_COMMIT=" + bad,
                "REMO_COMMIT_DATE=2026-11-07T15:12:43+01:00",
            )
            self.assertNotEqual(result.returncode, 0, bad)
            self.assertIn("REMO_COMMIT", result.stdout + result.stderr)

    def test_a_worktree_names_its_own_commit(self):
        s = Scratch(self)
        self.commit_the_tree(s)
        work = os.path.join(s.base, "work")
        git(s.tree, "worktree", "add", "-q", "-b", "other", work)
        git(work, "commit", "-q", "--allow-empty", "-m", "the worktree")
        self.assertEqual(
            self.version(s, tree=work)["commit"],
            git(work, "rev-parse", "HEAD"),
        )


REMAP_VARIABLE = "CARGO_TARGET_WASM32_UNKNOWN_UNKNOWN_RUSTFLAGS"
WASM_RUSTFLAGS_KEY = "target.wasm32-unknown-unknown.rustflags"
# The bundle is built with wasm's 128-bit vector instructions (CLAUDE.md,
# Quality gates): the decoders of a screen of tiles are written for them,
# and without them the page falls behind a server that sends no H.264
# (SC-22 of docs/audit/2026-11-16-server-compatibility.md). Ahead of the
# remaps, whose order is theirs.
SIMD = "-Ctarget-feature=+simd128"


def config_rustflags(value):
    """The wasm target's rustflags a cargo `--config KEY=VALUE` gives, read
    as TOML reads `value`'s array of strings: basic ones, their `\\` and
    `\"` escapes undone, and literal ones as written. tomllib would do,
    but it is Python 3.11's, and a Mac's python3 may be older."""
    key, _, array = value.partition("=")
    if key.strip() != WASM_RUSTFLAGS_KEY:
        raise ValueError("not the wasm target's rustflags: " + value)
    array = array.strip()
    if not (array.startswith("[") and array.endswith("]")):
        raise ValueError("not an array: " + array)
    strings = re.findall(r'"((?:[^"\\]|\\.)*)"|\'([^\']*)\'|(\S)', array[1:-1])
    flags = []
    for basic, literal, other in strings:
        if other and other != ",":
            raise ValueError("not an array of strings: " + array)
        if not other:
            flags.append(
                re.sub(r"\\(.)", r"\1", basic)
                if basic or not literal
                else literal
            )
    return flags


def recipe_config(doc):
    """The `--config` the by-hand recipe in `doc` (tools/wasm_size.py's
    docstring) hands cargo, as written there: the text between the quotes
    after `--config `, its line continuations removed as sh removes them
    inside double quotes."""
    start = doc.index('--config "') + len('--config "')
    return doc[start : doc.index('"', start)].replace("\\\n", "")


def notes(result):
    """The lines a make run wrote that begin `note:`."""
    return [
        line for line in result.stdout.splitlines() if line.startswith("note:")
    ]


class WasmBuild(unittest.TestCase):
    """RD-7 and P-19 of docs/audit/2026-11-06-release-review/: the bundle names no build machine. rustc writes a
    crate's panic locations with the path cargo hands it, which for a crate
    from the registry is under the builder's cargo home, so the bundle named
    /home/<user>/.cargo/registry/src 86 times and two builders' bundles
    differed in those bytes alone. The wasm build remaps the registry's and
    the workspace's paths through a `--config` of the wasm target's
    rustflags, TOML strings, so that a path with a space in it reaches
    rustc whole (T1-09 of the same review)."""

    def build(self, s, *variables):
        """The bundle's rule in the scratch tree, wasm-pack a stub that logs
        each argument it was handed on a line of its own, then the wasm
        target's rustflags and build.rustflags in its environment."""
        s.stub(
            "wasm-pack",
            'for a in "$@"; do printf "arg=%%s\\n" "$a"; done >> "%s"\n'
            'printf "target=%%s\\nbuild=%%s\\n" "$%s" "$CARGO_BUILD_RUSTFLAGS" >> "%s"'
            % (s.log, REMAP_VARIABLE, s.log),
        )
        return s.make(
            os.path.join("static", "pkg", "rdp_wasm_bg.wasm"),
            "WASM_SRCS=",
            "WASM_CC_PROBE=true",
            *variables,
        )

    def handed(self, s):
        """What the stub wasm-pack was handed: its arguments after `--`,
        which it passes on to cargo build, and its environment's wasm target
        rustflags and build.rustflags."""
        logged = s.logged()
        args = [
            line[len("arg=") :] for line in logged if line.startswith("arg=")
        ]
        values = {
            k: [
                line.split("=", 1)[1]
                for line in logged
                if line.startswith(k + "=")
            ]
            for k in ("target", "build")
        }
        self.assertEqual([len(v) for v in values.values()], [1, 1], logged)
        extra = args[args.index("--") + 1 :] if "--" in args else []
        return extra, values["target"][0], values["build"][0]

    def reaching_rustc(self, s):
        """The rustflags cargo hands rustc from what the stub was handed,
        as cargo reads them (RUSTFLAGS aside, which replaces them all): the
        wasm target's variable split at white space, then the arrays of
        every `--config` of the wasm target's rustflags, which merge after
        it; build.rustflags only when no target's apply."""
        extra, target, build = self.handed(s)
        flags = target.split()
        for i, arg in enumerate(extra):
            if arg == "--config" and extra[i + 1].startswith(
                WASM_RUSTFLAGS_KEY + "="
            ):
                flags += config_rustflags(extra[i + 1])
        return flags or build.split()

    def test_the_bundle_is_built_with_the_registry_and_the_workspace_remapped(
        self,
    ):
        # The cargo home need not exist: the remap names a path, and the
        # stub builds nothing. The registry's rule comes last, so that it
        # wins where both match (rustc applies the last that matches).
        cargo_home = os.path.join(
            tempfile.gettempdir(), "a-cargo-home-that-is-not-there"
        )
        with mock.patch.dict(os.environ, {"CARGO_HOME": cargo_home}):
            s = Scratch(self)
            result = self.build(s)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(
            self.reaching_rustc(s),
            [
                SIMD,
                "--remap-path-prefix=%s=." % os.path.realpath(s.tree),
                "--remap-path-prefix=%s/registry/src=/cargo/registry/src"
                % cargo_home,
            ],
        )
        self.assertEqual(
            self.handed(s)[1], "", "the wasm target variable is left alone"
        )

    def test_a_path_with_a_space_reaches_rustc_whole(self):
        """cargo splits the wasm target's variable at white space, with no
        quoting, so a checkout or cargo home with a space in its path gave
        rustc `--remap-path-prefix=/x/My` and a stray `Projects/remo=.`, and
        nothing was built. TOML strings carry the path whole, quotes and
        backslashes escaped."""
        cargo_home = os.path.join(
            tempfile.gettempdir(), 'a cargo home "that" is not there\\'
        )
        with mock.patch.dict(os.environ, {"CARGO_HOME": cargo_home}):
            s = Scratch(self, tree_name='My "odd" tree\'s \\ dir')
            result = self.build(s)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(
            self.reaching_rustc(s),
            [
                SIMD,
                "--remap-path-prefix=%s=." % os.path.realpath(s.tree),
                "--remap-path-prefix=%s/registry/src=/cargo/registry/src"
                % cargo_home,
            ],
        )

    def test_without_a_cargo_home_the_registry_is_the_one_under_home(self):
        env = {k: v for k, v in os.environ.items() if k != "CARGO_HOME"}
        env["HOME"] = os.path.join(
            tempfile.gettempdir(), "a-home-that-is-not-there"
        )
        with mock.patch.dict(os.environ, env, clear=True):
            s = Scratch(self)
            result = self.build(s)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(
            "--remap-path-prefix=%s/.cargo/registry/src=/cargo/registry/src"
            % env["HOME"],
            self.reaching_rustc(s),
        )

    def test_a_relative_cargo_home_is_the_one_cargo_finds_from_the_tree(self):
        with mock.patch.dict(os.environ, {"CARGO_HOME": "a-relative-home"}):
            s = Scratch(self)
            result = self.build(s)
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(
            self.reaching_rustc(s)[-1],
            "--remap-path-prefix=%s/a-relative-home/registry/src"
            "=/cargo/registry/src" % os.path.realpath(s.tree),
        )

    def test_rustflags_of_ones_own_are_kept_and_said_to_leave_the_paths_in(
        self,
    ):
        """A person's own flags for the wasm target come first and are kept;
        a RUSTFLAGS is not dropped either, and since cargo takes it in place
        of every target's rustflags, the remap and the vector instructions
        with them, the build says so rather than shipping the paths, and a
        bundle that decodes a sample at a time, unseen."""
        s = Scratch(self)
        result = self.build(s, REMAP_VARIABLE + "=-Cdebug-assertions")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        reaching = self.reaching_rustc(s)
        self.assertEqual(reaching[:2], ["-Cdebug-assertions", SIMD])
        self.assertEqual(len(reaching), 4, reaching)
        self.assertEqual(notes(result), [])
        s = Scratch(self)
        result = self.build(s, "RUSTFLAGS=-Copt-level=2")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        said = notes(result)
        self.assertEqual(len(said), 1, result.stdout)
        self.assertIn("RUSTFLAGS", said[0])
        self.assertIn("names the paths", said[0])
        # The vector instructions go with the remap, and that is said too.
        self.assertIn("vector instructions", said[0])

    def test_build_rustflags_of_ones_own_still_reach_the_bundle(self):
        """cargo uses build.rustflags only when no target's rustflags apply,
        and the remap is the wasm target's, so a CARGO_BUILD_RUSTFLAGS was
        dropped from the bundle's build unseen while check_wasm kept it
        (T1-15 of the same review). The recipe gives its words to the wasm
        target, ahead of the remap, as cargo would have used them: only
        while the wasm target's variable is empty, since cargo takes that
        variable in its place."""
        s = Scratch(self)
        result = self.build(s, "CARGO_BUILD_RUSTFLAGS=--cfg person_flag")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        reaching = self.reaching_rustc(s)
        self.assertEqual(reaching[:3], ["--cfg", "person_flag", SIMD])
        self.assertEqual(len(reaching), 5, reaching)
        s = Scratch(self)
        result = self.build(
            s,
            "CARGO_BUILD_RUSTFLAGS=--cfg person_flag",
            REMAP_VARIABLE + "=-Cdebug-assertions",
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        reaching = self.reaching_rustc(s)
        self.assertEqual(reaching[0], "-Cdebug-assertions")
        self.assertNotIn("person_flag", reaching)

    def test_wasm_size_finishes_the_bundle_as_the_makefile_builds_it(self):
        """tools/wasm_size.py's by-hand recipe keeps a name section on a
        bundle whose code and data are the shipped bundle's, which holds only
        while its cargo build is given the same remap: the recipe's
        `--config`, evaluated by sh in the tree with the same home, is the
        flags the Makefile hands wasm-pack."""
        sys.path.insert(0, os.path.join(ROOT, "tools"))
        try:
            import wasm_size
        finally:
            sys.path.pop(0)
        env = {k: v for k, v in os.environ.items() if k != "CARGO_HOME"}
        env["HOME"] = os.path.join(
            tempfile.gettempdir(), "a-home-that-is-not-there"
        )
        with mock.patch.dict(os.environ, env, clear=True):
            s = Scratch(self)
            result = self.build(s)
            self.assertEqual(
                result.returncode, 0, result.stdout + result.stderr
            )
            evaluated = subprocess.run(
                [
                    "sh",
                    "-c",
                    'printf "%%s" "%s"' % recipe_config(wasm_size.__doc__),
                ],
                cwd=s.tree,
                env=dict(clean_env(), PWD=os.path.realpath(s.tree)),
                capture_output=True,
                text=True,
                check=True,
            ).stdout
        self.assertTrue(
            evaluated.startswith(WASM_RUSTFLAGS_KEY + "="), evaluated
        )
        self.assertEqual(config_rustflags(evaluated), self.reaching_rustc(s))


def tracked_shell_scripts():
    """Every file git tracks here whose first line runs sh or bash, the
    tree's shell scripts whatever their names."""
    names = git(ROOT, "ls-files", "-z").split("\0")
    scripts = []
    for name in names:
        path = os.path.join(ROOT, name)
        if not name or not os.path.isfile(path):
            continue
        with open(path, "rb") as f:
            first = f.readline()
        if re.match(rb"#!\S*(/|env )(ba)?sh\b", first):
            scripts.append(name)
    return sorted(scripts)


class ScriptStyle(unittest.TestCase):
    """The scripts' style is part of the gate (CLAUDE.md, Working rules):
    `make lint` holds every shell script to shellcheck with every optional
    check on, and the Python to ruff's formatter and linter."""

    def test_lint_checks_every_shell_script_and_the_python(self):
        s = Scratch(self)
        for name in ("cargo", "shellcheck", "ruff"):
            s.stub(name)
        result = s.make("lint")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        log = s.logged()
        shellcheck = [
            line.split() for line in log if line.startswith("shellcheck ")
        ]
        self.assertEqual(len(shellcheck), 1, log)
        self.assertEqual(shellcheck[0][:2], ["shellcheck", "--enable=all"])
        self.assertEqual(sorted(shellcheck[0][2:]), tracked_shell_scripts())
        self.assertIn("ruff format --check --quiet", log)
        self.assertIn("ruff check --quiet", log)

    def test_the_tree_has_its_shell_scripts(self):
        """The guard above finds scripts by their first line: it sees the
        six the tree has, so it would see a seventh."""
        self.assertEqual(
            tracked_shell_scripts(),
            [
                ".githooks/commit-msg",
                ".githooks/pre-commit",
                ".githooks/pre-push",
                "container/entrypoint.sh",
                "remo-proxy/tests/fixtures/make-certs.sh",
                "tools/fuzz_run.sh",
                "tools/suite/folder_guest.sh",
            ],
        )

    def test_a_missing_checker_fails_the_gate_and_says_how_to_get_it(self):
        for present in ("shellcheck", "ruff"):
            with self.subTest(present=present):
                s = Scratch(self)
                s.stub(present)
                result = s.make("lint_scripts", stubs_alone=True)
                self.assertNotEqual(result.returncode, 0)
                missing = "ruff" if present == "shellcheck" else "shellcheck"
                self.assertIn(
                    "lint_scripts: %s not found" % missing, result.stderr
                )
                self.assertIn("dnf install ShellCheck ruff", result.stderr)
                self.assertEqual(s.logged(), [])


class Notices(unittest.TestCase):
    """RD-1 (docs/audit/2026-11-06-release-review/): the gate holds the
    committed third-party notices to Cargo.lock, through the tool's check
    mode, and runs the tool's doctests; `make notices` writes the file."""

    def test_the_gate_checks_the_notices_and_tests_the_tool(self):
        s = Scratch(self)
        for name in (
            "cargo",
            "node",
            "python3",
            "cargo-sweep",
            "shellcheck",
            "ruff",
        ):
            s.stub(name)
        result = s.make(
            "check", "WASM_CC_PROBE=true", "SWEEP_ATIME_MOVES=true"
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertIn(
            "python3 tools/third_party_notices.py --check", s.logged()
        )
        self.assertIn(
            "python3 -m doctest tools/third_party_notices.py", s.logged()
        )

    def test_the_notices_name_the_standard_library_and_what_it_vendors(self):
        """Every Rust program compiles in the standard library, and with it
        the crates its own lock vendors, which Cargo.lock never names: the
        committed notices list them, dlmalloc, the bundle's allocator,
        among them (T1-14 of docs/audit/2026-11-06-release-review/)."""
        with open(
            os.path.join(ROOT, "static", "third-party-notices.txt"),
            encoding="utf-8",
        ) as f:
            entries = {}
            for block in f.read().split("\n\n"):
                lines = block.splitlines()
                into = [
                    line
                    for line in lines[1:]
                    if line.startswith("    Compiled into: ")
                ]
                if into:
                    entries[lines[0].rsplit(" ", 1)[0]] = into[0].split(
                        ": ", 1
                    )[1]
        self.assertEqual(
            entries.get("Rust standard library"),
            "the proxy and the browser's bundle",
        )
        self.assertEqual(entries.get("dlmalloc"), "the browser's bundle")
        for vendored in (
            "hashbrown",
            "compiler_builtins",
            "gimli",
            "addr2line",
            "rustc-demangle",
        ):
            self.assertIn(vendored, entries)

    def test_make_notices_writes_the_file(self):
        s = Scratch(self)
        s.stub("python3")
        result = s.make("notices")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(s.logged(), ["python3 tools/third_party_notices.py"])


def reads_move_access_times(directory):
    """Whether a read moves a file's access time in `directory`, asked as
    the sweep asks it: one set back to 2000, then read."""
    probe = os.path.join(directory, "atime-probe")
    with open(probe, "w") as f:
        f.write("x")
    os.utime(probe, (946684800, os.stat(probe).st_mtime))
    with open(probe) as f:
        f.read()
    moved = os.stat(probe).st_atime > 946684800 + 86400
    os.remove(probe)
    return moved


class Sweep(unittest.TestCase):
    """R1-18: the sweep runs after every other step of the gate, and only
    where a read moves an access time. cargo-sweep dates a unit by the newest
    access time of its fingerprint files, which a build that uses the unit
    reads (cargo writes invoked.timestamp only when it builds a unit again),
    so the gate deleting what it was using under `make -j check`, or on a
    noatime mount, is what the sweep's own rule says never happens."""

    def test_the_sweep_waits_for_every_other_step_of_the_gate(self):
        s = Scratch(self)
        # Each step's programs take a while and say when they are done; the
        # sweep must not start before the last of them is. A twentieth of a
        # second is enough: a sweep started beside the steps, as before
        # R1-18's fix, is called before the first of them is done.
        for name in ("cargo", "node", "python3", "shellcheck", "ruff"):
            s.stub(name, 'sleep 0.05; echo "done %s" >> "%s"' % (name, s.log))
        s.stub("cargo-sweep")
        result = s.make(
            "-j8", "check", "WASM_CC_PROBE=true", "SWEEP_ATIME_MOVES=true"
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        log = s.logged()
        swept = [
            i for i, line in enumerate(log) if line.startswith("cargo-sweep ")
        ]
        done = [i for i, line in enumerate(log) if line.startswith("done ")]
        self.assertEqual(len(swept), 1, log)
        self.assertTrue(done, log)
        self.assertGreater(swept[0], max(done), log)

    def test_the_sweep_stands_aside_where_a_read_moves_no_access_time(self):
        s = Scratch(self)
        s.stub("cargo-sweep")
        result = s.make("sweep", "SWEEP_ATIME_MOVES=false")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(s.logged(), [])
        self.assertIn("not swept", result.stdout)

    def test_the_probe_stands_aside_where_its_read_moves_no_access_time(self):
        """Q1-16: the real probe, with a `cat` that reads nothing standing in
        for a mount where a read moves no access time. The tests beside it
        answer for the probe or run it where reads do move access times, so
        none of them could fail on a probe that always said yes."""
        s = Scratch(self)
        s.stub("cat")
        s.stub("cargo-sweep")
        result = s.make("sweep")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue(
            [line for line in s.logged() if line.startswith("cat ")],
            "the probe reads its file with something other than cat, which this test stubs",
        )
        self.assertEqual(
            [line for line in s.logged() if line.startswith("cargo-sweep")],
            [],
            result.stdout,
        )
        self.assertIn("not swept", result.stdout)

    def test_the_sweep_asks_the_target_directory_whether_reads_move_access_times(
        self,
    ):
        s = Scratch(self)
        s.stub("cargo-sweep")
        result = s.make("sweep", "SWEEP_DAYS=3")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        expected = (
            ["cargo-sweep sweep --time 3 ."]
            if reads_move_access_times(s.tree)
            else []
        )
        self.assertEqual(s.logged(), expected, result.stdout)

    def test_the_probe_is_in_the_target_directory_cargo_sweep_sweeps(self):
        """Q1-17: cargo-sweep sweeps the target directory cargo metadata
        names, which a cargo configuration's [build] target-dir, a user's
        own included, moves away from ./target: the probe asked ./target's
        mount while the sweep deleted from another's."""
        s = Scratch(self)
        elsewhere = os.path.join(s.base, "elsewhere")
        os.mkdir(os.path.join(s.base, ".cargo"))
        with open(os.path.join(s.base, ".cargo", "config.toml"), "w") as f:
            f.write("[build]\ntarget-dir = %s\n" % json.dumps(elsewhere))
        with open(os.path.join(s.tree, "Cargo.toml"), "w") as f:
            f.write(
                '[package]\nname = "scratch"\nversion = "0.1.0"\nedition = "2021"\n'
            )
        os.mkdir(os.path.join(s.tree, "src"))
        open(os.path.join(s.tree, "src", "lib.rs"), "w").close()
        s.stub("cargo-sweep")
        result = s.make("sweep")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertTrue(
            os.path.exists(os.path.join(elsewhere, ".sweep-atime-probe")),
            result.stdout,
        )
        self.assertFalse(
            os.path.exists(os.path.join(s.tree, "target")), result.stdout
        )


class FuzzCap(unittest.TestCase):
    """docs/audit/2026-11-21-fuzz-campaign-oom.md: every container of fuzz
    work shares one total and is the first to go. A campaign's containers had
    caps of 289 GiB between them on a host of 251, one beside them had none,
    and the kernel killed the desktop and the deployed proxy before any of
    them. So tools/fuzz_run.sh starts each: the slice's limits first, then
    the container in the slice, or nothing."""

    SLICE = "remo-fuzz.slice"
    REMOTE = 'if [ "$1" = info ]; then echo true; fi'

    def scratch(self, podman="", systemctl=""):
        s = Scratch(self)
        os.mkdir(os.path.join(s.tree, "tools"))
        shutil.copy(
            os.path.join(ROOT, "tools", "fuzz_run.sh"),
            os.path.join(s.tree, "tools"),
        )
        s.stub("podman", podman)
        s.stub("systemctl", systemctl)
        return s

    def calls(self, s, program, verb):
        return [
            line.split()
            for line in s.logged()
            if line.startswith("%s %s" % (program, verb))
        ]

    def run_script(self, s, *args, **variables):
        env = clean_env()
        env["PATH"] = s.bin + os.pathsep + env.get("PATH", "")
        env.update(variables)
        return subprocess.run(
            [os.path.join(s.tree, "tools", "fuzz_run.sh")] + list(args),
            env=env,
            capture_output=True,
            text=True,
            timeout=60,
        )

    def half_the_processors(self):
        return max(1, os.sysconf("SC_NPROCESSORS_ONLN") // 2)

    def test_make_fuzz_sets_the_total_and_starts_its_container_under_it(self):
        s = self.scratch()
        result = s.make("fuzz", "TIME=1")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(
            self.calls(s, "systemctl", ""),
            [
                [
                    "systemctl",
                    "--user",
                    "set-property",
                    "--runtime",
                    self.SLICE,
                    "MemoryMax=25%",
                    "MemorySwapMax=0",
                    "CPUQuota=%d%%" % (self.half_the_processors() * 100),
                ]
            ],
        )
        runs = self.calls(s, "podman", "run")
        self.assertEqual(len(runs), 1, s.logged())
        self.assertEqual(
            runs[0][2:4],
            ["--cgroup-parent=" + self.SLICE, "--oom-score-adj=1000"],
        )
        # Its own bound stays, inside the total.
        self.assertIn("--memory=16g", runs[0])
        image = runs[0].index("remo-fuzz")
        self.assertEqual(
            runs[0][image + 1 : image + 4], ["cargo", "fuzz", "run"], runs[0]
        )
        # The limits are there before the container is.
        log = s.logged()
        self.assertLess(
            log.index(" ".join(self.calls(s, "systemctl", "")[0])),
            log.index(" ".join(runs[0])),
        )

    def test_every_recipe_that_runs_the_fuzz_image_goes_through_it(self):
        for target in ("fuzz_seed", "fuzz_list"):
            with self.subTest(target):
                s = self.scratch()
                result = s.make(target)
                self.assertEqual(
                    result.returncode, 0, result.stdout + result.stderr
                )
                runs = self.calls(s, "podman", "run")
                self.assertEqual(len(runs), 1, s.logged())
                self.assertIn("--cgroup-parent=" + self.SLICE, runs[0])
                self.assertEqual(
                    len(self.calls(s, "systemctl", "--user set-property")),
                    1,
                    s.logged(),
                )

    def test_the_total_and_the_processors_are_the_callers_to_set(self):
        s = self.scratch()
        result = s.make(
            "fuzz", "TIME=1", "FUZZ_MEMORY_TOTAL=8g", "FUZZ_CPUS=3"
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(
            self.calls(s, "systemctl", "")[0][5:],
            ["MemoryMax=8g", "MemorySwapMax=0", "CPUQuota=300%"],
        )

    def test_a_slice_that_cannot_be_set_starts_nothing(self):
        s = self.scratch(systemctl="exit 1")
        result = s.make("fuzz", "TIME=1")
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertEqual(self.calls(s, "podman", "run"), [], s.logged())
        self.assertIn("nothing is started", result.stderr)

    def test_no_systemctl_starts_nothing(self):
        s = self.scratch()
        os.remove(os.path.join(s.bin, "systemctl"))
        env = clean_env()
        # Only the stubs and what the script itself needs: no systemctl.
        tools = os.path.join(s.base, "tools")
        os.mkdir(tools)
        for name in ("sh", "getconf"):
            os.symlink(shutil.which(name), os.path.join(tools, name))
        env["PATH"] = s.bin + os.pathsep + tools
        result = subprocess.run(
            [os.path.join(s.tree, "tools", "fuzz_run.sh"), "--rm", "image"],
            env=env,
            capture_output=True,
            text=True,
            timeout=60,
        )
        self.assertNotEqual(result.returncode, 0, result.stdout)
        self.assertEqual(self.calls(s, "podman", "run"), [], s.logged())
        self.assertIn("nothing is started", result.stderr)

    def test_processors_that_are_no_count_start_nothing(self):
        for cpus in ("0", "half", "1.5", "-2"):
            with self.subTest(cpus):
                s = self.scratch()
                result = self.run_script(s, "--rm", "image", FUZZ_CPUS=cpus)
                self.assertEqual(
                    result.returncode, 2, result.stdout + result.stderr
                )
                self.assertEqual(
                    self.calls(s, "podman", "run"), [], s.logged()
                )
                self.assertEqual(
                    self.calls(s, "systemctl", ""), [], s.logged()
                )

    def test_a_campaigns_own_container_takes_the_same_way(self):
        # Any image and any arguments: FreeRDP's oracle over a fuzz corpus
        # was the container with no cap at all.
        s = self.scratch()
        result = self.run_script(
            s,
            "--rm",
            "--name",
            "oracle",
            "-v",
            "/a dir:/d:z",
            "localhost/oracle",
            "sh",
            "-c",
            "a  b",
        )
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(
            len(self.calls(s, "systemctl", "--user set-property")),
            1,
            s.logged(),
        )
        self.assertEqual(
            [line for line in s.logged() if line.startswith("podman run")],
            [
                "podman run --cgroup-parent=%s --oom-score-adj=1000 --rm --name oracle "
                "-v /a dir:/d:z localhost/oracle sh -c a  b" % self.SLICE
            ],
        )

    def test_a_remote_podman_is_bounded_by_its_machine(self):
        # A Mac's podman machine: the slice would be the Mac's, which has
        # none, and the machine's memory is what the containers share.
        s = self.scratch(podman=self.REMOTE)
        result = s.make("fuzz", "TIME=1")
        self.assertEqual(result.returncode, 0, result.stdout + result.stderr)
        self.assertEqual(self.calls(s, "systemctl", ""), [], s.logged())
        runs = self.calls(s, "podman", "run")
        self.assertEqual(len(runs), 1, s.logged())
        self.assertEqual(runs[0][2:4], ["--oom-score-adj=1000", "--rm"])
        self.assertNotIn("--cgroup-parent=" + self.SLICE, runs[0])

    def test_no_arguments_is_a_usage_error(self):
        s = self.scratch()
        result = self.run_script(s)
        self.assertEqual(result.returncode, 2, result.stdout + result.stderr)
        self.assertEqual(s.logged(), [])


if __name__ == "__main__":
    unittest.main()
