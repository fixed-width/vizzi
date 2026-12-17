import assert from 'node:assert/strict';
import { readFile, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, startHost, workspace } from './support.mjs';

if (!process.argv.includes('--no-build')) buildHost();
const input = await workspace({ files: {
  'a.ts': "import './b.ts';\n".repeat(16) + ' '.repeat(256 * 1024),
  'b.ts': '',
  'call.rb': "require_relative 'target'\n" + ' '.repeat(268 * 1024),
  'target.rb': '',
  'bad.ts': Buffer.alloc(400000, 255),
} });
const path = join(input.root, 'vizzi.toml');
const button = (page, name) => page.getByRole('button', { name, exact: true });
const errors = [];
let host, chrome;
try {
  host = await startHost({ ...input, sourceArguments: ['--source-spool-mib', '2'] }, 1);
  chrome = await browser({ desktopBus: false });
  const open = async () => {
    const page = await chrome.newPage();
    page.setDefaultTimeout(8000);
    page.on('pageerror', error => errors.push(error.message));
    await page.goto(host.url + '/dependencies');
    await button(page, 'Scan settings').click();
    return page;
  };
  const page = await open();
  await page.route('**/api/dependency-matrix/preview?*', route => route.fulfill({
    status: 409, body: 'Selection interrupted.',
  }), {times:1});
  await button(page, 'Use 269 KiB').click();
  await page.getByText(/Preview unavailable/).waitFor();
  assert.equal(await button(page, 'Apply for this session').isDisabled(), true);
  assert.equal(await button(page, 'Save to vizzi.toml').isDisabled(), true);
  await button(page, 'Retry preview').click();
  const panel = page.getByRole('region', { name: 'Scan settings' });
  await panel.getByText(/2 files would become eligible/).waitFor();
  assert.equal(await panel.getByText('a.ts', { exact: true }).count(), 1);
  assert.equal(await panel.getByText('call.rb', { exact: true }).count(), 1);
  assert.equal(await panel.getByText('bad.ts', { exact: true }).count(), 0);
  await button(page, 'Apply for this session').click();
  const cell = button(page, 'a.ts → b.ts, 16 references');
  await cell.click();
  await page.getByRole('searchbox', { name: 'Filter source evidence' }).fill('a.ts:16');
  await button(page, 'a.ts:16').click();
  await page.locator('.reference-line').getByText("'./b.ts'",{exact:true}).waitFor();
  await page.getByText(/skipped 3 → 1/).first().waitFor();
  await assert.rejects(readFile(path), { code: 'ENOENT' });
  const other = await open();
  await button(other, 'Use 269 KiB').waitFor();
  assert.equal(await button(other, 'a.ts → b.ts, 16 references').count(), 0);
  await other.close();
  await page.reload();
  await cell.waitFor();
  await button(page, 'Scan settings').click();
  await button(page, 'Revert').click();
  await cell.waitFor({state:'hidden'});
  await button(page, 'Use 269 KiB').click();
  await button(page, 'Save to vizzi.toml').click();
  await page.getByText(/Saved scan settings/).waitFor();
  assert.match(await readFile(path, 'utf8'), /max-file-kib\s*=\s*269/);
  await button(page, 'Refresh to latest').click();
  await page.getByText(/1 skipped/).first().waitFor();
  await page.close();
  await host.close();

  const custom = join(input.root, '..', 'custom.toml');
  const original = '# keep this\n[limits.dependency-matrix]\nscan = "page"\nmax-file-kib = 269 # size\n';
  await writeFile(custom, original);
  host = await startHost({ ...input, sourceArguments: ['--config', custom] }, 1);
  const configured = await open();
  await button(configured, 'a.ts → b.ts, 16 references').waitFor();
  const limit = configured.getByLabel('Maximum file size (KiB)');
  await limit.fill('0');
  assert.equal(await button(configured, 'Apply for this session').isDisabled(), true);
  await limit.fill('256');
  await configured.getByText(/2 files would become ineligible/).waitFor();
  // A delayed save must preserve the requested capture and a forced live refresh.
  async function saveDuringRefresh(size, live) {
    const writeFinished = Promise.withResolvers();
    const releaseSave = Promise.withResolvers();
    await configured.route('**/api/dependency-matrix/config', async route => {
      const response = await route.fetch();
      writeFinished.resolve();
      await releaseSave.promise;
      await route.fulfill({ response });
    }, { times: 1 });
    await button(configured, 'Save to custom.toml').click();
    await writeFinished.promise;
    if (!live) await writeFile(join(input.root, 'target.rb'), '# updated\n');
    const refresh = button(configured, live ? 'Refresh' : 'Refresh to latest');
    await refresh.waitFor();
    const refreshStarted = configured.waitForRequest('**/api/dependency-matrix?*');
    // Hold the old request until the browser aborts it.
    await configured.route('**/api/dependency-matrix?*', () => {}, { times: 1 });
    await refresh.click();
    const initial = new URL((await refreshStarted).url()).searchParams;
    const rescan = configured.waitForRequest(request => {
      const url = new URL(request.url());
      return url.pathname === '/api/dependency-matrix' &&
        JSON.parse(url.searchParams.get('limits') ?? '{}')['max-file-kib'] === size;
    });
    releaseSave.resolve();
    const query = new URL((await rescan).url()).searchParams;
    assert.equal(query.get('snapshot'), initial.get('snapshot'));
    assert.equal(query.has('refresh'), live);
    assert.equal(query.has('resume'), !live);
    await configured.getByText(/Saved scan settings/).waitFor();
    assert.equal(await readFile(custom, 'utf8'), original.replace('269', String(size)));
  }
  await saveDuringRefresh(256, false);
  await button(configured, 'a.ts → b.ts, 16 references').waitFor({ state: 'hidden' });
  await limit.fill('268');
  await saveDuringRefresh(268, true);
  await button(configured, 'a.ts → b.ts, 16 references').waitFor();
  await writeFile(custom, original + '# external change\n');
  await limit.fill('512');
  await button(configured, 'Save to custom.toml').click();
  await configured.getByText(/configuration changed/i).waitFor();
  assert.equal(await readFile(custom, 'utf8'), original + '# external change\n');
  // Keep the tab open across a server restart at the same address. Neither
  // a session override nor the old configuration revision should survive.
  const port = Number(new URL(host.url).port);
  const restarted = join(input.root, '..', 'restarted.toml');
  await writeFile(restarted, '[limits.dependency-matrix]\nscan = "page"\nmax-file-kib = 300\n');
  await configured.getByLabel('Scan scope').selectOption('project');
  await button(configured, 'Apply for this session').click();
  await configured.getByText(/Project scan ·/).waitFor();
  await host.close();
  const unexpected = [];
  configured.on('request', request => {
    if (request.url().includes('/api/dependency-matrix/project?')) unexpected.push(request.url());
  });
  host = await startHost({ ...input, sourceArguments: ['--config', restarted] }, 1, port);
  await configured.waitForFunction(() =>
    document.querySelector('[name="max-file-kib"]')?.value === '300' &&
    !document.querySelector('#show-scan-settings').disabled);
  if (!(await limit.isVisible())) await button(configured, 'Scan settings').click();
  assert.equal(await configured.getByLabel('Scan scope').inputValue(), 'page');
  assert.equal(await button(configured, 'Revert').isDisabled(), true);
  await limit.fill('295');
  await button(configured, 'Save to restarted.toml').click();
  await configured.getByText(/Saved scan settings/).waitFor();
  assert.match(await readFile(restarted, 'utf8'), /max-file-kib = 295/);
  assert.equal(await readFile(custom, 'utf8'), original + '# external change\n');
  assert.deepEqual(unexpected, []);
  assert.deepEqual(errors, []);
  console.log('Interactive settings, captured evidence, per-tab isolation, revert, create, edit and conflict checks passed');
} finally {
  await chrome?.close();
  await host?.close();
  await input.close();
}
