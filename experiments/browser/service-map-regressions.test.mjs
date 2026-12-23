import { connectionType, mapFormat, mapTool, switchMap } from './architecture-controls.mjs';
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
  await page.locator('#systems:enabled').waitFor();
  return {page, click, root:input.root};
}

test('crowded arrowheads describe and open the reference under the pointer', async t => {
  const sources = Array.from({length: 6}, (_, i) => 'source' + i);
  const {page, click} = await fixture(t, {
    'compose.yaml': ['services:', '  worker: {}',
      ...sources.map(id => '  ' + id + ': {depends_on: [worker]}')].join('\n'),
  });
  await mapFormat(page).selectOption('diagram');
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
    assert.equal(await page.locator('#connection-hint').innerText(), id + ' → worker · Depends on');
    await page.mouse.click(x, y);
    await page.getByRole('article', {name: id, exact: true}).getByText(/depends_on/).first().waitFor();
    await click('Close ' + id + ' → worker · Depends on');
    await paint(page);
  }
});

test('filtering out the last pair preserves every node position', async t => {
  const {page, click} = await fixture(t);
  await connectionType(page).selectOption('all');
  const boxes = () => page.locator('#graph .node').evaluateAll(nodes =>
    nodes.map(node => node.getBoundingClientRect().toJSON()));
  const before = await boxes();
  assert.equal(before.length, 2);
  await connectionType(page).selectOption('address');
  await paint(page);
  assert.equal(await page.locator('#graph .edge').count(), 0);
  await page.getByText(/No matching connections/).waitFor();
  assert.deepEqual(await boxes(), before);
  await connectionType(page).selectOption('all');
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
  await switchMap(page,'Discovery method','kubernetes');
  await connectionType(page).selectOption('selector');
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
  await connectionType(page).selectOption('startup');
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
  await switchMap(page,'Discovery method','kubernetes');
  const empty = page.locator('#empty');
  await empty.waitFor();
  assert.match(await empty.innerText(), /1 entr(y|ies) left unmapped/);
});

async function coverage(page) {
  const button = page.getByRole('button', {name:/^Coverage/});
  assert.equal(await button.count(), 1, 'Coverage is available for this selection');
  await button.click();
  return page.getByRole('dialog', {name:'Service map coverage'});
}

test('coverage distinguishes an unbound Compose setting from an unknown target without exposing values', async t => {
  const {page, click, root} = await fixture(t, {
    'compose.yaml': 'services:\n  api: {environment: [DEST=http://worker]}\n  worker: {}',
    'compose.overlay.yaml': 'services:\n  api:\n    environment:\n      - DEST\n      - HOST\n      - MODE=opaque',
  });
  await mapTool(page,'Configuration');
  await page.getByRole('dialog').getByLabel('Overlay').selectOption({label:'compose.overlay.yaml'});
  await page.getByLabel('Variables file').setInputFiles({
    name:'example.env',mimeType:'text/plain',buffer:Buffer.from('HOST=http://private-name:80/key?token=confidential'),
  });
  const applied = page.waitForResponse(r => r.url().includes('/api/service-map?') && r.request().method() === 'POST');
  await click('Apply configuration');
  const response = await applied;
  const data = await response.json();
  assert.doesNotMatch(JSON.stringify(data), /private-name|confidential|opaque/);
  const dialog = await coverage(page);
  await dialog.getByText('Missing variable binding', {exact:true}).click();
  await dialog.getByText(/sanitised variables file/).waitFor();
  const open = dialog.getByRole('link', {name:/compose\.overlay\.yaml.*line 4/});
  const position = new URLSearchParams((await open.getAttribute('href')).split('#')[1]);
  assert.equal(position.get('editor-file'), data.overlay.id);
  assert.equal(position.get('snapshot'), data.snapshot);
  assert.equal(position.get('line'), '4');
  await dialog.getByText('No destination in this selection', {exact:true}).click();
  await dialog.getByRole('link', {name:/compose\.overlay\.yaml.*line 5/}).waitFor();
  await dialog.getByText(/does not establish an external service/).waitFor();
  assert.equal(await page.locator('#coverage').innerText(),'Coverage · 2 skipped');
  await dialog.getByText('How Vizzi builds this map').click();
  await dialog.getByText('Other environment variables',{exact:true}).click();
  await dialog.getByText(/MODE · compose\.overlay\.yaml/).waitFor();
  assert.doesNotMatch(await dialog.textContent(), /private-name|confidential|opaque/);
  const [source] = await Promise.all([page.waitForEvent('popup'), open.click()]);
  await source.locator('#file-title').getByText('compose.overlay.yaml', {exact:true}).waitFor();
  await source.close();
  await writeFile(join(root, 'change.py'), 'pass');
  await page.getByText('Refresh to latest').waitFor();
  assert.equal(await dialog.getByRole('link').count(), 0);
  await dialog.getByText(/compose\.overlay\.yaml.*line 4/).first().waitFor();
});

test('coverage links each indirect setting and separates unsupported Compose entries', async t => {
  const {page, click} = await fixture(t, {
    'compose.yaml': `services:
  api:
    env_file:
      - first.env
      - path: second.env
    depends_on: ["\${TARGET}"]
    environment: [SERVICE-URL]`,
    'k8s/services.yaml': `apiVersion: v1
kind: Pod
metadata: {name: api}
spec:
  containers:
    - envFrom:
        - secretRef: {name: first}
        - configMapRef: {name: second}`,
  });
  const checkSettings = async (dialog, label, lines) => {
    const group = dialog.locator('details').filter({hasText:label});
    await group.locator('summary').click();
    assert.equal(await group.locator('strong').textContent(), '2');
    const links = await group.getByRole('link').evaluateAll(nodes => nodes.map(n => n.href));
    assert.deepEqual(links.map(url => new URLSearchParams(new URL(url).hash.slice(1)).get('line')), lines);
  };
  const dialog = await coverage(page);
  await checkSettings(dialog, 'Compose env_file', ['4', '5']);
  await dialog.getByText('Unsupported pass-through name', {exact:true}).click();
  await dialog.getByRole('link', {name:/compose\.yaml.*line 7/}).waitFor();
  await dialog.getByText('Unsupported Compose declaration', {exact:true}).click();
  await dialog.getByRole('link', {name:/compose\.yaml.*line 6/}).waitFor();
  assert.doesNotMatch(await dialog.textContent(), /Missing variable binding|No destination in this selection/);
  await click('Close coverage');
  await switchMap(page,'Discovery method','kubernetes');
  await checkSettings(await coverage(page), 'Kubernetes envFrom', ['7', '8']);
});

test('empty Kubernetes coverage separates oversized files, unsupported resources and invalid YAML', async t => {
  const {page} = await fixture(t, {
    'k8s/big.yaml':'#' + 'a'.repeat(1024*1024),
    'k8s/bad.yaml':'broken: [',
  });
  await page.setViewportSize({width:390,height:800});
  await switchMap(page,'Discovery method','kubernetes');
  await page.locator('#empty').waitFor();
  const dialog = await coverage(page);
  await dialog.getByText('File exceeds 1 MiB',{exact:true}).click();
  await dialog.getByText('k8s/big.yaml',{exact:true}).waitFor();
  await dialog.getByText('Invalid YAML',{exact:true}).waitFor();
  await dialog.getByText('Unsupported Kubernetes resource',{exact:true}).waitFor();
  assert.doesNotMatch(await dialog.innerText(), /hidden pair|matching pairs/);
  assert.equal(await dialog.evaluate(n => n.scrollWidth <= n.clientWidth), true);
});

test('rejected inputs show the competing declarations and clear them on scope change', async t => {
  const {page, click} = await fixture(t, {
    'broken/compose.yaml':'services:\n  cart: {}\n  cart: {}',
  });
  await switchMap(page,'Compose file',{label:'broken/compose.yaml'});
  await page.getByRole('alert').getByText(/Duplicate service name/).waitFor();
  const dialog = await coverage(page);
  await dialog.getByText('Conflicting declarations',{exact:true}).click();
  assert.equal(await dialog.getByRole('link',{name:/broken\/compose\.yaml.*line [23]/}).count(), 2);
  await click('Close coverage');
  await switchMap(page,'Compose file',{label:'compose.yaml'});
  await page.getByRole('button',{name:'Focus worker'}).waitFor();
  await coverage(page);
  assert.doesNotMatch(await dialog.textContent(), /Conflicting|broken\/compose/);
});

test('an empty folder that gains resources starts with all relationships visible', async t => {
  const {page, click, root} = await fixture(t);
  await switchMap(page,'Discovery method','kubernetes');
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
  await connectionType(page).waitFor();
  assert.equal(await connectionType(page).inputValue(), 'all');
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
