#!/usr/bin/env python3
"""Minimal scripted LSP server used by linc interaction_check.

Usage: python3 fake_lsp_server.py <definition-target-path>

Implements just enough JSON-RPC/LSP over stdio to exercise Linc's editor
integration: initialize, diagnostics, completion, hover, signature help,
document/workspace symbols, inlay hints, definition, rename, formatting,
code actions and shutdown.
"""

import json
import sys
import time

TARGET_PATH = sys.argv[1] if len(sys.argv) > 1 else "/tmp/linc_fake_target.lx"
OPENED_URIS = []


def read_message():
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        text = line.decode("ascii", "replace")
        if ":" in text:
            k, v = text.split(":", 1)
            headers[k.strip().lower()] = v.strip()
    length = int(headers.get("content-length", "0"))
    body = sys.stdin.buffer.read(length)
    if not body:
        return None
    return json.loads(body.decode("utf-8"))


def send(obj):
    payload = json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    sys.stdout.buffer.write(
        ("Content-Length: %d\r\n\r\n" % len(payload)).encode("ascii") + payload
    )
    sys.stdout.buffer.flush()


def diagnostic(line, character, message, severity=2):
    return {
        "range": {
            "start": {"line": line, "character": character},
            "end": {"line": line, "character": character + 1},
        },
        "severity": severity,
        "code": "fake",
        "source": "fake-lsp",
        "message": message,
    }


def publish_items(uri, diagnostics):
    send(
        {
            "jsonrpc": "2.0",
            "method": "textDocument/publishDiagnostics",
            "params": {"uri": uri, "diagnostics": diagnostics},
        }
    )


def publish(uri, message, severity=2):
    publish_items(uri, [diagnostic(0, 0, message, severity)])


def main():
    while True:
        msg = read_message()
        if msg is None:
            return
        method = msg.get("method")
        mid = msg.get("id")
        params = msg.get("params") or {}
        if method == "initialize":
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": {
                        "serverInfo": {"name": "fake", "version": "1"},
                        "capabilities": {
                            "textDocumentSync": {"openClose": True, "change": 1, "save": True},
                            "completionProvider": {},
                            "hoverProvider": True,
                            "definitionProvider": True,
                            "renameProvider": True,
                            "documentFormattingProvider": True,
                            "codeActionProvider": True,
                            "signatureHelpProvider": {},
                            "documentSymbolProvider": True,
                            "workspaceSymbolProvider": True,
                            "inlayHintProvider": True,
                        },
                    },
                }
            )
        elif method == "initialized":
            pass
        elif method == "textDocument/didOpen":
            uri = params["textDocument"]["uri"]
            if uri not in OPENED_URIS:
                OPENED_URIS.append(uri)
            publish(uri, "unused", 2)
        elif method == "textDocument/didChange":
            uri = params["textDocument"]["uri"]
            publish_items(
                uri,
                [
                    diagnostic(0, 0, "changed", 1),
                    diagnostic(2, 0, "changed-later", 2),
                ],
            )
        elif method == "textDocument/didSave":
            uri = params["textDocument"]["uri"]
            publish(uri, "saved", 2)
        elif method == "textDocument/completion":
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": [
                        {"label": "println", "detail": "fn", "insertText": "println", "kind": 3},
                        {"label": "print", "detail": "fn", "insertText": "print", "kind": 3},
                    ],
                }
            )
        elif method == "textDocument/hover":
            pos = params.get("position") or {}
            if pos.get("line") == 2:
                # Used to exercise client-side timeout/cancel without a reply in time.
                time.sleep(0.35)
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": {"contents": {"kind": "markdown", "value": "**fake** hover"}},
                }
            )
        elif method == "textDocument/definition":
            # 第 0 行作为“无定义”探针位置，其余位置返回固定目标。
            pos = params.get("position") or {}
            if pos.get("line") == 0:
                result = []
            else:
                result = {
                    "uri": "file://" + TARGET_PATH,
                    "range": {
                        "start": {"line": 1, "character": 2},
                        "end": {"line": 1, "character": 8},
                    },
                }
            send({"jsonrpc": "2.0", "id": mid, "result": result})
        elif method == "textDocument/signatureHelp":
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": {
                        "signatures": [
                            {
                                "label": "fn greet(name: string, count: int)",
                                "documentation": "Greets a value",
                                "parameters": [
                                    {
                                        "label": "name: string",
                                        "documentation": "who",
                                    },
                                    {"label": "count: int", "documentation": "times"},
                                ],
                            }
                        ],
                        "activeSignature": 0,
                        "activeParameter": 1,
                    },
                }
            )
        elif method == "textDocument/documentSymbol":
            uri = params["textDocument"]["uri"]
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": [
                        {
                            "name": "greet",
                            "detail": "fn",
                            "kind": 12,
                            "range": {
                                "start": {"line": 0, "character": 0},
                                "end": {"line": 1, "character": 5},
                            },
                            "selectionRange": {
                                "start": {"line": 1, "character": 0},
                                "end": {"line": 1, "character": 5},
                            },
                            "children": [
                                {
                                    "name": "count",
                                    "detail": "param",
                                    "kind": 13,
                                    "range": {
                                        "start": {"line": 1, "character": 2},
                                        "end": {"line": 1, "character": 7},
                                    },
                                    "selectionRange": {
                                        "start": {"line": 1, "character": 2},
                                        "end": {"line": 1, "character": 7},
                                    },
                                }
                            ],
                        },
                        {
                            "name": "Beta",
                            "detail": "struct",
                            "kind": 23,
                            "range": {
                                "start": {"line": 2, "character": 0},
                                "end": {"line": 2, "character": 4},
                            },
                            "selectionRange": {
                                "start": {"line": 2, "character": 0},
                                "end": {"line": 2, "character": 4},
                            },
                        },
                    ],
                }
            )
        elif method == "workspace/symbol":
            main_uri = OPENED_URIS[0] if OPENED_URIS else "file:///tmp/linc_fake_main.lx"
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": [
                        {
                            "name": "main_symbol",
                            "kind": 12,
                            "location": {
                                "uri": main_uri,
                                "range": {
                                    "start": {"line": 0, "character": 1},
                                    "end": {"line": 0, "character": 3},
                                },
                            },
                        },
                        {
                            "name": "target_symbol",
                            "kind": 12,
                            "containerName": "Fake",
                            "location": {
                                "uri": "file://" + TARGET_PATH,
                                "range": {
                                    "start": {"line": 1, "character": 2},
                                    "end": {"line": 1, "character": 8},
                                },
                            },
                        },
                    ],
                }
            )
        elif method == "textDocument/inlayHint":
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": [
                        {
                            "position": {"line": 0, "character": 1},
                            "label": " : str",
                            "kind": 1,
                        },
                        {
                            "position": {"line": 1, "character": 2},
                            "label": [{"value": "n="}, {"value": "int"}],
                            "kind": 2,
                        },
                    ],
                }
            )
        elif method == "textDocument/rename":
            uri = params["textDocument"]["uri"]
            new_name = params.get("newName", "renamed")
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": {
                        "changes": {
                            uri: [
                                {
                                    "range": {
                                        "start": {"line": 0, "character": 0},
                                        "end": {"line": 0, "character": 3},
                                    },
                                    "newText": new_name,
                                }
                            ],
                            "file://" + TARGET_PATH: [
                                {
                                    "range": {
                                        "start": {"line": 1, "character": 2},
                                        "end": {"line": 1, "character": 8},
                                    },
                                    "newText": new_name,
                                }
                            ],
                        }
                    },
                }
            )
        elif method == "textDocument/formatting":
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": [
                        {
                            "range": {
                                "start": {"line": 0, "character": 0},
                                "end": {"line": 0, "character": 0},
                            },
                            "newText": "// fmt\n",
                        }
                    ],
                }
            )
        elif method == "textDocument/codeAction":
            uri = params["textDocument"]["uri"]
            send(
                {
                    "jsonrpc": "2.0",
                    "id": mid,
                    "result": [
                        {
                            "title": "Insert TODO",
                            "kind": "quickfix",
                            "edit": {
                                "changes": {
                                    uri: [
                                        {
                                            "range": {
                                                "start": {"line": 0, "character": 0},
                                                "end": {"line": 0, "character": 0},
                                            },
                                            "newText": "TODO",
                                        }
                                    ]
                                }
                            },
                        },
                        {
                            "title": "Insert FIX",
                            "kind": "quickfix",
                            "edit": {
                                "changes": {
                                    uri: [
                                        {
                                            "range": {
                                                "start": {"line": 0, "character": 0},
                                                "end": {"line": 0, "character": 0},
                                            },
                                            "newText": "FIX",
                                        }
                                    ]
                                }
                            },
                        },
                    ],
                }
            )
        elif method == "shutdown":
            send({"jsonrpc": "2.0", "id": mid, "result": None})
        elif method == "exit":
            return
        elif mid is not None:
            send({"jsonrpc": "2.0", "id": mid, "result": None})


if __name__ == "__main__":
    main()
