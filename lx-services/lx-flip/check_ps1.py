#!/usr/bin/env python3
# check_ps1.py - static syntax sanity for the rt_lxcore guest
# scripts (install/verify/rollback.ps1). Own code.
# No pwsh in container/CI, so this is NOT a PowerShell parse:
# it lexes comments, single/double-quoted strings (with ''
# and backtick escapes), here-strings, and $( ) subexpressions
# inside double-quoted strings, then requires balanced
# () {} [] with matching kinds and no unterminated string,
# here-string, or block comment. Catches gross breakage that
# would waste a guest run; guest run is still the proof.
# Self-test: mutated copies (dropped brace, unterminated
# string/here-string) must be rejected.
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPTS = ["install.ps1", "verify.ps1", "rollback.ps1"]
OPEN = {"(": ")", "{": "}", "[": "]"}
CLOSE = {v: k for k, v in OPEN.items()}


def lex(text):
    """Return list of (kind, char, line) code tokens outside
    strings/comments, or raise ValueError with line info.
    kind is 'open'/'close' for delimiters."""
    toks = []
    i, n, line = 0, len(text), 1
    # stack frames: ('code',) or ('dq',) double-quoted string;
    # $( inside dq pushes a code frame tagged 'subexpr' whose
    # matching ')' pops back to the string.
    stack = ["code"]
    while i < n:
        c = text[i]
        if c == "\n":
            line += 1
            i += 1
            continue
        top = stack[-1]
        if top == "dq":
            if c == "`":
                i += 2
                continue
            if c == '"':
                if i + 1 < n and text[i + 1] == '"':
                    i += 2
                    continue
                stack.pop()
                i += 1
                continue
            if c == "$" and i + 1 < n and text[i + 1] == "(":
                toks.append(("open", "(", line))
                stack.append("subexpr")
                i += 2
                continue
            i += 1
            continue
        # code or subexpr frame
        if text.startswith("<#", i):
            end = text.find("#>", i + 2)
            if end < 0:
                raise ValueError("unterminated block comment "
                                 "at line %d" % line)
            line += text.count("\n", i, end)
            i = end + 2
            continue
        if c == "#":
            end = text.find("\n", i)
            i = n if end < 0 else end
            continue
        if c == "@" and i + 1 < n and text[i + 1] in "'\"":
            quote = text[i + 1]
            term = quote + "@"
            # terminator must start a line
            pos = i + 2
            found = -1
            while True:
                nl = text.find("\n", pos)
                if nl < 0:
                    break
                if text.startswith(term, nl + 1):
                    found = nl + 1
                    break
                pos = nl + 1
            if found < 0:
                raise ValueError("unterminated here-string "
                                 "at line %d" % line)
            line += text.count("\n", i, found)
            i = found + 2
            continue
        if c == "'":
            j = i + 1
            while True:
                if j >= n:
                    raise ValueError("unterminated single-quoted "
                                     "string at line %d" % line)
                if text[j] == "'":
                    if j + 1 < n and text[j + 1] == "'":
                        j += 2
                        continue
                    break
                if text[j] == "\n":
                    line += 1
                j += 1
            i = j + 1
            continue
        if c == '"':
            stack.append("dq")
            i += 1
            continue
        if c == "`":
            i += 2
            continue
        if c in OPEN:
            toks.append(("open", c, line))
            i += 1
            continue
        if c in CLOSE:
            toks.append(("close", c, line))
            if top == "subexpr" and c == ")":
                stack.pop()
            i += 1
            continue
        i += 1
    if len(stack) > 1:
        raise ValueError("unterminated double-quoted string")
    return toks


def check(text):
    toks = lex(text)
    stack = []
    for kind, ch, line in toks:
        if kind == "open":
            stack.append((ch, line))
        else:
            if not stack:
                raise ValueError("unmatched %s at line %d"
                                 % (ch, line))
            op, oline = stack.pop()
            if OPEN[op] != ch:
                raise ValueError("%s at line %d closed by %s "
                                 "at line %d" % (op, oline, ch, line))
    if stack:
        op, oline = stack[-1]
        raise ValueError("unclosed %s from line %d" % (op, oline))
    return len(toks)


def main():
    passed = failed = 0

    def ok(name, cond):
        nonlocal passed, failed
        if cond:
            passed += 1
        else:
            failed += 1
            print("FAIL %s" % name)

    for name in SCRIPTS:
        with open(os.path.join(HERE, name)) as f:
            text = f.read()
        try:
            ntok = check(text)
            ok("%s balanced (%d delims)" % (name, ntok), True)
        except ValueError as e:
            ok("%s: %s" % (name, e), False)
            continue
        # self-test mutations must be rejected
        muts = {
            "dropped-brace": text + "\nfunction X {\n",
            "extra-close": text + "\n}\n",
            "unterminated-sq": text + "\n$x = 'oops\n",
            "unterminated-dq": text + '\n$x = "oops\n',
            "unterminated-here": text + "\n$x = @'\nbody\n",
            "mismatched": text + "\n$x = (1]\n",
        }
        for mname, mtext in sorted(muts.items()):
            try:
                check(mtext)
                ok("%s mutation %s rejected" % (name, mname), False)
            except ValueError:
                ok("%s mutation %s rejected" % (name, mname), True)
    total = passed + failed
    print("check_ps1: %d/%d PASS (static lex/balance only, "
          "no pwsh parse, guest run is the proof)"
          % (passed, total))
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
