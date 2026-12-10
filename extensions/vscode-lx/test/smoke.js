'use strict';

// 不依赖 VSCode 的冒烟测试：校验静态 JSON + 真正跑一遍 lx lsp 协议。
const assert = require('assert');
const fs = require('fs');
const path = require('path');
const { LxLanguageClient } = require('../lsp-client');

const extensionDir = path.resolve(__dirname, '..');
const repoRoot = path.resolve(extensionDir, '..', '..');

function loadJson(file) {
  return JSON.parse(fs.readFileSync(path.join(extensionDir, file), 'utf8'));
}

function validateStaticFiles() {
  const packageJson = loadJson('package.json');
  const language = loadJson('language-configuration.json');
  const grammar = loadJson('syntaxes/lx.tmLanguage.json');
  assert.strictEqual(packageJson.main, './extension.js');
  assert.strictEqual(language.comments.lineComment, '//');
  assert.strictEqual(grammar.scopeName, 'source.lx');

  let regexCount = 0;
  const walk = (node) => {
    if (!node || typeof node !== 'object') return;
    if (Array.isArray(node)) {
      node.forEach(walk);
      return;
    }
    for (const [key, value] of Object.entries(node)) {
      if ((key === 'match' || key === 'begin' || key === 'end') && typeof value === 'string') {
        new RegExp(value); // 至少保证是合法 JS 正则；Oniguruma 语法是它的子集
        regexCount += 1;
      } else {
        walk(value);
      }
    }
  };
  walk(grammar);
  assert(regexCount > 10, `TextMate 正则太少：${regexCount}`);
  validateSnippets(packageJson);
  console.log(`静态文件 OK（${regexCount} 条正则）`);
}

/** 校验 snippets：清单里注册的路径存在、每个 snippet 都有唯一前缀和 body。 */
function validateSnippets(packageJson) {
  const entries = packageJson.contributes && packageJson.contributes.snippets;
  assert(Array.isArray(entries) && entries.length > 0, 'package.json 未注册 snippets');
  for (const entry of entries) {
    assert.strictEqual(entry.language, 'lx');
    const snippets = loadJson(entry.path.replace(/^\.\//, ''));
    const names = Object.keys(snippets);
    assert(names.length >= 15, `snippet 太少：${names.length}`);
    const prefixes = new Set();
    for (const name of names) {
      const snip = snippets[name];
      assert(Array.isArray(snip.prefix) || typeof snip.prefix === 'string', `${name}: 缺 prefix`);
      assert(Array.isArray(snip.body), `${name}: body 必须是行数组`);
      assert(snip.body.length > 0, `${name}: body 为空`);
      for (const p of [].concat(snip.prefix)) {
        assert(typeof p === 'string' && p.length > 0, `${name}: 空前缀`);
        assert(!prefixes.has(p), `${name}: 前缀重复 ${p}`);
        prefixes.add(p);
      }
      // snippet 里 `$$` 是非法转义，`${` 后面必须跟数字或合法占位符
      const text = snip.body.join('\n');
      assert(!/\$\$/.test(text), `${name}: 出现非法 \$\$`);
    }
  }
}

function waitFor(predicate, timeoutMs) {
  const deadline = Date.now() + timeoutMs;
  return new Promise((resolve, reject) => {
    const tick = () => {
      if (predicate()) return resolve();
      if (Date.now() > deadline) return reject(new Error('等待 lx lsp 通知超时'));
      setTimeout(tick, 20);
    };
    tick();
  });
}

async function testLsp() {
  const source = [
    'fn add(a: i32, b: i32): i32 {',
    '    a + b',
    '}',
    '',
    'fn main(): i32 {',
    '    let x: i32 = add(1, 2);',
    '    println(x)',
    '    0',
    '}',
    '',
  ].join('\n');
  const uri = 'file:///tmp/lx-vscode-smoke.lx';
  const line = 5;
  const character = source.split('\n')[line].indexOf('add');
  assert(character >= 0);

  let diagnostics = null;
  const client = new LxLanguageClient({
    command: path.join(repoRoot, 'lx.sh'),
    args: ['lsp'],
    cwd: repoRoot,
    rootUri: 'file:///tmp',
    timeout: 15000,
    onDiagnostics: (params) => { if (params.uri === uri) diagnostics = params; },
    onError: (text) => { if (text) console.log(`[lx lsp] ${text}`); },
  });

  try {
    const init = await client.start();
    assert(init.capabilities.hoverProvider, 'hover 能力未声明');
    assert(init.capabilities.definitionProvider, 'definition 能力未声明');
    assert(init.capabilities.documentSymbolProvider, 'documentSymbol 能力未声明');

    client.notify('textDocument/didOpen', {
      textDocument: { uri, languageId: 'lx', version: 1, text: source },
    });
    await waitFor(() => diagnostics !== null, 5000);
    assert(Array.isArray(diagnostics.diagnostics), '诊断通知格式错误');

    const hover = await client.request('textDocument/hover', {
      textDocument: { uri },
      position: { line, character },
    });
    assert(hover && hover.contents && /add/.test(hover.contents.value), 'hover 未返回 add 签名');

    const definition = await client.request('textDocument/definition', {
      textDocument: { uri },
      position: { line, character },
    });
    assert(Array.isArray(definition) && definition.length > 0, '跳转定义失败');
    assert.strictEqual(definition[0].uri, uri);

    const symbols = await client.request('textDocument/documentSymbol', {
      textDocument: { uri },
    });
    const names = (symbols || []).map((symbol) => symbol.name);
    assert(names.includes('add') && names.includes('main'), `大纲缺失：${names.join(',')}`);

    client.notify('textDocument/didClose', { textDocument: { uri } });
    console.log('lx lsp OK（初始化/诊断/hover/definition/documentSymbol）');
  } finally {
    await client.stop();
  }
}

// 用最小 stub 模拟 VSCode API，真的走一遍 extension.js 的注册与 provider 调用。
// 本机没装 VSCode 时也能验证胶水层没有写错 API 形状。
async function testExtensionGlue() {
  const Module = require('module');
  const uriString = 'file:///tmp/lx-vscode-glue.lx';
  const source = 'fn main(): i32 {\n    0\n}\n';
  const document = {
    uri: { toString: () => uriString, fsPath: '/tmp/lx-vscode-glue.lx' },
    languageId: 'lx',
    version: 1,
    getText: () => source,
  };

  const providers = {};
  const disposable = { dispose() {} };
  class Range {
    constructor(a, b, c, d) { this.raw = typeof a === 'object' ? a : { start: { line: a, character: b }, end: { line: c, character: d } }; }
  }
  class MarkdownString { constructor(value) { this.value = value; } }
  class Hover { constructor(contents, hoverRange) { this.contents = contents; this.range = hoverRange; } }
  class Location { constructor(uri, locRange) { this.uri = uri; this.range = locRange; } }
  class DocumentSymbol {
    constructor(name, detail, kind, symbolRange, selectionRange) {
      Object.assign(this, { name, detail, kind, range: symbolRange, selectionRange, children: [] });
    }
  }

  const stub = {
    Range, Location, DocumentSymbol, Hover, MarkdownString,
    Diagnostic: class { constructor(dRange, message, severity) { Object.assign(this, { range: dRange, message, severity }); } },
    DiagnosticSeverity: { Error: 0, Warning: 1, Information: 2 },
    Uri: {
      parse: (value) => ({ toString: () => value }),
      file: (value) => ({ fsPath: value, toString: () => `file://${value}` }),
    },
    commands: { registerCommand: () => disposable },
    window: {
      createOutputChannel: () => ({ appendLine() {}, show() {} }),
      showWarningMessage: () => Promise.resolve(undefined),
    },
    workspace: {
      workspaceFolders: [],
      textDocuments: [document],
      getConfiguration: () => ({ get: (_key, fallback) => fallback }),
      onDidOpenTextDocument: () => disposable,
      onDidChangeTextDocument: () => disposable,
      onDidCloseTextDocument: () => disposable,
      onDidChangeConfiguration: () => disposable,
    },
    languages: {
      createDiagnosticCollection: () => ({ set() {}, delete() {}, clear() {} }),
      registerHoverProvider: (_selector, provider) => { providers.hover = provider; return disposable; },
      registerDefinitionProvider: (_selector, provider) => { providers.definition = provider; return disposable; },
      registerDocumentSymbolProvider: (_selector, provider) => { providers.symbol = provider; return disposable; },
    },
  };

  const originalLoad = Module._load;
  Module._load = function (request) {
    if (request === 'vscode') return stub;
    return originalLoad.apply(this, arguments);
  };
  let extension;
  try {
    extension = require('../extension');
  } finally {
    Module._load = originalLoad;
  }

  const context = { subscriptions: [] };
  extension.activate(context);
  await waitFor(() => !!providers.hover, 5000);
  assert(providers.definition && providers.symbol, 'provider 注册不全');
  const hover = await providers.hover.provideHover(document, { line: 0, character: 4 });
  assert(hover && /main/.test(hover.contents.value), '扩展 hover provider 未接上');
  await extension.deactivate();
  console.log('扩展入口 OK（provider 注册与 hover 调用）');
}

async function main() {
  validateStaticFiles();
  await testLsp();
  await testExtensionGlue();
}

main().catch((err) => {
  console.error(err);
  process.exitCode = 1;
});
