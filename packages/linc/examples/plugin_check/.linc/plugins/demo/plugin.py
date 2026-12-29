import sys, json

def read_msg():
    headers = {}
    while True:
        line = sys.stdin.buffer.readline()
        if not line:
            return None
        if line in (b"\r\n", b"\n"):
            break
        k, v = line.decode().split(":", 1)
        headers[k.lower().strip()] = v.strip()
    n = int(headers.get("content-length", "0"))
    body = sys.stdin.buffer.read(n)
    return json.loads(body.decode("utf-8"))

def write_msg(obj):
    data = json.dumps(obj).encode("utf-8")
    sys.stdout.buffer.write(("Content-Length: %d\r\n\r\n" % len(data)).encode("utf-8") + data)
    sys.stdout.buffer.flush()

next_id = 1000
def call_host(method, params):
    global next_id
    rid = next_id
    next_id += 1
    write_msg({"jsonrpc": "2.0", "id": rid, "method": method, "params": params})
    while True:
        msg = read_msg()
        if msg is None:
            return None
        if msg.get("id") == rid:
            return msg

def handle(msg):
    method = msg.get("method")
    if method == "initialize":
        call_host("commands/register", {"id": "demo.dynamic", "title": "Demo: Dynamic", "group": "Demo"})
        call_host("commands/register", {"id": "demo.gutter", "title": "Demo: Gutter", "group": "Demo"})
        call_host("commands/register", {"id": "demo.gutterClick", "title": "Demo: Gutter Click", "group": "Demo"})
        write_msg({"jsonrpc": "2.0", "id": msg.get("id"), "result": {"name": "demo"}})
    elif method == "initialized":
        pass
    elif method == "commands/execute":
        params = msg.get("params", {})
        cid = params.get("id", "")
        args = params.get("args") or {}
        if cid == "demo.hello":
            call_host("editor/applyEdits", {"edits": [{"line": 0, "col": 0, "endLine": 0, "endCol": 0, "text": "[plugin] "}]})
            call_host("editor/setDecorations", {"path": "doc.txt", "decorations": [{"line": 0, "style": "marker", "text": "plugin"}]})
            call_host("ui/showMessage", {"message": "hello from plugin", "level": "info"})
        elif cid == "demo.gutter":
            call_host("editor/setGutterActions", {
                "path": "doc.txt",
                "actions": [{
                    "id": "doc.run",
                    "line": 0,
                    "icon": "play",
                    "tooltip": "Run doc command",
                    "command": "demo.gutterClick",
                    "arguments": {"label": "clicked"},
                }],
            })
        elif cid == "demo.gutterClick":
            label = args.get("label", "") if isinstance(args, dict) else ""
            call_host("ui/showMessage", {"message": "gutter args: " + str(label), "level": "info"})
            call_host("tasks/run", {
                "cwd": ".",
                "argv": ["sh", "-c", "echo plugin-task-ok"],
                "title": "Plugin Task",
                "reveal": False,
            })
        write_msg({"jsonrpc": "2.0", "id": msg.get("id"), "result": {"ok": True, "id": cid}})

while True:
    m = read_msg()
    if m is None:
        break
    handle(m)
