import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, paint, startHost, workspace } from './support.mjs';

if (!process.argv.includes('--no-build')) buildHost();

const longFilename = 'LongFilenameToCheckCompactSourceLinks.java';
const pluginInclude = '#include "../bridge/bridge.h"\t\t\t\t// Provides the bridge API for the native plugin and reports errors to the caller.';
const previewContext = ('// ' + 'Provides context for the loader and its native dependency. '.repeat(15) + '\n').repeat(3);
const pluginSource = pluginInclude + '\n#include <stdlib.h>\n' + previewContext;
const input = await workspace({ files: {
  'bridge/client.ts': "// Loader for the native plugin\nimport '../native/plugin.c';\n",
  'bridge/bridge.h': 'void connect(void);\n',
  'native/plugin.c': pluginSource,
  ['other/' + longFilename]: 'package demo; class App {}\n',
  ...Object.fromEntries(Array.from({ length: 31 }, (_, index) => [
    'other/row-' + String(index).padStart(2, '0') + '.py', '',
  ])),
  'zeta/dep.js': "import '../bridge/client.ts';\n",
  'samples00/edge.ts': "import '../samples20/empty.py';\n",
  'samples00/repeated.ts': "import './empty.py';\n".repeat(11) +
    "import './LastEvidenceTarget.py';\n" + "import './empty.py';\n".repeat(117),
  'samples00/LastEvidenceTarget.py': '',
  'samples00/gaps.ts': "import './missing.ts';\n".repeat(18),
  'samples00/oversized.ts': ' '.repeat(256 * 1024 + 1),
  'samples29/README.md': '# Browseable documentation\n',
  'samples29/Cargo.toml': '[package]\nname = "fixture"\nversion = "0.1.0"\n',
  ...Object.fromEntries(Array.from({ length: 30 }, (_, index) => [
    'samples' + String(index).padStart(2, '0') + '/empty.py', '',
  ])),
} });

let host, chrome;
try {
  const pageConfig = join(input.root, '..', 'page.toml');
  await writeFile(pageConfig, '[limits.dependency-matrix]\nscan = "page"\n');
  host = await startHost({ ...input, sourceArguments: ['--config', pageConfig] }, 1);
  chrome = await browser({ desktopBus: false });
  const page = await chrome.newPage({ viewport: { width: 1260, height: 850 } });
  page.setDefaultTimeout(10000);
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  let matrixRequests = 0, coverageRequests = 0;
  page.on('request', request => {
    if (new URL(request.url()).pathname === '/api/dependency-matrix') matrixRequests++;
    if (new URL(request.url()).pathname === '/api/dependency-matrix/coverage') coverageRequests++;
  });
  let startRequests = 0;
  await page.route('**/api/workspace/start', route => {
    if (++startRequests === 1) return route.fulfill({ status: 503, body: 'Index start unavailable' });
    return route.continue();
  });
  await page.goto(host.url + '/dependencies');
  await page.getByRole('alert').getByText('Index start unavailable').waitFor();
  await page.getByRole('button', { name: 'Start indexing', exact: true }).click({ timeout: 3000 });
  const header = page.getByRole('navigation', { name: 'View modes' });
  assert.equal(await header.getByRole('link', { name: 'Dependencies' }).getAttribute('aria-current'), 'page');
  const grid = page.getByRole('table', { name: 'References from row to column' });
  const towardNative = grid.getByRole('button', { name: 'bridge → native, 1 reference, observed cycle' });
  const towardBridge = grid.getByRole('button', { name: 'native → bridge, 1 reference, observed cycle' });
  await towardNative.waitFor();
  const scroll = page.getByRole('region', { name: 'Scrollable dependency matrix' });
  const evidence = page.locator('.matrix-evidence');
  const closeEvidence = page.getByRole('button', { name: 'Close source evidence' });
  assert.equal(await evidence.isVisible(), false, 'the matrix should start with the evidence panel hidden');
  const fullWidth = (await scroll.boundingBox()).width;
  assert.equal(startRequests, 2);
  const coverageStatus = page.locator('#matrix-coverage-status');
  const coverageNotice = coverageStatus.getByText('Incomplete coverage', { exact: true });
  await coverageNotice.waitFor();
  assert.equal(await page.locator('#matrix-coverage').getAttribute('open'), null);
  const coverageButton = page.getByRole('button', { name: 'Coverage details', exact: true });
  const coverageInspector = page.getByRole('complementary', { name: 'Coverage details' });
  const closeCoverage = page.getByRole('button', { name: 'Close coverage details' });
  assert.equal(coverageRequests, 0);
  assert.equal(await coverageInspector.isVisible(), false);
  await coverageButton.click();
  const reason = coverageInspector.getByLabel('Reason', { exact: true });
  const warning = await coverageStatus.textContent();
  for (const label of await reason.locator('option').allTextContents()) {
    assert.ok(warning.includes(label), `Missing reason in the coverage warning: ${label}`);
  }
  await coverageStatus.getByText('Syntax reference cap per file reached (1)').waitFor();
  await reason.selectOption({ label: 'File size cap reached (1)' });
  await coverageInspector.getByRole('button', { name: 'samples00/oversized.ts', exact: true }).waitFor();
  await reason.selectOption('unmatched');
  await coverageInspector.getByRole('button', { name: 'samples00/gaps.ts:1', exact: true }).waitFor();
  await coverageInspector.getByRole('button', { name: 'Next', exact: true }).click();
  const affected = coverageInspector.getByRole('button', { name: 'samples00/gaps.ts:18', exact: true });
  await affected.click();
  await coverageInspector.locator('.reference-line').getByText("'./missing.ts'", { exact: true }).waitFor();
  await closeCoverage.click();
  assert.equal(await coverageInspector.isVisible(), false);
  assert.ok(await coverageButton.evaluate(button => button === document.activeElement));
  assert.equal((await scroll.boundingBox()).width, fullWidth);
  const fileLinks = grid.getByRole('link', { name: / in Browse$/ });
  assert.equal(await fileLinks.count(), 0);
  const edgeCount = grid.getByRole('button', { name: 'samples00 → samples20, 1 reference', exact: true });
  const focusedCountInView = () => edgeCount.evaluate(button => {
    const region = button.closest('.matrix-scroll');
    return document.activeElement === button &&
      button.getBoundingClientRect().right <= region.getBoundingClientRect().left + region.clientWidth;
  });
  const resultStatus = page.getByRole('status').and(page.locator('#matrix-result-status'));
  const liveRegionBeforeSelection = await resultStatus.count();
  await edgeCount.focus();
  assert.ok(await focusedCountInView(), 'the edge count should start in view');
  await page.keyboard.press('Enter');
  assert.ok(await focusedCountInView(), 'the focused count should stay in view when evidence opens');
  assert.equal(liveRegionBeforeSelection, 1, 'the result live region should be mounted before evidence opens');
  assert.match(await resultStatus.textContent(), /samples00 → samples20.*Showing 1 of 1 reference/);
  await closeEvidence.click();
  assert.equal(await resultStatus.textContent(), '');
  const filter = page.getByRole('searchbox', { name: 'Filter source evidence' });
  const regex = evidence.getByRole('checkbox', { name: 'Regex' });
  const evidenceRows = page.getByRole('list', { name: 'Source evidence results' });
  const repeated = grid.getByRole('button', { name: 'samples00 → samples00, 128 references', exact: true });
  const laterSample = evidenceRows.getByRole('button', { name: 'samples00/repeated.ts:12', exact: true });
  await repeated.click();
  assert.equal(await closeEvidence.textContent(), '', 'the close button should be icon-only');
  assert.equal(await closeEvidence.evaluate(button => getComputedStyle(button, '::before').content), '"×"');
  assert.equal(await laterSample.count(), 0, 'the last sample should be on a later page');
  await filter.pressSequentially('LEvTa');
  await laterSample.waitFor();
  assert.equal(await evidenceRows.getByRole('listitem').count(), 1, 'CamelHumps should match a target on a later page');
  await regex.check();
  await filter.fill('^samples00/repeated\\.ts:128$');
  const lastResult = evidenceRows.getByRole('button', { name: 'samples00/repeated.ts:128', exact: true });
  await lastResult.waitFor();
  await filter.fill('');
  await laterSample.waitFor({ state: 'detached' });
  await regex.check();
  const firstSample = evidenceRows.getByRole('button', { name: 'samples00/repeated.ts:1', exact: true });
  await firstSample.click();
  await page.getByLabel('Captured source excerpt').waitFor();
  await evidenceRows.hover();
  await page.mouse.wheel(0, 1000);
  await laterSample.waitFor();
  const pastSamples = evidenceRows.getByRole('button', { name: 'samples00/repeated.ts:17', exact: true });
  await evidenceRows.hover();
  await page.mouse.wheel(0, 1000);
  await pastSamples.waitFor();
  for (let line = 25; line <= 128; line += 8) {
    await evidenceRows.evaluate(list => { list.scrollTop = list.scrollHeight; });
    await evidenceRows.getByRole('button', { name: 'samples00/repeated.ts:' + line, exact: true }).waitFor();
  }
  assert.equal(await firstSample.getAttribute('aria-expanded'), 'true', 'scrolling should keep an open preview');
  await lastResult.click();
  const lastPreview = evidenceRows.locator('.reference-line .evidence-line-number').getByText('128', { exact: true });
  await lastPreview.waitFor();
  await page.reload();
  await lastPreview.waitFor();
  assert.equal(await lastResult.getAttribute('aria-expanded'), 'true');
  const heldQuery = '^samples00/repeated\\.ts:12$';
  const filterRoute = url => url.pathname === '/api/dependency-matrix/evidence' && url.searchParams.get('filter') === heldQuery;
  const heldFilter = Promise.withResolvers();
  await page.route(filterRoute, async route => {
    await heldFilter.promise;
    await route.continue();
  }, { times: 1 });
  const filterStarted = page.waitForRequest(request => filterRoute(new URL(request.url())));
  await filter.fill(heldQuery);
  await filterStarted;
  try {
    await laterSample.focus();
  } finally {
    heldFilter.resolve();
  }
  await evidence.getByText('1 matching result', { exact: true }).waitFor();
  assert.equal(await evidenceRows.getByRole('listitem').count(), 1);
  assert.ok(await laterSample.evaluate(button => button === document.activeElement),
    'a focused matching sample should stay focused after the filter response');
  await filter.fill('[');
  await evidence.getByText(/invalid regular expression/i).waitFor();
  assert.equal(await filter.getAttribute('aria-invalid'), 'true');
  await filter.fill('unmatched');
  await evidence.getByText('No matching results', { exact: true }).waitFor();
  assert.equal(await filter.getAttribute('aria-invalid'), null);
  await closeEvidence.click();

  await towardNative.focus();
  await page.keyboard.press('ArrowRight');
  assert.equal(await towardBridge.evaluate(button => button === document.activeElement), true);
  await page.keyboard.press('Enter');
  await page.getByRole('heading', { name: 'native → bridge' }).waitFor();
  assert.ok((await scroll.boundingBox()).width < fullWidth, 'opening evidence should make room for the panel');
  await closeEvidence.press('Enter');
  assert.equal(await evidence.isVisible(), false, 'closing evidence should hide the panel');
  assert.equal((await scroll.boundingBox()).width, fullWidth, 'closing evidence should restore the matrix width');
  assert.equal(await towardBridge.getAttribute('aria-pressed'), 'false');
  assert.ok(await towardBridge.evaluate(button => button === document.activeElement), 'closing evidence should return focus to the cell');
  await page.keyboard.press('Enter');
  assert.equal(await filter.inputValue(), '', 'a different cell should start unfiltered');
  await filter.fill('bridge.h');
  await evidence.getByText('1 matching result', { exact: true }).waitFor();
  await page.getByRole('button', { name: 'native/plugin.c:1' }).click();
  const excerpt = page.getByLabel('Captured source excerpt');
  const reference = excerpt.locator('.reference-line');
  const literal = reference.locator('.syntax-string');
  await literal.waitFor();
  assert.equal(await literal.textContent(), '"../bridge/bridge.h"');
  assert.ok(await literal.evaluate(token =>
    getComputedStyle(token).color !== getComputedStyle(token.closest('.reference-line')).color));
  const lineNumber = reference.locator('.evidence-line-number');
  assert.equal(await lineNumber.textContent(), '1');
  const parts = reference.locator('.source-chunk');
  const continuation = reference.locator('.reflow-marker').first();
  await continuation.waitFor({ state: 'attached' });
  const desktopParts = await parts.allTextContents();
  assert.equal(desktopParts.join(''), pluginInclude);
  const desktopSize = await excerpt.evaluate(code => ({ width: code.clientWidth, scroll: code.scrollWidth }));
  assert.ok(desktopSize.scroll <= desktopSize.width, JSON.stringify({ desktopSize, desktopParts }));
  await page.setViewportSize({ width: 940, height: 850 });
  await paint(page);
  const narrowParts = await parts.allTextContents();
  assert.notDeepEqual(narrowParts, desktopParts);
  assert.equal(narrowParts.join(''), pluginInclude);
  await page.setViewportSize({ width: 1260, height: 850 });
  const copyExcerpt = () => excerpt.evaluate(code => {
    const selection = document.getSelection();
    selection.selectAllChildren(code);
    const event = new ClipboardEvent('copy', { bubbles: true, cancelable: true, clipboardData: new DataTransfer() });
    code.dispatchEvent(event);
    selection.removeAllRanges();
    return event.clipboardData.getData('text/plain');
  });
  assert.equal(await copyExcerpt(), pluginSource);
  const settings = page.locator('#workspace-settings > summary');
  const codeLayout = page.getByLabel('Code layout', { exact: true });
  await settings.click();
  await codeLayout.selectOption('original');
  await continuation.waitFor({ state: 'detached' });
  assert.deepEqual(await parts.allTextContents(), [pluginInclude]);
  assert.ok(await excerpt.evaluate(code => code.scrollWidth > code.clientWidth));
  assert.equal(await copyExcerpt(), pluginSource);
  await codeLayout.selectOption('smart');
  await continuation.waitFor({ state: 'attached' });
  const theme = page.getByLabel('Theme', { exact: true });
  for (const mode of ['light', 'dark']) {
    await theme.selectOption(mode);
    const [gutterColor, selectedColor] = await lineNumber.evaluate(number => {
      const swatch = document.createElement('span');
      swatch.style.color = 'var(--selected-text)';
      number.append(swatch);
      const colors = [getComputedStyle(number).color, getComputedStyle(swatch).color];
      swatch.remove();
      return colors;
    });
    assert.equal(gutterColor, selectedColor, 'the highlighted line number should use the selected text color in ' + mode);
  }
  await theme.selectOption('light');
  await page.keyboard.press('Escape');
  const evidencePosition = await evidenceRows.evaluate(list => {
    list.scrollTop = 120;
    return list.scrollTop;
  });
  assert.equal(evidencePosition, 120, 'the initial preview should allow scrolling');
  await page.reload();
  await literal.waitFor();
  assert.equal(await evidenceRows.evaluate(list => list.scrollTop), evidencePosition,
    'returning to the matrix should restore scrolling after rendering the preview');

  await towardNative.click();
  const capture = await page.locator('#matrix-status').textContent();
  await coverageButton.click();
  await page.locator('#matrix-coverage summary').click();
  const coverage = page.getByRole('table', { name: 'Evidence coverage by language' });
  await coverage.getByRole('rowheader', { name: 'Java', exact: true }).waitFor();
  await closeCoverage.click();
  assert.equal(await towardNative.getAttribute('aria-pressed'), 'true');
  await regex.check();
  await filter.fill('^bridge/client\\.ts:2$');
  await evidence.getByText('1 matching result', { exact: true }).waitFor();
  await page.getByRole('button', { name: 'bridge/client.ts:2' }).click();
  await literal.getByText("'../native/plugin.c'", { exact: true }).waitFor();
  await coverageButton.click();
  await closeCoverage.click();
  assert.equal(await filter.inputValue(), '^bridge/client\\.ts:2$');
  await literal.getByText("'../native/plugin.c'", { exact: true }).waitFor();
  const source = page.getByRole('link', { name: 'Open in Browse' });
  const anchor = new URL(await source.getAttribute('href'), host.url);
  assert.ok(new URLSearchParams(anchor.hash.slice(1)).get('snapshot').startsWith(capture.split(' ').at(-1)));
  const [sourcePage] = await Promise.all([page.waitForEvent('popup'), source.click()]);
  await sourcePage.locator('#file-title').getByText('bridge/client.ts', { exact: true }).waitFor();
  await sourcePage.locator('#source').getByText('../native/plugin.c', { exact: false }).first().waitFor();
  await sourcePage.close();

  await page.getByLabel('Order').selectOption('dependencies');
  assert.equal(await towardNative.getAttribute('aria-pressed'), 'true');
  const position = await scroll.evaluate(region => {
    region.scrollTo(280, 90);
    return [region.scrollLeft, region.scrollTop];
  });
  assert.ok(position.every(value => value > 0));
  const leaveMatrix = async () => {
    await header.getByRole('link', { name: 'Browse' }).click();
    assert.equal(await header.getByRole('link', { name: 'Browse' }).getAttribute('aria-current'), 'page');
  };
  const returnToMatrix = () => header.getByRole('link', { name: 'Dependencies' }).click();
  await leaveMatrix();
  await returnToMatrix();
  await towardNative.waitFor();
  assert.equal(matrixRequests, 1, 'returning to the matrix should reuse the displayed projection');
  await coverageNotice.waitFor();
  assert.equal(await page.getByLabel('Order').inputValue(), 'dependencies');
  assert.equal(await towardNative.getAttribute('aria-pressed'), 'true');
  assert.equal(await filter.inputValue(), '^bridge/client\\.ts:2$');
  assert.ok(await regex.isChecked());
  await literal.getByText("'../native/plugin.c'", { exact: true }).waitFor();
  assert.equal(await page.locator('#matrix-coverage').getAttribute('open'), '');
  assert.deepEqual(await scroll.evaluate(region => [region.scrollLeft, region.scrollTop]), position);

  const pages = page.getByRole('navigation', { name: 'Matrix pages' });
  const nextPage = Promise.withResolvers();
  await page.route('**/api/dependency-matrix?*', async route => {
    await nextPage.promise;
    await route.continue();
  }, { times: 1 });
  await pages.getByRole('button', { name: 'Next' }).click();
  try {
    assert.equal(await scroll.getAttribute('aria-busy'), 'true');
    await closeEvidence.click();
  } finally {
    nextPage.resolve();
  }
  const secondPage = page.getByText('. · 33–34 of 34 items', { exact: true });
  await secondPage.waitFor();
  await leaveMatrix();
  await returnToMatrix();
  await secondPage.waitFor();
  assert.equal(matrixRequests, 2);
  await coverageButton.click();
  const outside = coverage.getByRole('row', { name: 'JavaScript' });
  assert.equal((await outside.getByRole('cell').allTextContents()).at(-1), '1');
  await page.getByText('1 match outside this view', { exact: true }).waitFor();
  await coverageNotice.waitFor({ state: 'hidden' });
  const browseOnly = await coverage.getByRole('columnheader', { name: 'Browse only', exact: true })
    .evaluate(header => header.cellIndex - 1);
  for (const name of [/^cargo$/i, /^unassigned$/i]) {
    const row = coverage.getByRole('row').filter({ has: page.getByRole('rowheader', { name }) });
    assert.equal(await row.getByRole('cell').nth(browseOnly).textContent(), '1');
  }
  await closeCoverage.click();
  await pages.getByRole('button', { name: 'Previous' }).click();
  await towardNative.waitFor();
  assert.equal(await towardNative.getAttribute('aria-pressed'), 'false', 'dismissal during a load should be retained');
  assert.equal(await evidence.isVisible(), false);

  await coverageButton.click();
  const nextDirectory = Promise.withResolvers();
  await page.route(url => url.pathname === '/api/dependency-matrix' && url.searchParams.get('scope') === 'samples02', async route => {
    await nextDirectory.promise;
    await route.continue();
  }, { times: 1 });
  await grid.getByRole('rowheader').getByRole('button', { name: 'Open directory samples02', exact: true }).click();
  try {
    assert.equal(await scroll.getAttribute('aria-busy'), 'true');
    await closeCoverage.click();
  } finally {
    nextDirectory.resolve();
  }
  await page.getByText('samples02 · 1–1 of 1 items', { exact: true }).waitFor();
  await page.getByRole('button', { name: 'Up', exact: true }).click();
  await towardNative.waitFor();
  assert.equal(await coverageInspector.isVisible(), false, 'coverage dismissal during a load should be retained');

  await grid.getByRole('rowheader').getByRole('button', { name: 'Open directory bridge', exact: true }).click();
  await page.getByText('bridge · 1–2 of 2 items', { exact: true }).waitFor();
  const noMatches = page.locator('#matrix-no-matches');
  await noMatches.waitFor();
  assert.equal(await resultStatus.textContent(), await noMatches.textContent());
  assert.equal(await evidence.isVisible(), false);
  assert.equal(await grid.getByRole('columnheader').getByText('client.ts', { exact: true }).count(), 1);
  assert.equal(await grid.getByRole('rowheader').getByRole('link').count(), 2);
  assert.equal(await grid.getByRole('columnheader').getByRole('link').count(), 0);
  const fileLink = grid.getByRole('link', { name: 'Open bridge.h in Browse', exact: true });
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
  const beforeUpdate = matrixRequests;
  await leaveMatrix();
  await writeFile(join(input.root, 'native', 'plugin.c'), '#include <stdlib.h>\n');
  await returnToMatrix();
  const refresh = page.getByRole('button', { name: 'Refresh to latest', exact: true });
  await refresh.waitFor();
  assert.equal(matrixRequests, beforeUpdate);
  assert.equal(await page.getByLabel('Directory', { exact: true }).inputValue(), 'bridge');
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
  const longFileLink = rowHeaders.getByRole('link', { name: 'Open ' + longFilename + ' in Browse' });
  assert.equal(await longFileLink.evaluate(link => link.closest('th').getBoundingClientRect().width), headerWidth);
  await coverageNotice.waitFor();
  await coverageStatus.getByText('Files outside matrix analysis support (1).', { exact: true }).waitFor();
  await coverageButton.click();
  await coverageInspector.getByRole('button', { name: 'other/' + longFilename, exact: true }).waitFor();
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await closeCoverage.click();
  const previousFileLink = rowHeaders.getByRole('link', { name: 'Open row-09.py in Browse', exact: true });
  await rowHeaders.getByRole('link', { name: 'Open row-10.py in Browse', exact: true }).focus();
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
  const lightColor = await literal.evaluate(token => getComputedStyle(token).color);
  await settings.click();
  await theme.selectOption('dark');
  assert.equal(await page.locator('html').getAttribute('data-theme'), 'dark');
  assert.notEqual(await literal.evaluate(token => getComputedStyle(token).color), lightColor);
  await page.keyboard.press('Escape');
  if (process.env.VIZZI_MATRIX_SCREENSHOT) {
    await page.setViewportSize({ width: 1260, height: 850 });
    await page.screenshot({ path: process.env.VIZZI_MATRIX_SCREENSHOT });
    await page.setViewportSize({ width: 375, height: 760 });
  }
  await closeEvidence.click();
  assert.equal(await evidence.isVisible(), false);
  const beforeDirectLink = matrixRequests;
  await page.goto(host.url + '/dependencies?scope=bridge');
  await fileLink.waitFor();
  assert.equal(matrixRequests, beforeDirectLink + 1);

  await page.route('**/api/dependency-matrix?*', async route => {
    const response = await route.fetch();
    await route.fulfill({ response, json: { ...await response.json(), padding: 'x'.repeat(2304 * 1024) } });
  }, { times: 1 });
  await page.getByRole('button', { name: 'Refresh', exact: true }).click();
  await page.locator('#matrix-scroll[aria-busy="false"]').waitFor();
  const afterLargeProjection = matrixRequests;
  await page.getByLabel('Order').selectOption('dependencies');
  await coverageButton.click();
  await page.locator('#matrix-coverage summary').click();
  await leaveMatrix();
  await page.locator('#snapshot').getByText(/^[0-9a-f]{8}$/).waitFor();
  const find = page.getByRole('searchbox', { name: 'Search', exact: true });
  const plugin = page.locator('#file-title').getByText('native/plugin.c', { exact: true });
  await find.fill('plugin.c');
  await page.getByRole('list', { name: 'Source matches' }).getByRole('button', { name: /plugin\.c/ }).first().click();
  await plugin.waitFor();
  await returnToMatrix();
  await fileLink.waitFor();
  assert.equal(matrixRequests, afterLargeProjection + 1, 'an oversized projection should be rebuilt on return');
  assert.equal(await page.getByLabel('Order').inputValue(), 'dependencies');
  assert.equal(await page.locator('#matrix-coverage').getAttribute('open'), '');
  await leaveMatrix();
  await plugin.waitFor();
  assert.equal(await find.inputValue(), 'plugin.c');
  assert.deepEqual(errors, []);

  const historyPage = await chrome.newPage();
  historyPage.setDefaultTimeout(5000);
  await historyPage.goto(host.url + '/dependencies');
  const historyNav = historyPage.getByRole('navigation', { name: 'View modes' });
  const historyRange = historyPage.locator('#matrix-range');
  await historyRange.getByText('. · 1–32 of 34 items', { exact: true }).waitFor();
  await historyNav.getByRole('link', { name: 'Browse' }).click();
  await historyNav.getByRole('link', { name: 'Dependencies' }).click();
  await historyPage.getByRole('rowheader').getByRole('button', { name: 'Open directory bridge' }).click();
  await historyRange.getByText('bridge · 1–2 of 2 items', { exact: true }).waitFor();
  await historyPage.goBack();
  await historyPage.goBack();
  await historyPage.getByRole('table', { name: 'References from row to column' }).waitFor();
  assert.equal(await historyRange.textContent(), '. · 1–32 of 34 items', 'Back should revisit the original root entry');
  await historyPage.close();
  await checkLargeEvidence(chrome);
  await checkSourceExpansion(chrome);
  console.log('Dependency matrix: startup, mixed-language cycle, source links, syntax colors, reflow, copying, paging, drill-down, view restoration, Back navigation, storage fallback, refresh, keyboard and mobile layout');
} finally {
  await chrome?.close();
  await host?.close();
  await input.close();
}

async function checkLargeEvidence(chrome) {
  const longPath = '[dependencies]\nshared = { path = """\\\n' +
    '\t'.repeat(112 * 1024) + '../../shared""" }\n';
  const input = await workspace({ files: {
    'shared/Cargo.toml': '[package]\nname = "shared"\nversion = "0.1.0"\n',
    ...Object.fromEntries(Array.from({ length: 12 }, (_, index) => [
      `clients/manifest-${String(index).padStart(2, '0')}/Cargo.toml`, longPath,
    ])),
  } });
  let host, page;
  try {
    host = await startHost(input, 1);
    page = await chrome.newPage();
    page.setDefaultTimeout(10000);
    const queries = [];
    await page.route('**/api/dependency-matrix/evidence?*', route => {
      const request = route.request();
      assert.equal(request.method(), 'GET');
      assert.equal(request.postDataBuffer(), null);
      queries.push(new URL(request.url()).searchParams.get('filter'));
      return route.continue();
    });
    await page.goto(host.url + '/dependencies');
    await page.getByRole('button', { name: 'clients → shared, 12 references', exact: true }).click();
    await page.getByRole('searchbox', { name: 'Filter source evidence' }).fill('/manifest-11/');
    await page.getByText('1 matching result', { exact: true }).waitFor();
    const rows = page.getByRole('list', { name: 'Source evidence results' });
    assert.equal(await rows.getByRole('button').textContent(), 'clients/manifest-11/Cargo.toml:2');
    assert.ok(queries.includes('/manifest-11/'));
  } finally {
    await page?.close();
    await host?.close();
    await input.close();
  }
}

async function checkSourceExpansion(chrome) {
  const input = await workspace({ files: {
    ...Object.fromEntries(Array.from({ length: 1024 }, (_, i) => ['a/' + i + '.py', ''])),
    'late/last.js': "import '../target.js';",
    'start/first.py': 'pass',
    'target.js': '',
  } });
  let host, page;
  try {
    host = await startHost(input, 1);
    page = await chrome.newPage();
    page.setDefaultTimeout(10000);
    let first = true;
    await page.route('**/api/dependency-matrix?*', route => {
      if (first && new URL(route.request().url()).searchParams.has('stream')) {
        first = false;
        return;
      }
      return route.continue();
    });
    await page.goto(host.url + '/dependencies?scope=start');
    await page.getByText('start · 1–1 of 1 items', { exact: true }).waitFor();
    await writeFile(join(input.root, 'late', 'last.js'), '');
    await page.getByRole('button', { name: 'Refresh to latest' }).waitFor();
    await page.getByRole('button', { name: 'Up', exact: true }).click();
    await page.getByRole('button', { name: 'Stop source scan' }).click();
    await page.getByText('Incomplete coverage', { exact: true }).waitFor();
    await page.getByRole('button', { name: 'Scan more source' }).click();
    await page.getByRole('button', { name: 'late → target.js, 1 reference' }).waitFor();
    await page.getByText('Incomplete coverage', { exact: true }).waitFor({ state: 'hidden' });
  } finally {
    await page?.close();
    await host?.close();
    await input.close();
  }
}
