import { mapFormat } from './architecture-controls.mjs';
import {after, before, test} from 'node:test';
import assert from 'node:assert/strict';
import {browser, buildHost, startHost, workspace} from './support.mjs';

let chrome;
before(async () => {
  if (!process.argv.includes('--no-build')) buildHost();
  chrome = await browser({desktopBus:false});
});
after(async () => chrome?.close());

async function open(t, files, width=1280) {
  const input = await workspace({files});
  const host = await startHost(input, 1);
  const page = await chrome.newPage({viewport:{width,height:800}});
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.setDefaultTimeout(4000);
  t.after(async () => {
    await page.close();
    await host.close();
    await input.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(host.url + '/architecture');
  const button = name => page.getByRole('button',{name,exact:typeof name==='string'});
  const graph = page.getByRole('region',{name:'Connections'});
  await graph.waitFor();
  return {page,button,graph};
}

const shop = {
  'compose.yaml': `services:
  gateway:
    build: ./web
    depends_on: [orders]
    environment: {ORDERS_URL: "http://orders:5000"}
  orders: {build: ./api}
  isolated: {}
`,
  'web/main.go': 'package main\nfunc main(){ host := os.Getenv("ORDERS_URL"); http.Get(host + "/active") }',
  'api/routes.py': '@router.get("/active")\ndef active(): pass',
};

test('the first connection offers both reasons and a direct path to matching code',async t=>{
  const {page,button,graph} = await open(t,shop);
  const details = page.getByRole('region',{name:'Source evidence'});
  assert.equal(await details.isVisible(),false);
  assert.equal(await button('Same service on other maps').isVisible(),false);
  assert.equal(await button('Find messages').isVisible(),false);
  const edge = button('gateway to orders');
  assert.equal(await edge.innerText(),'Dependency + address');
  await edge.press('Enter');
  await details.getByText(/depends_on/).first().waitFor();
  await details.getByText(/ORDERS_URL/).first().waitFor();
  assert.ok(await details.evaluate(el=>el.contains(document.activeElement)));
  assert.ok(await button('Find matching calls').isVisible(), 'the address is ready to search on first selection');
  await button('Find matching calls').click();
  await details.getByText(/http.Get/).waitFor();
  await details.getByText(/@router.get/).waitFor();
  assert.equal(await page.getByLabel('Client folder').isVisible(),false);
  await page.keyboard.press('Escape');
  assert.ok(await edge.evaluate(el=>document.activeElement===el));
  assert.equal(await details.isVisible(),false);
  await edge.press('Enter');
  await details.getByText(/http.Get/).waitFor();
  await button('Explore isolated').click();
  assert.equal(await details.getByText(/http.Get/).isVisible(),false);
  await button('Overview').click();
  await details.getByText(/http.Get/).waitFor();
  await graph.getByRole('button',{name:'Explore gateway'}).click();
  await button('Manage source').click();
  await button('Preview web/').click();
  const dialog = page.getByRole('dialog');
  await dialog.getByText(/http.Get/).waitFor();
  await dialog.getByRole('button',{name:'Edit selection'}).click();
  await dialog.getByRole('button',{name:'Add api'}).waitFor();
  await page.keyboard.press('Escape');
  await button('Manage source').click();
  await button('Choose source').click();
  await dialog.getByRole('button',{name:'Save & view code'}).waitFor();
});

test('keyboard access to a busy summary does not traverse every row',async t=>{
  const {page,button,graph} = await open(t,{'compose.yaml':'services:\n  sink: {}\n'+
    Array.from({length:100},(_,i)=>'  worker'+i+': {depends_on: [sink]}').join('\n')});
  const skip = page.getByRole('link',{name:'Skip to map'});
  assert.ok(await skip.isVisible(), 'keyboard users can bypass the list');
  await page.keyboard.press('Tab');
  assert.ok(await skip.evaluate(el=>el===document.activeElement));
  await page.keyboard.press('Enter');
  assert.ok(await graph.evaluate(el=>el===document.activeElement));
  const search=page.getByRole('searchbox',{name:'Find service'});
  await search.focus();
  await page.keyboard.press('ArrowDown');
  await page.keyboard.press('ArrowDown');
  assert.ok(await button('Focus worker0').evaluate(el=>el===document.activeElement));
  for(let n=0;n<20 && !await graph.evaluate(el=>el===document.activeElement);n++) await page.keyboard.press('Tab');
  assert.ok(await graph.evaluate(el=>el===document.activeElement));
});

test('narrow Kubernetes map distinguishes both ends and brings the matching labels into view',async t=>{
  const {page,button,graph}=await open(t,{'k8s/orders.yaml':`apiVersion: v1
kind: Service
metadata: {name: orders}
spec: {selector: {app: shop}}
---
apiVersion: v1
kind: Pod
metadata: {name: orders, labels: {app: shop}}`},390);
  assert.ok((await graph.boundingBox()).y<400);
  await mapFormat(page).selectOption('diagram');
  await button('orders · default/Service to orders · default/Pod').click();
  const details=page.getByRole('region',{name:'Source evidence'});
  await page.getByText(/Service orders → Pod orders/).waitFor();
  await details.getByText(/selector:/).first().waitFor();
  assert.ok((await details.boundingBox()).y<600);
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
});

test('both map controls have room for their selected labels on a phone', async t => {
  const {page} = await open(t, shop, 390);
  for (const name of ['Map format', 'Connection type']) {
    const fits = await page.getByRole('combobox',{name}).evaluate(select => {
      const context = document.createElement('canvas').getContext('2d');
      context.font = getComputedStyle(select).font;
      return select.clientWidth > context.measureText(select.selectedOptions[0].text).width;
    });
    assert.ok(fits, name);
  }
});

test('Map tools stays on screen when the header wraps',async t=>{
  const {page} = await open(t,shop);
  await page.getByText('Map tools',{exact:true}).click();
  const menu = page.locator('#map-tools > div');
  for (const width of [761,780,800,820,850,900,1024,390]) {
    await page.setViewportSize({width,height:800});
    const box = await menu.boundingBox();
    assert.ok(box.x>=0 && box.x+box.width<=width, 'menu at '+width+'px');
  }
  await page.getByRole('button',{name:'Configuration',exact:true}).click();
  await page.getByRole('dialog',{name:'Map configuration'}).waitFor();
});

test('suggested folder and adjacent service controls never overlap',async t=>{
  const {page,button} = await open(t, shop);
  await button('Focus gateway').click();
  for(const width of [940,980,1000,1024,1050,1100,1140,1180,1220,1280,390]){
    await page.setViewportSize({width,height:800});
    const controls = [button('Preview declaration'),page.getByRole('link',{name:'Open declaration'}),
      page.getByRole('link',{name:'Browse source'}),button('Manage source')];
    const boxes=await Promise.all(controls.map(control=>control.boundingBox()));
    for(const [i,a] of boxes.entries()){
      assert.ok(a.x>=0 && a.x+a.width<=width, 'offscreen control at '+width+'px');
      for(const b of boxes.slice(i+1)){
        assert.ok(a.x+a.width<=b.x || b.x+b.width<=a.x || a.y+a.height<=b.y || b.y+b.height<=a.y,
          'overlapping controls at '+width+'px');
      }
    }
  }
});
