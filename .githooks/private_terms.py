"""Refuse a commit or a push that names something private.

The repository names nobody's machines, accounts or life (CLAUDE.md,
Working rules). The words that rule guards cannot be listed here, since
the list would put them in the tree, so they live in a file outside it,
which `git config hooks.privateTerms` names: one regular expression a
line, matched without regard to case, `#` starting a comment. With no
such setting nothing is checked; with a setting whose file is missing,
everything is refused, so that a list moved away is not a guard turned
off unseen.

The hooks in this directory run it:

    private_terms.py staged          the files a commit changes, as staged
    private_terms.py message FILE    a commit message
    private_terms.py push REMOTE     what a push adds, read as pre-push's
                                     standard input gives it

A hit names where it is and what it matched, and the hook fails.
"""

import os
import re
import subprocess
import sys

ZERO = "0" * 40


def read_patterns(text):
    """The list's expressions as one pattern, or None for an empty list.

    >>> p = read_patterns('# a comment\\n\\nfoo\\nbar(?!@x)\\n')
    >>> bool(p.search('a FOO here')), bool(p.search('bar@x'))
    (True, False)
    >>> read_patterns('# nothing\\n') is None
    True
    """
    lines = [
        line.strip()
        for line in text.splitlines()
        if line.strip() and not line.lstrip().startswith("#")
    ]
    if not lines:
        return None
    return re.compile("|".join(f"(?:{line})" for line in lines), re.I)


def hits(pattern, data):
    """Each line of the bytes that holds a term, as (line, what it matched).

    >>> p = read_patterns('host-a\\nacme')
    >>> hits(p, b'one\\nwe ran it on Host-A\\nACME and host-a\\n')
    [(2, 'Host-A'), (3, 'ACME')]
    >>> hits(p, b'\\x00\\xffbinary with acme inside')
    [(1, 'acme')]
    >>> hits(p, b'nothing here')
    []
    """
    found = []
    text = data.decode("utf-8", "replace")
    for number, line in enumerate(text.split("\n"), 1):
        match = pattern.search(line)
        if match:
            found.append((number, match.group(0)))
    return found


def report(where, found):
    """The lines a refusal prints.

    >>> report('docs/a.md', [(3, 'acme')])
    ['private_terms: docs/a.md:3 names "acme"']
    """
    return [f'private_terms: {where}:{n} names "{term}"' for n, term in found]


def git(*args, data=None):
    return subprocess.run(
        ["git", *args], input=data, capture_output=True, check=True
    ).stdout


class Objects:
    """One `git cat-file --batch` for every object a check reads."""

    def __init__(self):
        self.proc = subprocess.Popen(
            ["git", "cat-file", "--batch"],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
        )

    def read(self, name):
        self.proc.stdin.write(name.encode() + b"\n")
        self.proc.stdin.flush()
        head = self.proc.stdout.readline().split()
        if len(head) < 3:
            return None, b""
        data = self.proc.stdout.read(int(head[2]))
        self.proc.stdout.read(1)
        return head[1].decode(), data


def message_of(data):
    """A commit's or a tag's message, its headers left out."""
    return data.partition(b"\n\n")[2]


def check_staged(pattern):
    names = git(
        "diff", "--cached", "--name-only", "-z", "--diff-filter=ACMR"
    ).split(b"\0")
    objects, out = Objects(), []
    for name in filter(None, names):
        path = name.decode("utf-8", "surrogateescape")
        out += report("file name", hits(pattern, name))
        _, data = objects.read(":" + path)
        out += report(path, hits(pattern, data))
    return out


def check_message(pattern, path):
    with open(path, "rb") as f:
        data = f.read()
    kept = b"\n".join(
        line for line in data.split(b"\n") if not line.startswith(b"#")
    )
    return report("commit message", hits(pattern, kept))


def check_push(pattern, remote, lines):
    objects, out, seen = Objects(), [], set()
    for line in lines:
        parts = line.split()
        if len(parts) != 4 or parts[1] == ZERO:
            continue
        local, remote_sha = parts[1], parts[3]
        if remote_sha == ZERO:
            span = [local, "--not", f"--remotes={remote}"]
        else:
            span = [f"{remote_sha}..{local}"]
        kind, data = objects.read(local)
        if kind == "tag":
            out += report(f"tag {parts[0]}", hits(pattern, message_of(data)))
        listed = git("rev-list", "--objects", *span).decode().splitlines()
        for entry in listed:
            name, _, path = entry.partition(" ")
            if name in seen:
                continue
            seen.add(name)
            kind, data = objects.read(name)
            if kind == "commit":
                where = f"commit {name[:12]} message"
                out += report(where, hits(pattern, message_of(data)))
            elif kind == "blob":
                where = f"{path} in {name[:12]}"
                out += report(where, hits(pattern, data))
                out += report("file name", hits(pattern, path.encode()))
    return out


def main(argv):
    try:
        listed = git("config", "--path", "--get", "hooks.privateTerms")
    except subprocess.CalledProcessError:
        return 0
    list_path = listed.decode().strip()
    if not os.path.isfile(list_path):
        print(
            f"private_terms: the list hooks.privateTerms names, {list_path},"
            " is not there; refusing until it is",
            file=sys.stderr,
        )
        return 1
    with open(list_path, encoding="utf-8") as f:
        pattern = read_patterns(f.read())
    if pattern is None:
        return 0
    if argv[1:2] == ["staged"]:
        out = check_staged(pattern)
    elif argv[1:2] == ["message"] and len(argv) == 3:
        out = check_message(pattern, argv[2])
    elif argv[1:2] == ["push"] and len(argv) == 3:
        out = check_push(pattern, argv[2], sys.stdin.read().splitlines())
    else:
        print(__doc__, file=sys.stderr)
        return 2
    for line in out:
        print(line, file=sys.stderr)
    if out:
        print(
            f"private_terms: refused; the list is {list_path} (CLAUDE.md:"
            " the repository names nobody's machines, accounts or life)",
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
