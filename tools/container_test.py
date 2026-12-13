#!/usr/bin/env python3
"""The container's entrypoint held to its contract (CLAUDE.md, The container).

`container/entrypoint.sh` turns the container's environment into the
proxy's flags, makes the page's self-signed certificate at the first start
and prints a Quadlet unit. Each test runs it with bash in a scratch
directory, `remo-proxy` and `openssl` replaced by stubs on PATH that write
what they were asked into a log, so nothing is served and no key is made.
The image itself is checked by building it and connecting through it
(docs/container.md), which no test here does.

`make test_tools` runs it; on its own, `python3 tools/container_test.py`.
"""

import os
import shutil
import subprocess
import tempfile
import unittest

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
ENTRYPOINT = os.path.join(ROOT, "container", "entrypoint.sh")
PIN = "sha256//QUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUFBQUE="

# A stub writes each argument on a line of its own, then a line `--`, so a
# test reads back exactly what the entrypoint handed it. The openssl stub
# also makes the two files its `-keyout` and `-out` name, as req would, and
# answers `x509 -checkend` as expiring when STUB_EXPIRING is set. The getent
# stub prints STUB_GETENT, as `getent ahosts` would, and fails as a name
# that does not resolve when it is unset.
STUB = r"""#!/bin/bash
log="$STUB_LOG"
{ printf '%s\n' "$(basename "$0")"; printf '%s\n' "$@"; printf -- '--\n'; } >> "$log"
if [ "$(basename "$0")" = getent ]; then
  [ -n "${STUB_GETENT:-}" ] || exit 2
  printf '%b' "$STUB_GETENT"
  exit 0
fi
if [ "$(basename "$0")" = openssl ]; then
  if [ "$1" = x509 ] && [ -n "${STUB_EXPIRING:-}" ]; then exit 1; fi
  while [ $# -gt 0 ]; do
    case "$1" in -keyout|-out) : > "$2"; shift ;; esac
    shift
  done
fi
"""


class Entrypoint(unittest.TestCase):
    def setUp(self):
        self.dir = tempfile.mkdtemp(prefix="remo-container-test-")
        self.addCleanup(shutil.rmtree, self.dir)
        self.bin = os.path.join(self.dir, "bin")
        self.data = os.path.join(self.dir, "data")
        os.mkdir(self.bin)
        os.mkdir(self.data)
        for name in ("remo-proxy", "openssl", "getent"):
            path = os.path.join(self.bin, name)
            with open(path, "w") as f:
                f.write(STUB)
            os.chmod(path, 0o755)
        self.log = os.path.join(self.dir, "log")

    def run_entry(self, *args, **env):
        base = {
            "PATH": self.bin + os.pathsep + os.environ["PATH"],
            "STUB_LOG": self.log,
            "REMO_DATA": self.data,
            "HOSTNAME": "box",
        }
        base.update(env)
        return subprocess.run(
            ["bash", ENTRYPOINT, *args],
            env=base,
            capture_output=True,
            text=True,
            timeout=30,
        )

    def calls(self):
        """Each stub call as (program, [arguments])."""
        if not os.path.exists(self.log):
            return []
        out, cur = [], None
        with open(self.log) as f:
            text = f.read()
        for line in text.split("\n"):
            if cur is None:
                if line:
                    cur = (line, [])
            elif line == "--":
                out.append(cur)
                cur = None
            else:
                cur[1].append(line)
        return out

    def proxy_args(self):
        runs = [a for p, a in self.calls() if p == "remo-proxy"]
        self.assertEqual(len(runs), 1, self.calls())
        return runs[0]

    def test_no_target_is_refused_naming_the_variable(self):
        r = self.run_entry(REMO_SERVER_PIN=PIN)
        self.assertEqual(r.returncode, 2)
        self.assertIn("REMO_TARGET", r.stderr)
        self.assertEqual(self.calls(), [])

    def test_no_pin_is_refused_saying_where_it_comes_from(self):
        r = self.run_entry(REMO_TARGET="127.0.0.1")
        self.assertEqual(r.returncode, 2)
        self.assertIn("REMO_SERVER_PIN", r.stderr)
        self.assertIn("docs/container.md", r.stderr)
        self.assertEqual(self.calls(), [])

    def test_a_pin_that_is_not_one_is_refused(self):
        r = self.run_entry(REMO_TARGET="127.0.0.1", REMO_SERVER_PIN="AbCdEf")
        self.assertEqual(r.returncode, 2)
        self.assertIn("sha256//", r.stderr)
        self.assertEqual(self.calls(), [])

    def test_the_proxy_runs_with_the_target_the_pin_and_https(self):
        r = self.run_entry(REMO_TARGET="127.0.0.1", REMO_SERVER_PIN=PIN)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(
            self.proxy_args(),
            [
                "--listen",
                "0.0.0.0:8443",
                "--tls-cert",
                os.path.join(self.data, "tls.crt"),
                "--tls-key",
                os.path.join(self.data, "tls.key"),
                "--allow",
                "127.0.0.1:3389",
                "--server-pin",
                PIN,
            ],
        )

    def test_a_target_keeps_its_port_and_listen_can_be_changed(self):
        r = self.run_entry(
            REMO_TARGET="grd.example:3390",
            REMO_SERVER_PIN=PIN,
            REMO_LISTEN="127.0.0.1:9000",
            STUB_GETENT="203.0.113.7     STREAM grd.example\\n",
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        args = self.proxy_args()
        self.assertEqual(args[args.index("--allow") + 1], "grd.example:3390")
        self.assertEqual(
            args[args.index("--allow-cidr") + 1], "203.0.113.7/32:3390"
        )
        self.assertEqual(args[args.index("--listen") + 1], "127.0.0.1:9000")

    def test_a_name_on_the_lan_is_allowed_by_each_address_it_resolves_to(self):
        # An --allow name reaches public addresses alone, so a LAN name
        # resolving to 192.168.x was refused at connect; each address it
        # resolves to at the start is allowed as itself (CLAUDE.md, The
        # container).
        getent = (
            "192.168.1.20    STREAM rdp.lan\\n192.168.1.20    DGRAM\\n192.168.1.20    RAW\\n"
            "fd00::5         STREAM\\n"
        )
        r = self.run_entry(
            REMO_TARGET="rdp.lan", REMO_SERVER_PIN=PIN, STUB_GETENT=getent
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        args = self.proxy_args()
        allowed = [
            args[i + 1]
            for i, a in enumerate(args)
            if a in ("--allow", "--allow-cidr")
        ]
        self.assertEqual(
            allowed,
            ["rdp.lan:3389", "192.168.1.20/32:3389", "[fd00::5/128]:3389"],
        )
        self.assertIn("192.168.1.20", r.stderr)
        self.assertIn([p for p, _ in self.calls()].count("getent"), [1])

    def test_a_name_that_does_not_resolve_is_refused_asking_for_its_address(
        self,
    ):
        r = self.run_entry(REMO_TARGET="nowhere.lan", REMO_SERVER_PIN=PIN)
        self.assertEqual(r.returncode, 2)
        self.assertIn("nowhere.lan", r.stderr)
        self.assertIn("IP address", r.stderr)
        self.assertNotIn("remo-proxy", [p for p, _ in self.calls()])

    def test_an_address_target_is_not_looked_up(self):
        r = self.run_entry(REMO_TARGET="[fd00::1]:3390", REMO_SERVER_PIN=PIN)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertNotIn("getent", [p for p, _ in self.calls()])
        self.assertNotIn("--allow-cidr", self.proxy_args())

    def test_an_ipv6_target_takes_the_default_port_in_brackets(self):
        r = self.run_entry(REMO_TARGET="[fd00::1]", REMO_SERVER_PIN=PIN)
        self.assertEqual(r.returncode, 0, r.stderr)
        args = self.proxy_args()
        self.assertEqual(args[args.index("--allow") + 1], "[fd00::1]:3389")

    def test_the_first_start_makes_a_self_signed_certificate_naming_the_host(
        self,
    ):
        r = self.run_entry(
            REMO_TARGET="127.0.0.1",
            REMO_SERVER_PIN=PIN,
            REMO_HOSTNAMES="box.lan,192.168.1.10",
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        ossl = [a for p, a in self.calls() if p == "openssl"]
        self.assertEqual(len(ossl), 1)
        args = ossl[0]
        self.assertEqual(args[:2], ["req", "-x509"])
        # 825 days, the most Apple's platforms take for a TLS server
        # certificate, and marked as the entrypoint's own.
        self.assertEqual(args[args.index("-days") + 1], "825")
        self.assertTrue(
            os.path.exists(os.path.join(self.data, "tls.made-by-remo"))
        )
        san = args[args.index("-addext") + 1]
        self.assertEqual(san, "subjectAltName=DNS:box.lan,IP:192.168.1.10")
        self.assertTrue(os.path.exists(os.path.join(self.data, "tls.crt")))
        self.assertIn("tls.crt", r.stderr)

    def test_a_kept_certificate_is_used_again(self):
        for name in ("tls.crt", "tls.key"):
            open(os.path.join(self.data, name), "w").close()
        r = self.run_entry(REMO_TARGET="127.0.0.1", REMO_SERVER_PIN=PIN)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual([p for p, _ in self.calls()], ["remo-proxy"])

    def test_a_made_certificate_near_its_end_is_made_again(self):
        for name in ("tls.crt", "tls.key", "tls.made-by-remo"):
            open(os.path.join(self.data, name), "w").close()
        r = self.run_entry(
            REMO_TARGET="127.0.0.1", REMO_SERVER_PIN=PIN, STUB_EXPIRING="1"
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        ossl = [a for p, a in self.calls() if p == "openssl"]
        self.assertEqual([a[0] for a in ossl], ["x509", "req"])
        self.assertEqual(
            ossl[0][ossl[0].index("-checkend") + 1], str(30 * 86400)
        )

    def test_a_made_certificate_with_time_left_is_kept(self):
        for name in ("tls.crt", "tls.key", "tls.made-by-remo"):
            open(os.path.join(self.data, name), "w").close()
        r = self.run_entry(REMO_TARGET="127.0.0.1", REMO_SERVER_PIN=PIN)
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(
            [a[0] for p, a in self.calls() if p == "openssl"], ["x509"]
        )

    def test_an_operators_own_certificate_is_never_replaced(self):
        for name in ("tls.crt", "tls.key"):
            open(os.path.join(self.data, name), "w").close()
        r = self.run_entry(
            REMO_TARGET="127.0.0.1", REMO_SERVER_PIN=PIN, STUB_EXPIRING="1"
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual([p for p, _ in self.calls()], ["remo-proxy"])

    def test_without_names_the_certificate_names_the_host_and_localhost(self):
        r = self.run_entry(REMO_TARGET="127.0.0.1", REMO_SERVER_PIN=PIN)
        self.assertEqual(r.returncode, 0, r.stderr)
        args = [a for p, a in self.calls() if p == "openssl"][0]
        san = args[args.index("-addext") + 1]
        self.assertTrue(
            san.startswith(
                "subjectAltName=DNS:box,DNS:localhost,IP:127.0.0.1"
            ),
            san,
        )

    def test_flags_given_replace_the_environment_and_reach_the_proxy_as_given(
        self,
    ):
        r = self.run_entry(
            "--listen",
            "127.0.0.1:8081",
            "--allow",
            "10.0.0.5:3389",
            "--insecure-server-tls",
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        self.assertEqual(
            self.proxy_args(),
            [
                "--listen",
                "127.0.0.1:8081",
                "--allow",
                "10.0.0.5:3389",
                "--insecure-server-tls",
            ],
        )
        self.assertEqual([p for p, _ in self.calls()], ["remo-proxy"])

    def test_quadlet_prints_a_unit_with_the_environment_given(self):
        r = self.run_entry(
            "quadlet",
            REMO_TARGET="127.0.0.1",
            REMO_SERVER_PIN=PIN,
            REMO_IMAGE="ghcr.io/patchon/remo:latest",
        )
        self.assertEqual(r.returncode, 0, r.stderr)
        unit = r.stdout
        for line in (
            "[Container]",
            "Image=ghcr.io/patchon/remo:latest",
            "Network=host",
            "Volume=remo:/var/lib/remo:Z",
            "Environment=REMO_TARGET=127.0.0.1",
            "Environment=REMO_SERVER_PIN=" + PIN,
            "WantedBy=default.target",
        ):
            self.assertIn(line + "\n", unit)
        self.assertEqual(self.calls(), [])

    def test_quadlet_wants_the_pin_too(self):
        r = self.run_entry("quadlet", REMO_TARGET="127.0.0.1")
        self.assertEqual(r.returncode, 2)
        self.assertIn("REMO_SERVER_PIN", r.stderr)
        self.assertEqual(r.stdout, "")

    def test_an_unknown_word_is_refused_with_the_usage(self):
        r = self.run_entry(
            "serve", REMO_TARGET="127.0.0.1", REMO_SERVER_PIN=PIN
        )
        self.assertEqual(r.returncode, 2)
        self.assertIn("quadlet", r.stderr)
        self.assertEqual(self.calls(), [])


if __name__ == "__main__":
    unittest.main()
