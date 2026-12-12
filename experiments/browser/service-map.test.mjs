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
      - ORDERS_URL=http://orders:5000
      - BROKER=queue:9092
  orders:
    build: ./python
    depends_on: {queue: {condition: service_healthy}}
    environment: {RETURN_URL: "https://gateway/callback"}
  queue: {}
  isolated: {}
`;
const input = await workspace({ files: {
  'go/main.go': `package main
func main() {
  host := os.Getenv("ORDERS_URL")
  http.Get(host + "/active")
  client := pb.NewInventoryClient(connect(host))
  client.GetStock(ctx, query)
}`,
  'python/api.py': `@router.get("/active")
def active(): pass
class Reader(InventoryServicer):
    def GetStock(self, request, context): pass`,
  'shared/items.proto': 'syntax = "proto3";\nservice Inventory { rpc GetStock (Query) returns (Count); }',
  'compose.yaml': manifest,
  'compose.runtime.yaml': 'services:\n  gateway:\n    environment: [ORDERS_URL]\n  ledger:\n    depends_on: [orders]\n',
  'dev/docker-compose.yml': 'services: {gateway: {}, staging: {depends_on: [gateway]}}',
  'compose.invalid.yml': 'services: [',
  'k8s/local/app.yaml': `apiVersion: apps/v1
kind: Deployment
metadata: {name: gateway}
spec:
  template:
    spec:
      containers:
        - name: web
          env: [{name: ORDERS_URL, value: "http://orders:5000"}]`,
  'k8s/local/service.yaml': `apiVersion: v1
kind: Service
metadata: {name: orders}
spec:
  selector: {app: worker}`,
  'k8s/local/backend.yaml': `apiVersion: v1
kind: Pod
metadata:
  name: orders
  labels: {app: worker}`,
  'k8s/stage/service.yaml': 'apiVersion: v1\nkind: Service\nmetadata: {name: staging}',
  '.env': 'PASSWORD=private',
}});
let host, chrome;
try {
  chrome = await browser({ desktopBus: false });
  host = await startHost(input, 1);
  const page = await chrome.newPage({ viewport: { width: 1280, height: 800 } });
  const errors = [];
  const mapRequests = [];
  page.on('request', request => {
    const path = new URL(request.url()).pathname;
    if (path.startsWith('/api/service-map')) mapRequests.push(path);
  });
  page.on('pageerror', error => errors.push(error.message));
  page.setDefaultTimeout(6000);
  const click = name => page.getByRole('button', { name, exact: true }).click();
  const edge = name => page.getByRole('region', { name: 'Connections' }).getByRole('button', { name, exact: true });
  await page.goto(host.url + '/browse');
  const navigation = page.getByRole('navigation', {name: 'View modes'});
  const architecture = navigation.getByRole('link', {name: 'Architecture', exact: true});
  await architecture.click();
  await page.waitForURL(host.url + '/architecture');
  assert.equal(await architecture.getAttribute('aria-current'), 'page');
  assert.equal(await page.title(), 'Vizzi · Architecture');
  assert.equal(await page.getByRole('group', {name: 'Architecture controls'}).count(), 1);
  const graph = page.getByRole('region', {name: 'Connections'});
  const diagram = page.getByRole('button', {name: 'Diagram', exact: true});
  const table = graph.getByRole('table');
  await click('Overview');
  assert.equal(await diagram.count(), 1, 'Overview offers a diagram alongside the table');
  assert.equal(await diagram.getAttribute('aria-pressed'), 'true');
  assert.equal(await table.count(), 0);
  for (const name of ['gateway', 'orders', 'queue', 'isolated']) {
    assert.equal(await edge('Explore ' + name).count(), 1, name);
  }
  assert.equal(await edge('gateway to orders').innerText(), 'Mixed × 2');
  assert.equal(await edge('orders to gateway').innerText(), 'Address');
  assert.equal(await edge('gateway to queue').count(), 1);
  assert.equal(await edge('orders to queue').count(), 1);
  await edge('orders to gateway').focus();
  await page.getByText('orders → gateway · Address', {exact: true}).waitFor();
  const beforeFilter = await edge('Explore queue').boundingBox();
  await click('Addresses');
  assert.equal(await edge('orders to queue').count(), 0);
  assert.deepEqual(await edge('Explore queue').boundingBox(), beforeFilter);
  await click('All');
  await edge('gateway to orders').click();
  const evidence = page.getByRole('region', {name: 'Source evidence'});
  await evidence.getByText('depends_on: [orders]', {exact: false}).waitFor();
  const occurrence = evidence.getByRole('combobox', { name: 'Written reference' });
  assert.equal(await evidence.getByRole('button', {name:'Find code'}).count(),0);
  assert.equal(await occurrence.locator('option').count(), 2);
  await occurrence.selectOption({index: 1});
  await evidence.getByText(/ORDERS_URL=http/).waitFor();
  await click('Table');
  assert.equal(await table.getByRole('row').count(), 5);
  assert.equal(await edge('gateway to orders').getAttribute('aria-pressed'), 'true');
  await edge('orders to gateway').press('Enter');
  await evidence.getByRole('article', {name:'orders'}).getByText(/RETURN_URL/).waitFor();
  await click('Startup order');
  assert.equal(await edge('orders to gateway').count(), 0);
  await diagram.click();
  assert.equal(await edge('orders to gateway').count(), 0);
  assert.equal(await edge('gateway to orders').innerText(), 'Startup');
  await click('All');
  await edge('gateway to orders').press('Enter');
  assert.equal(await occurrence.evaluate(select => select.selectedIndex), 1);
  await click('Close orders → gateway · Address');
  assert.deepEqual(mapRequests, ['/api/service-map']);
  await edge('Explore gateway').click();
  assert.equal(await page.getByRole('button', {name:'Table', exact:true}).count(), 0);
  assert.equal(await diagram.getAttribute('aria-pressed'), 'true');
  assert.equal(await page.getByRole('button', {name:'Overview'}).getAttribute('aria-pressed'), 'false');
  await edge('gateway to orders').click();
  const browse = evidence.getByRole('link', {name: 'Open in Browse'}).first();
  assert.match(await browse.getAttribute('href'), /snapshot=.+&version=.+&line=6$/);
  const [source] = await Promise.all([page.waitForEvent('popup'), browse.click()]);
  await source.locator('#file-title').getByText('compose.yaml', { exact: true }).waitFor();
  await source.locator('#source').getByText(/ORDERS_URL=http/).first().waitFor();
  await source.close();
  await click('Find code');
  const candidate = evidence.getByRole('combobox', {name: 'Code candidate'});
  await candidate.waitFor();
  assert.equal(await candidate.locator('option').count(), 2);
  await evidence.getByText(/http.Get\(host/).waitFor();
  await evidence.getByText(/@router.get/).waitFor();
  const [clientPage] = await Promise.all([page.waitForEvent('popup'), browse.click()]);
  await clientPage.locator('#file-title').getByText('go/main.go', {exact:true}).waitFor();
  await clientPage.close();
  await click('Setting mention');
  await evidence.getByText(/os.Getenv/).waitFor();
  await candidate.selectOption({index:1});
  await evidence.getByText(/client.GetStock/).waitFor();
  await evidence.getByText(/def GetStock/).waitFor();
  await click('RPC contract');
  await evidence.getByText(/rpc GetStock/).waitFor();
  const [contractPage] = await Promise.all([page.waitForEvent('popup'), browse.click()]);
  await contractPage.locator('#file-title').getByText('shared/items.proto', {exact:true}).waitFor();
  await contractPage.close();
  await page.setViewportSize({width:390, height:800});
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await page.setViewportSize({width:1280, height:800});
  const targetFolder = evidence.getByLabel('Server folder');
  await targetFolder.fill('missing');
  await click('Find code');
  await evidence.getByText(/No candidates in the scanned source/).waitFor();
  assert.equal(await candidate.count(), 0);
  await targetFolder.fill('python');
  await click('Find code');
  await candidate.waitFor();
  await click('Map evidence');
  await evidence.getByText(/ORDERS_URL=http/).waitFor();
  await click('Pin gateway');
  await click('Addresses');
  assert.equal(await edge('orders to gateway').count(), 1);
  await click('Startup order');
  assert.equal(await edge('orders to gateway').count(), 0);
  await edge('gateway to orders').click();
  assert.equal(await occurrence.locator('option').count(), 1);
  await evidence.getByRole('article', { name: 'Pinned gateway' }).getByText(/ORDERS_URL=http/).waitFor();
  await click('Unpin gateway');
  await click('Configuration');
  const config = page.getByRole('dialog', {name: 'Map configuration'});
  await config.getByLabel('Overlay').selectOption({label: 'compose.runtime.yaml'});
  await config.getByLabel('Variables file').setInputFiles({
    name: 'billing.env', mimeType: 'text/plain',
    buffer: Buffer.from('PORT=8080\nORDERS_URL=http://ledger:${PORT}/v2?key=confidential'),
  });
  const applied = page.waitForResponse(response =>
    response.url().includes('/api/service-map?') && response.request().method() === 'POST');
  await click('Apply configuration');
  const response = await applied;
  assert.doesNotMatch(response.url(), /confidential|billing.env/);
  assert.doesNotMatch(await response.text(), /confidential/);
  await click('Addresses');
  await edge('gateway to ledger').click();
  assert.equal(await edge('gateway to orders').count(), 0);
  await evidence.getByText(/billing.env · lines 1, 2/).waitFor();
  const overlayId = new URL(response.url()).searchParams.get('overlay');
  assert.ok(overlayId);
  assert.equal(new URLSearchParams((await browse.getAttribute('href')).split('#')[1]).get('editor-file'), overlayId);
  await click('Startup order');
  await click('Focus orders');
  await edge('ledger to orders').click();
  await evidence.getByRole('article', {name: 'ledger'}).getByText(/depends_on: \[orders\]/).waitFor();
  const links = evidence.getByRole('link', { name: 'Open in Browse' });
  assert.ok((await links.first().getAttribute('href')).includes(overlayId));
  assert.ok(!(await links.last().getAttribute('href')).includes(overlayId));
  const refreshed = page.waitForResponse(r => r.url().includes('/api/service-map?') &&
    r.request().method() === 'POST');
  await click('Refresh');
  assert.equal((await refreshed).status(), 200);
  await click('Focus gateway');
  await click('Addresses');
  await edge('gateway to ledger').click();
  await evidence.getByText(/billing.env · lines 1, 2/).waitFor();
  assert.doesNotMatch(await page.locator('body').innerText(), /confidential/);
  await click('Clear configuration');
  await edge('gateway to orders').waitFor();
  assert.equal(await edge('gateway to ledger').count(), 0);
  assert.equal(await page.getByRole('button', { name: 'Focus ledger' }).count(), 0);
  await click('Configuration');
  assert.equal(await config.getByLabel('Overlay').inputValue(), '');
  assert.equal(await config.getByLabel('Variables file').inputValue(), '');
  await click('Cancel');
  const provider = page.getByLabel('Discovery method');
  assert.equal(await provider.inputValue(), 'compose');
  await provider.selectOption('kubernetes');
  const folder = page.getByLabel('Manifest folder');
  await folder.waitFor();
  assert.equal(await folder.locator('option').count(), 2);
  assert.equal(await page.getByRole('button', {name: 'Configuration'}).count(), 0);
  assert.equal(await page.getByRole('button', {name: 'Startup order'}).count(), 0);
  await click('Focus orders · default/Service');
  const focused = page.getByRole('button', {name:'Explore orders · default/Service',exact:true});
  assert.equal(await focused.locator('strong').innerText(), 'orders');
  assert.match(await focused.locator('small').innerText(), /Service · default/);
  await click('Selectors');
  await edge('orders · default/Service to orders · default/Pod').click();
  await evidence.getByText(/selector: \{app: worker\}/).waitFor();
  await evidence.getByText(/labels: \{app: worker\}/).waitFor();
  assert.equal(await evidence.getByRole('button', {name:'Find code'}).count(),0);
  const [pod] = await Promise.all([page.waitForEvent('popup'), links.last().click()]);
  await pod.locator('#file-title').getByText('k8s/local/backend.yaml', {exact:true}).waitFor();
  await pod.close();
  await click('Addresses');
  await edge('gateway · default/Deployment to orders · default/Service').click();
  await evidence.getByLabel('Client folder').fill('go');
  await evidence.getByLabel('Server folder').fill('python');
  await click('Find code');
  await candidate.waitFor();
  assert.equal(await candidate.locator('option').count(),2);
  await click('Overview');
  assert.equal(await diagram.getAttribute('aria-pressed'), 'true');
  assert.equal(await edge('Explore orders · default/Pod').count(), 1);
  assert.equal(await edge('Explore orders · default/Service').count(), 1);
  await click('Selectors');
  await edge('orders · default/Service to orders · default/Pod').click();
  await evidence.getByText(/selector: \{app: worker\}/).waitFor();
  assert.equal(await edge('gateway · default/Deployment to orders · default/Service').count(), 0);
  await click('Table');
  await page.getByRole('table').getByText('orders · default/Pod', {exact:true}).waitFor();
  await folder.selectOption({label:'k8s/stage'});
  await click('Focus staging · default/Service');
  assert.equal(await candidate.count(),0);
  await provider.selectOption('compose');
  await click('Focus isolated');
  assert.match(await page.getByRole('link', {name: 'Open declaration'}).getAttribute('href'), /line=13$/);
  await click('Overview');
  await click('Table');
  await page.getByRole('table').getByText('isolated').waitFor();
  await diagram.click();
  await page.setViewportSize({width: 390, height: 800});
  await click('Fit');
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await page.setViewportSize({width: 1280, height: 800});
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
  for (const name of ['compose.invalid.yml', 'compose.runtime.yaml', 'dev/docker-compose.yml', 'compose.yaml']) {
    await unlink(join(input.root, name));
    await click('Refresh to latest');
    await page.getByRole('button', {name: 'Refresh', exact: true}).waitFor();
  }
  await page.getByText(/No Compose files in this capture/).waitFor();
  await click('Coverage');
  const emptyCoverage = page.getByRole('dialog', {name:'Service map coverage'});
  await emptyCoverage.getByText(/No eligible inputs/).waitFor();
  assert.equal(await emptyCoverage.getByRole('link').count(), 0);
  await click('Close coverage');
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
