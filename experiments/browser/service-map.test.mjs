import { connectionType, mapFormat, mapTool, reasons, switchMap } from './architecture-controls.mjs';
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
  const format = mapFormat(page);
  await format.waitFor();
  const table = graph.getByRole('table');
  assert.equal(await format.locator('option[value=diagram]').count(), 1, 'Overview offers a diagram alongside the table');
  assert.equal(await format.inputValue(), 'diagram');
  assert.equal(await table.count(), 0);
  for (const name of ['gateway', 'orders', 'queue', 'isolated']) {
    assert.equal(await edge('Explore ' + name).count(), 1, name);
  }
  assert.equal(await edge('gateway to orders').innerText(), 'Dependency + address');
  assert.equal(await edge('orders to gateway').innerText(), 'RETURN_URL');
  assert.equal(await edge('gateway to queue').count(), 1);
  assert.equal(await edge('orders to queue').count(), 1);
  await edge('orders to gateway').focus();
  await page.getByText('orders → gateway · RETURN_URL', {exact: true}).waitFor();
  const beforeFilter = await edge('Explore queue').boundingBox();
  await connectionType(page).selectOption('address');
  assert.equal(await edge('orders to queue').count(), 0);
  assert.deepEqual(await edge('Explore queue').boundingBox(), beforeFilter);
  await connectionType(page).selectOption('all');
  await edge('gateway to orders').click();
  const evidence = page.getByRole('region', {name: 'Source evidence'});
  await reasons(page).getByRole('button',{name:/depends_on/}).click();
  await evidence.getByText('depends_on: [orders]', {exact: false}).waitFor();
  const occurrence = reasons(page);
  assert.equal(await evidence.getByRole('button', {name:'Find matching calls'}).count(),0);
  assert.equal(await occurrence.getByRole('button').count(), 2);
  await occurrence.getByRole('button').nth(1).click();
  await evidence.getByText(/ORDERS_URL=http/).waitFor();
  await mapFormat(page).selectOption('table');
  assert.equal(await table.getByRole('row').count(), 5);
  assert.equal(await edge('gateway to orders').getAttribute('aria-pressed'), 'true');
  await edge('orders to gateway').press('Enter');
  await evidence.getByRole('article', {name:'orders'}).getByText(/RETURN_URL/).waitFor();
  await connectionType(page).selectOption('startup');
  assert.equal(await edge('orders to gateway').count(), 0);
  await format.selectOption('diagram');
  assert.equal(await edge('orders to gateway').count(), 0);
  assert.equal(await edge('gateway to orders').innerText(), 'Depends on');
  await connectionType(page).selectOption('all');
  await edge('gateway to orders').press('Enter');
  assert.equal(await occurrence.getByRole('button').evaluateAll(buttons=>buttons.findIndex(b=>b.ariaPressed==='true')), 1);
  await click('Close orders → gateway · RETURN_URL');
  assert.deepEqual(mapRequests, ['/api/service-map']);
  await edge('Explore gateway').click();
  assert.equal(await format.locator('option[value=table]').count(), 0);
  assert.equal(await format.inputValue(), 'diagram');
  assert.ok(await page.getByRole('button', {name:'Overview'}).isVisible());
  assert.equal(await edge('gateway to orders').getAttribute('aria-pressed'), 'true');
  const browse = evidence.getByRole('link', {name: 'Open in Browse'}).first();
  assert.match(await browse.getAttribute('href'), /snapshot=.+&version=.+&line=6$/);
  const [source] = await Promise.all([page.waitForEvent('popup'), browse.click()]);
  await source.locator('#file-title').getByText('compose.yaml', { exact: true }).waitFor();
  await source.locator('#source').getByText(/ORDERS_URL=http/).first().waitFor();
  await source.close();
  await click('Find matching calls');
  const candidate = evidence.getByRole('combobox', {name: 'Code candidate'});
  await candidate.waitFor();
  assert.equal(await candidate.locator('option').count(), 2);
  await evidence.getByText(/http.Get\(host/).waitFor();
  await evidence.getByText(/@router.get/).waitFor();
  const [clientPage] = await Promise.all([page.waitForEvent('popup'), browse.click()]);
  await clientPage.locator('#file-title').getByText('go/main.go', {exact:true}).waitFor();
  await clientPage.close();
  await page.getByText('Why this match?',{exact:true}).click();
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
  await evidence.getByText('Search folders',{exact:true}).click();
  const targetFolder = evidence.getByLabel('Server folder');
  await targetFolder.fill('missing');
  await click('Find matching calls');
  await evidence.getByText(/No server files scanned/).waitFor();
  assert.equal(await candidate.count(), 0);
  await targetFolder.fill('python');
  await click('Find matching calls');
  await candidate.waitFor();
  await click('Back to configuration');
  await evidence.getByText(/ORDERS_URL=http/).waitFor();
  await click('Pin gateway');
  await connectionType(page).selectOption('address');
  assert.equal(await edge('orders to gateway').count(), 1);
  await connectionType(page).selectOption('startup');
  assert.equal(await edge('orders to gateway').count(), 0);
  await edge('gateway to orders').click();
  assert.match(await occurrence.innerText(), /depends_on/);
  await evidence.getByRole('article', { name: 'Pinned gateway' }).getByText(/ORDERS_URL=http/).waitFor();
  await click('Unpin gateway');
  await mapTool(page,'Configuration');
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
  await connectionType(page).selectOption('address');
  await edge('gateway to ledger').click();
  assert.equal(await edge('gateway to orders').count(), 0);
  await evidence.getByText(/billing.env · lines 1, 2/).waitFor();
  const overlayId = new URL(response.url()).searchParams.get('overlay');
  assert.ok(overlayId);
  assert.equal(new URLSearchParams((await browse.getAttribute('href')).split('#')[1]).get('editor-file'), overlayId);
  await connectionType(page).selectOption('startup');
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
  await connectionType(page).selectOption('address');
  await edge('gateway to ledger').click();
  await evidence.getByText(/billing.env · lines 1, 2/).waitFor();
  assert.doesNotMatch(await page.locator('body').innerText(), /confidential/);
  await mapTool(page,'Clear configuration');
  await edge('gateway to orders').waitFor();
  assert.equal(await edge('gateway to ledger').count(), 0);
  assert.equal(await page.getByRole('button', { name: 'Focus ledger' }).count(), 0);
  await mapTool(page,'Configuration');
  assert.equal(await config.getByLabel('Overlay').inputValue(), '');
  assert.equal(await config.getByLabel('Variables file').inputValue(), '');
  await click('Cancel');
  const provider = page.getByLabel('Discovery method');
  assert.equal(await provider.inputValue(), 'compose');
  await page.getByRole('button',{name:/^Switch map/}).click();
  await provider.selectOption('kubernetes');
  await page.getByRole('button',{name:'Open system k8s/stage'}).waitFor();
  assert.equal(await page.getByRole('button',{name:/^Open system /}).count(), 2);
  await click('Open system k8s/local');
  await page.locator('#systems:enabled').waitFor();
  assert.equal(await page.locator('#configure:not([hidden])').count(), 0);
  assert.equal(await connectionType(page).locator('option[value=startup]').count(), 0);
  await click('Focus orders · default/Service');
  const focused = page.getByRole('button', {name:'Explore orders · default/Service',exact:true});
  assert.equal(await focused.locator('strong').innerText(), 'orders');
  assert.match(await focused.locator('small').innerText(), /Service · default/);
  await connectionType(page).selectOption('selector');
  await edge('orders · default/Service to orders · default/Pod').click();
  await evidence.getByText(/selector: \{app: worker\}/).waitFor();
  await evidence.getByText(/labels: \{app: worker\}/).waitFor();
  assert.equal(await evidence.getByRole('button', {name:'Find matching calls'}).count(),0);
  const [pod] = await Promise.all([page.waitForEvent('popup'), links.last().click()]);
  await pod.locator('#file-title').getByText('k8s/local/backend.yaml', {exact:true}).waitFor();
  await pod.close();
  await connectionType(page).selectOption('address');
  await edge('gateway · default/Deployment to orders · default/Service').click();
  await evidence.getByLabel('Client folder').fill('go');
  await evidence.getByLabel('Server folder').fill('python');
  await click('Find matching calls');
  await candidate.waitFor();
  assert.equal(await candidate.locator('option').count(),2);
  await click('Overview');
  assert.equal(await format.inputValue(), 'diagram');
  assert.equal(await edge('Explore orders · default/Pod').count(), 1);
  assert.equal(await edge('Explore orders · default/Service').count(), 1);
  await connectionType(page).selectOption('selector');
  await edge('orders · default/Service to orders · default/Pod').click();
  await evidence.getByText(/selector: \{app: worker\}/).waitFor();
  assert.equal(await edge('gateway · default/Deployment to orders · default/Service').count(), 0);
  await mapFormat(page).selectOption('table');
  await page.getByRole('table').getByText('orders · default/Pod', {exact:true}).waitFor();
  await switchMap(page,'Manifest folder',{label:'k8s/stage'});
  await click('Focus staging · default/Service');
  assert.equal(await candidate.count(),0);
  await switchMap(page,'Discovery method','compose');
  await click('Focus isolated');
  assert.match(await page.getByRole('link', {name: 'Open declaration'}).getAttribute('href'), /line=13$/);
  await click('Overview');
  await mapFormat(page).selectOption('table');
  await page.getByRole('table').getByText('isolated').waitFor();
  await format.selectOption('diagram');
  await page.setViewportSize({width: 390, height: 800});
  await click('Zoom to fit');
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await page.setViewportSize({width: 1280, height: 800});
  await switchMap(page,'Compose file',{ label: 'dev/docker-compose.yml' });
  await click('Focus staging');
  assert.equal(await edge('staging to gateway').count(), 1);
  await switchMap(page,'Compose file',{ label: 'compose.invalid.yml' });
  await page.getByRole('alert').getByText(/Invalid YAML/).waitFor();
  assert.equal(await edge('staging to gateway').count(), 0);
  await switchMap(page,'Compose file',{label: 'compose.yaml'});
  await click('Focus gateway');
  assert.equal(await edge('gateway to orders').getAttribute('aria-pressed'), 'true');
  await edge('gateway to orders').click();
  assert.equal(await evidence.isVisible(),false);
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
