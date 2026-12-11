import assert from 'node:assert/strict';
import { unlink, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, startHost, workspace } from './support.mjs';

if (!process.argv.includes('--no-build')) buildHost();

const manifest = `services:
  gateway:
    build: ./go
    depends_on: [orders]
    environment:
      - ORDERS_URL=http://orders:5000/v2
      - BROKER=queue:9092
  orders:
    build: ./python
    depends_on: {queue: {condition: service_healthy}}
    environment: {RETURN_URL: "https://gateway/callback"}
  queue: {}
  isolated: {}
`;
const input = await workspace({ files: {
  'go/main.go': 'package main\nfunc main() {}',
  'python/api.py': 'def order(): pass',
  'compose.yaml': manifest,
  'dev/docker-compose.yml': 'services: {gateway: {}, staging: {depends_on: [gateway]}}',
  'compose.invalid.yml': 'services: [',
  '.env': 'PASSWORD=private',
}});
let host, chrome;
try {
  chrome = await browser({ desktopBus: false });
  host = await startHost(input, 1);
  const page = await chrome.newPage({ viewport: { width: 1280, height: 800 } });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.setDefaultTimeout(6000);
  const click = name => page.getByRole('button', { name, exact: true }).click();
  const edge = name => page.getByRole('region', { name: 'Connections' }).getByRole('button', { name, exact: true });
  await page.goto(host.url + '/dependencies');
  await page.getByRole('link', {name: 'Service map'}).click();
  await click('Focus gateway');
  await edge('gateway to orders').click();
  const evidence = page.getByRole('region', {name: 'Source evidence'});
  await evidence.getByText('depends_on: [orders]', {exact: false}).waitFor();
  const occurrence = evidence.getByRole('combobox');
  assert.equal(await occurrence.locator('option').count(), 2);
  await occurrence.selectOption({index: 1});
  await evidence.getByText(/ORDERS_URL=http/).waitFor();
  const browse = evidence.getByRole('link', {name: 'Open in Browse'}).first();
  assert.match(await browse.getAttribute('href'), /snapshot=.+&version=.+&line=6$/);
  const [source] = await Promise.all([page.waitForEvent('popup'), browse.click()]);
  await source.locator('#file-title').getByText('compose.yaml', { exact: true }).waitFor();
  await source.locator('#source').getByText(/ORDERS_URL=http/).first().waitFor();
  await source.close();
  await click('Pin gateway');
  await click('Addresses');
  assert.equal(await edge('orders to gateway').count(), 1);
  await click('Startup order');
  assert.equal(await edge('orders to gateway').count(), 0);
  await edge('gateway to orders').click();
  assert.equal(await occurrence.locator('option').count(), 1);
  await evidence.getByRole('article', { name: 'Pinned gateway' }).getByText(/ORDERS_URL=http/).waitFor();
  await click('Unpin gateway');
  await click('Focus isolated');
  assert.match(await page.getByRole('link', {name: 'Open declaration'}).getAttribute('href'), /line=13$/);
  await click('Overview');
  await page.getByRole('table').getByText('isolated').waitFor();
  const file = page.getByRole('combobox', { name: 'Compose file' });
  await file.selectOption({ label: 'dev/docker-compose.yml' });
  await click('Focus staging');
  assert.equal(await edge('staging to gateway').count(), 1);
  await file.selectOption({ label: 'compose.invalid.yml' });
  await page.getByRole('alert').getByText(/Invalid YAML/).waitFor();
  assert.equal(await edge('staging to gateway').count(), 0);
  await file.selectOption({label: 'compose.yaml'});
  await click('Focus gateway');
  await edge('gateway to orders').click();
  await browse.waitFor();
  await writeFile(join(input.root, 'compose.yaml'), 'services: {changed: {}}');
  await page.getByText('Refresh to latest').waitFor();
  assert.equal(await browse.isVisible(), false);
  await click('Refresh to latest');
  await click('Focus changed');
  assert.equal(await edge('gateway to orders').count(), 0);
  await page.setViewportSize({width: 390, height: 800});
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  for (const name of ['compose.invalid.yml', 'dev/docker-compose.yml', 'compose.yaml']) {
    await unlink(join(input.root, name));
    await click('Refresh to latest');
    await page.getByRole('button', {name: 'Refresh', exact: true}).waitFor();
  }
  await page.getByText(/No Compose files in this capture/).waitFor();
  await writeFile(join(input.root, 'compose.yaml'), manifest);
  await click('Refresh to latest');
  await click('Focus orders');
  await edge('gateway to orders').waitFor();
  assert.deepEqual(errors, []);
  console.log('Service map passed with two source languages, pinned evidence, file changes and an empty inventory.');
} finally {
  await chrome?.close();
  await host?.close();
  await input.close();
}
