import assert from 'node:assert/strict';
import { chmod, mkdtemp, rm, stat, writeFile } from 'node:fs/promises';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { setTimeout as pause } from 'node:timers/promises';
import { fileURLToPath } from 'node:url';
import { browser, buildHost, startHost, workspace } from './support.mjs';

if (process.platform === 'win32') process.exit(0);
if (!process.argv.includes('--no-build')) buildHost();

const tools = await mkdtemp(join(tmpdir(), 'vizzi-matrix-servers-'));
const jdtls = join(tools, 'jdtls');
const csharp = join(tools, 'csharp-ls');
const typescript = join(tools, 'tsgo');
const server = fileURLToPath(new URL('./fixtures/dependency-matrix-server.mjs', import.meta.url));
const quote = value => "'" + value.replaceAll("'", "'\"'\"'") + "'";
const longType = 'é'.repeat(257);
let input, host, chrome;
try {
  for (const [executable, language] of [[jdtls, 'java'], [csharp, 'csharp'], [typescript, 'typescript']]) {
    const command = [process.execPath, server, language, tools].map(quote).join(' ');
    await writeFile(executable, '#!/bin/sh\nexec ' + command + '\n');
    await chmod(executable, 0o700);
  }
  input = await workspace({
    sourceArguments: ['--jdtls', jdtls, '--java-source-root', 'app', '--java-source-root', 'lib', '--csharp-ls', csharp, '--typescript-server', typescript],
    files: {
      'Matrix.csproj': '<Project />',
      '00-outside/Outside.java': 'class Outside { Service field; }',
      'app/Main.java': 'import lib.Service; class Main { /* 😀 */ Service obj; External foreign; Ambiguous uncertain; void run() { obj.work(); } }',
      'app/Main.cs': 'using T = Lib.Service; class Main { T obj; External foreign; void Run() { obj.Work(); } }',
      'lib/Service.java': 'package lib; class Service { void work() {} }',
      'lib/Other.java': 'package lib; class Other {}',
      'lib/Service.cs': 'namespace Lib; class Service { void Work() {} }',
      'lexical/entry.rb': "require_relative 'target'",
      'lexical/target.rb': '',
      'lib/service.ts': 'export function handle() {}',
      'tsconfig.json': '{"compilerOptions":{"paths":{"@lib/*":["./lib/*"]}}}',
      'web/entry.ts': "import './local.ts'; import { handle } from '@lib/service'; handle();",
      'web/local.ts': '',
      'web/package.ts': "import { widgetCall } from 'widget'; widgetCall();",
      'node_modules/widget/package.json': '{"name":"widget","version":"1.2.3","types":"index.d.ts"}',
      'node_modules/widget/index.d.ts': 'export function widgetCall(): void;',
      'slow/Slow.cs': 'class Slow { SlowService field; }',
      'dense/A.cs': 'class A { ' + 'MissingType field; '.repeat(25) + '}',
      'dense/B.cs': 'class B { ' + 'MissingType field; '.repeat(24) + '}',
      'dense/C.cs': 'class C { MissingType field; }',
      'empty/leaf.ts': 'export const leaf = 1;',
      'wide/Caller.cs': `class Caller { ${longType} field; }`,
      'wide/Target.cs': `class ${longType} {}`,
    },
  });
  host = await startHost(input, 1);
  chrome = await browser({ desktopBus: false });
  const page = await chrome.newPage({ viewport: { width: 1200, height: 850 } });
  page.setDefaultTimeout(10000);
  const matrixResponse = (mode = 'source_only') => page.waitForResponse(response => {
    const url = new URL(response.url());
    return url.pathname === '/api/dependency-matrix' && url.searchParams.has(mode) && response.status() !== 429;
  });
  const pageRequests = [];
  page.on('request', request => {
    const url = new URL(request.url());
    if (url.pathname === '/api/dependency-matrix') pageRequests.push(url.search);
  });
  const readStream = async url => {
    const response = await fetch(url);
    const events = (await response.text()).trim().split('\n').map(JSON.parse);
    assert.equal(events[0].stage, 'queued');
    return events.at(-1).matrix;
  };
  const go = async scope => {
    await page.getByLabel('Directory', { exact: true }).fill(scope);
    await page.getByRole('button', { name: 'Go', exact: true }).click();
  };

  await writeFile(join(tools, 'hold-initialize'), '');
  const matrix = matrixResponse();
  const initialEnrichment = matrixResponse('stream');
  await page.goto(host.url + '/dependencies');
  const response = await matrix;
  assert.equal(response.status(), 200);
  const source = await response.json();
  assert.equal(source.semantic_available, true);
  assert.equal(source.lookup_counts, undefined);
  assert.deepEqual(source.external_columns, []);
  await page.getByText('Starting TypeScript language server', { exact: true }).waitFor();
  await page.getByRole('button', { name: 'web → web, 1 reference', exact: true }).click();
  const closeEvidence = page.getByRole('button', { name: 'Close source evidence' });
  await closeEvidence.click();
  await writeFile(join(tools, 'release-initialize'), '');
  const data = await readStream((await initialEnrichment).url());
  assert.equal(data.snapshot, source.snapshot);
  assert.ok(data.lookup_counts.checked > 0);
  assert.deepEqual(data.semantic_errors, {});
  const appToLib = data.cells.find(cell => data.axes[cell.row].label === 'app' && data.axes[cell.column].label === 'lib');
  assert.deepEqual(appToLib.kinds, { java_type: 2, java_call: 1, c_sharp_type: 1, c_sharp_call: 1 });
  assert.ok(appToLib.evidence.every(item => /^[0-9a-f]{64}$/.test(item.semantic_context)));
  assert.equal(data.coverage.java.unsupported, 1);
  assert.equal(data.coverage.java.ambiguous, 1);
  assert.equal(data.coverage.csharp.external, 1);
  assert.equal(data.coverage.java.external, 1);
  const webToLib = data.cells.find(cell => data.axes[cell.row].label === 'web' && data.axes[cell.column].label === 'lib');
  assert.deepEqual(webToLib.kinds, { resolved_import: 1, resolved_call: 1 });
  const webFallback = data.cells.find(cell => data.axes[cell.row].label === 'web' && cell.row === cell.column);
  assert.deepEqual(webFallback.kinds, { ecma_import: 1 });
  assert.equal(data.coverage.typescript.semantic_unmatched, 1);
  const origin = data.external_columns.find(item => item.label === 'widget');
  assert.equal(origin.version, '1.2.3');
  const packageColumn = data.axes.length + data.external_columns.indexOf(origin);
  const packageCell = data.cells.find(cell => cell.column === packageColumn);
  assert.equal(data.axes[packageCell.row].label, 'web');
  assert.deepEqual(packageCell.kinds, { resolved_import: 1, resolved_call: 1 });
  assert.ok(packageCell.evidence.every(item => item.target === 'index.d.ts'));
  assert.equal(packageCell.cycle, false);
  assert.equal(data.order.includes(packageColumn), false);
  const matrixTable = page.getByRole('table', { name: 'References from row to column' });
  await matrixTable.getByRole('columnheader', { name: 'widget 1.2.3, external dependency', exact: true }).waitFor();
  const coverageInspector = page.getByRole('complementary', { name: 'Coverage details' });
  await page.getByRole('button', { name: 'Coverage details', exact: true }).click();
  const coverageNotice = page.getByRole('status').filter({ hasText: 'Incomplete coverage' });
  const warning = await coverageNotice.textContent();
  for (const label of await coverageInspector.locator('option').allTextContents()) {
    assert.ok(warning.includes(label), `Missing reason in the coverage warning: ${label}`);
  }
  await coverageInspector.getByLabel('Reason', { exact: true }).selectOption('semantic_unmatched');
  for (const first of [17, 33, 49]) {
    await coverageInspector.getByRole('button', { name: 'Next', exact: true }).click();
    await coverageInspector.getByRole('status').filter({ hasText: new RegExp(`^${first}–`) }).waitFor();
  }
  const fallback = coverageInspector.getByRole('listitem').filter({ hasText: 'web/entry.ts:1' });
  await fallback.getByText('Syntax match counted in the grid.', { exact: true }).waitFor();
  await coverageInspector.getByRole('button', { name: 'Close coverage details' }).click();
  assert.equal(await closeEvidence.isVisible(), false);
  assert.equal(await matrixTable.getByRole('rowheader', { name: /widget/ }).count(), 0);
  await matrixTable.getByRole('button', { name: 'web → widget 1.2.3, 2 references' }).click();
  await page.locator('#evidence-list').getByText('Target file: index.d.ts', { exact: true }).first().waitFor();
  await page.getByRole('button', { name: 'web/package.ts:1', exact: true }).first().click();
  await page.locator('.reference-line').getByText("from 'widget'", { exact: false }).waitFor();
  await page.getByLabel('Order').selectOption('dependencies');
  assert.equal(await matrixTable.locator('thead th').last().getAttribute('aria-label'), 'widget 1.2.3, external dependency');
  const originalCell = page.getByRole('button', { name: 'app → lib, 5 references' });
  await originalCell.click();
  await page.locator('#evidence-list').getByText('C# call, language-server definition', { exact: true }).waitFor();
  await page.locator('#evidence-list').getByText('Java call, language-server definition', { exact: true }).waitFor();

  await go('lexical');
  await page.getByRole('button', { name: 'entry.rb → target.rb, 1 reference', exact: true }).waitFor();
  const beforeReturning = pageRequests.length;
  await go('.');
  await originalCell.waitFor();
  assert.equal(await originalCell.getAttribute('aria-pressed'), 'true');
  assert.equal(pageRequests.length, beforeReturning, 'returning to a resolved directory should issue no scan');
  await closeEvidence.click();

  await go('lexical');
  await page.getByRole('button', { name: 'entry.rb → target.rb, 1 reference', exact: true }).waitFor();
  await page.reload();
  await page.getByRole('button', { name: 'entry.rb → target.rb, 1 reference', exact: true }).waitFor();
  await go('.');
  await originalCell.waitFor();
  assert.equal(await closeEvidence.isVisible(), false);
  assert.equal(pageRequests.length, beforeReturning, 'reload should retain other resolved directories');

  await writeFile(join(tools, 'enable'), '');
  await writeFile(join(input.root, 'slow', 'Slow.cs'), 'class Slow { SlowService updated; }');
  const refreshToLatest = page.getByRole('button', { name: 'Refresh to latest', exact: true });
  await refreshToLatest.waitFor();
  await go('slow');
  await page.getByText('slow · 1–1 of 1 items', { exact: true }).waitFor();
  const newSource = matrixResponse();
  await refreshToLatest.click();
  const currentSnapshot = (await (await newSource).json()).snapshot;
  assert.notEqual(currentSnapshot, data.snapshot);
  await page.getByText('Waiting for the first definition from C# language server', { exact: true }).waitFor();
  assert.equal(await page.getByRole('button', { name: 'Stop language-server analysis' }).count(), 1);
  const deadline = Date.now() + 5000;
  while (!(await stat(join(tools, 'started')).catch(error => {
    if (error.code !== 'ENOENT') throw error;
  }))) {
    assert.ok(Date.now() < deadline, 'The slow language-server query did not start');
    await pause(20);
  }
  await page.getByRole('button', { name: 'Stop language-server analysis' }).click();
  await page.getByText('Source evidence ready', { exact: true }).waitFor();
  await go('lexical');
  await page.getByRole('button', { name: 'entry.rb → target.rb, 1 reference', exact: true }).waitFor({ timeout: 5000 });
  const endpoint = (snapshot, scope) => host.url + '/api/dependency-matrix?' +
    new URLSearchParams({ snapshot, scope });
  let settled = false;
  const waiting = fetch(endpoint(currentSnapshot, 'app')).finally(() => { settled = true; });
  await pause(1800);
  assert.equal(settled, false, 'A semantic scope should wait for the busy provider');
  await writeFile(join(tools, 'release'), '');
  assert.equal((await waiting).status, 200);
  const beforeUnrelatedEdit = await readStream(endpoint(currentSnapshot, 'app') + '&stream=true');

  await go('slow');
  await page.getByText('Source evidence ready', { exact: true }).waitFor();
  const slowPath = join(input.root, 'slow', 'Slow.cs');
  await writeFile(slowPath, 'class Slow { SlowService refreshed; }');
  await refreshToLatest.waitFor();
  await refreshToLatest.click();
  await page.getByText('1 of 1 selected positions checked (100%)').waitFor();

  await writeFile(slowPath, 'class Slow { SlowService updated; }');
  await refreshToLatest.waitFor();
  const revertedSource = matrixResponse();
  const revertedAnalysis = matrixResponse('stream');
  await refreshToLatest.click();
  const reverted = await (await revertedSource).json();
  assert.equal(reverted.snapshot, currentSnapshot);
  assert.equal(reverted.saved_scan, undefined);
  assert.equal((await revertedAnalysis).status(), 200);
  await page.getByText('1 of 1 selected positions checked (100%)').waitFor();

  await go('.');
  await originalCell.waitFor();
  await writeFile(join(input.root, 'lexical', 'extra.rb'), '');
  const refresh = page.getByRole('button', { name: 'Refresh to latest', exact: true });
  await refresh.waitFor();
  const retained = await fetch(endpoint(currentSnapshot, 'lexical'));
  assert.equal(retained.status, 200);
  assert.deepEqual((await retained.json()).axes.map(axis => axis.label), ['entry.rb', 'target.rb']);
  const stale = await fetch(endpoint(currentSnapshot, 'app') + '&stream=true');
  const staleError = (await stale.text()).trim().split('\n').map(JSON.parse).at(-1);
  assert.equal(staleError.status, 409);
  assert.match(staleError.error, /Refresh the matrix to analyze current source/);
  await go('app');
  await page.getByText('app · 1–2 of 2 items', { exact: true }).waitFor();
  assert.ok(await page.getByRole('button', { name: 'Resolve with language servers', exact: true }).isDisabled());
  const { snapshot: latestSnapshot } = await fetch(host.url + '/api/status').then(response => response.json());
  assert.notEqual(latestSnapshot, currentSnapshot);
  const completed = await readStream(endpoint(latestSnapshot, 'app') + '&stream=true');
  assert.equal(completed.lookup_counts.checked, beforeUnrelatedEdit.lookup_counts.checked);
  assert.equal(completed.lookup_counts.reused, 6);
  assert.deepEqual(completed.semantic_errors, {});
  const freshApp = await readStream(endpoint(latestSnapshot, 'app') + '&stream=true&refresh=true');
  assert.equal(freshApp.lookup_counts.reused, 0);
  assert.deepEqual(completed.cells, freshApp.cells);
  assert.deepEqual(completed.coverage, freshApp.coverage);
  const beforeRefresh = pageRequests.length;
  const replacement = matrixResponse();
  await refresh.click();
  const updated = await replacement;
  assert.equal(updated.status(), 200);
  const restored = await updated.json();
  assert.equal(restored.snapshot, latestSnapshot);
  assert.equal(restored.saved_scan, true);
  assert.deepEqual(restored.cells, completed.cells);
  await page.getByText(/^Saved scan · /).waitFor();
  assert.equal(pageRequests.length, beforeRefresh + 1);

  await go('dense');
  await page.getByText('dense · 1–3 of 3 items', { exact: true }).waitFor();
  await page.getByText('50 of 50 selected positions checked (100%)').waitFor();
  assert.equal(await coverageNotice.getByText(/position cap per file reached/i).count(), 0);
  assert.equal(await coverageNotice.getByText(/lookup (cap|time allowance|deferred|interrupted)/i).count(), 0);
  await page.locator('#matrix-no-matches').waitFor();

  const wide = matrixResponse('stream');
  await go('wide');
  await page.getByText('wide · 1–2 of 2 items', { exact: true }).waitFor();
  const wideCoverage = (await readStream((await wide).url())).coverage.csharp;
  const spanLimit = 'Language-server position size cap reached (1)';
  await coverageNotice.getByText(spanLimit).waitFor();
  await page.getByRole('button', { name: 'Coverage details', exact: true }).click();
  await coverageInspector.getByLabel('Reason', { exact: true }).selectOption({ label: spanLimit });
  await coverageInspector.getByRole('button', { name: 'wide/Caller.cs:1', exact: true }).waitFor();
  await coverageInspector.getByRole('button', { name: 'Close coverage details' }).click();
  assert.equal(wideCoverage.partial, 1);
  assert.equal(wideCoverage.semantic_position_limited, 0);
  assert.equal(wideCoverage.deferred, 0);

  const completedRoot = matrixResponse('stream');
  await go('.');
  assert.equal((await completedRoot).status(), 200);
  await originalCell.waitFor();
  await go('empty');
  await page.getByText('No language-server positions found on this page', { exact: true }).waitFor();
  await host.close();
  host = await startHost(input, 1);
  const reopened = await chrome.newPage();
  reopened.setDefaultTimeout(10000);
  const scans = [];
  reopened.on('request', request => {
    const url = new URL(request.url());
    if (url.pathname === '/api/dependency-matrix' && url.searchParams.has('stream')) scans.push(url);
  });
  await reopened.goto(host.url + '/dependencies?offset=1');
  await reopened.getByText(/^Saved scan · /).waitFor();
  await reopened.getByRole('button', { name: 'app → lib, 5 references', exact: true }).waitFor();
  assert.equal(scans.length, 0, 'restoring a completed page must not run a language server');
  const fresh = reopened.waitForResponse(response => scans.some(url => url.href === response.url()));
  await reopened.getByRole('button', { name: 'Refresh', exact: true }).click();
  assert.equal((await fresh).status(), 200);
  await reopened.getByRole('button', { name: 'app → lib, 5 references', exact: true }).waitFor();
  assert.equal(await reopened.getByText(/^Saved scan · /).count(), 0);
  const liveScans = scans.length;
  await reopened.getByLabel('Directory', { exact: true }).fill('empty');
  await reopened.getByRole('button', { name: 'Go', exact: true }).click();
  await reopened.getByText('Saved scan · No language-server positions found on this page', { exact: true }).waitFor();
  assert.equal(scans.length, liveScans);
  await reopened.close();

  await host.close();
  const config = join(tools, 'limits.toml');
  const projectionLimits = '[limits.dependency-matrix]\nsemantic-positions-per-file = 24\nexternal-columns = 0\n';
  const configuredInput = { ...input, sourceArguments: [...input.sourceArguments, '--config', config] };
  await writeFile(config, projectionLimits + '[limits.dependency-matrix.cache.tab]\npages = 1\n');
  host = await startHost(configuredInput, 1);
  const configured = await chrome.newPage();
  configured.setDefaultTimeout(10000);
  await configured.goto(host.url + '/dependencies?scope=.');
  await configured.getByRole('button', { name: 'app → lib, 5 references', exact: true }).waitFor();
  await configured.getByText('External column cap reached (2)').waitFor();
  await configured.getByText(/^Saved scan · /).waitFor();
  assert.equal(await configured.getByRole('columnheader', { name: 'widget 1.2.3, external dependency', exact: true }).count(), 0);
  await configured.getByLabel('Directory', { exact: true }).fill('dense');
  await configured.getByRole('button', { name: 'Go', exact: true }).click();
  await configured.getByText(/49 of 49 selected positions checked/).waitFor();
  await configured.getByText('Language-server position cap per file reached (1)').waitFor();
  const rootRead = configured.waitForResponse(response => {
    const url = new URL(response.url());
    return url.pathname === '/api/dependency-matrix' && url.searchParams.get('scope') === '.' &&
      url.searchParams.has('source_only');
  });
  await configured.getByLabel('Directory', { exact: true }).fill('.');
  await configured.getByRole('button', { name: 'Go', exact: true }).click();
  assert.equal((await (await rootRead).json()).saved_scan, true);
  await configured.close();

  await host.close();
  await writeFile(config, projectionLimits + '[limits.dependency-matrix.cache.disk]\npages = 1\n');
  host = await startHost(configuredInput, 1);
  const reduced = await chrome.newPage();
  reduced.setDefaultTimeout(10000);
  await reduced.goto(host.url + '/dependencies?scope=dense');
  await reduced.getByText('Saved scan · 49 of 49 selected positions checked (100%)').waitFor();
  const evicted = reduced.waitForResponse(response => {
    const url = new URL(response.url());
    return url.pathname === '/api/dependency-matrix' && url.searchParams.get('scope') === '.' &&
      url.searchParams.has('source_only');
  });
  await reduced.getByLabel('Directory', { exact: true }).fill('.');
  await reduced.getByRole('button', { name: 'Go', exact: true }).click();
  assert.equal((await (await evicted).json()).saved_scan, undefined);
  await reduced.close();

  await host.close();
  await writeFile(config, '[limits.dependency-matrix]\nsemantic-positions-per-file = 0\n');
  host = await startHost(configuredInput, 1);
  const zero = await chrome.newPage();
  zero.setDefaultTimeout(10000);
  await zero.goto(host.url + '/dependencies?scope=app');
  const limitedSummary = 'No positions selected because of the per-file language-server limit';
  await zero.getByText(limitedSummary, { exact: true }).waitFor();
  await zero.getByText('Language-server position cap per file reached (2)').waitFor();
  await zero.getByLabel('Directory', { exact: true }).fill('empty');
  await zero.getByRole('button', { name: 'Go', exact: true }).click();
  await zero.getByText('No language-server positions found on this page', { exact: true }).waitFor();
  await zero.close();

  await host.close();
  await writeFile(config, '[limits.dependency-matrix.cache.answers]\nmib = 0\n');
  host = await startHost(configuredInput, 1);
  const started = await fetch(host.url + '/api/workspace/start', {
    method: 'POST', headers: { 'Content-Type': 'application/json' }, body: '{}',
  });
  assert.ok(started.ok);
  const captureAfter = async previous => {
    const deadline = Date.now() + 10000;
    for (;;) {
      const { snapshot } = await fetch(host.url + '/api/status').then(response => response.json());
      if (snapshot && snapshot !== previous) return snapshot;
      assert.ok(Date.now() < deadline, 'The new capture did not publish');
      await pause(20);
    }
  };
  const beforeTargetEdit = await captureAfter(null);
  await readStream(endpoint(beforeTargetEdit, '.') + '&stream=true&refresh=true');
  await writeFile(join(input.root, 'lib', 'Service.cs'), 'namespace Lib; class Replacement { void Work() {} }');
  const afterTargetEdit = await captureAfter(beforeTargetEdit);
  const incremental = await readStream(endpoint(afterTargetEdit, '.') + '&stream=true&resume=true');
  assert.ok(incremental.lookup_counts.reused >= 3, JSON.stringify(incremental.lookup_counts));
  const revisedCell = incremental.cells.find(cell =>
    incremental.axes[cell.row].label === 'app' && incremental.axes[cell.column].label === 'lib');
  assert.deepEqual(revisedCell.kinds, { java_type: 2, java_call: 1 });
  const freshAfterTargetEdit = await readStream(endpoint(afterTargetEdit, '.') + '&stream=true&refresh=true');
  assert.equal(freshAfterTargetEdit.lookup_counts.reused, 0);
  assert.deepEqual(incremental.cells, freshAfterTargetEdit.cells);
  assert.deepEqual(incremental.coverage, freshAfterTargetEdit.coverage);

  await host.close();
  await input.close();
  input = await workspace({
    sourceArguments: ['--typescript-server', typescript],
    files: {
      'tsconfig.json': '{}',
      'lib/service.ts': 'export function handle() {}',
      'new/service.ts': 'export function handle() {}',
      ...Object.fromEntries(Array.from({ length: 17 }, (_, i) => [
        'app/' + String(i).padStart(2, '0') + '.ts',
        (i === 8 ? 'holdPreview();\n' : '') + 'handle();\n'.repeat(256),
      ])),
    },
  });
  host = await startHost(input, 1);
  const large = await chrome.newPage();
  large.setDefaultTimeout(20000);
  await large.goto(host.url + '/dependencies');
  const partial = large.getByRole('button', { name: 'app → lib, 2048 references' });
  await partial.click();
  await large.getByText(/Lookups pending after preview \(2,305\)/).first().waitFor();
  assert.equal(await large.getByText(/Lookup cap per page reached/).count(), 0);
  await large.getByRole('button', { name: 'Stop language-server analysis' }).click();
  await large.getByText(/Preview · 2,048 of 4,353/).waitFor();
  await writeFile(join(tools, 'release-preview'), '');
  await large.getByRole('button', { name: 'Resolve with language servers' }).click();
  const complete = large.getByRole('button', { name: 'app → lib, 4352 references' });
  await complete.waitFor();
  assert.equal(await complete.getAttribute('aria-pressed'), 'true');
  // Change the provider's answer without changing the capture or launch configuration.
  await rm(join(tools, 'release-preview'));
  await writeFile(join(tools, 'retarget'), '');
  await large.getByRole('button', { name: 'Refresh', exact: true }).click();
  await large.getByRole('button', { name: 'app → new, 2048 references' }).waitFor();
  await large.getByRole('button', { name: 'Stop language-server analysis' }).click();
  await large.getByText(/Preview · 2,048 of 4,353/).waitFor();
  await large.reload();
  await large.getByText(/Preview · 2,048 of 4,353/).waitFor();
  await writeFile(join(tools, 'release-preview'), '');
  const continuation = large.waitForRequest(request => {
    const url = new URL(request.url());
    return url.pathname === '/api/dependency-matrix' && url.searchParams.has('stream');
  });
  await large.getByRole('button', { name: 'Resolve with language servers' }).click();
  const params = new URL((await continuation).url()).searchParams;
  assert.equal(params.get('refresh'), 'true');
  assert.equal(params.has('resume'), false);
  await large.getByRole('button', { name: 'app → new, 4352 references' }).waitFor();
  assert.equal(await complete.count(), 0);
  await large.getByRole('button', { name: 'Scan settings', exact: true }).click();
  // Applying settings to a stopped live preview must continue the forced
  // lookup even after the original request's pending state has been cleared.
  await rm(join(tools, 'release-preview'));
  await large.getByRole('button', { name: 'Refresh', exact: true }).click();
  await large.getByRole('button', { name: 'app → new, 2048 references' }).waitFor();
  await large.getByRole('button', { name: 'Stop language-server analysis' }).click();
  await large.getByText(/Preview · 2,048 of 4,353/).waitFor();
  await large.getByLabel('External columns').fill('63');
  await writeFile(join(tools, 'release-preview'), '');
  const settingsStream = large.waitForRequest(request => {
    const url = new URL(request.url());
    return url.pathname === '/api/dependency-matrix' && url.searchParams.has('stream');
  });
  await large.getByRole('button', { name: 'Apply for this session' }).click();
  const resumed = new URL((await settingsStream).url()).searchParams;
  assert.equal(resumed.get('refresh'), 'true');
  assert.equal(resumed.has('resume'), false);
  await large.getByRole('button', { name: 'app → new, 4352 references' }).waitFor();
  for (const [limit, delta] of [['1', '4,353 → 17'], ['2', '17 → 34']]) {
    await large.getByLabel('Positions per file', { exact: true }).fill(limit);
    await large.getByRole('button', { name: 'Apply for this session' }).click();
    await large.locator('#scan-change').filter({ hasText: /^Project/ })
      .filter({ hasText: 'positions checked ' + delta }).waitFor();
  }
  await large.close();

  console.log('Semantic matrix: mixed evidence, external packages, configured limits, cancellation, saved scans and cross-capture invalidation');
} finally {
  await writeFile(join(tools, 'release-preview'), '');
  await writeFile(join(tools, 'release-initialize'), '');
  await writeFile(join(tools, 'release'), '');
  await chrome?.close();
  await host?.close();
  await input?.close();
  await rm(tools, { recursive: true, force: true });
}
