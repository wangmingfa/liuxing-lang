'use strict';

const { spawn } = require('child_process');

/**
 * lx lsp 的极简 JSON-RPC 客户端。
 *
 * 只用 Node 内置模块，不依赖 vscode-languageclient，既给扩展用，也能在
 * 终端里直接跑 smoke 测试。服务器是 stdio 帧：Content-Length: N\r\n\r\n<json>。
 */
class LxLanguageClient {
  constructor(options) {
    this.command = options.command;
    this.args = options.args || [];
    this.cwd = options.cwd;
    this.rootUri = options.rootUri || null;
    this.onDiagnostics = options.onDiagnostics || (() => {});
    this.onError = options.onError || (() => {});
    this.onExit = options.onExit || (() => {});
    this.timeout = options.timeout || 10000;

    this.child = null;
    this.buffer = Buffer.alloc(0);
    this.pending = new Map();
    this.nextId = 0;
    this.started = false;
    this.stopping = false;
    this.exitedNotified = false;
  }

  get running() {
    return !!this.child && this.child.exitCode === null && this.child.signalCode === null;
  }

  start() {
    if (this.started) return Promise.resolve();
    this.started = true;

    // Windows 上 PATH 里的一般是 lx.cmd，需要 shell 才能启动。
    const useShell = process.platform === 'win32';
    this.child = spawn(this.command, this.args, {
      cwd: this.cwd,
      stdio: ['pipe', 'pipe', 'pipe'],
      shell: useShell,
      windowsHide: true,
    });

    this.child.stdout.on('data', (chunk) => {
      this.buffer = Buffer.concat([this.buffer, chunk]);
      this._drain();
    });
    this.child.stderr.on('data', (chunk) => this.onError(chunk.toString('utf8').trimEnd()));
    this.child.on('error', (err) => this._failAll(err));
    this.child.on('close', (code, signal) => this._failAll(new Error(`lx lsp 退出：code=${code} signal=${signal || '-'}`)));

    return this.request('initialize', {
      processId: process.pid,
      rootUri: this.rootUri,
      capabilities: {},
      workspaceFolders: null,
    }).then((result) => {
      this.notify('initialized', {});
      return result;
    });
  }

  request(method, params) {
    const id = ++this.nextId;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.pending.delete(id);
        reject(new Error(`lx lsp 请求超时：${method}`));
      }, this.timeout);
      this.pending.set(id, { resolve, reject, timer, method });
      this._send({ jsonrpc: '2.0', id, method, params: params === undefined ? null : params });
    });
  }

  notify(method, params) {
    this._send({ jsonrpc: '2.0', method, params: params === undefined ? null : params });
  }

  async stop() {
    if (!this.child || this.stopping) return;
    this.stopping = true;
    if (this.running && this.child.stdin.writable) {
      try {
        await this.request('shutdown', null);
      } catch (_) {
        // 服务器可能已经退出；不把关闭阶段的超时当错误。
      }
      this.notify('exit');
      const child = this.child;
      const timer = setTimeout(() => child.kill(), 500);
      timer.unref();
    }
    this._failAll(new Error('lx lsp 已关闭'));
  }

  _send(message) {
    if (!this.child || !this.child.stdin.writable) {
      this._failPending(new Error('lx lsp 未运行'));
      return;
    }
    const body = Buffer.from(JSON.stringify(message), 'utf8');
    const header = Buffer.from(`Content-Length: ${body.length}\r\n\r\n`, 'ascii');
    this.child.stdin.write(Buffer.concat([header, body]));
  }

  _drain() {
    for (;;) {
      let split = this.buffer.indexOf('\r\n\r\n');
      let headerEnd = split;
      if (split < 0) {
        split = this.buffer.indexOf('\n\n');
        headerEnd = split;
      }
      if (split < 0) return;
      const header = this.buffer.slice(0, split).toString('ascii');
      const match = /content-length:\s*(\d+)/i.exec(header);
      const skip = headerEnd === this.buffer.indexOf('\r\n\r\n') ? 4 : 2;
      if (!match) {
        this.buffer = this.buffer.slice(split + skip);
        continue;
      }
      const length = Number(match[1]);
      if (this.buffer.length < split + skip + length) return;
      const body = this.buffer.slice(split + skip, split + skip + length).toString('utf8');
      this.buffer = this.buffer.slice(split + skip + length);
      try {
        this._dispatch(JSON.parse(body));
      } catch (err) {
        this.onError(`无法解析 lx lsp 消息：${err.message}`);
      }
    }
  }

  _dispatch(msg) {
    if (msg.id !== undefined && (Object.prototype.hasOwnProperty.call(msg, 'result') || msg.error)) {
      const pending = this.pending.get(msg.id);
      if (!pending) return;
      this.pending.delete(msg.id);
      clearTimeout(pending.timer);
      if (msg.error) {
        pending.reject(new Error(`${pending.method}: ${msg.error.message || JSON.stringify(msg.error)}`));
      } else {
        pending.resolve(msg.result);
      }
      return;
    }
    if (msg.method === 'textDocument/publishDiagnostics') {
      this.onDiagnostics(msg.params || {});
      return;
    }
    if (msg.method && msg.id !== undefined) {
      // 服务器目前不会向客户端发请求；保底回一个 MethodNotFound。
      this._send({
        jsonrpc: '2.0',
        id: msg.id,
        error: { code: -32601, message: `客户端未实现：${msg.method}` },
      });
    }
  }

  _failAll(err) {
    this._failPending(err);
    if (this.exitedNotified) return;
    this.exitedNotified = true;
    this.onExit(err);
  }

  _failPending(err) {
    for (const pending of this.pending.values()) {
      clearTimeout(pending.timer);
      pending.reject(err);
    }
    this.pending.clear();
  }
}

module.exports = { LxLanguageClient };
