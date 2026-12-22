import { connectionType, mapFormat, reasons, switchMap } from './architecture-controls.mjs';
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {after, before, test} from 'node:test';
import {browser, buildHost, paint, startHost, workspace} from './support.mjs';

const workers = Array.from({length:100}, (_, i) => 'worker-' + i);
const compose = ['services:', '  collector: {}', '  detached: {}',
  ...workers.map(name => '  ' + name + ': {environment: {URL: "http://collector:9000"}}')].join('\n');
const manifests = [`apiVersion: v1
kind: Service
metadata: {name: collector, namespace: archive}`,
  `apiVersion: v1
kind: Pod
metadata: {name: detached, namespace: archive}`,
  ...workers.map(name => `apiVersion: apps/v1
kind: Deployment
metadata: {name: ${name}, namespace: archive}
spec:
  template:
    spec:
      containers:
        - name: publisher
          env: [{name: URL, value: "http://collector:9000"}]`)].join('\n---\n');
const mixed = `services:
  a:
    depends_on: [b]
    environment: {URL: "http://b", API: "http://b:9000", UNSET: "\${MISSING}"}
  b:
    environment: {REPLY: "http://a"}
  c:
    depends_on: [b]
  d: {}
`;
let chrome, host, input;
before(async () => {
  if (!process.argv.includes('--no-build')) buildHost();
  input = await workspace({files:{
    'compose.yaml':compose, 'k8s/services.yaml':manifests, 'other/compose.yaml':mixed,
    'k8s/unready/services.yaml':'apiVersion: v1\nkind: ConfigMap\nmetadata: {name: ignored}\n',
    'broken/compose.yaml':'services: [',
  }});
  host = await startHost(input, 1);
  chrome = await browser({desktopBus:false});
});
after(async () => { await chrome?.close(); await host?.close(); await input?.close(); });

async function open(t, width) {
  const page = await chrome.newPage({viewport:{width,height:900}});
  const errors = [];
  page.setDefaultTimeout(4000);
  page.on('pageerror', error => errors.push(error.message));
  t.after(async () => { await page.close(); assert.deepEqual(errors, []); });
  await page.goto(host.url + '/architecture');
  const button = name => page.getByRole('button', {name, exact:true});
  const enter = name => button(name).press('Enter');
  const graph = page.getByRole('region', {name:'Connections'});
  await page.locator('#graph').waitFor();
  return {page, graph, button, enter};
}

for (const width of [1440, 390]) {
  for (const provider of ['compose', 'kubernetes']) {
    test(provider + ' fits 100 workers, reveals an address and restores hidden nodes at ' + width + 'px', async t => {
      const {page, graph, button, enter} = await open(t,width);
      const kube = provider === 'kubernetes';
      const collector = 'collector' + (kube ? ' · archive/Service' : '');
      const worker = 'worker-97' + (kube ? ' · archive/Deployment' : '');
      const detached = 'detached' + (kube ? ' · archive/Pod' : '');
      if (kube) {
        await switchMap(page,'Discovery method','kubernetes');
        await connectionType(page).locator('option[value=selector]').waitFor({state:'attached'});
      }
      assert.equal(await button('Overview').isVisible(), false);
      assert.equal(await mapFormat(page).inputValue(), 'summary');
      const reads = [];
      page.on('request', r => {if (r.url().includes('/api/service-map')) reads.push(r.url());});
      await mapFormat(page).selectOption('diagram');
      assert.equal(await graph.locator('.node').count(), 102);
      await enter('Zoom to fit');
      assert.equal(await mapFormat(page).inputValue(),'diagram');
      await mapFormat(page).selectOption('summary');
      await paint(page);
      const group = '100 incoming Addresses for ' + collector;
      assert.equal(await mapFormat(page).inputValue(), 'summary');
      assert.equal(await button('Explore ' + detached).count(), 1);
      assert.equal(await graph.locator('.node').count(), 0);
      assert.equal(await button(group).evaluate(n => parseFloat(getComputedStyle(n).fontSize) >= 13), true);
      assert.equal(await graph.evaluate(n => n.scrollWidth <= n.clientWidth), true);
      assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
      await enter(group);
      const search = page.getByRole('searchbox', {name:'Find a neighbour'});
      await search.fill('worker-97');
      assert.equal(await button('Explore ' + worker).count(), 1);
      assert.equal(await button('Explore ' + worker.replace('97','96')).count(), 0);
      await enter(worker + ' to ' + collector);
      await page.getByRole('article', {name: worker, exact:true}).getByText(/http:\/\/collector/).first().waitFor();
      await enter('Explore ' + worker);
      assert.equal(await button(worker + ' to ' + collector).count(), 1);
      await enter('Overview');
      assert.equal(await search.inputValue(), 'worker-97');
      assert.ok(await button('Explore ' + worker).evaluate(b => b === document.activeElement));
      await enter('Hide ' + collector);
      assert.match(await page.locator('#count').innerText(), /101 (services|resources) · 0 connections/);
      assert.match(await page.locator('#visibility').innerText(), /100 hidden pairs/);
      assert.equal(await button(group).count(), 0);
      assert.equal(await button('Explore ' + detached).count(), 1);
      await mapFormat(page).selectOption('table');
      assert.equal(await graph.locator('tbody tr').count(),101);
      await enter('Restore ' + collector);
      assert.equal(await graph.locator('tbody tr').count(),102);
      await mapFormat(page).selectOption('summary');
      assert.equal(await button(group).count(), 1);
      assert.deepEqual(reads, []);
    });
  }
}

test('landing diagram and visibility keep directions, mixed evidence and omissions separate', async t => {
  const {page, button, enter} = await open(t,1440);
  await switchMap(page,'Compose file',{label:'other/compose.yaml'});
  await button('Focus a').waitFor();
  assert.equal(await mapFormat(page).inputValue(), 'diagram');
  await mapFormat(page).selectOption('summary');
  await enter('1 incoming Addresses for b');
  const inspected = [];
  page.on('request', request => {
    const url = new URL(request.url());
    if (url.pathname === '/api/window') inspected.push(url.searchParams.get('line_start'));
  });
  await enter('a to b');
  await page.getByRole('article',{name:'a',exact:true}).getByText(/environment:/).first().waitFor();
  assert.equal(inspected.includes('3'),false,'address inspection must skip the startup reference');
  const picker = reasons(page);
  assert.match(await picker.locator('[aria-pressed=true]').innerText(), /URL|API/);
  assert.equal(await picker.getByRole('button').count(),3);
  assert.equal(await button('1 outgoing Addresses for b').count(), 1);
  assert.equal(await button('2 incoming Dependencies for b').count(), 1);
  await enter('2 incoming Dependencies for b');
  assert.equal(await button('a to b').getAttribute('aria-pressed'), 'false');
  await enter('a to b');
  assert.match(await picker.locator('[aria-pressed=true]').innerText(), /depends_on/);
  assert.equal(await button('a to b').getAttribute('aria-pressed'), 'true');
  await picker.getByRole('button').nth(2).click();
  assert.equal(await button('a to b').getAttribute('aria-pressed'), 'false');
  await connectionType(page).selectOption('address');
  await page.getByRole('button',{name:/^Coverage/}).click();
  await page.getByRole('dialog').getByText(/1 more pair.*excluded by evidence type/).waitFor();
  await page.keyboard.press('Escape');
  await enter('Hide a');
  await enter('Hide b');
  assert.match(await page.locator('#visibility').innerText(), /3 hidden pairs/);
  await enter('Hide c');
  await enter('Hide d');
  assert.equal(await button(/^Center /).count(), 0);
  await page.getByText(/All nodes are hidden/).waitFor();
  await page.getByRole('button',{name:/^Coverage/}).click();
  await page.getByRole('dialog').getByText(/1 unresolved reference/).waitFor();
  await page.keyboard.press('Escape');
  await enter('Restore all');
  assert.match(await page.locator('#count').innerText(), /4 services · 2 connections/);
  await enter('Hide a');
  await switchMap(page,'Compose file',{label:'compose.yaml'});
  await button('Focus collector').waitFor();
  assert.equal(await page.locator('#visibility').isVisible(), false);
});

test('Fit in a focused neighbourhood respects direction, hidden peers and evidence filters', async t => {
  const {page, graph, button, enter} = await open(t, 1100);
  await enter('Focus collector');
  const direction = page.getByLabel('Direction');
  await direction.selectOption('in');
  await enter('Zoom to fit');
  assert.equal(await graph.locator('.node').count(),101);
  await mapFormat(page).selectOption('summary');
  assert.equal(await button('100 incoming Addresses for collector').count(), 1);
  await enter('Hide worker-30');
  await enter('99 incoming Addresses for collector');
  const search = page.getByRole('searchbox',{name:'Find a neighbour'});
  await search.fill('worker-30');
  await graph.getByText('No matching neighbours.').waitFor();
  await search.fill('worker-31');
  assert.equal(await button('Explore worker-31').count(), 1);
  await direction.selectOption('out');
  assert.equal(await button('99 incoming Addresses for collector').count(), 0);
  assert.equal(await button('Explore collector').count(), 1);
  await direction.selectOption('both');
  await connectionType(page).selectOption('startup');
  assert.equal(await button('99 incoming Addresses for collector').count(), 0);
  await connectionType(page).selectOption('all');
  await enter('Restore worker-30');
  assert.equal(await button('100 incoming Addresses for collector').count(), 1);
  await mapFormat(page).selectOption('diagram');
  assert.equal(await graph.locator('.node').count(), 101);
});

test('a filtered-out focus stays marked and reachable above a connected branch', async t => {
  const {page, graph, button, enter} = await open(t, 390);
  await switchMap(page,'Compose file',{label:'other/compose.yaml'});
  await enter('Focus b');
  await enter('Explore c');
  await connectionType(page).selectOption('address');
  await mapFormat(page).selectOption('summary');
  const focused = button('Explore c');
  assert.equal(await focused.count(), 1);
  assert.equal(await focused.getAttribute('aria-current'), 'true');
  assert.equal(await graph.locator('.origin').innerText(), await focused.innerText());
  await enter('1 incoming Addresses for b');
  await graph.evaluate(n => { n.scrollTop = n.scrollHeight; });
  assert.ok(await graph.evaluate(n => n.scrollTop > 0));
  await enter('Center c');
  await paint(page);
  const area = await graph.boundingBox(), box = await focused.boundingBox();
  assert.ok(box.y >= area.y && box.y + box.height <= area.y + area.height);
});

test('declaration controls remain usable beside hidden node counts at desktop widths', async t => {
  const {page, button, enter} = await open(t,1121);
  await enter('Focus collector');
  await enter('Hide worker-0');
  const preview = button('Preview declaration');
  const link = page.getByRole('link',{name:'Open declaration'});
  const direction = page.getByLabel('Direction');
  for (const width of [1121, 1180, 1280, 1440, 390]) {
    await page.setViewportSize({width,height:900});
    await paint(page);
    const [site, browse, select] = await Promise.all([preview.boundingBox(), link.boundingBox(), direction.boundingBox()]);
    assert.ok(site.width >= 90, 'preview name must have room at ' + width + 'px');
    assert.ok(browse.x + browse.width <= select.x || select.x + select.width <= browse.x || browse.y >= select.y + select.height ||
      browse.y + browse.height <= select.y, 'Open declaration overlaps Direction at ' + width + 'px');
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth));
  }
});

for (const kind of ['empty', 'invalid']) {
  test('first nonempty map after refreshing an ' + kind + ' selection chooses a readable format', async t => {
    const {page, button, enter} = await open(t,1440);
    if (kind === 'empty') {
      await switchMap(page,'Discovery method','kubernetes');
      await switchMap(page,'Manifest folder',{label:'k8s/unready'});
      await page.getByText(/No supported declarations/).waitFor();
      await writeFile(join(input.root,'k8s/unready/services.yaml'), manifests);
    } else {
      await switchMap(page,'Compose file',{label:'broken/compose.yaml'});
      await page.getByRole('alert').getByText(/Invalid YAML/).waitFor();
      await writeFile(join(input.root,'broken/compose.yaml'), compose);
    }
    await enter('Refresh to latest');
    await page.locator('#graph').waitFor();
    assert.equal(await mapFormat(page).inputValue(), 'summary');
    await mapFormat(page).selectOption('table');
    await enter('Refresh');
    await page.getByRole('button', {name:'Refresh', exact:true, disabled:false}).waitFor();
    assert.equal(await mapFormat(page).inputValue(), 'table');
  });
}
