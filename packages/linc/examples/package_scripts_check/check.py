#!/usr/bin/env python3
"""package-scripts 内置插件协议回归：用模拟宿主驱动编译后的 lx 插件二进制。"""
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))))
BIN = os.path.join(ROOT, "packages", "linc", "plugins", "package-scripts", "package_scripts")


class Plugin:
    def __init__(self):
        self.p = subprocess.Popen(
            [BIN],
            stdin=subprocess.PIPE,
            stdout=subprocess.PIPE,
            stderr=subprocess.PIPE,
        )
        self.next_id = 1
        self.exists = set()
        self.actions = []
        self.task_params = None

    def send(self, obj):
        body = json.dumps(obj, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
        self.p.stdin.write(b"Content-Length: %d\r\n\r\n" % len(body) + body)
        self.p.stdin.flush()

    def reply(self, rid, result=None, error=None):
        msg = {"jsonrpc": "2.0", "id": rid}
        if error is not None:
            msg["error"] = {"code": -32000, "message": error}
        else:
            msg["result"] = result
        self.send(msg)

    def recv(self):
        headers = {}
        while True:
            line = self.p.stdout.readline()
            if not line:
                raise RuntimeError("plugin closed stdout; stderr=" + self.p.stderr.read().decode("utf-8", "replace"))
            if line in (b"\r\n", b"\n"):
                break
            k, v = line.decode("utf-8").split(":", 1)
            headers[k.lower().strip()] = v.strip()
        n = int(headers["content-length"])
        body = self.p.stdout.read(n)
        return json.loads(body.decode("utf-8"))

    def poll_host(self, msg):
        method = msg.get("method")
        if method == "workspace/exists":
            self.reply(msg["id"], msg["params"].get("path", "") in self.exists)
            return True
        if method == "editor/setGutterActions":
            self.actions.append(msg["params"])
            self.reply(msg["id"], True)
            return True
        if method == "tasks/run":
            self.task_params = msg["params"]
            self.reply(msg["id"], {"id": 1})
            return True
        if method == "commands/register":
            self.reply(msg["id"], True)
            return True
        return False

    def initialize(self):
        self.send({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}})
        while True:
            msg = self.recv()
            if msg.get("id") == 1 and ("result" in msg or "error" in msg):
                assert "result" in msg, msg
                return
            if "id" in msg:
                if not self.poll_host(msg):
                    self.reply(msg["id"], None)
            # notifications ignored

    def did_open(self, path, text, exists):
        self.exists = set(exists)
        self.actions = []
        self.send({
            "jsonrpc": "2.0",
            "method": "workspace/didOpen",
            "params": {"path": path, "text": text},
        })
        while True:
            msg = self.recv()
            if "id" in msg and self.poll_host(msg):
                if msg.get("method") == "editor/setGutterActions":
                    return self.actions[-1]
            elif "id" in msg and "method" in msg:
                self.reply(msg["id"], None)

    def did_close(self, path):
        before = len(self.actions)
        self.send({"jsonrpc": "2.0", "method": "workspace/didClose", "params": {"path": path}})
        while len(self.actions) == before:
            msg = self.recv()
            if "id" in msg and self.poll_host(msg):
                continue
            if "id" in msg and "method" in msg:
                self.reply(msg["id"], None)
        return self.actions[-1]

    def click(self, args):
        self.task_params = None
        self.send({
            "jsonrpc": "2.0",
            "id": 2,
            "method": "commands/execute",
            "params": {"id": "packageScripts.run", "args": args, "context": {}},
        })
        while True:
            msg = self.recv()
            if msg.get("id") == 2 and ("result" in msg or "error" in msg):
                assert "result" in msg, msg
                return self.task_params
            if "id" in msg and self.poll_host(msg):
                continue

    def close(self):
        try:
            self.p.stdin.close()
        except Exception:
            pass
        try:
            self.p.wait(timeout=3)
        except subprocess.TimeoutExpired:
            self.p.kill()


PKG = """{
  "name": "demo",
  "packageManager": "pnpm@11.11.0",
  "scripts": {
    "dev": "vite",
    "build": "vite build"
  }
}
"""

PLAIN = """{
  "name": "demo",
  "scripts": {
    "dev": "vite",
    "test": "vitest"
  }
}
"""


def open_case(text, path="package.json", exists=()):
    p = Plugin()
    p.initialize()
    res = p.did_open(path, text, exists)
    return p, res


def expect_pm(actions, pm, cwd=".", scripts=("dev", "build")):
    assert len(actions) == len(scripts), actions
    for i, name in enumerate(scripts):
        a = actions[i]
        assert a["command"] == "packageScripts.run", a
        assert a["icon"] == "play", a
        assert a["arguments"]["script"] == name, a
        assert a["arguments"]["packageManager"] == pm, a
        assert a["arguments"]["cwd"] == cwd, a
        assert a["tooltip"] == ('Run "%s": %s run %s' % (name, pm, name)), a


def main():
    # 1) packageManager 优先于所有 lock 文件；并验证点击分发 tasks/run。
    p, res = open_case(PKG, exists={"pnpm-lock.yaml", "yarn.lock", "package-lock.json"})
    acts = res["actions"]
    expect_pm(acts, "pnpm")
    assert acts[0]["line"] == 4 and acts[1]["line"] == 5, acts
    task = p.click(acts[0]["arguments"])
    assert task is not None, "tasks/run 未调用"
    assert task["argv"] == ["pnpm", "run", "dev"], task
    assert task["cwd"] == ".", task
    assert task["title"] == "pnpm run dev", task
    assert task["reveal"] is True, task
    # didClose 清理
    closed = p.did_close("package.json")
    assert closed["actions"] == [], closed
    p.close()

    # 2) 无 packageManager：同目录多 lock 文件按 pnpm > yarn > npm。
    p, res = open_case(PLAIN, exists={"pnpm-lock.yaml", "yarn.lock", "package-lock.json"})
    expect_pm(res["actions"], "pnpm", scripts=("dev", "test"))
    p.close()

    p, res = open_case(PLAIN, exists={"yarn.lock", "package-lock.json"})
    expect_pm(res["actions"], "yarn", scripts=("dev", "test"))
    p.close()

    p, res = open_case(PLAIN, exists={"package-lock.json"})
    expect_pm(res["actions"], "npm", scripts=("dev", "test"))
    p.close()

    p, res = open_case(PLAIN, exists={"npm-shrinkwrap.json"})
    expect_pm(res["actions"], "npm", scripts=("dev", "test"))
    p.close()

    # 3) 无任何 lock 默认 npm。
    p, res = open_case(PLAIN)
    expect_pm(res["actions"], "npm", scripts=("dev", "test"))
    p.close()

    # 4) 子包向上查找工作区根 lock；packageManager 优先于 lock。
    NESTED = """{
  "name": "app",
  "scripts": {
    "start": "node ."
  }
}
"""
    p, res = open_case(NESTED, path="packages/app/package.json", exists={"pnpm-lock.yaml"})
    expect_pm(res["actions"], "pnpm", cwd="packages/app", scripts=("start",))
    p.close()

    # 5) 非法 JSON / 非对象 scripts / 缺失 scripts 都清空按钮。
    p, res = open_case("{ bad json", exists={"pnpm-lock.yaml"})
    assert res["actions"] == [], res
    p.close()

    p, res = open_case('{"name":"x","scripts":[]}', exists={"pnpm-lock.yaml"})
    assert res["actions"] == [], res
    p.close()

    p, res = open_case('{"name":"x"}', exists={"pnpm-lock.yaml"})
    assert res["actions"] == [], res
    p.close()

    print("package_scripts_check=ok")


if __name__ == "__main__":
    main()
