import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, startHost, workspace } from './support.mjs';

if (!process.argv.includes('--no-build')) buildHost();

const longFilename = 'LongFilenameToCheckCompactSourceLinks.java';
const input = await workspace({ files: {
  'bridge/client.ts': "// Loader for the native plugin\nimport '../native/plugin.c';\n",
  'bridge/bridge.h': 'void connect(void);\n',
  'native/plugin.c': '#include "../bridge/bridge.h"\n#include <stdlib.h>\n',
  ['other/' + longFilename]: 'package demo; class App {}\n',
  ...Object.fromEntries(Array.from({ length: 31 }, (_, index) => [
    'other/row-' + String(index).padStart(2, '0') + '.py', '',
  ])),
  'zeta/dep.js': "import '../bridge/client.ts';\n",
  ...Object.fromEntries(Array.from({ length: 30 }, (_, index) => [
    'samples' + String(index).padStart(2, '0') + '/empty.py', '',
  ])),
} });

let host, chrome;
try {
  host = await startHost(input, 1);
  chrome = await browser({ desktopBus: false });
  const page = await chrome.newPage({ viewport: { width: 1260, height: 850 } });
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  let startRequests = 0;
  await page.route('**/api/workspace/start', route => {
    if (++startRequests === 1) return route.fulfill({ status: 503, body: 'Index start unavailable' });
    return route.continue();
  });
  await page.goto(host.url + '/dependency-matrix');
  await page.getByRole('alert').getByText('Index start unavailable').waitFor();
  await page.getByRole('button', { name: 'Start indexing', exact: true }).click({ timeout: 3000 });
  const header = page.getByRole('navigation', { name: 'View modes' });
  assert.equal(await header.getByRole('link', { name: 'Dependency matrix' }).getAttribute('aria-current'), 'page');
  const grid = page.getByRole('table', { name: 'References from row to column' });
  const towardNative = grid.getByRole('button', { name: 'bridge → native, 1 reference, observed cycle' });
  const towardBridge = grid.getByRole('button', { name: 'native → bridge, 1 reference, observed cycle' });
  await towardNative.waitFor();
  assert.equal(startRequests, 2);
  const fileLinks = grid.getByRole('link', { name: / in Source browser$/ });
  assert.equal(await fileLinks.count(), 0);
  await towardNative.focus();
  await page.keyboard.press('ArrowRight');
  assert.equal(await towardBridge.evaluate(button => button === document.activeElement), true);
  await page.keyboard.press('Enter');
  await page.getByRole('heading', { name: 'native → bridge' }).waitFor();
  await towardNative.click();

  const first = page.locator('#matrix-status');
  const capture = await first.textContent();
  const details = page.locator('#matrix-coverage summary');
  await details.click();
  const coverage = page.getByRole('table', { name: 'Evidence coverage by language' });
  await coverage.getByRole('rowheader', { name: 'Java', exact: true }).waitFor();

  await page.getByRole('button', { name: 'bridge/client.ts:2' }).click();
  await page.locator('.reference-line').getByText('../native/plugin.c', { exact: false }).waitFor();
  const source = page.getByRole('link', { name: 'Open in Source browser' });
  const anchor = new URL(await source.getAttribute('href'), host.url);
  assert.ok(new URLSearchParams(anchor.hash.slice(1)).get('snapshot').startsWith(capture.split(' ').at(-1)));
  const [sourcePage] = await Promise.all([page.waitForEvent('popup'), source.click()]);
  await sourcePage.locator('#file-title').getByText('bridge/client.ts', { exact: true }).waitFor();
  await sourcePage.locator('#source').getByText('../native/plugin.c', { exact: false }).first().waitFor();
  await sourcePage.close();

  await page.getByLabel('Order').selectOption('dependencies');
  assert.equal(await towardNative.getAttribute('aria-pressed'), 'true');
  const pages = page.getByRole('navigation', { name: 'Matrix pages' });
  await pages.getByRole('button', { name: 'Next' }).click();
  await page.getByText('. · 33–34 of 34 items', { exact: true }).waitFor();
  const outside = coverage.getByRole('row', { name: 'JavaScript' });
  assert.equal((await outside.getByRole('cell').allTextContents()).at(-1), '1');
  await pages.getByRole('button', { name: 'Previous' }).click();
  await towardNative.waitFor();

  await grid.getByRole('rowheader').getByRole('button', { name: 'Open directory bridge', exact: true }).click();
  await page.getByText('bridge · 1–2 of 2 items', { exact: true }).waitFor();
  assert.equal(await grid.getByRole('columnheader').getByText('client.ts', { exact: true }).count(), 1);
  assert.equal(await grid.getByRole('rowheader').getByRole('link').count(), 2);
  assert.equal(await grid.getByRole('columnheader').getByRole('link').count(), 0);
  const fileLink = grid.getByRole('link', { name: 'Open bridge.h in Source browser', exact: true });
  const [filePage] = await Promise.all([page.waitForEvent('popup'), fileLink.press('Enter')]);
  await filePage.locator('#file-title').getByText('bridge/bridge.h', { exact: true }).waitFor();
  await filePage.locator('#source').getByText('void connect(void);', { exact: false }).first().waitFor();
  await filePage.close();
  await page.getByRole('button', { name: 'Up', exact: true }).click();
  await towardNative.waitFor();
  await page.getByLabel('Directory', { exact: true }).fill('missing');
  await page.getByRole('button', { name: 'Go', exact: true }).click();
  await page.getByRole('alert').getByText('Directory is absent', { exact: false }).waitFor();
  assert.equal(await towardNative.count(), 1);

  await grid.getByRole('rowheader').getByRole('button', { name: 'Open directory bridge', exact: true }).click();
  await fileLink.waitFor();
  await writeFile(join(input.root, 'native', 'plugin.c'), '#include <stdlib.h>\n');
  const refresh = page.getByRole('button', { name: 'Refresh to latest', exact: true });
  await refresh.waitFor();
  assert.equal(await fileLinks.count(), 0);
  await page.getByRole('button', { name: 'Up', exact: true }).click();
  await towardBridge.click();
  await page.getByRole('button', { name: 'native/plugin.c:1' }).click();
  await page.locator('.reference-line').getByText('../bridge/bridge.h', { exact: false }).waitFor();
  assert.equal(await source.count(), 0);
  await refresh.click();
  const current = grid.getByRole('button', { name: 'bridge → native, 1 reference', exact: true });
  await current.waitFor();
  assert.equal(await towardBridge.count(), 0);

  await page.setViewportSize({ width: 375, height: 760 });
  const rowHeaders = grid.getByRole('rowheader');
  const headerWidth = (await rowHeaders.first().boundingBox()).width;
  await rowHeaders.getByRole('button', { name: 'Open directory other', exact: true }).click();
  const longFileLink = rowHeaders.getByRole('link', { name: 'Open ' + longFilename + ' in Source browser' });
  assert.equal(await longFileLink.evaluate(link => link.closest('th').getBoundingClientRect().width), headerWidth);
  const previousFileLink = rowHeaders.getByRole('link', { name: 'Open row-09.py in Source browser', exact: true });
  await rowHeaders.getByRole('link', { name: 'Open row-10.py in Source browser', exact: true }).focus();
  await previousFileLink.evaluate(link => {
    const scroll = link.closest('.matrix-scroll');
    const header = link.closest('table').querySelector('thead th');
    scroll.scrollTop += link.getBoundingClientRect().top - header.getBoundingClientRect().bottom + 24;
  });
  await page.keyboard.press('Shift+Tab');
  assert.ok(await previousFileLink.evaluate(link => {
    const header = link.closest('table').querySelector('thead th');
    return document.activeElement === link &&
      link.getBoundingClientRect().top >= header.getBoundingClientRect().bottom + 4;
  }), 'Shift+Tab should expose the focused file link and its focus ring below the sticky header');
  await page.getByRole('button', { name: 'Up', exact: true }).click();
  await current.click();
  await page.getByRole('button', { name: 'bridge/client.ts:2' }).click();
  await source.waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await page.locator('#workspace-settings > summary').click();
  await page.getByLabel('Theme', { exact: true }).selectOption('dark');
  assert.equal(await page.locator('html').getAttribute('data-theme'), 'dark');
  await page.keyboard.press('Escape');
  if (process.env.VIZZI_MATRIX_SCREENSHOT) {
    await page.setViewportSize({ width: 1260, height: 850 });
    await page.screenshot({ path: process.env.VIZZI_MATRIX_SCREENSHOT });
  }
  assert.deepEqual(errors, []);
  console.log('Dependency matrix: deferred startup, mixed-language cycle, file and evidence links, paging, directory drill-down, refresh, keyboard and mobile layout');
} finally {
  await chrome?.close();
  await host?.close();
  await input.close();
}
