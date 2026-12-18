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
  const dslLanguage = loadJson('dsl-configuration.json');
  const grammar = loadJson('syntaxes/lx.tmLanguage.json');
  const dslGrammar = loadJson('syntaxes/lx-dsl.tmLanguage.json');
  assert.strictEqual(packageJson.main, './extension.js');
  assert.strictEqual(language.comments.lineComment, '//');
  assert.strictEqual(dslLanguage.comments.lineComment, '#');
  assert.strictEqual(grammar.scopeName, 'source.lx');
  assert.strictEqual(dslGrammar.scopeName, 'source.lx-dsl');
  const dslEntry = (packageJson.contributes.languages || []).find((l) => l.id === 'lx-dsl');
  assert(dslEntry, 'package.json 缺 lx-dsl 语言');
  assert((dslEntry.filenames || []).includes('lx.dsl.toml'), 'lx-dsl 应按文件名关联 lx.dsl.toml');
  assert.strictEqual(dslEntry.configuration, './dsl-configuration.json');
  assert((packageJson.activationEvents || []).includes('onLanguage:lx-dsl'), '缺 onLanguage:lx-dsl 激活');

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
  walk(dslGrammar);
  assert(regexCount > 16, `含配置语法后正则应更多：${regexCount}`);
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

    // 配置文档补全与诊断（同一服务器，URI 决定走配置分支）。
    const cfgUri = 'file:///tmp/lx.dsl.toml';
    let cfgDiagnostics = null;
    const cfgClient = new LxLanguageClient({
      command: path.join(repoRoot, 'lx.sh'),
      args: ['lsp'],
      cwd: repoRoot,
      rootUri: 'file:///tmp',
      timeout: 15000,
      onDiagnostics: (params) => { if (params.uri === cfgUri) cfgDiagnostics = params; },
      onError: (text) => { if (text) console.log(`[lx lsp] ${text}`); },
    });
    try {
      const cfgInit = await cfgClient.start();
      assert(Array.isArray(cfgInit.capabilities.completionProvider.triggerCharacters), '缺补全触发字符');
      assert(cfgInit.capabilities.completionProvider.triggerCharacters.includes('"'));
      cfgClient.notify('textDocument/didOpen', {
        textDocument: { uri, languageId: 'lx', version: 1, text: source },
      });
      const cfgSource = '[[dsl]]\nbase = "\nrender = "\n';
      cfgClient.notify('textDocument/didOpen', {
        textDocument: { uri: cfgUri, languageId: 'lx-dsl', version: 1, text: cfgSource },
      });
      await waitFor(() => cfgDiagnostics !== null, 5000);
      assert(Array.isArray(cfgDiagnostics.diagnostics));
      const baseComp = await cfgClient.request('textDocument/completion', {
        textDocument: { uri: cfgUri },
        position: { line: 1, character: 9 },
      });
      const baseLabels = (baseComp.items || []).map((it) => it.label);
      assert(baseLabels.includes('str') && baseLabels.includes('xml'), `base 补全缺失：${baseLabels}`);
      const renderComp = await cfgClient.request('textDocument/completion', {
        textDocument: { uri: cfgUri },
        position: { line: 2, character: 11 },
      });
      const renderLabels = (renderComp.items || []).map((it) => it.label);
      assert(renderLabels.includes('add'), `render 应出现已打开 .lx 的函数：${renderLabels}`);
      const badClient = new LxLanguageClient({
        command: path.join(repoRoot, 'lx.sh'),
        args: ['lsp'],
        cwd: repoRoot,
        rootUri: 'file:///tmp',
        timeout: 15000,
      });
      try {
        await badClient.start();
        let badDiag = null;
        badClient.onDiagnostics = (params) => { if (params.uri === cfgUri) badDiag = params; };
        badClient.notify('textDocument/didOpen', {
          textDocument: { uri: cfgUri, languageId: 'lx-dsl', version: 1, text: '[[dsl]]\nbase = \"nope\"\n' },
        });
        await waitFor(() => badDiag !== null, 5000);
        assert((badDiag.diagnostics || []).some((d) => d.code === 'LX0366'), '坏配置应有 LX0366 诊断');
      } finally {
        await badClient.stop();
      }
    } finally {
      await cfgClient.stop();
    }
    client.notify('textDocument/didClose', { textDocument: { uri } });
    console.log('lx lsp OK（初始化/诊断/hover/definition/documentSymbol/配置补全）');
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
  const cfgUriString = 'file:///tmp/lx.dsl.toml';
  const cfgSource = '[[dsl]]\nbase = ""\nrender = ""\n';
  const cfgDocument = {
    uri: { toString: () => cfgUriString, fsPath: '/tmp/lx.dsl.toml' },
    languageId: 'lx-dsl',
    version: 1,
    getText: () => cfgSource,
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
  class CompletionItem {
    constructor(label, kind) { Object.assign(this, { label, kind }); }
  }
  const CompletionItemKind = {
    Text: 0, Method: 1, Function: 2, Constructor: 3, Field: 4, Variable: 5, Class: 6,
    Interface: 7, Module: 8, Property: 9, Unit: 10, Value: 11, Enum: 12, Keyword: 13,
    Snippet: 14, File: 16, Reference: 17, Struct: 18, Constant: 20, EnumMember: 19,
    TypeParameter: 21,
  };

  const stub = {
    Range, Location, DocumentSymbol, CompletionItem, CompletionItemKind, Hover, MarkdownString,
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
      textDocuments: [document, cfgDocument],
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
      registerCompletionItemProvider: (selector, provider) => {
        providers.completion = provider;
        providers.completionSelector = selector;
        return disposable;
      },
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
  assert(providers.completion, '补全 provider 未注册');
  const selectorLanguages = (providers.completionSelector || []).map((s) => s.language);
  assert(selectorLanguages.includes('lx') && selectorLanguages.includes('lx-dsl'), '补全选择器未覆盖两种语言');
  // 等同步打开两份文档后再取配置补全
  await new Promise((r) => setTimeout(r, 150));
  const comp = await providers.completion.provideCompletionItems(cfgDocument, { line: 1, character: 9 });
  const labels = comp.map((it) => it.label);
  assert(labels.includes('str') && labels.includes('xml'), `扩展配置补全缺失：${labels}`);
  const renderComp = await providers.completion.provideCompletionItems(cfgDocument, { line: 2, character: 11 });
  const renderLabels = renderComp.map((it) => it.label);
  assert(renderLabels.includes('main'), `扩展 render 补全应含 main：${renderLabels}`);
  await extension.deactivate();
  console.log('扩展入口 OK（provider 注册、hover、配置补全）');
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
