#!/usr/bin/env python3
"""A small LSP server for Liuxing.

It intentionally stays dependency-free.  The goal is editor navigation, not
type checking: declarations are found from the source text and resolved by
name, with locals preferred over top-level items.
"""
from __future__ import annotations

import json
import os
import re
import sys
from pathlib import Path
from urllib.parse import unquote, urlparse

IDENT = re.compile(r"[A-Za-z_][A-Za-z0-9_]*")
KEYWORDS = {
    "fn", "let", "mut", "struct", "enum", "trait", "impl", "pub", "copy", "const",
    "defer", "return", "break", "continue", "while", "loop", "for", "in", "if",
    "else", "match", "as", "true", "false", "self", "defer",
}

DOCS: dict[str, str] = {}
ROOT_URI = None
SHUTDOWN = False
current_uri = ""


def uri_to_path(uri: str) -> Path | None:
    p = urlparse(uri)
    if p.scheme != "file":
        return None
    return Path(unquote(p.path))


def path_to_uri(path: Path) -> str:
    return path.resolve().as_uri()


def read_message():
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        key, _, value = line.decode("ascii", "replace").partition(":")
        headers[key.strip().lower()] = value.strip()
    length = int(headers.get("content-length", "0"))
    body = sys.stdin.buffer.read(length)
    return json.loads(body) if body else None


def send(payload):
    data = json.dumps(payload, ensure_ascii=False).encode("utf-8")
    sys.stdout.buffer.write(b"Content-Length: " + str(len(data)).encode() + b"\r\n\r\n")
    sys.stdout.buffer.write(data)
    sys.stdout.buffer.flush()


def send_result(req_id, result):
    send({"jsonrpc": "2.0", "id": req_id, "result": result})


def send_error(req_id, code, message):
    send({"jsonrpc": "2.0", "id": req_id, "error": {"code": code, "message": message}})


def notify(method, params):
    send({"jsonrpc": "2.0", "method": method, "params": params})


def text_of(uri: str) -> str:
    if uri in DOCS:
        return DOCS[uri]
    path = uri_to_path(uri)
    if path and path.exists():
        return path.read_text(encoding="utf-8")
    return ""


def pos_at(text: str, line: int, character: int):
    lines = text.splitlines()
    if line < 0 or line >= len(lines):
        return 0, 0
    return line, min(character, len(lines[line]))


def word_at(text: str, line: int, character: int):
    lines = text.splitlines()
    if line < 0 or line >= len(lines):
        return None
    chars = lines[line]
    character = min(character, len(chars))
    start = character
    while start > 0 and (chars[start - 1].isalnum() or chars[start - 1] == "_"):
        start -= 1
    end = character
    while end < len(chars) and (chars[end].isalnum() or chars[end] == "_"):
        end += 1
    if start == end:
        return None
    word = chars[start:end]
    if word in KEYWORDS:
        return None
    return word, start, end


def block_end(lines, start_line: int) -> int:
    """Return the last line of a brace block beginning on or after start_line."""
    depth = 0
    seen = False
    for i in range(start_line, len(lines)):
        line = lines[i]
        # Strip line comments; this is good enough for Liuxing examples.
        line = re.sub(r"//.*$", "", line)
        for ch in line:
            if ch == "{":
                depth += 1
                seen = True
            elif ch == "}":
                depth -= 1
                if seen and depth == 0:
                    return i
    return len(lines) - 1


def collect_declarations(text: str):
    """Return (name, line, character, kind, detail)."""
    lines = text.splitlines()
    decls = []
    enum_depth = 0
    struct_depth = 0

    for i, raw in enumerate(lines):
        line = re.sub(r"//.*$", "", raw)
        stripped = line.strip()
        if not stripped:
            continue
        indent = len(line) - len(line.lstrip())

        m = re.match(r"(?:pub\s+)?fn\s+([A-Za-z_]\w*)", stripped)
        if m:
            decls.append((m.group(1), i, line.find(m.group(1)), "function", stripped))
            # parameters
            lp = line.find("(")
            rp = line.rfind(")")
            if lp != -1 and rp > lp:
                search_from = lp + 1
                for part in line[lp + 1:rp].split(","):
                    part = part.strip()
                    if not part:
                        search_from += 1
                        continue
                    pm = re.match(r"(?:&?\s*)?(?:mut\s+)?([A-Za-z_]\w*)", part)
                    if pm and pm.group(1) not in ("self",):
                        name = pm.group(1)
                        col = line.find(name, search_from)
                        search_from = max(search_from, col + len(name))
                        decls.append((name, i, col, "parameter", part))
            continue

        m = re.match(r"(?:pub\s+)?(?:copy\s+)?(struct|enum|trait)\s+([A-Za-z_]\w*)", stripped)
        if m:
            kind = {"struct": "struct", "enum": "enum", "trait": "trait"}[m.group(1)]
            decls.append((m.group(2), i, line.find(m.group(2)), kind, stripped))
            if kind == "enum":
                enum_depth = block_end(lines, i)
            elif kind == "struct":
                struct_depth = block_end(lines, i)
            continue

        m = re.match(r"impl\s+", stripped)
        if m:
            # Methods are picked up by their own `fn` lines.
            continue

        m = re.match(r"(?:pub\s+)?const\s+([A-Za-z_]\w*)", stripped)
        if m:
            decls.append((m.group(1), i, line.find(m.group(1)), "constant", stripped))
            continue

        m = re.match(r"(?:pub\s+)?let\s+(?:mut\s+)?([A-Za-z_]\w*)", stripped)
        if m:
            decls.append((m.group(1), i, line.find(m.group(1)), "variable", stripped))
            continue

        m = re.match(r"for\s+([A-Za-z_]\w*)\s+in\b", stripped)
        if m:
            decls.append((m.group(1), i, line.find(m.group(1)), "variable", stripped))
            continue

        # closure parameters: (a: T, b) => ...
        cm = re.search(r"\(([^()]*)\)\s*=>", line)
        if cm:
            search_from = cm.start(1)
            for part in cm.group(1).split(","):
                part = part.strip()
                pm = re.match(r"(?:mut\s+)?([A-Za-z_]\w*)", part)
                if pm:
                    name = pm.group(1)
                    col = line.find(name, search_from)
                    search_from = max(search_from, col + len(name))
                    decls.append((name, i, col, "parameter", part))

        # enum variants and struct fields
        if enum_depth and i > 0 and i <= enum_depth:
            vm = re.match(r"([A-Za-z_]\w*)\s*(?:\(|,|$)", stripped)
            if vm:
                decls.append((vm.group(1), i, line.find(vm.group(1)), "variant", stripped))
        if struct_depth and i > 0 and i <= struct_depth:
            fm = re.match(r"(?:pub\s+)?([A-Za-z_]\w*)\s*:\s", stripped)
            if fm:
                decls.append((fm.group(1), i, line.find(fm.group(1)), "field", stripped))

    return decls


def find_definition(text: str, line: int, character: int):
    hit = word_at(text, line, character)
    if not hit:
        return None
    word, _, _ = hit
    lines = text.splitlines()
    decls = collect_declarations(text)
    current = lines[line] if 0 <= line < len(lines) else ""

    # Method call / field access: prefer methods and fields.
    prefix = current[:character].rstrip()
    if prefix.endswith("."):
        for d in decls:
            if d[0] == word and d[3] in ("function", "field"):
                return d
    if "::" in prefix[-3:]:
        for d in decls:
            if d[0] == word and d[3] in ("variant", "function", "constant", "struct", "enum"):
                return d

    # Local declarations before the cursor, nearest first.
    local_kinds = {"variable", "parameter"}
    candidates = [d for d in decls if d[0] == word and d[1] <= line and d[3] in local_kinds]
    if candidates:
        d = max(candidates, key=lambda x: x[1])
        return d

    # Top-level declarations.
    candidates = [d for d in decls if d[0] == word and d[3] in ("function", "struct", "enum", "trait", "constant", "variant", "field")]
    if candidates:
        d = min(candidates, key=lambda x: (x[1], x[2]))
        return d
    return None


def location(uri: str, decl, text: str):
    name, line, col, _kind, detail = decl
    lines = text.splitlines()
    length = len(name)
    return {
        "uri": uri,
        "range": {
            "start": {"line": line, "character": col},
            "end": {"line": line, "character": col + length},
        },
    }


def find_references(text: str, line: int, character: int):
    hit = word_at(text, line, character)
    if not hit:
        return []
    word = hit[0]
    lines = text.splitlines()
    refs = []
    for i, raw in enumerate(lines):
        code = re.sub(r"//.*$", "", raw)
        for m in re.finditer(r"\b" + re.escape(word) + r"\b", code):
            refs.append({
                "uri": current_uri,
                "range": {
                    "start": {"line": i, "character": m.start()},
                    "end": {"line": i, "character": m.end()},
                },
            })
    return refs


def document_symbols(text: str):
    lines = text.splitlines()
    symbols = []

    def make(name, kind, line_no, end_line):
        return {
            "name": name,
            "kind": kind,
            "range": {"start": {"line": line_no, "character": 0}, "end": {"line": end_line, "character": len(lines[end_line])}},
            "selectionRange": {"start": {"line": line_no, "character": lines[line_no].find(name)}, "end": {"line": line_no, "character": lines[line_no].find(name) + len(name)}},
        }

    def child_symbols(start_line, end_line, parent_kind):
        children = []
        for j in range(start_line + 1, min(end_line, len(lines) - 1) + 1):
            raw = re.sub(r"//.*$", "", lines[j])
            if not raw.strip():
                continue
            stripped = raw.strip()
            indent = len(raw) - len(raw.lstrip())
            if indent == 0:
                continue
            fm = re.match(r"(?:pub\s+)?fn\s+([A-Za-z_]\w*)", stripped)
            if fm:
                child_end = block_end(lines, j) if "{" in raw else j
                children.append(make(fm.group(1), 6, j, child_end))
                continue
            if parent_kind in (10, 22):
                vm = re.match(r"([A-Za-z_]\w*)\s*(?:\(|,|$)", stripped)
                if vm:
                    children.append(make(vm.group(1), 22, j, j))
                    continue
            if parent_kind in (23, 8):
                fm = re.match(r"(?:pub\s+)?([A-Za-z_]\w*)\s*:\s", stripped)
                if fm:
                    children.append(make(fm.group(1), 8, j, j))
                    continue
            sm = re.match(r"(?:pub\s+)?fn\s+([A-Za-z_]\w*)", stripped)
            if sm:
                children.append(make(sm.group(1), 12, j, block_end(lines, j) if "{" in raw else j))
        return children

    i = 0
    while i < len(lines):
        line = re.sub(r"//.*$", "", lines[i])
        stripped = line.strip()
        indent = len(line) - len(line.lstrip())
        if indent != 0:
            i += 1
            continue
        m = None
        kind = None
        m = re.match(r"(?:pub\s+)?fn\s+([A-Za-z_]\w*)", stripped)
        if m:
            kind = 12
        else:
            m = re.match(r"(?:pub\s+)?(?:copy\s+)?struct\s+([A-Za-z_]\w*)", stripped)
            if m:
                kind = 23
            else:
                m = re.match(r"(?:pub\s+)?(?:copy\s+)?enum\s+([A-Za-z_]\w*)", stripped)
                if m:
                    kind = 10
                else:
                    m = re.match(r"(?:pub\s+)?trait\s+([A-Za-z_]\w*)", stripped)
                    if m:
                        kind = 11
                    else:
                        m = re.match(r"impl\s+([^\s{]+)", stripped)
                        if m:
                            kind = 5
                        else:
                            m = re.match(r"(?:pub\s+)?const\s+([A-Za-z_]\w*)", stripped)
                            if m:
                                kind = 14
                            else:
                                m = re.match(r"(?:pub\s+)?let\s+(?:mut\s+)?([A-Za-z_]\w*)", stripped)
                                if m:
                                    kind = 13
        if not m:
            i += 1
            continue
        name = m.group(1)
        end = block_end(lines, i) if "{" in line else i
        sym = make(name, kind, i, end)
        if kind in (5, 10, 11, 22, 23):
            children = child_symbols(i, end, kind)
            if children:
                sym["children"] = children
        symbols.append(sym)
        i = end + 1 if end > i else i + 1
    return symbols


def hover(text: str, line: int, character: int):
    hit = word_at(text, line, character)
    if not hit:
        return None
    d = find_definition(text, line, character)
    if not d:
        return None
    detail = d[4]
    return {"contents": {"kind": "markdown", "value": f"```lx\n{detail}\n```"}}


def handle(msg):
    global ROOT_URI, SHUTDOWN, current_uri
    method = msg.get("method")
    req_id = msg.get("id")
    params = msg.get("params") or {}

    if method == "initialize":
        ROOT_URI = params.get("rootUri") or params.get("rootPath")
        send_result(req_id, {
            "capabilities": {
                "textDocumentSync": 1,
                "definitionProvider": True,
                "documentSymbolProvider": True,
                "referencesProvider": True,
                "hoverProvider": True,
            },
            "serverInfo": {"name": "lx-lsp", "version": "0.1.0"},
        })
        return
    if method == "initialized":
        return
    if method == "shutdown":
        SHUTDOWN = True
        send_result(req_id, None)
        return
    if method == "exit":
        raise SystemExit(0)
    if method == "textDocument/didOpen":
        doc = params.get("textDocument", {})
        DOCS[doc.get("uri")] = doc.get("text", "")
        return
    if method == "textDocument/didChange":
        doc = params.get("textDocument", {})
        changes = params.get("contentChanges") or []
        if changes and "text" in changes[-1]:
            DOCS[doc.get("uri")] = changes[-1]["text"]
        return
    if method == "textDocument/didClose":
        DOCS.pop(params.get("textDocument", {}).get("uri"), None)
        return
    if method == "textDocument/definition":
        doc = params.get("textDocument", {})
        pos = params.get("position", {})
        text = text_of(doc.get("uri", ""))
        current_uri = doc.get("uri", "")
        d = find_definition(text, pos.get("line", 0), pos.get("character", 0))
        send_result(req_id, location(doc.get("uri", ""), d, text) if d else None)
        return
    if method == "textDocument/references":
        doc = params.get("textDocument", {})
        pos = params.get("position", {})
        text = text_of(doc.get("uri", ""))
        current_uri = doc.get("uri", "")
        send_result(req_id, find_references(text, pos.get("line", 0), pos.get("character", 0)))
        return
    if method == "textDocument/documentSymbol":
        doc = params.get("textDocument", {})
        text = text_of(doc.get("uri", ""))
        send_result(req_id, document_symbols(text))
        return
    if method == "textDocument/hover":
        doc = params.get("textDocument", {})
        pos = params.get("position", {})
        text = text_of(doc.get("uri", ""))
        send_result(req_id, hover(text, pos.get("line", 0), pos.get("character", 0)))
        return
    if req_id is not None:
        send_error(req_id, -32601, f"Method not found: {method}")


def main():
    while True:
        msg = read_message()
        if msg is None:
            break
        try:
            handle(msg)
        except SystemExit:
            raise
        except Exception as exc:  # keep the editor alive on malformed input
            req_id = msg.get("id")
            if req_id is not None:
                send_error(req_id, -32603, str(exc))


if __name__ == "__main__":
    main()
