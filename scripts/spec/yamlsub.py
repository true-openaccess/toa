#!/usr/bin/env python3
"""A reader of the YAML subset of manifests and type files (TOA 0.2, 3.2.3), to check the test vectors.

    from yamlsub import load, Broken
    value = load(data)            # bytes; raises Broken(rule, message) when a rule of 3.2.3 is broken

It follows the rules of 3.2.3 one by one, and says which rule a file breaks first. It is a check of the
vectors, not a tool: a tool reads the subset its own way, and need not name the same rule. Python 3.10 or
later, standard library only.
"""
from __future__ import annotations

import math
import re

INT = re.compile(r"[-+]?(0|[1-9][0-9]{0,17})")
FLOAT = re.compile(r"[-+]?(0|[1-9][0-9]*)\.[0-9]+([eE][-+][0-9]+)?")
SPECIAL = {".inf": math.inf, "-.inf": -math.inf, ".nan": math.nan}
BOOLISH = {"y", "n", "yes", "no", "on", "off", "true", "false", "null"}
STARTS = set("-?:,[]{}#&*!|>'\"%@`")
ESCAPES = {"0": "\0", "a": "\a", "b": "\b", "t": "\t", "n": "\n", "v": "\v", "f": "\f", "r": "\r", "e": "\x1b",
           '"': '"', "\\": "\\", "N": "\x85", "_": "\xa0", "L": " ", "P": " "}
HEX = {"x": 2, "u": 4, "U": 8}
MAX_DEPTH = 16
MAX_KEY = 1024  # characters of a key as written, its quotes included (rule 3)


class Broken(Exception):
    def __init__(self, rule: int, message: str, line: int | None = None):
        super().__init__(f"rule {rule}: {message}" + (f" (line {line})" if line else ""))
        self.rule, self.message, self.line = rule, message, line


def printable(c: str) -> bool:
    o = ord(c)
    if c in "\t\n":
        return True
    if o in (0x2028, 0x2029, 0xFEFF):
        return False
    return 0x20 <= o <= 0x7E or 0xA0 <= o <= 0xD7FF or 0xE000 <= o <= 0xFFFD or 0x10000 <= o <= 0x10FFFF


def load(data: bytes):
    if data.startswith(b"\xef\xbb\xbf"):
        raise Broken(1, "a byte order mark")
    try:
        text = data.decode("utf-8")
    except UnicodeDecodeError:
        raise Broken(1, "not UTF-8")
    if "\r" in text:
        raise Broken(1, "a CR")
    for c in text:
        if not printable(c):
            raise Broken(1, f"the character U+{ord(c):04X}")
    if not text.endswith("\n"):
        raise Broken(1, "the file does not end with LF")
    lines = text[:-1].split("\n")
    for n, l in enumerate(lines, 1):
        if l.endswith((" ", "\t")):
            raise Broken(14, "a line ends with a space or a tab", n)
        if l in ("---", "...") or l.startswith(("--- ", "... ", "%")):
            raise Broken(2, "a directive or a document marker", n)
    return Reader(lines).document()


def scalar(raw: str, n: int, flow: bool):
    """A plain scalar, read by the table of rule 9 under rules 10 and 11."""
    if "\t" in raw:
        raise Broken(4, "a tab in a plain scalar", n)
    if raw in ("~", "null"):
        return None
    if raw in ("true", "false"):
        return raw == "true"
    if INT.fullmatch(raw):
        return int(raw)
    if FLOAT.fullmatch(raw):
        if not math.isfinite(float(raw)):
            raise Broken(9, f"{raw!r} has no finite value", n)
        return float(raw)
    if re.fullmatch(r"[-+]?[1-9][0-9]{18,}", raw):
        raise Broken(9, f"{raw!r} has more than 18 digits", n)
    if raw in SPECIAL:
        return SPECIAL[raw]
    c = raw[0]
    if c in "&*!":
        raise Broken(3, "an anchor, an alias or a tag", n)
    if c == "?" and raw[1:2] in ("", " "):
        raise Broken(3, "a complex key", n)
    if "0" <= c <= "9" or c in "+-." or raw.lower() in BOOLISH or raw in ("=", "<<"):
        raise Broken(10, f"{raw!r} must be quoted", n)
    if c == " " or c in STARTS:
        raise Broken(11, f"a plain scalar starts with {c!r}", n)
    if ": " in raw or " #" in raw or raw.endswith((":", " ")):
        raise Broken(11, f"the plain scalar {raw!r}", n)
    if flow and any(x in raw for x in ",[]{}"):
        raise Broken(8, "a flow indicator in a plain scalar", n)
    return raw


def quoted(s: str, i: int, n: int) -> tuple[str, int]:
    """A quoted scalar starting at s[i]; returns it and the index after the closing quote."""
    q, out, i = s[i], [], i + 1
    while True:
        if i >= len(s):
            raise Broken(5, "a quoted scalar does not end on its line", n)
        c = s[i]
        if q == "'":
            if c == "'":
                if s[i + 1:i + 2] == "'":
                    out.append("'")
                    i += 2
                    continue
                return "".join(out), i + 1
            out.append(c)
            i += 1
            continue
        if c == '"':
            return "".join(out), i + 1
        if c != "\\":
            out.append(c)
            i += 1
            continue
        e = s[i + 1:i + 2]
        if e in ESCAPES:
            out.append(ESCAPES[e])
            i += 2
        elif e in HEX:
            digits = s[i + 2:i + 2 + HEX[e]]
            if len(digits) != HEX[e] or not all(d in "0123456789abcdefABCDEF" for d in digits):
                raise Broken(12, f"the escape \\{e} needs {HEX[e]} hexadecimal digits", n)
            v = int(digits, 16)
            if 0xD800 <= v <= 0xDFFF or v > 0x10FFFF:
                raise Broken(12, "an escape that is no Unicode scalar value", n)
            out.append(chr(v))
            i += 2 + HEX[e]
        else:
            raise Broken(12, f"the escape \\{e}" if e else "a backslash at the end of the line", n)


def comment(rest: str, n: int, rule: int) -> None:
    """What may follow a value on its line: nothing, or spaces and a comment; else the rule given is broken."""
    if not rest:
        return
    if "\t" in rest:
        raise Broken(4, "a tab outside a scalar", n)
    stripped = rest.lstrip(" ")
    if stripped == rest or not stripped.startswith("#"):
        raise Broken(rule, f"{rest!r} after a value", n)


class Reader:
    def __init__(self, lines: list[str]):
        self.lines = lines  # the lines, as text; a compact mapping replaces its line with an indented one
        self.i = 0

    # ---------------------------------------------------------------- lines

    def indent(self, k: int) -> int:
        l = self.lines[k]
        return len(l) - len(l.lstrip(" "))

    def skippable(self, k: int) -> bool:
        body = self.lines[k].lstrip(" ")
        if body.startswith("#") and "\t" in body:
            raise Broken(4, "a tab in a comment", k + 1)
        return body == "" or body.startswith("#")

    def next_line(self) -> int | None:
        while self.i < len(self.lines) and self.skippable(self.i):
            self.i += 1
        return self.i if self.i < len(self.lines) else None

    def body(self, k: int) -> str:
        l = self.lines[k]
        b = l.lstrip(" ")
        if b.startswith("\t"):
            raise Broken(4, "a tab used to indent", k + 1)
        return b

    # ---------------------------------------------------------------- the document

    def document(self):
        k = self.next_line()
        if k is None or self.indent(k) != 0 or self.is_dash(self.body(k)):
            raise Broken(2, "the top is not a block mapping whose keys start in the first column", (k or 0) + 1)
        value = self.mapping(0, 1)
        k = self.next_line()
        if k is not None:
            raise Broken(6, "a line that belongs to no collection", k + 1)
        return value

    @staticmethod
    def is_dash(b: str) -> bool:
        return b == "-" or b.startswith("- ") or b.startswith("-\t") or b.startswith("-  ")

    def block(self, parent: int, depth: int, allow_same: bool):
        """The block collection on the next lines, after a key or a - with nothing after it."""
        k = self.next_line()
        if k is None:
            return None, False
        ind, b = self.indent(k), self.body(k)
        if ind > parent or (allow_same and ind == parent and self.is_dash(b)):
            if self.is_dash(b):
                return self.sequence(ind, depth), True
            return self.mapping(ind, depth), True
        return None, False

    def mapping(self, ind: int, depth: int) -> dict:
        if depth > MAX_DEPTH:
            raise Broken(2, "nesting deeper than 16 levels", self.i + 1)
        out: dict = {}
        inline = False
        while True:
            k = self.next_line()
            if k is None or self.indent(k) < ind:
                return out
            if self.indent(k) > ind:
                if inline:
                    raise Broken(5, "a value on its line goes on to the next line", k + 1)
                raise Broken(6, "an entry indented unlike the others", k + 1)
            b, n = self.body(k), k + 1
            if self.is_dash(b):
                raise Broken(6, "a sequence entry among mapping entries", n)
            key, rest = self.key(b, n)
            if key in out:
                raise Broken(3, f"the key {key!r} twice", n)
            self.i = k + 1
            inline = rest is not None and rest not in ("|", "|-")
            if rest is None:  # nothing after the colon
                value, found = self.block(ind, depth + 1, True)
                out[key] = value
            else:
                out[key] = self.inline(rest, ind, depth + 1, n)

    def key(self, b: str, n: int) -> tuple[str, str | None]:
        """The key of a block mapping entry, and what follows `: ` (None when nothing follows the colon)."""
        if b == "?" or b.startswith(("? ", "?\t")):
            raise Broken(3, "a complex key", n)
        if b[0] in "'\"":
            key, j = quoted(b, 0, n)
            if b[j:j + 1] != ":":
                raise Broken(6, "a quoted key without a colon right after it", n)
            j += 1
        else:
            m = re.search(r":( |\t|$)", b)
            if not m:
                raise Broken(6, "a line that is no entry", n)
            raw, j = b[:m.start()], m.start() + 1
            if raw == "":
                raise Broken(3, "an empty key", n)
            if raw[0] == "?" and raw[1:2] in ("", " "):
                raise Broken(3, "a complex key", n)
            key = scalar(raw, n, False)
            if not isinstance(key, str):
                raise Broken(3, f"the key {raw!r} is no string", n)
        if len(b[:j - 1]) > MAX_KEY:
            raise Broken(3, f"a key of more than {MAX_KEY} characters", n)
        if j == len(b):
            return key, None
        if b[j] == "\t":
            raise Broken(4, "a tab after a colon", n)
        if b[j] != " ":
            raise Broken(6, "no space after the colon of a key", n)
        if b[j + 1:j + 2] == " ":
            raise Broken(14, "more than one space after a colon", n)
        rest = b[j + 1:]
        if rest.startswith("#"):
            raise Broken(13, "a comment after a key with nothing after it", n)
        return key, rest

    def sequence(self, ind: int, depth: int) -> list:
        if depth > MAX_DEPTH:
            raise Broken(2, "nesting deeper than 16 levels", self.i + 1)
        out = []
        inline = False
        while True:
            k = self.next_line()
            if k is None or self.indent(k) < ind:
                return out
            b, n = self.body(k), k + 1
            if self.indent(k) > ind or not self.is_dash(b):
                if self.indent(k) == ind:
                    return out
                if out and inline:
                    raise Broken(5, "a value on its line goes on to the next line", n)
                raise Broken(6, "an entry indented unlike the others", n)
            self.i = k + 1
            if b == "-":
                inline = False
                value, found = self.block(ind, depth + 1, False)
                if not found:
                    raise Broken(6, "a - with nothing after it and nothing below", n)
                out.append(value)
                continue
            if b[1] == "\t":
                raise Broken(4, "a tab after a -", n)
            if b[2:3] == " ":
                raise Broken(14, "more than one space after a -", n)
            rest = b[2:]
            if rest.startswith("#"):
                raise Broken(13, "a comment after a - with nothing after it", n)
            if self.is_dash(rest):
                raise Broken(6, "a block sequence on the line of a -", n)
            inline = False
            if self.starts_entry(rest, n):
                self.i = k
                self.lines[k] = " " * (ind + 2) + rest
                out.append(self.mapping(ind + 2, depth + 1))
            else:
                inline = rest not in ("|", "|-")
                out.append(self.inline(rest, ind, depth + 1, n))

    def starts_entry(self, rest: str, n: int) -> bool:
        if rest[0] in "'\"":
            _, j = quoted(rest, 0, n)
            return rest[j:j + 1] == ":"
        if rest[0] in "[{|>":
            return False
        plain = rest.split(" #")[0]
        return re.search(r":( |$)", plain) is not None

    # ---------------------------------------------------------------- values on a line

    def inline(self, rest: str, parent: int, depth: int, n: int):
        c = rest[0]
        if c == "|":
            if rest not in ("|", "|-"):
                raise Broken(7, f"the block scalar header {rest!r}", n)
            return self.block_scalar(parent, rest == "|-", n)
        if c == ">":
            raise Broken(7, "a folded block scalar", n)
        if c in "[{":
            value, j = self.flow(rest, 0, depth, n)
            comment(rest[j:], n, 8)
            return value
        if c in "'\"":
            value, j = quoted(rest, 0, n)
            comment(rest[j:], n, 12)
            return value
        if self.is_dash(rest):
            raise Broken(6, "a block sequence on the line of its key", n)
        cut = rest.find(" #")
        raw = rest if cut < 0 else rest[:cut].rstrip(" ")
        if cut >= 0:
            comment(rest[len(raw):], n, 11)
        return scalar(raw, n, False)

    def block_scalar(self, parent: int, strip: bool, n: int) -> str:
        k = self.i
        if k >= len(self.lines) or self.lines[k] == "" or self.indent(k) <= parent:
            raise Broken(7, "a block scalar without content indented more than its key or -", n)
        ci, out = self.indent(k), []
        while k < len(self.lines):
            l = self.lines[k]
            if l == "":
                out.append("")
            elif self.indent(k) >= ci:
                out.append(l[ci:])
            else:
                break
            k += 1
        self.i = k
        while out and out[-1] == "":
            out.pop()
            self.i -= 1  # trailing empty lines are not content; give them back as empty lines
        value = "\n".join(out) + "\n"
        return value[:-1] if strip else value

    def flow(self, s: str, i: int, depth: int, n: int):
        if depth > MAX_DEPTH:
            raise Broken(2, "nesting deeper than 16 levels", n)
        close = "]" if s[i] == "[" else "}"
        out_l, out_d = [], {}
        i += 1
        if s[i:i + 1] == close:
            return ([] if close == "]" else {}), i + 1
        if s[i:i + 1] in (" ", "\t"):
            raise Broken(8 if s[i] == " " else 4, "a space right after an opening bracket", n)
        while True:
            if i >= len(s):
                raise Broken(5, "a flow collection does not end on its line", n)
            if s[i] in ",]}":
                raise Broken(8, "an empty entry or a trailing comma", n)
            if close == "}":
                key, i = self.flow_key(s, i, n)
                if key in out_d:
                    raise Broken(3, f"the key {key!r} twice", n)
                if s[i:i + 1] in ("", ",", "}"):
                    raise Broken(8, "a flow mapping entry without a value", n)
                if s[i] == "\t":
                    raise Broken(4, "a tab in a flow collection", n)
                if s[i] != " ":
                    raise Broken(8, "no space after the colon of a flow mapping entry", n)
                if s[i + 1:i + 2] == " ":
                    raise Broken(14, "more than one space after a colon", n)
                i += 1
                if s[i:i + 1] in ("", ",", "}"):
                    raise Broken(8, "a flow mapping entry without a value", n)
                value, i = self.flow_value(s, i, depth, n)
                out_d[key] = value
            else:
                value, i = self.flow_value(s, i, depth, n)
                out_l.append(value)
            j = i
            while s[j:j + 1] == " ":
                j += 1
            if s[j:j + 1] == "\t":
                raise Broken(4, "a tab in a flow collection", n)
            if s[j:j + 1] == ",":
                i = j + 1
                while s[i:i + 1] == " ":
                    i += 1
                if s[i:i + 1] in ("]", "}"):
                    raise Broken(8, "a trailing comma", n)
                continue
            if s[j:j + 1] == close:
                if j != i:
                    raise Broken(8, "a space right before a closing bracket", n)
                return (out_l if close == "]" else out_d), j + 1
            if j >= len(s):
                raise Broken(5, "a flow collection does not end on its line", n)
            raise Broken(8, f"{s[j]!r} where a , or {close} goes", n)

    def flow_key(self, s: str, i: int, n: int) -> tuple[str, int]:
        if s[i] in "'\"":
            key, j = quoted(s, i, n)
        elif s[i] in "[{":
            raise Broken(3, "a flow collection as a key", n)
        else:
            m = re.compile(r":(?=[ ,}\]]|$)").search(s, i)
            stop = re.compile(r"[,\[\]{}]").search(s, i)
            if not m or (stop and stop.start() < m.start()):
                raise Broken(8, "a flow mapping entry without a colon", n)
            raw, j = s[i:m.start()], m.start()
            if raw == "":
                raise Broken(3, "an empty key", n)
            key = scalar(raw, n, True)
            if not isinstance(key, str):
                raise Broken(3, f"the key {raw!r} is no string", n)
        if s[j:j + 1] != ":":
            raise Broken(8, "a flow mapping entry without a colon", n)
        if len(s[i:j]) > MAX_KEY:
            raise Broken(3, f"a key of more than {MAX_KEY} characters", n)
        return key, j + 1

    def flow_value(self, s: str, i: int, depth: int, n: int):
        if s[i] in "[{":
            return self.flow(s, i, depth + 1, n)
        if s[i] in "'\"":
            return quoted(s, i, n)
        m = re.compile(r"[,\[\]{}]").search(s, i)
        end = m.start() if m else len(s)
        raw = s[i:end].rstrip(" ")
        if m is None:
            raise Broken(5, "a flow collection does not end on its line", n)
        if s[end] in "[{":
            raise Broken(8, "a flow indicator in a plain scalar", n)
        if raw == "":
            raise Broken(8, "an empty entry", n)
        return scalar(raw, n, True), i + len(raw)
