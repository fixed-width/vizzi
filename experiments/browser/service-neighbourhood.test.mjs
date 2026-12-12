import {after, before, test} from 'node:test';
import assert from 'node:assert/strict';
import {browser, buildHost, paint, startHost, workspace} from './support.mjs';

const compose = `services:
  gateway:
    build: ./edge
    depends_on: [cart, mail]
    environment: {CART_URL: "http://cart", OTHER: "http://cart:1234"}
  cart:
    build: ./orders
    depends_on: [cache]
  mail:
    depends_on: [db]
  cache:
    depends_on: [cart]
  db: {}
  detached: {}
`;
const groups = Array.from({length:12}, (_, i) => {
  const name = 'api-' + String(i).padStart(2, '0');
  return ['  ' + name + ': {}', ...Array.from({length:4}, (_, j) =>
    '  client-' + name + '-' + j + ': {environment: {URL: "http://' + name + '"}}')].join('\n');
});
const large = `services:
  z-client:
    depends_on: [api-11]
    environment: {URL: "http://api-11"}
${groups.join('\n')}
`;
const manifests = `apiVersion: apps/v1
kind: Deployment
metadata: {name: gateway, namespace: sales}
spec:
  template:
    spec:
      containers:
        - name: web
          env: [{name: CART_URL, value: "http://cart:8080"}]
---
apiVersion: v1
kind: Service
metadata: {name: cart, namespace: sales}
spec: {selector: {app: basket}}
---
apiVersion: apps/v1
kind: Deployment
metadata: {name: cart, namespace: sales}
spec:
  template:
    metadata: {labels: {app: basket}}
---
apiVersion: apps/v1
kind: Deployment
metadata: {name: cart, namespace: stage}
spec:
  template:
    metadata: {labels: {app: basket}}
`;

let chrome, input, host;
before(async () => {
  if (!process.argv.includes('--no-build')) buildHost();
  input = await workspace({files:{
    'compose.yaml': compose, 'k8s/local/app.yaml': manifests,
    'large/compose.yaml': large,
    'edge/main.go':'package main\nfunc main() {}', 'orders/api.py':'def check(): pass',
  }});
  host = await startHost(input, 1);
  chrome = await browser({desktopBus:false});
});
after(async () => { await chrome?.close(); await host?.close(); await input?.close(); });

async function open(t) {
  const page = await chrome.newPage({viewport:{width:1100, height:830}});
  page.setDefaultTimeout(5000);
  const errors = [];
  page.on('pageerror', e => errors.push(e.message));
  t.after(async () => { await page.close(); assert.deepEqual(errors, []); });
  await page.goto(host.url + '/architecture');
  const button = name => page.getByRole('button', {name, exact:true});
  const enter = name => page.getByRole('button', {name, exact:true, disabled:false}).press('Enter');
  const node = name => button('Explore ' + name);
  const graph = page.getByRole('region', {name:'Connections'});
  const camera = () => graph.evaluate(region => ({
    left:region.scrollLeft, top:region.scrollTop,
    positions:[...region.querySelectorAll('.node')].map(el => el.getBoundingClientRect().toJSON()),
  }));
  await button('Overview').waitFor();
  return {page, graph, button, node, enter, camera};
}

async function largeMap(t) {
  const view = await open(t);
  await view.page.getByLabel('Compose file').selectOption({label:'large/compose.yaml'});
  await view.button('Focus api-05').waitFor();
  return view;
}

test('automatic zoom keeps the focused neighbourhood visible when evidence takes vertical space', async t => {
  const {page, graph, enter, node} = await largeMap(t);
  await enter('Focus api-05');
  const before = await graph.boundingBox();
  await enter('client-api-05-0 to api-05');
  await page.getByRole('article', {name:'api-05', exact:true}).getByText(/api-05: /).first().waitFor();
  await paint(page);
  const after = await graph.boundingBox();
  assert.equal(after.width, before.width);
  assert.ok(after.height < before.height);
  const focus = await node('api-05').boundingBox();
  assert.ok(focus.y >= after.y && focus.y + focus.height <= after.y + after.height,
    'the focus stays in the reduced viewport');
});

test('a different occurrence in a branch leaves the original table evidence and bottom row intact', async t => {
  const {page, graph, enter, node, camera} = await largeMap(t);
  await enter('Overview');
  await enter('Table');
  await enter('z-client to api-11');
  const occurrence = page.getByRole('combobox', {name:'Written reference'});
  await occurrence.selectOption({index:1});
  await page.getByRole('article', {name:'z-client'}).getByText(/URL: /).first().waitFor();
  await page.getByRole('article', {name:'api-11',exact:true}).getByText(/api-11: /).first().waitFor();
  await page.getByLabel('Client folder').fill('edited-scope');
  await node('z-client').focus();
  await graph.evaluate(g => { g.scrollTop = g.scrollHeight; });
  await paint(page);
  const before = await camera();
  assert.ok(before.top > 0);
  await page.keyboard.press('Enter');
  await occurrence.selectOption({index:0});
  await page.getByRole('article', {name:'z-client'}).getByText(/depends_on/).first().waitFor();
  const reads = [];
  page.on('request', request => { if (request.url().includes('/api/window?')) reads.push(request.url()); });
  await enter('Overview');
  await page.getByRole('article', {name:'z-client'}).getByText(/URL: /).first().waitFor();
  await paint(page);
  assert.equal(await occurrence.evaluate(n => n.selectedIndex), 1);
  assert.deepEqual(await camera(), before);
  assert.equal(await page.getByLabel('Client folder').inputValue(), 'edited-scope');
  assert.deepEqual(reads, []);
});

test('collapsing keeps the direction and relationship filters', async t => {
  const {page, button, enter} = await open(t);
  await enter('Focus gateway');
  await enter('Startup order');
  const direction = page.getByLabel('Direction');
  await direction.selectOption('out');
  await enter('Explore cart');
  await enter('Collapse branches');
  assert.equal(await direction.inputValue(), 'out');
  assert.equal(await button('Startup order').getAttribute('aria-pressed'), 'true');
  assert.equal(await button('gateway to cart').count(), 0);
  assert.equal(await button('cache to cart').count(), 0);
  assert.equal(await button('cart to cache').count(), 1);
});

for (const origin of ['Focused service', 'Revisit client-api-05-0 → api-05 · Address']) {
  test('return restores keyboard focus to ' + origin, async t => {
    const {page, enter, graph, button} = await largeMap(t);
    await enter('Focus api-05');
    await enter('client-api-05-0 to api-05');
    await page.getByRole('article', {name:'api-05',exact:true}).getByText(/api-05: /).first().waitFor();
    await enter('Overview');
    await enter('Table');
    await graph.evaluate(g => { g.scrollTop = g.scrollHeight; });
    const top = await graph.evaluate(g => g.scrollTop);
    await enter(origin);
    await enter('Overview');
    await paint(page);
    assert.equal(await graph.evaluate(g => g.scrollTop), top);
    assert.equal(await button(origin).evaluate(n => n === document.activeElement), true);
  });
}

test('closing the tab that opened a branch discards its saved preview and gives Overview focus', async t => {
  const {page, enter, button} = await open(t);
  await enter('Focus gateway');
  await enter('gateway to cart');
  const pair = 'gateway → cart · Mixed × 3';
  await enter('Overview');
  await enter('Revisit ' + pair);
  await page.getByRole('combobox', {name:'Written reference'}).selectOption({index:1});
  await enter('Close ' + pair);
  await enter('Overview');
  assert.equal(await page.getByRole('article').count(), 0);
  assert.equal(await button('Revisit ' + pair).count(), 0);
  assert.equal(await button('Overview').evaluate(n => n === document.activeElement), true);
});

test('expand two branches without moving the first and inspect a declaration by keyboard', async t => {
  const {page, button, node, enter} = await open(t);
  await enter('Overview');
  await node('gateway').focus();
  const original = await node('gateway').boundingBox();
  await enter('Explore gateway');
  assert.equal(await node('detached').count(), 0);
  assert.equal(await node('cache').count(), 0);
  assert.match(await node('cart').getAttribute('aria-description'), /Expand/);
  assert.match(await page.locator('#declaration').innerText(), /Suggested folder · edge/);
  assert.equal(await page.locator('#count').innerText(), '0 incoming · 2 outgoing');
  const initial = await node('gateway').boundingBox();
  await enter('Explore cart');
  assert.equal(await page.locator('#count').innerText(), '2 incoming · 1 outgoing');
  assert.equal(await node('mail').count(), 1);
  assert.deepEqual(await node('gateway').boundingBox(), initial);
  assert.equal(await node('cache').count(), 1);
  assert.equal(await button('cart to cache').count(), 1);
  assert.equal(await button('cache to cart').count(), 1);
  assert.match(await page.locator('#declaration').innerText(), /orders/);
  assert.match(await page.getByRole('link', {name:'Open declaration'}).getAttribute('href'), /line=6$/);
  const cart = await node('cart').boundingBox();
  await enter('Explore mail');
  assert.deepEqual(await node('cart').boundingBox(), cart);
  assert.equal(await node('db').count(), 1);
  assert.doesNotMatch(await node('db').getAttribute('aria-description'), /Expand/);
  assert.equal(await node('cache').count(), 1);
  assert.equal(await button('gateway to cart').count(), 1);
  await enter('Preview declaration');
  const dialog = page.getByRole('dialog');
  await dialog.getByText(/mail:/).waitFor();
  await page.keyboard.press('Escape');
  await dialog.waitFor({state:'hidden'});
  assert.equal(await node('cache').count(), 1);
  await enter('cart to cache');
  await page.getByRole('article', {name:'cart',exact:true}).getByText(/depends_on: \[cache\]/).waitFor();
  await enter('Focus detached');
  assert.equal(await node('cache').count(), 0);
  await enter('Revisit cart → cache · Startup');
  assert.equal(await node('db').count(), 1);
  assert.equal(await node('cache').count(), 1);
  await node('mail').focus();
  await page.keyboard.press('Escape');
  await paint(page);
  assert.deepEqual(await node('gateway').boundingBox(), original);
  assert.equal(await node('detached').count(), 1);
});

test('returning restores the diagram camera, filters, selected reference and verified pin', async t => {
  const {page, graph, button, node, enter, camera} = await open(t);
  await enter('Overview');
  await enter('Addresses');
  await enter('gateway to cart');
  const occurrence = page.getByRole('combobox', {name:'Written reference'});
  await occurrence.selectOption({index:1});
  await enter('Pin gateway');
  const pinned = page.getByRole('article', {name:'Pinned gateway'});
  await pinned.getByText(/CART_URL/).waitFor();
  const original = await pinned.locator('pre').innerText();
  await enter('Zoom in');
  await enter('Zoom in');
  await graph.evaluate(g => {g.scrollLeft = 28; g.scrollTop = 12;});
  await node('gateway').focus();
  await paint(page);
  const before = await camera();
  assert.ok(before.left > 0);
  await page.keyboard.press('Enter');
  await enter('Startup order');
  await enter('Explore cart');
  await enter('cart to cache');
  await enter('Pin cart');
  await page.getByRole('article', {name:'Pinned cart'}).waitFor();
  await page.getByLabel('Direction').selectOption('out');
  const requests = [];
  page.on('request', r => { if (r.url().includes('/api/')) requests.push(r.url()); });
  await enter('Overview');
  await paint(page);
  assert.equal(await button('Addresses').getAttribute('aria-pressed'), 'true');
  assert.equal(await button('gateway to cart').getAttribute('aria-pressed'), 'true');
  assert.equal(await occurrence.evaluate(n => n.selectedIndex), 1);
  await pinned.getByText(/CART_URL/).waitFor();
  assert.equal(await pinned.locator('pre').innerText(), original);
  assert.deepEqual(await camera(), before);
  assert.equal(await node('gateway').evaluate(n => n === document.activeElement), true);
  assert.deepEqual(requests, []);
});

test('fit covers the open branches and a narrow viewport keeps the active service visible', async t => {
  const {page, graph, button, node, enter} = await open(t);
  await enter('Overview');
  await enter('Explore gateway');
  await enter('Explore cart');
  await enter('Explore mail');
  await enter('Fit');
  await paint(page);
  const inView = () => graph.evaluate(g => {
    const area = g.getBoundingClientRect();
    return [...g.querySelectorAll('.node')].filter(n => {
      const box = n.getBoundingClientRect();
      return box.left >= area.left && box.right <= area.right && box.top >= area.top && box.bottom <= area.bottom;
    }).map(n => n.dataset.service).sort();
  });
  assert.deepEqual(await inView(), ['cache', 'cart', 'db', 'gateway', 'mail']);
  await page.setViewportSize({width:390,height:800});
  await paint(page);
  assert.ok((await inView()).includes('mail'));
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
  await enter('Collapse branches');
  assert.equal(await node('cache').count(), 0);
  assert.equal(await node('db').count(), 1);
  await page.getByLabel('Direction').selectOption('in');
  assert.equal(await button('gateway to mail').count(), 1);
  assert.equal(await node('db').count(), 0);
  await enter('Addresses');
  assert.equal(await node('mail').count(), 1);
  await page.getByText(/No matching connections/).waitFor();
});

test('a Kubernetes address expands to selectors in its own namespace and returns to the table', async t => {
  const {page, button, node, enter} = await open(t);
  await page.getByLabel('Discovery method').selectOption('kubernetes');
  await button('Selectors').waitFor();
  const gateway = 'gateway · sales/Deployment';
  const service = 'cart · sales/Service';
  const cart = 'cart · sales/Deployment';
  await enter('Overview');
  await enter('Table');
  await enter('Explore ' + gateway);
  assert.equal(await node(cart).count(), 0);
  await enter('Explore ' + service);
  assert.equal(await node(gateway).count(), 1);
  assert.equal(await node(cart).count(), 1);
  assert.equal(await node('cart · stage/Deployment').count(), 0);
  await enter(service + ' to ' + cart);
  await page.getByRole('article', {name:cart, exact:true}).getByText(/app: basket/).waitFor();
  await enter('Explore ' + cart);
  const declaration = page.getByRole('link', {name:'Open declaration', exact:true});
  assert.match(await declaration.getAttribute('href'), /line=18$/);
  const [browse] = await Promise.all([page.waitForEvent('popup'), declaration.press('Enter')]);
  await browse.locator('#file-title').getByText('k8s/local/app.yaml', {exact:true}).waitFor();
  await browse.close();
  await enter('Preview declaration');
  await page.getByRole('dialog').getByText(/name: cart, namespace: sales/).waitFor();
  await page.keyboard.press('Escape');
  await enter('Overview');
  assert.equal(await page.getByRole('table').count(), 1);
  assert.equal(await node(gateway).evaluate(n => n === document.activeElement), true);
  assert.equal(await node('cart · stage/Deployment').count(), 1);
  await enter('Explore ' + gateway);
  await enter('Explore ' + service);
  await page.getByLabel('Discovery method').selectOption('compose');
  await button('Startup order').waitFor();
  await enter('Overview');
  assert.equal(await button('Diagram').getAttribute('aria-pressed'), 'true');
});
