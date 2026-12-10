'use strict';

const vscode = require('vscode');
const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');
const { LxLanguageClient } = require('./lsp-client');

const SELECTOR = { language: 'lx', scheme: '*' };
const CONFIG_SECTION = 'lx.languageServer';

let output;
let diagnostics;
let client = null;
let starting = null;
let warned = false;
const synced = new Set();

function config() {
  return vscode.workspace.getConfiguration(CONFIG_SECTION);
}

function log(message) {
  output.appendLine(message);
}

function warnOnce(message) {
  if (warned) return;
  warned = true;
  log(message);
  vscode.window.showWarningMessage(message, '打开输出').then((choice) => {
    if (choice) output.show();
  });
}

function which(name) {
  const tool = process.platform === 'win32' ? 'where' : 'which';
  try {
    const stdout = execFileSync(tool, [name], {
      encoding: 'utf8',
      stdio: ['ignore', 'pipe', 'ignore'],
    });
    return stdout.split(/\r?\n/).map((line) => line.trim()).find(Boolean) || null;
  } catch (_) {
    return null;
  }
}

function findLx() {
  const configured = config().get('path', '');
  if (configured) return { command: configured, cwd: workspaceRoot() };

  const fromPath = which('lx');
  if (fromPath) return { command: fromPath, cwd: workspaceRoot() };

  // 本地开发：从每个工作区根目录一路向上找 lx.sh（和 Zed 扩展一致的兜底）；
  // 最后再试扩展所在仓库的根目录。
  const candidates = [];
  for (const folder of vscode.workspace.workspaceFolders || []) {
    let dir = folder.uri.fsPath;
    for (;;) {
      candidates.push(path.join(dir, 'lx.sh'));
      const parent = path.dirname(dir);
      if (parent === dir) break;
      dir = parent;
    }
  }
  candidates.push(path.resolve(__dirname, '..', '..', 'lx.sh'));
  const found = candidates.find((file) => fs.existsSync(file));
  if (found) return { command: found, cwd: path.dirname(found) };
  return null;
}

function workspaceRoot() {
  const folder = (vscode.workspace.workspaceFolders || [])[0];
  return folder ? folder.uri.fsPath : undefined;
}

function toRange(range) {
  if (!range) return new vscode.Range(0, 0, 0, 0);
  const start = range.start || { line: 0, character: 0 };
  const end = range.end || start;
  return new vscode.Range(start.line, start.character, end.line, end.character);
}

function applyDiagnostics(params) {
  const uri = vscode.Uri.parse(params.uri || '');
  const items = (params.diagnostics || []).map((d) => {
    const severity = d.severity === 2
      ? vscode.DiagnosticSeverity.Warning
      : d.severity === 3
        ? vscode.DiagnosticSeverity.Information
        : vscode.DiagnosticSeverity.Error;
    const diagnostic = new vscode.Diagnostic(toRange(d.range), d.message || '', severity);
    diagnostic.source = d.source || 'lx';
    if (d.code !== undefined) diagnostic.code = d.code;
    return diagnostic;
  });
  diagnostics.set(uri, items);
}

function ensureClient() {
  if (client && client.running) return Promise.resolve(client);
  if (starting) return starting;
  if (!config().get('enabled', true)) return Promise.resolve(null);

  const found = findLx();
  if (!found) {
    warnOnce('找不到 lx：请安装 lx 到 PATH，或设置 lx.languageServer.path；仅语法高亮可用。');
    return Promise.resolve(null);
  }

  const folder = (vscode.workspace.workspaceFolders || [])[0];
  const next = new LxLanguageClient({
    command: found.command,
    args: ['lsp'],
    cwd: found.cwd,
    rootUri: folder ? folder.uri.toString() : null,
    onDiagnostics: applyDiagnostics,
    onError: (text) => log(`[lx lsp] ${text}`),
    onExit: (err) => {
      if (client && client.stopping) return;
      warnOnce(`lx lsp 已退出：${err.message}`);
      if (client === next) {
        client = null;
        synced.clear();
      }
    },
  });

  starting = next.start().then(() => {
    warned = false;
    client = next;
    log(`lx lsp 已启动：${found.command}`);
    return client;
  }).catch((err) => {
    warnOnce(`lx lsp 启动失败：${err.message}`);
    return null;
  }).finally(() => {
    starting = null;
  });
  return starting;
}

function openDocument(document) {
  const key = document.uri.toString();
  if (synced.has(key)) return;
  synced.add(key);
  client.notify('textDocument/didOpen', {
    textDocument: {
      uri: key,
      languageId: 'lx',
      version: document.version,
      text: document.getText(),
    },
  });
}

function syncOpenDocuments() {
  if (!client) return;
  for (const document of vscode.workspace.textDocuments) {
    if (document.languageId === 'lx') openDocument(document);
  }
}

async function restart() {
  const old = client;
  client = null;
  synced.clear();
  diagnostics.clear();
  if (old) await old.stop();
  await ensureClient();
  syncOpenDocuments();
}

function activate(context) {
  output = vscode.window.createOutputChannel('Liuxing LSP');
  diagnostics = vscode.languages.createDiagnosticCollection('lx');
  context.subscriptions.push(output, diagnostics);

  context.subscriptions.push(vscode.commands.registerCommand('lx.restartLanguageServer', restart));

  context.subscriptions.push(vscode.workspace.onDidOpenTextDocument((document) => {
    if (document.languageId !== 'lx') return;
    ensureClient().then((c) => { if (c) openDocument(document); });
  }));

  context.subscriptions.push(vscode.workspace.onDidChangeTextDocument((event) => {
    if (event.document.languageId !== 'lx' || !client) return;
    client.notify('textDocument/didChange', {
      textDocument: {
        uri: event.document.uri.toString(),
        version: event.document.version,
      },
      contentChanges: [{ text: event.document.getText() }],
    });
  }));

  context.subscriptions.push(vscode.workspace.onDidCloseTextDocument((document) => {
    const key = document.uri.toString();
    if (!synced.has(key)) return;
    synced.delete(key);
    diagnostics.delete(document.uri);
    if (client) client.notify('textDocument/didClose', { textDocument: { uri: key } });
  }));

  context.subscriptions.push(vscode.workspace.onDidChangeConfiguration((event) => {
    if (event.affectsConfiguration(CONFIG_SECTION)) restart();
  }));

  context.subscriptions.push(vscode.languages.registerHoverProvider(SELECTOR, {
    async provideHover(document, position) {
      const c = await ensureClient();
      if (!c) return undefined;
      const result = await c.request('textDocument/hover', {
        textDocument: { uri: document.uri.toString() },
        position: { line: position.line, character: position.character },
      });
      if (!result || !result.contents) return undefined;
      const contents = result.contents.value || String(result.contents);
      return new vscode.Hover(new vscode.MarkdownString(contents), result.range ? toRange(result.range) : undefined);
    },
  }));

  context.subscriptions.push(vscode.languages.registerDefinitionProvider(SELECTOR, {
    async provideDefinition(document, position) {
      const c = await ensureClient();
      if (!c) return undefined;
      const result = await c.request('textDocument/definition', {
        textDocument: { uri: document.uri.toString() },
        position: { line: position.line, character: position.character },
      });
      if (!Array.isArray(result)) return undefined;
      return result.map((location) => new vscode.Location(
        vscode.Uri.parse(location.uri),
        toRange(location.range),
      ));
    },
  }));

  function toSymbol(symbol) {
    const item = new vscode.DocumentSymbol(
      symbol.name,
      symbol.detail || '',
      symbol.kind,
      toRange(symbol.range),
      toRange(symbol.selectionRange),
    );
    item.children = (symbol.children || []).map(toSymbol);
    return item;
  }

  context.subscriptions.push(vscode.languages.registerDocumentSymbolProvider(SELECTOR, {
    async provideDocumentSymbols(document) {
      const c = await ensureClient();
      if (!c) return [];
      const result = await c.request('textDocument/documentSymbol', {
        textDocument: { uri: document.uri.toString() },
      });
      return (result || []).map(toSymbol);
    },
  }));

  ensureClient().then(syncOpenDocuments);
}

function deactivate() {
  if (!client) return undefined;
  const old = client;
  client = null;
  synced.clear();
  return old.stop();
}

module.exports = { activate, deactivate };
