import { mapFormat, mapTool, reasons } from './architecture-controls.mjs';
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, startHost, workspace } from './support.mjs';

let chrome;
before(async () => {
  if (!process.argv.includes('--no-build')) buildHost();
  chrome = await browser({desktopBus:false});
});
after(async () => chrome?.close());

async function fixture(t, files, width = 1280) {
  const input = await workspace({files});
  const host = await startHost(input, 1);
  const page = await chrome.newPage({viewport:{width, height:820}});
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.setDefaultTimeout(5000);
  t.after(async () => {
    await page.close();
    await host.close();
    await input.close();
    assert.deepEqual(errors, []);
  });
  const click = name => page.getByRole('button', {name,exact:true}).click();
  const dialog = page.getByRole('dialog');
  const results = dialog.getByRole('region', {name:'Source results'});
  const preview = dialog.getByRole('region', {name:'Source preview'});
  const roots = dialog.getByRole('region', {name:'Selected source'});
  const choose = async name => {
    await click('Focus ' + name);
    await click('Manage source');
    await page.getByRole('button',{name:/^(Choose source|View code)$/}).click();
  };
  await page.goto(host.url + '/architecture');
  await page.locator('#systems:enabled').waitFor();
  assert.equal(await page.getByRole('button', {name:'Open application'}).count(), 0);
  return {page, click, dialog, results, preview, roots, choose, root:input.root};
}

const scripts = {
  'service/router.py':"@api.get('/left')\ndef first():\n    shared()\n    write()\n@api.get('/right')\ndef second():\n    shared()\n    remove()\ndef shared(): pass",
  'service/actions.py':"def write():\n    store()\ndef store():\n    db.query('select')\ndef remove():\n    bus.publish('gone')",
};

test('following calls keeps the next action in one place and lets the reader pick a handler',async t=>{
  const {page,dialog,choose,click}=await fixture(t,{
    'compose.yaml':'services: {api: {build: ./service, depends_on: [db]}, db: {}}',...scripts,
  });
  const next=dialog.getByRole('button',{name:'Follow calls',exact:true});
  await choose('api');
  const save=await dialog.getByRole('button',{name:'Save & view code'}).boundingBox();
  const samePlace=async()=>{
    const box=await next.boundingBox();
    assert.ok(Math.abs(box.x+box.width-save.x-save.width)<5);
    assert.ok(Math.abs(box.y-save.y)<12);
  };
  await click('Save & view code');
  await samePlace();
  await next.click();
  const entries=dialog.getByRole('region',{name:'Component evidence'});
  await entries.getByLabel('Filter entry points').waitFor();
  assert.equal(await dialog.getByRole('region',{name:'Possible operation'}).count(),0);
  await entries.getByRole('button',{name:/^Inspect Handler registration .*second/}).click();
  await samePlace();
  await next.click();
  const path=dialog.getByRole('region',{name:'Possible operation'});
  await path.getByRole('button',{name:/^Step .*remove/}).click();
  await path.locator('.reference-line').getByText(/def remove/).first().waitFor();
  assert.doesNotMatch(await path.locator('.trace-steps').innerText(),/write/);
  await page.setViewportSize({width:390,height:820});
  assert.ok(await dialog.evaluate(el=>el.scrollWidth<=el.clientWidth));
  await click('Back to entry points');
  await entries.locator('.reference-line').getByText(/right/).first().waitFor();
  await click('Back to source');
  await next.waitFor();
  assert.ok(await dialog.evaluate(el=>el.scrollWidth<=el.clientWidth));
});

test('a selection without entry points offers a way back to the files',async t=>{
  const {dialog,choose,click}=await fixture(t,{
    'compose.yaml':'services: {api: {build: ./service, depends_on: [db]}, db: {}}',
    'service/utils.py':'def _internal(): pass',
  });
  await choose('api');
  await click('Save & view code');
  await click('Follow calls');
  await dialog.getByText(/No entry points found/).waitFor();
  assert.equal(await dialog.getByRole('button',{name:'Follow calls'}).count(),0);
  await click('Back to source');
  await dialog.getByRole('button',{name:'Preview service/utils.py'}).waitFor();
});
async function serviceTrace(t, files, width) {
  const f=await fixture(t,{'compose.yaml':'services: {api: {depends_on: [db]}, db: {}}',...files},width);
  await f.choose('api');
  await f.click('Add service');
  await f.click('Save & view code');
  await f.click('Code structure');
  await f.click('Entry points');
  return f;
}

test('follow a single handler without joining its sibling through a shared module',async t=>{
  const {page,click,dialog}=await serviceTrace(t,scripts);
  const evidence=dialog.getByRole('region',{name:'Component evidence'});
  await evidence.getByLabel('Filter entry points').selectOption('handler');
  await evidence.locator('.reference-line').getByText(/left/).first().waitFor();
  const boxes=()=>dialog.locator('#component-diagram .node').evaluateAll(nodes=>nodes.map(n=>n.getBoundingClientRect().toJSON()));
  const before=await boxes();
  await click('Follow operation');
  const trace=dialog.getByRole('region',{name:'Possible operation'});
  await trace.getByRole('button',{name:/^Step .*write/}).click();
  assert.doesNotMatch(await trace.locator('.trace-steps').innerText(),/remove|second|publication/i);
  assert.match(await trace.locator('.trace-steps').innerText(),/data access/i);
  await trace.locator('.reference-line').getByText(/write/).first().waitFor();
  await click('Show declaration');
  await trace.locator('.reference-line').getByText(/def write/).first().waitFor();
  assert.deepEqual(await boxes(),before);
  await click('Back to evidence');
  assert.equal(await evidence.getByLabel('Filter entry points').inputValue(),'handler');
  await evidence.locator('.reference-line').getByText(/left/).first().waitFor();
  await click('Interactions');
  await evidence.getByLabel('Filter interactions').selectOption('publication');
  await click('Follow operation');
  await trace.getByText(/Handler registration/).first().waitFor();
  assert.match(await trace.locator('.trace-steps').innerText(),/second/);
  assert.doesNotMatch(await trace.locator('.trace-steps').innerText(),/first|shared/);
  assert.equal(await page.locator('#component-diagram .on-path').count()>0,true);
});

test('operation branches keep a gap, a cycle, and the original choice on return',async t=>{
  const {click,dialog}=await serviceTrace(t,{
    'service/root.js':'export function start(){ task(); }',
    'service/a.js':'function task(){ recurse(); } function recurse(){ recurse(); }',
    'service/b.ts':'function task(){ db.query("ok"); }',
  },390);
  await click('Follow operation');
  const trace=dialog.getByRole('region',{name:'Possible operation'});
  await trace.getByRole('button',{name:/^Step .*task/}).click();
  await trace.getByRole('button',{name:/^Follow task .*a.js/}).click();
  await trace.getByText(/cycle/i).first().waitFor();
  await click('Previous branch');
  await trace.getByRole('button',{name:/^Follow task .*b.ts/}).click();
  await trace.getByText(/data access/i).first().waitFor();
  assert.equal(await dialog.evaluate(d=>d.scrollWidth<=d.clientWidth),true);
});

test('Explore keeps the exact helper and returns to the same branch, with every shared role available', async t=>{
  const {page,click,dialog,choose}=await fixture(t,{
    'compose.yaml':'services: {one: {build: ./service, depends_on: [two]}, two: {build: ./service}, three: {build: ./service}}',...scripts,
  });
  for(const role of ['one','two','three']){
    await choose(role); await click('Save & view code');
    if(role!=='three')await click('Close implementation');
  }
  await click('Code structure');await click('Entry points');
  await dialog.getByLabel('Filter entry points').selectOption('handler');
  await click('Follow operation');
  const trace=dialog.getByRole('region',{name:'Possible operation'});
  await trace.getByRole('button',{name:/^Step .*write/}).click();
  const launch=trace.getByRole('link',{name:'Open in Explore'});
  const [explore]=await Promise.all([page.waitForEvent('popup'),launch.click()]);
  explore.setDefaultTimeout(8000);
  await explore.locator('[data-view][data-name=write] .code-line').first().waitFor();
  await explore.getByRole('button',{name:'Actions for store',exact:true}).click({modifiers:['Control']});
  await explore.locator('[data-view][data-name=store] .code-line').first().waitFor();
  await explore.getByRole('button',{name:'Actions for write bubble'}).click();
  await explore.getByText('Find in Architecture',{exact:true}).click();
  const associations=explore.getByRole('dialog',{name:'Architecture locations'});
  for(const role of ['one','two','three'])await associations.getByRole('button',{name:new RegExp('^Open '+role+' ·')}).waitFor();
  await explore.keyboard.press('Escape');
  await explore.getByRole('button',{name:'Return to Architecture'}).click();
  await page.bringToFront();
  assert.match(await trace.locator('.trace-steps [aria-pressed=true]').first().innerText(),/write/);
  const [source]=await Promise.all([page.waitForEvent('popup'),trace.getByRole('link',{name:'Open in Browse'}).click()]);
  source.setDefaultTimeout(8000);
  await source.getByRole('button',{name:'Find in Architecture'}).click();
  await source.getByRole('button',{name:/^Open one ·/}).click();
  await page.bringToFront();
  await dialog.getByText('Code structure · one',{exact:true}).waitFor();
  await dialog.getByRole('region',{name:'Component diagram'}).waitFor();
});

const system = {
 'compose.yaml':'services:\n  shop: {build: ./shop, environment: {CART: "http://cart"}}\n  cart: {build: ./cart, environment: {ALERTS: "alerts:9090"}}\n  alerts: {build: ./alerts}',
 'shop/app.go':'package shop\nfunc Load(){ http.Get("http://cart/start"); http.Get("http://cart/missing") }',
 'cart/api.rs':'#[get("/start")]\nfn accept(){ helper(); }\n#[get("/missing")]\nfn unrelated() {}\nfn helper(){ let addr=std::env::var("ALERTS"); let client = NotifyClient::new(addr); client.send(req); client.stop(req); }',
 'alerts/handler.py':'class NotifyServicer:\n    def Send(self,req): return record()\n    def Stop(self,req): pass\ndef record(): pass',
 'notify.proto':'syntax = "proto3"; package demo; service Notify { rpc Send(Request) returns (Reply); rpc Stop(Request) returns (Reply); }',
};

test('a mixed-language trail checks the middle handler, branches and restores both candidates and the pin', async t=>{
 const {page,click}=await fixture(t,system);
 await mapFormat(page).selectOption('diagram');
 await click('shop to cart');
 await click('Find matching calls');
 const picker=page.getByRole('combobox',{name:'Code candidate'});
 await picker.selectOption({index:1});
 await page.getByRole('button',{name:'Pin shop',exact:true}).click();
 await click('Start trail');
 await click('Next hop · cart to alerts');
 await click('Find matching calls');
 await picker.selectOption({index:0});
 await click('Add hop');
 const trail=page.getByRole('region',{name:'Operation trail'});
 await trail.getByText(/Possible path through cart/).waitFor();
  await click('Trace middle service');
  const selected=page.getByRole('region',{name:'Possible operation'}).locator('.trace-steps [aria-pressed=true]');
  await selected.getByText(/Selected client call .*send/i).first().waitFor();
  assert.doesNotMatch(await selected.innerText(),/Gap/);
  await click('Close implementation');
 await trail.getByRole('button',{name:/^Revisit hop .*shop.*start/}).click();
 assert.match(await picker.locator('option:checked').innerText(),/start/);
 await click('Next hop · cart to alerts');
 await page.getByText('Search folders',{exact:true}).filter({visible:true}).click();
 await click('Find matching calls');
 await picker.selectOption({index:1});
 await click('Add hop');
 assert.equal(await trail.getByRole('button',{name:/^Revisit hop/}).count(),3);
 await trail.getByRole('button',{name:/^Revisit hop .*Send/}).click();
 assert.match(await picker.locator('option:checked').innerText(),/Send/);
 await page.getByRole('article',{name:'Pinned shop'}).waitFor();
 await click('Trace handler');
 await page.getByRole('region',{name:'Possible operation'}).getByText(/record/).first().waitFor();
});

test('starting downstream and adding an unrelated incoming operation leaves a gap',async t=>{
 const {page,click}=await fixture(t,system);
 await mapFormat(page).selectOption('diagram');await click('cart to alerts');await click('Find matching calls');
 await page.getByRole('combobox',{name:'Code candidate'}).waitFor();
 await click('Start trail');await click('Previous hop · shop to cart');
 await click('Find matching calls');
 await page.getByRole('combobox',{name:'Code candidate'}).selectOption({index:0});
 await click('Add hop');
 await page.getByRole('region',{name:'Operation trail'}).getByText(/Gap in cart/).waitFor();
});

test('a newer capture leaves the original trace readable and blocks stale Explore handoffs',async t=>{
  const {page,root,click,dialog}=await serviceTrace(t,scripts);
  await dialog.getByLabel('Filter entry points').selectOption('handler');
  await click('Follow operation');
  const trace=dialog.getByRole('region',{name:'Possible operation'});
  await trace.getByRole('button',{name:/^Step .*write/}).click();
  await click('Show declaration');
  await trace.locator('.reference-line').getByText(/write/).first().waitFor();
  const link=trace.getByRole('link',{name:'Open in Explore'});
  const original=new URLSearchParams((await link.getAttribute('href')).split('#')[1]);
  let previous=original.get('snapshot');
  for(let n=0;n<4;n++){
    await writeFile(join(root,'revision.py'),'changed='+n);
    const before=previous;
    const deadline=Date.now()+10000;
    while(previous===before && Date.now()<deadline){
      await new Promise(resolve=>setTimeout(resolve,50));
      previous=(await (await page.request.get(new URL('/api/status',page.url()).href)).json()).snapshot;
    }
    assert.notEqual(previous,before);
  }
  await dialog.getByText(/New source is available/).waitFor();
  assert.equal(await link.count(),0);
  assert.match(await trace.locator('.reference-line').innerText(),/write/);
  await click('Trace incoming');
  await trace.getByText(/expired/i).waitFor();
  await click('Previous branch');
  assert.match(await trace.locator('.trace-steps [aria-pressed=true]').innerText(),/write/);
  await trace.locator('.reference-line').getByText(/def write/).first().waitFor();
});


test('a Kubernetes trail keeps the chosen workload and its selector as separate evidence', async t=>{
  const pod=(name,key,value)=>`apiVersion: v1
kind: Pod
metadata: {name: ${name}, labels: {app: cart}}
spec: {containers: [{name: worker, env: [{name: ${key}, value: "${value}"}]}]}`;
  const service=name=>'apiVersion: v1\nkind: Service\nmetadata: {name: '+name+'}';
  const {page,click,dialog}=await fixture(t,{
    'k8s/app.yaml':[pod('store','CART','http://cart').replace('app: cart','app: store'),
      service('cart')+'\nspec: {selector: {app: cart}}',pod('blue','ALERTS','alerts:9090'),
      pod('green','ALERTS','alerts:9090'),service('alerts')].join('\n---\n'),
    'shop/app.go':system['shop/app.go'],'cart/api.rs':system['cart/api.rs'],
    'alerts/handler.py':system['alerts/handler.py'],'notify.proto':system['notify.proto'],
  });
  const find=async (client,server)=>{
    await page.getByRole('textbox',{name:'Client folder'}).fill(client);
    await page.getByRole('textbox',{name:'Server folder'}).fill(server);
    await click('Find matching calls');
    await page.getByRole('combobox',{name:'Code candidate'}).waitFor();
  };
  await mapFormat(page).selectOption('diagram');
  await page.getByRole('button',{name:/^store .* to cart /}).first().click();
  await find('shop','cart');
  await page.getByRole('combobox',{name:'Code candidate'}).selectOption({index:1});
  await click('Trace handler');
  await dialog.getByRole('button',{name:/^Inspect green /}).waitFor();
  await dialog.getByRole('button',{name:/^Inspect blue /}).click();
  await dialog.locator('.trace-steps').getByText(/helper/).first().waitFor();
  await click('Close implementation');
  await click('Start trail');
  const trail=page.getByRole('region',{name:'Operation trail'});
  assert.equal(await trail.getByRole('button',{name:/^Next hop/}).count(),2);
  await trail.getByRole('button',{name:/^Next hop · blue /}).click();
  await find('cart','alerts');
  await click('Add hop');
  await trail.getByText(/Possible path through blue/).waitFor();
  await click('Trace middle service');
  await dialog.getByText(/^Code structure · blue /).first().waitFor();
  await dialog.locator('.trace-steps [aria-pressed=true]').getByText(/send/i).first().waitFor();
  await click('Close implementation');
  await click('Inspect workload selection');
  assert.match(await reasons(page).innerText(),/Pod labels/);
});

test('opening a peer from the traced exit carries that exact client into the next hop',async t=>{
  const {page,click,dialog}=await fixture(t,{
    ...system,
    'cart/api.rs':'#[get("/start")]\nfn accept(){ http::get("http://alerts/z"); http::get("http://alerts/a"); }',
    'alerts/handler.py':"@app.get('/a')\ndef first(): pass\n@app.get('/z')\ndef second(): pass",
  });
  await mapFormat(page).selectOption('diagram');
  await click('shop to cart');
  await click('Find matching calls');
  await click('Start trail');
  await click('Trace handler');
  await dialog.getByRole('button',{name:/^Step .*Network request/}).first().click();
  await dialog.getByRole('button',{name:/^Open peer alerts/}).click();
  await click('Find matching calls');
  await page.getByRole('combobox',{name:'Code candidate'}).waitFor();
  assert.match(await page.getByRole('combobox',{name:'Code candidate'}).locator('option:checked').innerText(),/GET .*z/);
  await click('Add hop');
  await page.getByText(/Possible path through cart/).waitFor();
});


test('Explore can locate the current handler in a temporary code search without claiming the role',async t=>{
  const {page,dialog,click,choose}=await fixture(t,system);
  await mapFormat(page).selectOption('diagram');
  await click('shop to cart');
  await click('Find matching calls');
  await page.getByRole('combobox',{name:'Code candidate'}).selectOption({index:1});
  await click('Trace handler');
  const trace=dialog.getByRole('region',{name:'Possible operation'});
  const [explore]=await Promise.all([page.waitForEvent('popup'),trace.getByRole('link',{name:'Open in Explore'}).click()]);
  explore.setDefaultTimeout(6000);
  await explore.getByRole('button',{name:'Actions for accept bubble'}).click();
  await explore.getByText('Find in Architecture',{exact:true}).click();
  await explore.getByRole('button',{name:/^Open cart · .*Temporary search folder/}).click();
  await page.bringToFront();
  await trace.locator('.trace-steps [aria-pressed=true]').getByText(/accept/).first().waitFor();
  await click('Close implementation');
  await choose('cart');
  await dialog.getByRole('button',{name:'Save & view code'}).waitFor();
});

async function startAtShop({click,page}) {
  await mapFormat(page).selectOption('diagram');
  await click('shop to cart');
  await click('Find matching calls');
  await page.getByRole('combobox',{name:'Code candidate'}).selectOption({index:1});
}

async function addSecondHop({click,page}) {
  await click('Start trail');
  await click('Next hop · cart to alerts');
  await click('Find matching calls');
  await click('Add hop');
  await page.getByRole('region',{name:'Operation trail'}).getByText(/Possible path through cart/).waitFor();
}

test('clearing a trail and starting again checks the middle service',async t=>{
  const f=await fixture(t,system);
  await startAtShop(f);
  await f.click('Start trail');
  await f.click('Clear operation trail');
  await addSecondHop(f);
});

test('a declaration elsewhere in the same file does not cover the handler or the next client',async t=>{
  const f=await fixture(t,system);
  const {click,choose,dialog,roots}=f;
  await choose('cart');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  await dialog.getByRole('button',{name:/^Use only unrelated · cart/}).click();
  await click('Save & view code');
  await click('Close implementation');
  await click('Overview');
  await startAtShop(f);
  await click('Trace handler');
  await dialog.locator('.trace-steps').getByText(/helper/).first().waitFor();
  assert.match(await roots.innerText(),/Temporary search folder/);
  await click('Close implementation');
  await addSecondHop(f);
});

test('a new variables file isolates Find code and role lookup before the picker opens',async t=>{
  const {click,choose,dialog,page,preview}=await fixture(t,system);
  await choose('shop');
  await click('Use only alerts');
  await click('Save & view code');
  const [browse]=await Promise.all([page.waitForEvent('popup'),preview.getByRole('link',{name:'Open in Browse'}).click()]);
  browse.setDefaultTimeout(5000);
  await page.bringToFront();
  await click('Close implementation');
  await click('Overview');
  await mapTool(page,'Configuration');
  await dialog.getByLabel('Variables file').setInputFiles({
    name:'new.env',mimeType:'text/plain',buffer:Buffer.from('CART=http://cart'),
  });
  await click('Apply configuration');
  await page.getByText(/Variables · new.env/).first().waitFor();
  await mapFormat(page).selectOption('diagram');
  await click('shop to cart');
  await page.getByText(/Search folders ·/).click();
  assert.equal(await page.getByRole('textbox',{name:'Client folder'}).inputValue(),'shop');
  await browse.getByRole('button',{name:'Find in Architecture'}).click();
  await browse.getByRole('dialog',{name:'Architecture locations'}).getByText(/No matching selection/).waitFor();
});

test('a failed role projection leaves matching roles usable with a coverage warning',async t=>{
  const {page,click,choose,preview}=await fixture(t,system);
  await choose('shop');
  await click('Use only .');
  await click('Save & view code');
  await click('Close implementation');
  await choose('cart');
  await click('Save & view code');
  const [browse]=await Promise.all([page.waitForEvent('popup'),preview.getByRole('link',{name:'Open in Browse'}).click()]);
  browse.setDefaultTimeout(5000);
  await page.route('**/api/architecture/components',route=>{
    const {roots,detail}=route.request().postDataJSON();
    if (roots[0].folder==='.' && detail?.kind==='locations') {
      return route.fulfill({status:400,body:'Too many files for the component map.'});
    }
    return route.continue();
  });
  await browse.getByRole('button',{name:'Find in Architecture'}).click();
  const locations=browse.getByRole('dialog',{name:'Architecture locations'});
  await locations.getByRole('button',{name:/^Open cart ·/}).waitFor();
  assert.match(await locations.innerText(),/incomplete|could not be checked/i);
  await locations.getByRole('button',{name:/^Open cart ·/}).click();
  await page.bringToFront();
  await page.getByRole('region',{name:'Component diagram'}).waitFor();
});

test('embedded Explore opens a handler in the workspace frame without popup permission',async t=>{
  const {page}=await fixture(t,system);
  const origin=new URL(page.url()).origin;
  await page.route(origin+'/editor-fixture',route=>route.fulfill({contentType:'text/html',
    body:'<iframe width="1200" height="780" src="/architecture" sandbox="allow-scripts allow-same-origin allow-forms allow-downloads"></iframe>'}));
  await page.route(url=>url.origin===origin && ['/architecture','/explore'].includes(url.pathname),async route=>{
    const response=await route.fetch();
    const headers=response.headers();
    headers['content-security-policy']=headers['content-security-policy'].replace(/; frame-ancestors [^;]+/,"; frame-ancestors 'self'");
    await route.fulfill({response,headers});
  });
  await page.goto(origin+'/editor-fixture');
  const frame=page.frameLocator('iframe');
  const click=name=>frame.getByRole('button',{name,exact:true}).click();
  await startAtShop({page:frame,click});
  await click('Trace handler');
  const link=frame.getByRole('link',{name:'Open in Explore'});
  await link.click();
  await frame.locator('[data-view][data-name=accept] .code-line').first().waitFor();
  assert.equal(page.context().pages().length,1);
  assert.equal(await frame.getByRole('button',{name:'Return to Architecture'}).count(),0);
});


test('an exact handler selection stays narrow but a client in another declaration uses the folder',async t=>{
  const f=await fixture(t,system);
  const {click,choose,dialog,roots}=f;
  await choose('cart');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  await dialog.getByRole('button',{name:/^Use only accept · cart/}).click();
  await click('Save & view code');
  await click('Close implementation');
  await click('Overview');
  await startAtShop(f);
  await click('Trace handler');
  await dialog.locator('.trace-steps').getByText(/accept/).first().waitFor();
  assert.match(await roots.innerText(),/accept · cart/);
  await click('Close implementation');
  await addSecondHop(f);
  await click('Trace middle service');
  await dialog.locator('.trace-steps').getByText(/Selected client call/).first().waitFor();
  assert.match(await roots.innerText(),/Temporary search folder/);
});

test('a single Kubernetes workload supplies the saved handler scope and configured peer',async t=>{
  const {page,click,dialog,roots}=await fixture(t,{
    'k8s/resources.yaml':`apiVersion: v1
kind: Pod
metadata: {name: store}
spec: {containers: [{name: store, env: [{name: CART, value: "http://cart"}]}]}
---
apiVersion: v1
kind: Service
metadata: {name: cart}
spec: {selector: {app: cart}}
---
apiVersion: v1
kind: Pod
metadata: {name: blue, labels: {app: cart}}
spec: {containers: [{name: worker, env: [{name: ALERTS, value: "http://alerts"}]}]}
---
apiVersion: v1
kind: Service
metadata: {name: alerts}`,
    'shop/app.go':system['shop/app.go'],
    'cart/api.rs':'#[get("/start")]\nfn accept(){ http::get("http://alerts/send"); }',
  });
  await page.getByRole('button',{name:/^Focus blue /}).click();
  await click('Manage source');
  await click('Choose source');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('files');
  await click('Add cart/api.rs');
  await click('Save & view code');
  await click('Close implementation');
  await click('Overview');
  await mapFormat(page).selectOption('diagram');
  await page.getByRole('button',{name:/^store .* to cart /}).first().click();
  await page.getByRole('textbox',{name:'Client folder'}).fill('shop');
  await page.getByRole('textbox',{name:'Server folder'}).fill('cart');
  await click('Find matching calls');
  await click('Trace handler');
  await dialog.getByRole('button',{name:/^Step .*Network request/}).click();
  assert.match(await roots.innerText(),/cart\/api.rs/);
  await dialog.getByRole('button',{name:/^Open peer alerts /}).click();
  await page.getByRole('button',{name:/^Revisit blue .*alerts/}).waitFor();
});

test('a different call in the selected folders keeps the unmatched exit warning visible', async t => {
  const {page,click,dialog} = await fixture(t,{
    ...system,
    'cart/api.rs':'#[get("/start")]\nfn accept(){ http::get("http://alerts/missing"); http::get("http://alerts/a"); }',
    'alerts/handler.py':"@app.get('/a')\ndef first(): pass",
  });
  await mapFormat(page).selectOption('diagram');
  await click('shop to cart');
  await click('Find matching calls');
  await click('Start trail');
  await click('Trace handler');
  await dialog.getByRole('button',{name:/^Step .*Network request/}).first().click();
  await dialog.getByRole('button',{name:/^Open peer alerts/}).click();
  await click('Find matching calls');
  const candidate = page.getByRole('combobox',{name:'Code candidate'});
  await candidate.waitFor();
  assert.match(await candidate.locator('option:checked').innerText(),/GET .*a/);
  const warning = page.getByText(/No match for the selected exit/).filter({visible:true});
  assert.ok(await warning.isVisible());
  assert.equal(await page.getByRole('textbox',{name:'Client folder'}).isVisible(),false);
  await click('Add hop');
  await click('Back to configuration');
  assert.equal(await warning.isVisible(),false);
  await page.getByRole('button',{name:/^Revisit hop .*GET .*a$/}).click();
  assert.ok(await warning.isVisible());
});
