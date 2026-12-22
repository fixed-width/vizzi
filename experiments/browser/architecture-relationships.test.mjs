import { connectionType, mapFormat, mapTool, reasons } from './architecture-controls.mjs';
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, startHost, workspace, paint } from './support.mjs';

let chrome;
before(async()=>{
  if (!process.argv.includes('--no-build')) buildHost();
  chrome=await browser({desktopBus:false});
});
after(async()=>chrome?.close());

async function open(t,files,width=1440) {
  const input=await workspace({files});
  const host=await startHost(input,1);
  const page=await chrome.newPage({viewport:{width,height:900}});
  page.setDefaultTimeout(5000);
  const errors=[];
  page.on('pageerror',e=>errors.push(e.message));
  t.after(async()=>{await page.close();await host.close();await input.close();assert.deepEqual(errors,[]);});
  const button=name=>page.getByRole('button',{name,exact:typeof name==='string'});
  const click=name=>button(name).click();
  const edit=async(path,value)=>{
    await writeFile(join(input.root,path),value);
    await click('Refresh to latest');
    await button('Refresh').waitFor();
    await paint(page);
  };
  await page.goto(host.url+'/architecture');
  await page.locator('#systems:enabled').waitFor();
  return {page,button,click,edit};
}


const messages={
  'compose.yaml':`services:
  bus: {}
  other: {}
  checkout: {build: ./ui, depends_on: [audit], environment: {BUS: "bus:9092"}}
  audit: {build: ./audit, environment: {BUS: "bus:9092"}}
  billing: {build: ./billing, environment: {BUS: "bus:9092"}}
  outside: {build: ./other, environment: {BUS: "other:9092"}}`,
  'ui/main.py':"bus=connect(os.getenv('BUS'))\nbus.publish('orders', OrderPlaced())",
  'audit/main.js':"const q=connect(process.env.BUS); q.subscribe('orders',{groupId:'history'},record); function record(){db.query('log');}",
  'billing/api.rb':"q=connect(ENV['BUS'])\nq.subscribe('orders', 'billers', handle)",
  'other/decoy.ts':"const q=connect(process.env.BUS); q.subscribe('orders', wrong);",
  'model.proto':'syntax = "proto3"; message OrderPlaced { string id = 1; }',
};

test('a message trail branches through the selected broker without calling a subscriber',async t=>{
  const {page,click,button}=await open(t,messages);
  await mapTool(page,'Find messages');
  const dialog=page.getByRole('dialog',{name:'System relationships'});
  await click('orders on bus');
  assert.doesNotMatch(await dialog.locator('.channel-flow').innerText(),/outside/);
  await click('Message contract');
  await dialog.getByRole('article',{name:'Message contract'}).getByText(/OrderPlaced/).first().waitFor();
  await click('Consumer group history');
  await dialog.getByRole('article',{name:'Consumer group history'}).getByText(/history/).first().waitFor();
  await click('Follow to audit');
  const trail=page.getByRole('region',{name:'Operation trail'});
  const first=trail.getByRole('button',{name:/^Revisit hop .*checkout.*orders.*bus.*audit/});
  await first.waitFor();
  await click('Other subscribers');
  await click('Follow to billing');
  await first.click();
  await dialog.getByRole('article',{name:'Subscription · audit'}).waitFor();
  await click('Close relationships');
  assert.equal(await trail.getByRole('button',{name:/^Revisit hop/}).count(),2);
  await click('Trace subscriber');
  await page.locator('.trace-steps').getByText(/data access/i).first().waitFor();
  await click('Close implementation');
  await mapFormat(page).selectOption('diagram');
  await button('checkout to audit').waitFor();
  await connectionType(page).selectOption('address');
  assert.equal(await button('checkout to audit').count(),0);
});

const http={
  'compose.yaml':'services: {one: {build: ./one, environment: {URL: "http://store:8080/api"}}, two: {build: ./two, environment: {URL: "http://store:8080/api"}}, store: {build: ./server}}',
  'one/send.js':"fetch(process.env.URL+'/items/42')",
  'two/cli.py':"requests.get(os.getenv('URL')+'/items/5')",
  'server/routes.js':"rewritePrefix('/api','/internal');\napp.listen(8080);\napp.get('/internal/items/:id', show);\nfunction show(){}",
  'staging/compose.yaml':'services: {other: {build: ., environment: {URL: "http://store:8080/api"}}, store: {}}',
  'staging/other.js':"fetch(process.env.URL+'/items/6')",
};

test('inspect HTTP routing and find a second caller outside the open folder',async t=>{
  const {click,page}=await open(t,http);
  await mapFormat(page).selectOption('diagram');
  await click('one to store');
  await click('Find matching calls');
  await page.getByText('Why this match?',{exact:true}).click();
  await click('Prefix rewrite');
  await page.getByRole('article',{name:'Prefix rewrite'}).getByText(/rewritePrefix/).first().waitFor();
  await click('Listener port');
  await page.getByRole('article',{name:'Listener port'}).getByText(/8080/).first().waitFor();
  await click('Find callers of handler');
  const dialog=page.getByRole('dialog',{name:'System relationships'});
  await dialog.getByText(/2 possible callers/).first().waitFor();
  await click(/^Inspect caller two /);
  await dialog.getByRole('article',{name:'Client call'}).getByText(/requests.get/).first().waitFor();
  assert.doesNotMatch(await dialog.innerText(),/staging\/other/);
  await click('Search again');
  await dialog.getByText(/2 reused/).first().waitFor();
});

test('gRPC receiver and contract are inspectable and support a reverse search',async t=>{
  const {click,page}=await open(t,{
    'compose.yaml':'services: {client: {build: ./ui, environment: {ONE: "billing:9090", TWO: "other:9090"}}, billing: {build: ./api}, other: {}}',
    'ui/client.py':"a=grpc.insecure_channel(os.getenv('ONE'))\nb=grpc.insecure_channel(os.getenv('TWO'))\nfirst=BillingStub(a)\nsecond=BillingStub(b)\nfirst.Charge(req)\nsecond.Charge(req)",
    'model.proto':'package demo; service Billing { rpc Charge(Request) returns (Reply); }',
    'api/impl.py':"class Service(BillingServicer):\n    def Charge(self,req): pass\nadd_BillingServicer_to_server(Service(), server)",
  });
  await mapFormat(page).selectOption('diagram');
  await click('client to billing');
  await click('Find matching calls');
  await page.getByText('Why this match?',{exact:true}).click();
  await click('Client construction');
  await page.getByRole('article',{name:'Client construction'}).locator('.reference-line').getByText(/first=/).first().waitFor();
  assert.equal(await page.getByLabel('Code candidate').locator('option').count(),1);
  await click('Server registration');
  await page.getByRole('article',{name:'Server registration'}).locator('.reference-line').getByText(/add_Billing/).first().waitFor();
  await click('Callers of contract');
  await page.getByRole('dialog').getByText(/1 possible caller/).first().waitFor();
});


test('a matched gateway forwards to the selected backend and its own implementation',async t=>{
  const {page,click}=await open(t,{
    'compose.yaml':"services: {ui: {build: ./ui, environment: {API: 'http://edge:9999'}}, edge: {build: ./edge, environment: {STORE: 'http://shop:7000', MONEY: 'http://billing:8000'}}, shop: {build: ./shop}, billing: {build: ./billing}}",
    'ui/send.js':"fetch(process.env.API+'/buy/items')",
    'edge/routes.js':"createProxyMiddleware({target:'http://shop:7000',pathRewrite:{'^/buy':'/v1'}});\ncreateProxyMiddleware({target:'http://billing:8000',pathRewrite:{'^/pay':'/v1'}});",
    'shop/routes.py':"@router.get('/v1/items')\ndef list_items(): return read()\ndef read(): pass",
    'billing/routes.py':"@router.get('/v1/items')\ndef wrong(): pass",
  });
  await mapFormat(page).selectOption('diagram');
  await click('ui to edge');
  await click('Find matching calls');
  await page.getByText('Why this match?',{exact:true}).click();
  await click('Forwarding address');
  await page.getByRole('article',{name:'shop'}).getByText(/list_items/).first().waitFor();
  await click('Trace handler');
  await page.getByRole('dialog').getByText('Code structure · shop',{exact:true}).waitFor();
  await page.locator('.trace-steps').getByText(/read/).first().waitFor();
});

test('reverse search starts at a component handler and flags skipped files',async t=>{
  const {page,click}=await open(t,{
    'compose.yaml':"services: {ui: {build: ./ui, environment: {API: 'http://backend'}}, backend: {build: ./api}}",
    'ui/large.ts':' '.repeat(262145),
    'api/handler.py':"@app.get('/items')\ndef items(): pass",
  });
  await click('Focus backend');
  await click('Manage source');
  await click('Choose source');
  await click('Save & view code');
  await click('Code structure');
  await click('Entry points');
  await page.getByLabel('Filter entry points').selectOption('handler');
  await click('Find callers');
  const dialog=page.getByRole('dialog',{name:'System relationships'});
  await dialog.getByText(/Partial results/).waitFor();
  await dialog.getByText('Search coverage').click();
  await dialog.getByText(/1 skipped/).first().waitFor();
  assert.doesNotMatch(await dialog.innerText(),/no callers/i);
});

test('Kubernetes uses role folder choices for the same broker and channel at narrow width',async t=>{
  const pod=name=>'apiVersion: v1\nkind: Pod\nmetadata: {name: '+name+'}\nspec: {containers: [{env: [{name: BUS, value: "bus:9092"}]}]}';
  const {page,click}=await open(t,{
    'k8s/system.yaml':['apiVersion: v1\nkind: Service\nmetadata: {name: bus}',pod('audit'),pod('checkout')].join('\n---\n'),
    'checkout/main.py':messages['ui/main.py'],'audit/main.js':messages['audit/main.js'],
  },390);
  await mapTool(page,'Find messages');
  const dialog=page.getByRole('dialog',{name:'System relationships'});
  await dialog.getByText('Source folders').click();
  for(const role of ['checkout','audit']){
    await dialog.getByRole('combobox',{name:'Role folder'}).selectOption('default/Pod/'+role);
    await dialog.getByRole('textbox',{name:'Source folder'}).fill(role);
    await click('Use folder');
  }
  await click(/^orders on bus /);
  await dialog.getByRole('button',{name:/Follow to audit/}).waitFor();
  assert.ok(await dialog.evaluate(d=>d.scrollWidth<=d.clientWidth));
});

test('a component publication starts on its own channel and leaves the implementation open on return',async t=>{
  const {page,click}=await open(t,{...messages,'ui/main.py':"bus=connect(os.getenv('BUS'))\nbus.publish('aaa', ping)\nbus.publish('orders', OrderPlaced())"});
  await click('Focus checkout');
  await click('Manage source');
  await click('Choose source');
  await click('Save & view code');
  await click('Code structure');
  await click('Interactions');
  await page.getByLabel('Filter interactions').selectOption('publication');
  await page.locator('#component-evidence .component-items button').nth(1).click();
  await click('Follow channel');
  const dialog=page.getByRole('dialog',{name:'System relationships'});
  await dialog.locator('.channel-topic').getByText(/orders on bus/).waitFor();
  await click('Close relationships');
  await page.locator('#component-evidence .reference-line').getByText(/orders/).first().waitFor();
});

test('a route, publication and subscriber share a branching trail with a checked middle step',async t=>{
  const {page,click,button}=await open(t,{...messages,
    'compose.yaml':messages['compose.yaml']+'\n  front: {build: ./web, environment: {ADDRESS: "http://checkout"}}',
    'web/main.ts':"fetch('http://checkout/order')",
    'ui/main.py':"bus=connect(os.getenv('BUS'))\n@app.get('/order')\ndef order(): bus.publish('orders', OrderPlaced())",
  });
  await mapFormat(page).selectOption('diagram');
  await click('front to checkout');
  await click('Find matching calls');
  await click('Start trail');
  await mapTool(page,'Find messages');
  await click('orders on bus');
  await click('Follow to billing');
  const trail=page.getByRole('region',{name:'Operation trail'});
  await trail.getByText(/Possible path through checkout/).waitFor();
  await click('Other subscribers');
  await click('Follow to audit');
  await button(/^Revisit hop 1 → 3 .*audit/).waitFor();
  await click(/^Revisit hop 1 → 2 .*billing/);
  await page.getByRole('article',{name:'Subscription · billing'}).waitFor();
});

const forwarded={
  'compose.yaml':"services: {web: {build: ./web, environment: {URL: 'http://edge'}}, direct: {build: ./direct, environment: {API: 'http://shop'}}, edge: {build: ./gateway, environment: {UP: 'http://shop'}}, shop: {build: ./shop}}",
  'web/client.js':"fetch('http://edge/in/items')",
  'direct/client.js':"fetch('http://shop/out/items')",
  'gateway/routes.js':"createProxyMiddleware({target:'http://shop', pathRewrite:{'^/in':'/out'}})",
  'shop/routes.py':"@app.get('/out/items')\ndef list_items(): pass",
};

test('forwarded handler callers include direct and gateway clients',async t=>{
  const {page,click}=await open(t,forwarded);
  await mapFormat(page).selectOption('diagram');
  await click('web to edge');
  await click('Find matching calls');
  await click('Find callers of handler');
  const dialog=page.getByRole('dialog',{name:'System relationships'});
  await dialog.getByRole('button',{name:/Inspect caller web /}).waitFor();
  await dialog.getByRole('button',{name:/Inspect caller direct /}).waitFor();
  assert.equal(await dialog.getByLabel('Destination').inputValue(),'shop');
});

test('forwarded handler traces retain the selected backend folder across trail visits',async t=>{
  const {page,click}=await open(t,{...forwarded,
    'custom/routes/api.py':"@app.get('/out/items')\ndef list_items(): return lookup()",
    'custom/storage/db.py':"def lookup(): db.query(1)"});
  await mapTool(page,'Find messages');
  await click('Callers');
  const dialog=page.getByRole('dialog',{name:'System relationships'});
  await dialog.getByLabel('Destination').selectOption('shop');
  await dialog.getByText('Source folders').click();
  await dialog.getByLabel('Role folder').selectOption('shop');
  await dialog.getByLabel('Source folder').fill('custom');
  await click('Use folder');
  await click(/^Inspect caller web /);
  await click('Open address evidence');
  await page.getByRole('article',{name:'shop'}).getByText(/custom\/routes/).waitFor();
  await click('Start trail');
  await click(/^Revisit hop 1 /);
  await click('Trace handler');
  await page.locator('.trace-steps').getByText(/data access/i).first().waitFor();
  assert.equal(await page.getByRole('region',{name:'Selected source'}).locator('code').innerText(),'custom/');
});

test('a Kubernetes selector bridges an incoming request and a publication in its workload',async t=>{
  const {page,click}=await open(t,{
    'k8s/app.yaml':[
      'apiVersion: v1\nkind: Service\nmetadata: {name: endpoint}\nspec: {selector: {app: checkout}}',
      'apiVersion: v1\nkind: Service\nmetadata: {name: bus}',
      'apiVersion: v1\nkind: Pod\nmetadata: {name: caller}\nspec: {containers: [{env: [{name: API, value: "http://endpoint"}]}]}',
      ...['checkout','audit'].map(role=>'apiVersion: v1\nkind: Pod\nmetadata: {name: '+role+', labels: {app: '+role+'}}\nspec: {containers: [{env: [{name: BUS, value: "bus:9092"}]}]}')
    ].join('\n---\n'),
    'web/client.js':"fetch('http://endpoint/pay')",
    'checkout/api.py':"bus=connect(os.getenv('BUS'))\n@app.get('/pay')\ndef pay(): bus.publish('orders',msg)",
    'audit/main.js':messages['audit/main.js'],
  });
  await mapFormat(page).selectOption('diagram');
  await click(/^caller .* to endpoint /);
  await page.getByLabel('Client folder').fill('web');
  await page.getByLabel('Server folder').fill('checkout');
  await click('Find matching calls');
  await click('Start trail');
  await mapTool(page,'Find messages');
  const dialog=page.getByRole('dialog',{name:'System relationships'});
  await dialog.getByText('Source folders').click();
  for(const id of ['checkout','audit']){
    await dialog.getByLabel('Role folder').selectOption('default/Pod/'+id);
    await dialog.getByLabel('Source folder').fill(id);
    await click('Use folder');
  }
  await click(/^Follow to audit /);
  await page.getByText(/Possible path through checkout/).waitFor();
  await click('Inspect workload selection');
  const reference=reasons(page);
  assert.match(await reference.innerText(),/Pod labels/);
});

test('channel navigation and tracing use a decorated subscription invocation',async t=>{
  const {page,click}=await open(t,{...messages,'audit/main.js':'',
    'audit/worker.py':"q=connect(os.getenv('BUS'))\n@q.subscribe('orders')\ndef record(evt): db.query(evt)"});
  await click('Focus audit');
  await click('Manage source');
  await click('Choose source');
  await click('Save & view code');
  await click('Code structure');
  await click('Entry points');
  await page.getByLabel('Filter entry points').selectOption('subscriber');
  await click('Follow channel');
  await page.getByRole('article',{name:'Subscription · audit'}).waitFor();
  await click('Follow to audit');
  await click('Trace subscriber');
  await page.locator('.trace-steps').getByText(/data access/i).first().waitFor();
});

test('one-line RPC contract handoff keeps the chosen operation',async t=>{
  const {page,click}=await open(t,{
    'compose.yaml':'services: {client: {build: ./ui, environment: {API: "billing:9090"}}, billing: {build: ./api}}',
    'ui/client.py':"bank=BillingStub(os.getenv('API'))\nbank.Charge(req)\nbank.Pay(req)",
    'model.proto':'package demo; service Billing { rpc Charge(M) returns (R); rpc Pay(M) returns (R); }',
    'api/server.py':"class BillingServicer:\n    def Charge(self):pass\n    def Pay(self):pass",
  });
  await click('client to billing');
  await click('Find matching calls');
  await page.getByLabel('Code candidate').selectOption({index:1});
  await click('Callers of contract');
  const dialog=page.getByRole('dialog',{name:'System relationships'});
  await dialog.getByRole('button',{name:/Inspect caller .*Pay/}).waitFor();
  assert.equal(await dialog.getByRole('button',{name:/Inspect caller .*Charge/}).count(),0);
});
