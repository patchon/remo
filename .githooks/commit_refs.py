"""Refuse a commit hash that a reader cannot follow.

Every commit a document, a code comment or a commit message names by its
hash is one a reader can find (CLAUDE.md, Working rules): this
repository's own, which the history the text stands on holds, or another
project's, which the same document or message links to by a URL that
holds the hash. So a hash of a branch never merged, of a history since
rewritten, or one mistyped, is refused.

A hash here is 7 to 40 lower-case hexadecimal digits, with a letter and
a digit among them, standing alone: not part of a longer word, a path, a
URL, a GUID or a number written 0x.... Hex that is not a commit is written
so that it does not stand alone (0x1d, a range such as a0..a3, the name
it has). A hash of digits alone cannot be told from a number, so it is
not checked, though the rule holds for it too.

The hooks in this directory and `make check` run it:

    commit_refs.py tree            every Markdown file git tracks or would
                                   add, and the comments of every other
                                   text file, against HEAD's history
    commit_refs.py staged          the same of the files a commit
                                   changes, as staged
    commit_refs.py message FILE    a commit message, against HEAD's
                                   history (and MERGE_HEAD's in a merge)
    commit_refs.py push REMOTE     the messages of the commits a push
                                   adds, each against its own history,
                                   read as pre-push's standard input
                                   gives them

A refusal names where the hash is, and the hook fails.
"""

import bisect
import os
import re
import subprocess
import sys

ZERO = "0" * 40

HASH = re.compile(r"(?<![0-9A-Za-z_./:#%+-])[0-9a-f]{7,40}(?![0-9A-Za-z_/+-])")
URL = re.compile(r"https?://\S+")
RUN = re.compile(r"[0-9a-f]{7,40}")
COMMENT = re.compile(r"^\s*(?://|#|/\*|\*|<!--)|\s(?://|#|/\*|<!--)(?=\s)")


def candidates(text):
    """Each hash the text names, as (line, hash).

    >>> list(candidates('on master `abc1234`, then def56789.\\n'))
    [(1, 'abc1234'), (1, 'def56789')]
    >>> list(candidates('20261221 deadbeef 0x1d2e3f4a a0..a3 Ed25519'))
    []
    >>> list(candidates('x/abc1234 abc1234-y v1.abc1234 #abc12345'))
    []
    """
    for number, line in enumerate(text.split("\n"), 1):
        for match in HASH.finditer(line):
            token = match.group(0)
            if re.search("[a-f]", token) and re.search("[0-9]", token):
                yield number, token


def linked(text):
    """The hex runs inside the text's URLs, which name what they link.

    >>> sorted(linked('see [abc1234](https://example.net/commit/abc1234'
    ...               'def5678) and https://example.net/x'))
    ['abc1234def5678']
    """
    return {run for url in URL.findall(text) for run in RUN.findall(url)}


def comments(text):
    """The comments of each line of code, everything else blanked.

    >>> comments('let a = 1; // a note\\n# another\\nx = 1')
    '// a note\\n# another\\n'
    >>> comments('url = "http://example.net/#top"')
    ''
    """
    kept = []
    for line in text.split("\n"):
        match = COMMENT.search(line)
        kept.append(line[match.start() :].lstrip() if match else "")
    return "\n".join(kept)


def prose(path, text):
    """What of a file is read: a Markdown file whole, else its comments."""
    return text if path.endswith(".md") else comments(text)


class History:
    """The commits a text may name, looked up by any prefix."""

    def __init__(self, commits):
        self.commits = sorted(commits)

    @classmethod
    def of(cls, *revs):
        if not revs:
            return cls([])
        return cls(git("rev-list", *revs).decode().split())

    def holds(self, token):
        """Whether a commit of the history starts with the hash.

        >>> h = History(['abc1234' + '0' * 33])
        >>> h.holds('abc1234'), h.holds('abc12340'), h.holds('abc1235')
        (True, True, False)
        """
        i = bisect.bisect_left(self.commits, token)
        return i < len(self.commits) and self.commits[i].startswith(token)


def unresolved(text, history, links=None):
    """Each hash of the text that is neither in the history nor linked.

    >>> h = History(['abc1234' + '0' * 33])
    >>> unresolved('at abc1234 and def5678', h)
    [(1, 'def5678')]
    >>> unresolved('[fed4321](https://example.net/c/fed4321e0)\\n'
    ...            'and fed4321 again', h)
    []
    """
    runs = linked(text) if links is None else links
    return [
        (number, token)
        for number, token in candidates(text)
        if not history.holds(token)
        and not any(r.startswith(token) or token.startswith(r) for r in runs)
    ]


def report(where, found):
    """The lines a refusal prints.

    >>> print(report('docs/a.md', [(3, 'def5678')])[0])
    commit_refs: docs/a.md:3 names def5678, which this history does not hold
    """
    return [
        f"commit_refs: {where}:{n} names {token}, which this history does"
        " not hold"
        for n, token in found
    ]


def git(*args, data=None):
    return subprocess.run(
        ["git", *args], input=data, capture_output=True, check=True
    ).stdout


def head():
    """HEAD, or nothing before a repository's first commit."""
    try:
        return [git("rev-parse", "--verify", "-q", "HEAD").decode().strip()]
    except subprocess.CalledProcessError:
        return []


def check_file(path, data, history):
    if b"\0" in data[:8000]:
        return []
    text = data.decode("utf-8", "replace")
    return report(path, unresolved(prose(path, text), history, linked(text)))


def check_tree():
    history, out = History.of(*head()), []
    listed = git(
        "ls-files", "-z", "--cached", "--others", "--exclude-standard"
    )
    for name in filter(None, listed.split(b"\0")):
        path = name.decode("utf-8", "surrogateescape")
        try:
            with open(path, "rb") as f:
                data = f.read()
        except OSError:
            continue
        out += check_file(path, data, history)
    return out


def check_staged():
    history, out = History.of(*head()), []
    names = git(
        "diff", "--cached", "--name-only", "-z", "--diff-filter=ACMR"
    ).split(b"\0")
    for name in filter(None, names):
        path = name.decode("utf-8", "surrogateescape")
        out += check_file(path, git("cat-file", "blob", ":" + path), history)
    return out


def check_message(path):
    with open(path, encoding="utf-8", errors="replace") as f:
        text = "\n".join(
            line for line in f.read().split("\n") if not line.startswith("#")
        )
    revs = head()
    try:
        merge = git("rev-parse", "-q", "--verify", "MERGE_HEAD")
        revs.append(merge.decode().strip())
    except subprocess.CalledProcessError:
        pass
    return report("commit message", unresolved(text, History.of(*revs)))


def check_push(remote, lines):
    out, seen = [], set()
    for line in lines:
        parts = line.split()
        if len(parts) != 4 or parts[1] == ZERO:
            continue
        local, remote_sha = parts[1], parts[3]
        if remote_sha == ZERO:
            span = [local, "--not", f"--remotes={remote}"]
        else:
            span = [f"{remote_sha}..{local}"]
        for commit in git("rev-list", *span).decode().split():
            if commit in seen:
                continue
            seen.add(commit)
            data = git("cat-file", "commit", commit)
            text = data.partition(b"\n\n")[2].decode("utf-8", "replace")
            if not any(candidates(text)):
                continue
            found = unresolved(text, History.of(commit))
            out += report(f"commit {commit[:12]} message", found)
    return out


def main(argv):
    top = git("rev-parse", "--show-toplevel").decode().strip()
    os.chdir(top)
    if argv[1:] == ["tree"]:
        out = check_tree()
    elif argv[1:] == ["staged"]:
        out = check_staged()
    elif argv[1:2] == ["message"] and len(argv) == 3:
        out = check_message(argv[2])
    elif argv[1:2] == ["push"] and len(argv) == 3:
        out = check_push(argv[2], sys.stdin.read().splitlines())
    else:
        print(__doc__, file=sys.stderr)
        return 2
    for line in out:
        print(line, file=sys.stderr)
    if out:
        print(
            "commit_refs: refused; name this repository's commits by a hash"
            " its history holds and link another project's (CLAUDE.md,"
            " Working rules)",
            file=sys.stderr,
        )
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
