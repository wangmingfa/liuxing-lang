'use strict';

const vscode = require('vscode');
const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');
const { LxLanguageClient } = require('./lsp-client');

// 扩展接管的两种语言：`.lx` 与 `lx.dsl.toml` 配置。
const LX_LANGUAGE = 'lx';
const DSL_CONFIG_LANGUAGE = 'lx-dsl';
const LANGUAGES = new Set([LX_LANGUAGE, DSL_CONFIG_LANGUAGE]);
const SELECTOR = [
  { language: LX_LANGUAGE, scheme: '*' },
  { language: DSL_CONFIG_LANGUAGE, scheme: '*' },
];
const COMPLETION_TRIGGERS = [':', '"', "'", '=', '['];
const CONFIG_SECTION = 'lx.languageServer';

// LSP CompletionItemKind → VSCode CompletionItemKind（两套枚举值不同，显式映射）。
function toCompletionKind(kind) {
  const map = {
    1: vscode.CompletionItemKind.Text,
    2: vscode.CompletionItemKind.Method,
    3: vscode.CompletionItemKind.Function,
    4: vscode.CompletionItemKind.Constructor,
    5: vscode.CompletionItemKind.Field,
    6: vscode.CompletionItemKind.Variable,
    7: vscode.CompletionItemKind.Class,
    8: vscode.CompletionItemKind.Interface,
    9: vscode.CompletionItemKind.Module,
    10: vscode.CompletionItemKind.Property,
    11: vscode.CompletionItemKind.Unit,
    12: vscode.CompletionItemKind.Value,
    13: vscode.CompletionItemKind.Enum,
    14: vscode.CompletionItemKind.Keyword,
    15: vscode.CompletionItemKind.Snippet,
    17: vscode.CompletionItemKind.File,
    18: vscode.CompletionItemKind.Reference,
    20: vscode.CompletionItemKind.EnumMember,
    21: vscode.CompletionItemKind.Constant,
    22: vscode.CompletionItemKind.Struct,
    25: vscode.CompletionItemKind.TypeParameter,
  };
  return map[kind] !== undefined ? map[kind] : vscode.CompletionItemKind.Text;
}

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

function isLxDocument(document) {
  return LANGUAGES.has(document.languageId);
}

function openDocument(document) {
  const key = document.uri.toString();
  if (synced.has(key)) return;
  synced.add(key);
  client.notify('textDocument/didOpen', {
    textDocument: {
      uri: key,
      languageId: document.languageId || LX_LANGUAGE,
      version: document.version,
      text: document.getText(),
    },
  });
}

function syncOpenDocuments() {
  if (!client) return;
  for (const document of vscode.workspace.textDocuments) {
    if (isLxDocument(document)) openDocument(document);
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
    if (!isLxDocument(document)) return;
    ensureClient().then((c) => { if (c) openDocument(document); });
  }));

  context.subscriptions.push(vscode.workspace.onDidChangeTextDocument((event) => {
    if (!isLxDocument(event.document) || !client) return;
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

  context.subscriptions.push(vscode.languages.registerCompletionItemProvider(SELECTOR, {
    async provideCompletionItems(document, position, _token, context) {
      const c = await ensureClient();
      if (!c) return undefined;
      const reqContext = context && context.triggerCharacter
        ? { triggerKind: 2, triggerCharacter: context.triggerCharacter }
        : { triggerKind: 1 };
      const result = await c.request('textDocument/completion', {
        textDocument: { uri: document.uri.toString() },
        position: { line: position.line, character: position.character },
        context: reqContext,
      });
      const raw = Array.isArray(result) ? result : (result && result.items) || [];
      return raw.map((entry) => {
        const item = new vscode.CompletionItem(entry.label || '', toCompletionKind(entry.kind));
        if (entry.detail) item.detail = entry.detail;
        return item;
      });
    },
  }, ...COMPLETION_TRIGGERS));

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
