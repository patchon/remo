"""Refuse a commit or a push that names something private.

The repository names nobody's machines, accounts or life (CLAUDE.md,
Working rules). The words that rule guards cannot be listed here, since
the list would put them in the tree, so they live in files outside it,
which `git config hooks.privateTerms` names, a value for each: a general
list of the words no repository may name, set once for all of them
(`git config --global`), and the repository's own list, set in its clone
(`git config --add`), which may add words and may excuse one of the
general list that is this repository's to name, by a line that starts
with `!`. A list is one regular expression a line, matched without regard
to case, `#` starting a comment; the lists are read as one. An excuse
lets through only what it matches whole, so `!acme` excuses "acme" and
not "acme-7". With no list named nothing is checked; with a list named
whose file is missing, everything is refused, so that a list moved away
is not a guard turned off unseen.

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


def read_list(text):
    """A list's expressions: those it refuses, and those it excuses.

    >>> read_list('# a comment\\n\\nfoo\\n  !bar \\nbaz(?!@x)\\n')
    (['foo', 'baz(?!@x)'], ['bar'])
    >>> read_list('# nothing\\n')
    ([], [])
    """
    refused, excused = [], []
    for line in text.splitlines():
        line = line.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith("!"):
            excused.append(line[1:].strip())
        else:
            refused.append(line)
    return refused, excused


class Terms:
    """The lists' words as one check: what they refuse, less what they excuse.

    >>> terms = Terms.of(['host-a\\nacme\\nacme-\\\\d+', '!acme'])
    >>> terms.found('made by ACME'), terms.found('it ran on acme-7')
    (None, 'acme-7')
    >>> terms.found('acme on host-a'), terms.found('nothing here')
    ('host-a', None)
    >>> Terms.of(['# nothing\\n', '!acme']) is None
    True
    """

    def __init__(self, refused, excused):
        self.any = re.compile("|".join(f"(?:{e})" for e in refused), re.I)
        self.each = [re.compile(e, re.I) for e in refused]
        self.excused = [re.compile(e, re.I) for e in excused]

    @classmethod
    def of(cls, texts):
        """The lists' texts as one check, or None where none refuses a word."""
        refused, excused = [], []
        for text in texts:
            more, less = read_list(text)
            refused += more
            excused += less
        return cls(refused, excused) if refused else None

    def found(self, line):
        """The first word of the line that is refused, or None.

        Each word is looked for on its own, so that one excused where it
        stands does not hide another that begins there.
        """
        if not self.any.search(line):
            return None
        first = None
        for pattern in self.each:
            for match in pattern.finditer(line):
                word = match.group(0)
                if any(e.fullmatch(word) for e in self.excused):
                    continue
                if first is None or match.start() < first[0]:
                    first = (match.start(), word)
                break
        return first and first[1]


def hits(terms, data):
    """Each line of the bytes that holds a term, as (line, what it matched).

    >>> terms = Terms.of(['host-a\\nacme\\nwidgetco', '!widgetco'])
    >>> hits(terms, b'one\\nwe ran it on Host-A\\nACME and host-a\\n')
    [(2, 'Host-A'), (3, 'ACME')]
    >>> hits(terms, b'\\x00\\xffbinary with acme inside')
    [(1, 'acme')]
    >>> hits(terms, b'nothing here, widgetco')
    []
    """
    found = []
    text = data.decode("utf-8", "replace")
    for number, line in enumerate(text.split("\n"), 1):
        word = terms.found(line)
        if word is not None:
            found.append((number, word))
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


def check_staged(terms):
    names = git(
        "diff", "--cached", "--name-only", "-z", "--diff-filter=ACMR"
    ).split(b"\0")
    objects, out = Objects(), []
    for name in filter(None, names):
        path = name.decode("utf-8", "surrogateescape")
        out += report("file name", hits(terms, name))
        _, data = objects.read(":" + path)
        out += report(path, hits(terms, data))
    return out


def check_message(terms, path):
    with open(path, "rb") as f:
        data = f.read()
    kept = b"\n".join(
        line for line in data.split(b"\n") if not line.startswith(b"#")
    )
    return report("commit message", hits(terms, kept))


def check_push(terms, remote, lines):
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
            out += report(f"tag {parts[0]}", hits(terms, message_of(data)))
        listed = git("rev-list", "--objects", *span).decode().splitlines()
        for entry in listed:
            name, _, path = entry.partition(" ")
            if name in seen:
                continue
            seen.add(name)
            kind, data = objects.read(name)
            if kind == "commit":
                where = f"commit {name[:12]} message"
                out += report(where, hits(terms, message_of(data)))
            elif kind == "blob":
                where = f"{path} in {name[:12]}"
                out += report(where, hits(terms, data))
                out += report("file name", hits(terms, path.encode()))
    return out


def main(argv):
    try:
        listed = git("config", "--path", "--get-all", "hooks.privateTerms")
    except subprocess.CalledProcessError:
        return 0
    list_paths = listed.decode().splitlines()
    texts = []
    for list_path in list_paths:
        if not os.path.isfile(list_path):
            print(
                f"private_terms: a list hooks.privateTerms names, {list_path},"
                " is not there; refusing until it is",
                file=sys.stderr,
            )
            return 1
        with open(list_path, encoding="utf-8") as f:
            texts.append(f.read())
    terms = Terms.of(texts)
    if terms is None:
        return 0
    if argv[1:2] == ["staged"]:
        out = check_staged(terms)
    elif argv[1:2] == ["message"] and len(argv) == 3:
        out = check_message(terms, argv[2])
    elif argv[1:2] == ["push"] and len(argv) == 3:
        out = check_push(terms, argv[2], sys.stdin.read().splitlines())
    else:
        print(__doc__, file=sys.stderr)
        return 2
    for line in out:
        print(line, file=sys.stderr)
    if out:
        print(
            f"private_terms: refused; the lists are {', '.join(list_paths)}"
            " (CLAUDE.md: the repository names nobody's machines, accounts"
            " or life)",
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
