import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, paint, startHost, workspace } from './support.mjs';

const longLine = '    depends_on: [worker] # ' + 'keep this identifier intact '.repeat(10);
const excerpt = [longLine, '  worker: {}', ''].join('\r\n');
const compose = 'services:\r\n  client:\r\n' + excerpt;
let chrome;
before(async () => {
  if (!process.argv.includes('--no-build')) buildHost();
  chrome = await browser({ desktopBus: false });
});
after(async () => chrome?.close());

async function fixture(t, files = {}) {
  const input = await workspace({ files: {
    'compose.yaml': compose,
    'k8s/services.yaml': 'apiVersion: v1\nkind: ConfigMap\nmetadata: {name: ignored}\n',
    ...files,
  } });
  const host = await startHost(input, 1);
  const page = await chrome.newPage({viewport: {width: 1100, height: 800}});
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.setDefaultTimeout(6000);
  t.after(async () => {
    await page.close();
    await host.close();
    await input.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(host.url + '/architecture');
  const click = name => page.getByRole('button', { name, exact: true }).click();
  await click('Startup order');
  return {page, click, root:input.root};
}

test('crowded arrowheads describe and open the reference under the pointer', async t => {
  const sources = Array.from({length: 6}, (_, i) => 'source' + i);
  const {page, click} = await fixture(t, {
    'compose.yaml': ['services:', '  worker: {}',
      ...sources.map(id => '  ' + id + ': {depends_on: [worker]}')].join('\n'),
  });
  await click('Overview');
  await click('Diagram');
  const heads = page.locator('#graph .wires .head');
  assert.equal(await heads.count(), sources.length);
  const boxes = await heads.evaluateAll(items =>
    items.map(item => item.getBoundingClientRect().toJSON()).sort((a, b) => a.y - b.y));
  for (let i = 1; i < boxes.length; i++) {
    assert.ok(boxes[i-1].bottom <= boxes[i].top, 'each painted tip fits its own pointer target');
  }
  for (const id of sources) {
    // Use the painted arrowhead's centre, not the much larger label button.
    const key = await page.getByRole('button', {name: id + ' to worker', exact: true}).getAttribute('data-key');
    const {x, y} = await heads.evaluateAll((items, key) => {
      const head = items.find(node => node.closest('[data-key]').dataset.key === key);
      const box = head.getBoundingClientRect();
      return {x: box.x + box.width / 2, y: box.y + box.height / 2};
    }, key);
    await page.mouse.move(x, y);
    assert.equal(await page.locator('#connection-hint').innerText(), id + ' → worker · Startup');
    await page.mouse.click(x, y);
    await page.getByRole('article', {name: id, exact: true}).getByText(/depends_on/).first().waitFor();
    await click('Close ' + id + ' → worker · Startup');
    await paint(page);
  }
});

test('filtering out the last pair preserves every node position', async t => {
  const {page, click} = await fixture(t);
  await click('All');
  await click('Overview');
  const boxes = () => page.locator('#graph .node').evaluateAll(nodes =>
    nodes.map(node => node.getBoundingClientRect().toJSON()));
  const before = await boxes();
  assert.equal(before.length, 2);
  await click('Addresses');
  await paint(page);
  assert.equal(await page.locator('#graph .edge').count(), 0);
  await page.getByText(/No matching connections/).waitFor();
  assert.deepEqual(await boxes(), before);
  await click('All');
  await paint(page);
  assert.deepEqual(await boxes(), before);
});

test('long qualified Kubernetes names leave the diagram and Coverage control in place', async t => {
  const namespace = 'tenant-' + 'x'.repeat(48);
  const pod = 'publisher-' + 'a'.repeat(48);
  const service = 'destination-' + 'b'.repeat(48);
  const {page, click} = await fixture(t, {'k8s/services.yaml': `apiVersion: v1
kind: Service
metadata: {name: ${service}, namespace: ${namespace}}
spec: {selector: {role: worker}}
---
apiVersion: v1
kind: Pod
metadata: {name: ${pod}, namespace: ${namespace}, labels: {role: worker}}
`});
  await page.getByLabel('Discovery method').selectOption('kubernetes');
  await click('Selectors');
  await click('Overview');
  const edge = page.locator('#graph .edge');
  const bounds = () => Promise.all([edge.boundingBox(), page.locator('#coverage').boundingBox()]);
  const before = await bounds();
  await edge.hover();
  await paint(page);
  assert.deepEqual(await bounds(), before);
  assert.ok((await page.locator('#connection-hint').textContent()).includes(pod));
  await page.mouse.move(0, 0);
  await edge.focus();
  await paint(page);
  assert.deepEqual(await bounds(), before);
});

test('old service map links open Architecture, and Dependencies still opens the matrix', async t => {
  const {page, click} = await fixture(t);
  await page.goto(new URL('/dependencies/services', page.url()).href);
  await click('Startup order');
  const current = page.locator('.view-navigation [aria-current="page"]');
  assert.equal(await current.innerText(), 'Architecture');
  assert.equal(await current.getAttribute('href'), '/architecture');
  await page.getByRole('link', {name: 'Dependencies', exact:true}).click();
  await page.locator('#matrix-scroll').waitFor({state:'attached'});
  assert.equal(await current.innerText(), 'Dependencies');
  assert.equal(await page.getByRole('link',{name:'Service map'}).count(), 0);
});

test('unsupported Kubernetes manifests show omissions in the empty selection', async t => {
  const {page} = await fixture(t);
  await page.getByLabel('Discovery method').selectOption('kubernetes');
  const empty = page.locator('#empty');
  await empty.waitFor();
  assert.match(await empty.innerText(), /1 entr(y|ies) left unmapped/);
});

test('an empty folder that gains resources starts with all relationships visible', async t => {
  const {page, click, root} = await fixture(t);
  await page.getByLabel('Discovery method').selectOption('kubernetes');
  await page.locator('#empty').waitFor();
  await writeFile(join(root,'k8s/services.yaml'), `apiVersion: v1
kind: Service
metadata: {name: public}
spec: {selector: {role: worker}}
---
apiVersion: v1
kind: Pod
metadata: {name: backend, labels: {role: worker}}
`);
  await click('Refresh to latest');
  const all = page.getByRole('button', { name: 'All', exact: true });
  await all.waitFor();
  assert.equal(await all.getAttribute('aria-pressed'), 'true');
  assert.equal(await page.getByRole('button', {name: /public .* to backend/}).count(), 1);
});

test('pinning a displayed fragment still works after eviction without another read', async t => {
  const {page, click, root} = await fixture(t);
  const windows = [];
  page.on('request', req => { if (req.url().includes('/api/window?')) windows.push(req.url()); });
  await click('client to worker');
  await page.getByText(/depends_on: \[worker\]/).first().waitFor();
  const original = windows[0];
  let previous = new URL(original).searchParams.get('snapshot');
  for (let i = 0; i < 4; i++) {
    await writeFile(join(root,'revision.py'), 'change = ' + i);
    const deadline = Date.now() + 8000;
    for (;;) {
      const {snapshot} = await (await page.request.get(new URL('/api/status', original).href)).json();
      if (snapshot && snapshot !== previous) {
        previous = snapshot;
        break;
      }
      assert.ok(Date.now() < deadline, 'workspace did not publish revision ' + i);
      await page.waitForTimeout(40);
    }
  }
  assert.equal((await page.request.get(original)).status(), 409);
  const before = windows.length;
  await click('Pin client');
  const pin = page.getByRole('article', { name: 'Pinned client' });
  await pin.getByText(/depends_on: \[worker\]/).first().waitFor();
  assert.equal(windows.length, before);
  assert.equal(await pin.getByRole('link').count(), 0);
});

test('smart and original layouts copy exact CRLF rows in previews and pins', async t => {
  const {page, click} = await fixture(t);
  await click('client to worker');
  const code = page.getByRole('article',{name:'client',exact:true}).locator('pre');
  await code.getByText(/depends_on/).first().waitFor();
  const copy = loc => loc.evaluate(node => {
    const selection = document.getSelection();
    selection.selectAllChildren(node);
    const event = new ClipboardEvent('copy', {bubbles:true,cancelable:true,clipboardData:new DataTransfer()});
    node.dispatchEvent(event);
    selection.removeAllRanges();
    return event.clipboardData.getData('text/plain');
  });
  assert.equal(await copy(code), excerpt);
  await click('Pin client');
  const pinned = page.getByRole('article',{name:'Pinned client'}).locator('pre');
  await pinned.locator('.reflow-marker').first().waitFor();
  assert.equal(await copy(pinned),excerpt);
  await page.locator('#workspace-settings > summary').click();
  await page.getByLabel('Code layout').selectOption('original');
  await pinned.locator('.reflow-marker').first().waitFor({state:'detached'});
  assert.equal(await code.locator('.reflow-marker').count(),0);
  assert.equal(await copy(code),excerpt);
  assert.equal(await copy(pinned),excerpt);
});
