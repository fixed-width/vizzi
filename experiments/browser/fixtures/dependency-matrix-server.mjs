import assert from 'node:assert/strict';
import { existsSync, readFileSync, writeFileSync } from 'node:fs';
import { isAbsolute, join, relative, sep } from 'node:path';
import { setTimeout as pause } from 'node:timers/promises';
import { fileURLToPath, pathToFileURL } from 'node:url';

const [, , language, gates] = process.argv;
const java = language === 'java';
const root = process.cwd();

function send(message) {
  const body = Buffer.from(JSON.stringify({ jsonrpc: '2.0', ...message }));
  process.stdout.write(Buffer.concat([Buffer.from('Content-Length: ' + body.length + '\r\n\r\n'), body]));
}

function location(uri, character) {
  const position = { line: 0, character };
  return { uri, range: { start: position, end: position } };
}

function target(file, character) {
  return location(pathToFileURL(join(root, file)).href, character);
}

async function answer(request) {
  const { id, method, params } = request;
  switch (method) {
    case 'initialize':
      if (language === 'typescript' && existsSync(join(gates, 'hold-initialize'))) {
        while (!existsSync(join(gates, 'release-initialize'))) await pause(10);
      }
      send({ id, result: { capabilities: { definitionProvider: true } } });
      return;
    case 'initialized':
      if (java) {
        send({ method: 'language/status', params: { type: 'ServiceReady' } });
      } else if (language === 'csharp') {
        for (const value of [
          { kind: 'begin', title: 'Loading Matrix.csproj' },
          { kind: 'end', message: 'Loaded Matrix.csproj' },
        ]) {
          send({ method: '$/progress', params: { token: 'project', value } });
        }
      }
      return;
    case 'workspace/executeCommand':
    case 'shutdown':
      send({ id, result: null });
      return;
    case 'exit':
      process.exit(0);
    case 'textDocument/definition':
      break;
    default:
      return;
  }

  const path = fileURLToPath(params.textDocument.uri);
  const resolved = relative(root, path);
  assert.ok(resolved && !isAbsolute(resolved) && resolved !== '..' && !resolved.startsWith('..' + sep));
  const text = readFileSync(path, 'utf8').replace(/^\uFEFF/, '');
  const span = text.split(/\r\n|\n|\r/)[params.position.line].slice(params.position.character);
  let result = [];
  if (span.startsWith('holdPreview')) {
    while (!existsSync(join(gates, 'release-preview'))) await pause(10);
  } else if (span.startsWith('SlowService') && existsSync(join(gates, 'enable'))) {
    writeFileSync(join(gates, 'started'), '');
    while (!existsSync(join(gates, 'release'))) await pause(10);
  } else if (language === 'typescript' && /^(widget|widgetCall)\b/.test(span)) {
    result = [target('node_modules/widget/index.d.ts', 16)];
  } else if (language === 'typescript' && /^(@lib\/service|handle)\b/.test(span)) {
    const file = existsSync(join(gates, 'retarget')) ? 'new/service.ts' : 'lib/service.ts';
    result = [target(file, 16)];
  } else if (/^(Service|work|Work)\b/.test(span)) {
    const file = java ? 'lib/Service.java' : 'lib/Service.cs';
    const declaration = readFileSync(join(root, file), 'utf8').indexOf('Service');
    if (declaration >= 0) result = [target(file, declaration)];
  } else if (span.startsWith('External')) {
    result = [location(java ? 'jdt://contents/library/External.java' : 'csharp:/outside/External.cs', 0)];
  } else if (span.startsWith('Ambiguous')) {
    result = [target('lib/Service.java', 19), target('lib/Other.java', 19)];
  }
  send({ id, result });
}

let buffer = Buffer.alloc(0);
for await (const chunk of process.stdin) {
  buffer = Buffer.concat([buffer, chunk]);
  let headerEnd;
  while ((headerEnd = buffer.indexOf('\r\n\r\n')) !== -1) {
    const length = Number(/^Content-Length: (\d+)\r?$/mi.exec(buffer.subarray(0, headerEnd).toString())?.[1]);
    assert.ok(Number.isSafeInteger(length));
    const end = headerEnd + 4 + length;
    if (buffer.length < end) break;
    await answer(JSON.parse(buffer.subarray(headerEnd + 4, end)));
    buffer = buffer.subarray(end);
  }
}
