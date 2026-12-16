import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, startHost, workspace } from './support.mjs';

if (!process.argv.includes('--no-build')) buildHost();
const input = await workspace({ files: {
  ...Object.fromEntries(Array.from({ length: 65 }, (_, n) => [
    'dir' + String(n).padStart(2, '0') + (n % 2 ? '/client.py' : '/client.ts'), '',
  ])),
  'dir64/late.js': "import './client.ts';\n".repeat(150),
  'dir64/large.js': ' '.repeat(256 * 1024 + 1),
} });
let chrome, host;
try {
  host = await startHost(input, 1);
  chrome = await browser({ desktopBus: false });
  const page = await chrome.newPage();
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  const requests = [];
  const held = Promise.withResolvers();
  await page.route('**/api/dependency-matrix/project?*', async route => {
    requests.push(Number(new URL(route.request().url()).searchParams.get('offset')));
    if (requests.length === 1) await held.promise;
    if (requests.length === 2) return route.fulfill({ status: 500, body: 'Test interruption' });
    return route.continue();
  });
  await page.goto(host.url + '/browse');
  assert.deepEqual(requests, []);
  await page.goto(host.url + '/dependencies?offset=64');
  const late = page.getByRole('button', { name: 'dir64 → dir64, 150 references' });
  await late.click();
  const pause = page.getByRole('button', { name: 'Pause project scan' });
  await pause.click();
  await page.getByText(/Project scan paused/).waitFor();
  held.resolve();
  assert.deepEqual(requests, [0]);
  await page.getByRole('button', { name: 'Resume project scan' }).click();
  await page.getByRole('button', { name: 'Retry project scan' }).click();
  await page.getByText(/3 of 3 root pages processed.*66 scanned.*1 skipped/).waitFor();
  assert.deepEqual(requests, [0, 0, 0, 32]);
  await page.getByText('Scan settings', { exact: true }).click();
  await buttonForSize().waitFor();
  function buttonForSize() { return page.getByRole('button', { name: 'Use 257 KiB' }); }
  assert.equal(await late.getAttribute('aria-pressed'), 'true');
  await page.getByRole('button', { name: 'Previous', exact: true }).click();
  await page.getByText('. · 33–64 of 65 items', { exact: true }).waitFor();
  assert.equal(requests.length, 4);
  await writeFile(join(input.root, 'dir64', 'large.js'), '');
  await page.getByRole('button', { name: 'Refresh to latest' }).click();
  await page.getByText(/3 of 3 root pages processed.*67 scanned/).waitFor();
  assert.deepEqual(requests.slice(4), [0, 64]);
  assert.equal(await buttonForSize().isVisible(), false);
  await page.close();

  const scoped = await chrome.newPage();
  scoped.setDefaultTimeout(5000);
  const order = [];
  const firstRequest = Promise.withResolvers();
  const unblock = Promise.withResolvers();
  await scoped.route('**/api/dependency-matrix/project?*', async route => {
    firstRequest.resolve();
    await unblock.promise;
    return route.continue();
  }, { times: 1 });
  scoped.on('request', request => {
    const url = new URL(request.url());
    if (url.pathname === '/api/dependency-matrix') order.push(url.searchParams.get('scope'));
    if (url.pathname.endsWith('/dependency-matrix/project')) order.push(Number(url.searchParams.get('offset')));
  });
  await scoped.goto(host.url + '/dependencies?scope=dir01');
  await firstRequest.promise;
  await scoped.getByRole('button', {name: 'Up', exact:true}).click();
  await scoped.getByText('. · 1–32 of 65 items', { exact:true }).waitFor();
  unblock.resolve();
  await scoped.getByText(/3 of 3 root pages processed.*67 scanned/).waitFor();
  assert.deepEqual(order, ['dir01', 0, '.', 32, 64]);
  await scoped.close();

  const paused = await chrome.newPage();
  paused.setDefaultTimeout(5000);
  const background = [];
  await paused.route('**/api/dependency-matrix/project?*', route => {
    background.push(route.request().url());
  });
  await paused.goto(host.url + '/dependencies?scope=dir01');
  await paused.getByRole('button', { name: 'Pause project scan' }).click();
  const pending = Promise.withResolvers();
  await paused.route('**/api/dependency-matrix?*', async route => {
    if (new URL(route.request().url()).searchParams.has('stream')) {
      await pending.promise;
    }
    return route.continue();
  });
  await paused.getByLabel('Directory', { exact: true }).fill('dir64');
  await paused.getByRole('button', { name: 'Go', exact: true }).click();
  await paused.getByRole('button', { name: 'Stop source scan' }).click();
  await paused.getByRole('button', { name: 'Scan more source' }).waitFor();
  pending.resolve();
  await paused.getByRole('button', { name: 'Scan more source' }).click();
  await paused.getByRole('button', { name: 'late.js → client.ts, 150 references' }).waitFor();
  await paused.getByRole('button', { name: 'Resume project scan' }).waitFor();
  assert.equal(background.length, 1);
  await paused.close();

  const gaps = await chrome.newPage();
  gaps.setDefaultTimeout(5000);
  await gaps.route('**/api/dependency-matrix?*', async route => {
    const response = await route.fetch();
    const data = await response.json();
    data.details_limited = true;
    data.coverage_groups = [
      {reason: 'file_size', label: 'File size cap reached', count: 4, indexed: 0},
      {reason: 'unmatched', label: 'Unmatched references', count: 12, indexed: 1},
    ];
    await route.fulfill({ response, json: data });
  });
  await gaps.route('**/api/dependency-matrix/coverage?*', route => route.fulfill({
    json: {total: 1, offset: 0, items: [{ source: 'client.py' }], next: null, previous: null},
  }));
  await gaps.goto(host.url + '/dependencies?scope=dir01');
  await gaps.getByRole('button', { name: 'Coverage details' }).click();
  await gaps.getByText(/detail limit was reached before any locations/).waitFor();
  await gaps.getByLabel('Reason', { exact: true }).selectOption({ label: 'Unmatched references (12)' });
  await gaps.getByText(/1 of 12 affected locations retained/).waitFor();
  await gaps.close();

  await host.close();
  const config = join(input.root, '..', 'page.toml');
  await writeFile(config, '[limits.dependency-matrix]\nscan = "page"\n');
  host = await startHost({ ...input, sourceArguments: ['--config', config] }, 1);
  const limited = await chrome.newPage();
  limited.setDefaultTimeout(5000);
  limited.on('request', request => {
    if (request.url().includes('/dependency-matrix/project?')) errors.push('unexpected project request');
  });
  await limited.goto(host.url + '/dependencies?offset=64');
  await limited.getByRole('button', { name: 'dir64 → dir64, 128 references' }).waitFor();
  await limited.getByText('Syntax reference cap per file reached (1)').waitFor();
  assert.equal(await limited.locator('#project-scan').isVisible(), false);
  assert.deepEqual(errors, []);
  console.log('Project scans prioritize the open page, pause, retry, refresh, and respect page-only settings');
} finally {
  await chrome?.close();
  await host?.close();
  await input.close();
}
