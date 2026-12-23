import { connectionType, mapFormat, mapTool, reasons, switchMap } from './architecture-controls.mjs';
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

const catalogue=`apiVersion: backstage.io/v1alpha1
kind: System
metadata: {name: shop}
---
apiVersion: backstage.io/v1alpha1
kind: Component
metadata: {name: api}
spec: {system: shop, consumesApis: [stock]}
---
apiVersion: backstage.io/v1alpha1
kind: API
metadata: {name: stock}
spec: {system: shop}
`;
const programs={'cmd/app.go':'package main\nfunc main() {}','tools/__main__.py':'import shared','shared.py':'def f(): pass'};
const mixed={'catalog-info.yaml':catalogue,...programs,'compose.yaml':'services: {api: {}, other: {}}',
  'staging/compose.yaml':'services: {api: {}}',
  'k8s/pod.yaml':'apiVersion: v1\nkind: Pod\nmetadata: {name: api}'};
const focus=(page,id)=>page.locator('#inventory button[data-service="'+id+'"]').click();
const method=(page,id)=>switchMap(page,'Discovery method',id);

test('standalone entry files lead to code views without a standalone picker',async t=>{
  const {page,click,button}=await open(t,{...programs,
    'examples/demo.rs':'fn main(){}','tests/demo.py':'if __name__=="__main__": run()',
    'build.rs':'fn main(){}','Cargo.toml':"[package]\nname='example'\n[[bin]]\nname='send'\npath='work/send.rs'",
    'work/send.rs':'fn run(){}'},390);
  assert.equal(await page.locator('#provider option[value="programs"]').count(),0);
  await page.getByRole('heading',{name:'No service connections found'}).waitFor();
  assert.equal(await page.locator('main').isVisible(),false);
  assert.equal(await button('Find messages').isVisible(),false);
  for(const path of ['browse','dependencies','explore']){
    await page.locator('.architecture-guide a[href="/'+path+'"]').waitFor();
  }
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
  await page.getByRole('button',{name:/^Switch map/}).click();
  assert.doesNotMatch(await page.getByRole('dialog').innerText(),/Candidate programs|Workspace programs/);
  await click('Close systems');
  assert.equal(await button('Open application').count(),0);
  assert.equal(await button('View code').count(),0);
});

test('entry files and manifest evidence are available through a service implementation',async t=>{
  const {page,click,button}=await open(t,{...programs,
    'compose.yaml':'services: {orders: {depends_on: [db]}, db: {}}',
    'examples/demo.rs':'fn main(){}','tests/demo.py':'if __name__=="__main__": run()',
    'build.rs':'fn main(){}','Cargo.toml':"[package]\nname='example'\n[[bin]]\nname='send'\npath='work/send.rs'",
    'work/send.rs':'fn run(){}'},390);
  await click('Focus orders');
  await click('Manage source');
  await page.getByRole('combobox',{name:'Source type'}).selectOption('targets');
  await button('Add cmd/app.go').waitFor();
  await button('Add work/send.rs').waitFor();
  assert.equal(await button('Add examples/demo.rs').count(),0);
  await click('Preview work/send.rs');
  await click(/^Declared binary path · Cargo.toml/);
  await page.locator('#impl-preview .reference-line').getByText(/path=/).first().waitFor();
  await page.getByLabel('Include tests, examples and tools').check();
  for (const path of ['examples/demo.rs','tests/demo.py','build.rs','tools/__main__.py'])await button('Add '+path).waitFor();
  await click('Add cmd/app.go');
  await click('Save & close');
  await page.getByText(/Saved source · cmd\/app.go/).first().waitFor();
  await mapTool(page,'Code structure');
  assert.equal(await button('My groups').count(),0);
  await button('Group code').waitFor();
});

test('a deployment without links keeps access to implementations without an automatic diagram',async t=>{
  const {page,click,button}=await open(t,{'compose.yaml':'services: {web: {build: ./web}}','web/start.go':'package main\nfunc main() {}'});
  await page.getByRole('heading',{name:'1 service · 0 connections'}).waitFor();
  assert.equal(await page.locator('#graph .node').count(),0);
  await click('Focus web');
  await click('Manage source');
  await button('Save & close').waitFor();
});

test('a direct source match opens its exact evidence and handler without deployment setup',async t=>{
  const {page,click,button}=await open(t,{
    'apps/frontend/start.js':"function run(){fetch('http://shop/items')}",
    'apps/shop/routes.py':"@app.get('/items')\ndef list_items(): return []",
    'apps/extras/main.go':"package main\nfunc main() {}",
    'tests/example.py':"requests.get('http://shop/items')"});
  assert.equal(await page.locator('#provider').inputValue(),'source');
  assert.equal(await page.locator('#inventory button[data-service]').count(),2);
  await click('frontend to shop');
  await page.getByRole('article',{name:'frontend'}).getByText(/fetch/).first().waitFor();
  await page.getByRole('article',{name:'shop'}).getByText(/app.get/).first().waitFor();
  await click('Trace handler');
  await page.getByRole('region',{name:'Possible operation'}).getByText(/list_items/).first().waitFor();
  await click('Close implementation');
  await click('Trace client');
  await page.getByRole('region',{name:'Possible operation'}).getByText(/run/).first().waitFor();
  await click('Close implementation');
  await click('Focus shop');
  const source=page.locator('#declaration .saved-source');
  assert.equal(await source.innerText(),'Source · apps/shop/');
  assert.match(await source.getAttribute('title'),/HTTP evidence/);
  await click('Manage source');
  await button('Remove apps/shop').waitFor();
});

test('catalogue-only map keeps API declarations inspectable and groups by system',async t=>{
  const {page,click,button}=await open(t,{'catalog-info.yaml':catalogue});
  assert.equal(await page.locator('#provider').inputValue(),'backstage');
  await connectionType(page).selectOption('consumes');
  await click(/^default\/api .* to default\/stock /);
  assert.match(await reasons(page).innerText(),/consumesApis/);
  assert.equal(await button('Find matching calls').count(),0);
  await mapFormat(page).selectOption('groups');
  await page.getByText(/System · default\/shop/).first().waitFor();
});

test('one component can link to two deployments, a workload and a source target and unlink independently',async t=>{
  const {page,click,button}=await open(t,mixed);
  const dialog=page.getByRole('dialog',{name:'Same service on other maps'});
  await method(page,'backstage');
  await focus(page,'component:default/api');
  await mapTool(page,'Same service on other maps');
  await page.getByText('Create a named link',{exact:true}).click();
  await page.getByLabel('Link name').fill('Shop API');
  await click('Create link');
  await click('Close associations');
  async function add(id) {
    await focus(page,id);
    await mapTool(page,'Same service on other maps');
    await click('Link with Shop API');
    await click('Close associations');
  }
  await method(page,'compose');
  await add('api');
  await switchMap(page,'Compose file',{label:'staging/compose.yaml'});
  await page.locator('#total').getByText('1',{exact:true}).waitFor();
  await focus(page,'api');
  await mapTool(page,'Same service on other maps');
  assert.equal(await button('Link with Shop API').isEnabled(),true);
  assert.doesNotMatch(await dialog.innerText(),/Reader choice.*staging\/compose/);
  await click('Link with Shop API');
  await click('Close associations');
  await method(page,'kubernetes');
  await add('default/Pod/api');
  await click('Manage source');
  await page.getByRole('combobox',{name:'Source type'}).selectOption('targets');
  await click('Add cmd/app.go');
  await click('Save & close');
  await page.setViewportSize({width:390,height:850});
  await mapTool(page,'Same service on other maps');
  assert.equal(await dialog.getByRole('button',{name:/^Unlink /}).count(),4);
  assert.match(await dialog.innerText(),/cmd\/app.go/);
  assert.equal(await dialog.evaluate(d=>d.scrollWidth<=d.clientWidth),true);
  await click(/^Unlink api · Docker Compose · staging/);
  assert.equal(await dialog.getByRole('button',{name:/^Unlink /}).count(),3);
  await click('Open api · Docker Compose · compose.yaml');
  await button('Focus api').waitFor();
  await button('Manage source').waitFor();
  assert.equal(await page.locator('#systems').innerText(),'compose.yaml');
  await mapTool(page,'Same service on other maps');
  await click('Delete link Shop API');
  await click('Close associations');
  assert.equal(await page.locator('#inventory button[data-service]').count(),2);
  await method(page,'backstage');
  await button(/^default\/api .* to default\/stock /).waitFor();
});

test('new captures retire manual associations even if the service name survives',async t=>{
  const {page,click,edit}=await open(t,mixed);
  await method(page,'compose');
  await click('Focus api');
  await mapTool(page,'Same service on other maps');
  await page.getByText('Create a named link',{exact:true}).click();
  await click('Create link');
  await click('Close associations');
  await edit('compose.yaml','services: {api: {image: another}}');
  await mapTool(page,'Same service on other maps');
  assert.equal(await page.getByRole('button',{name:/^Unlink /}).count(),0);
  await page.getByText(/previous capture/i).first().waitFor();
});

test('read effective Compose evidence, the overridden declaration and the chain',async t=>{
  const {page,click}=await open(t,{'compose.yaml':'services:\n  api:\n    extends: {file: compose.base.yml, service: common}\n    environment: {B: "db:20"}\n  db: {}',
    'compose.base.yml':'services:\n  common:\n    environment: {A: "db:10", B: "old:10"}'});
  await click('api to db');
  const select=reasons(page);
  await select.getByRole('button',{name:/A · line 3/}).click();
  await click(/^Extends · compose.yaml/);
  await page.getByRole('dialog').getByText(/extends:/).first().waitFor();
  await page.keyboard.press('Escape');
  await select.getByRole('button',{name:/B · line 4/}).click();
  await click(/^Overridden setting · compose.base.yml/);
  await page.getByRole('dialog').getByText(/old:10/).first().waitFor();
});

test('Kubernetes indirect addresses keep both sites and the workload setting',async t=>{
  const {page,click}=await open(t,{'k8s/config.yaml':'apiVersion: v1\nkind: ConfigMap\nmetadata: {name: hosts}\ndata:\n  endpoint: http://db:8000',
    'k8s/app.yaml':'apiVersion: v1\nkind: Pod\nmetadata: {name: app}\nspec: {containers: [{env: [{name: URL, valueFrom: {configMapKeyRef: {name: hosts, key: endpoint}}}]}]}\n---\napiVersion: v1\nkind: Service\nmetadata: {name: db}'});
  await click(/^app .* to db /);
  await page.getByRole('article',{name:/^app /}).getByText(/configMapKeyRef/).first().waitFor();
  await click(/^ConfigMap data · k8s\/config.yaml/);
  await page.getByRole('dialog').getByText(/endpoint: http/).first().waitFor();
});

test('refresh reports changes in associated configuration even when the address stays local',async t=>{
  const config='apiVersion: v1\nkind: ConfigMap\nmetadata: {name: hosts}\ndata:\n  endpoint: http://db:8000';
  const {page,click,edit}=await open(t,{'k8s/config.yaml':config,
    'k8s/app.yaml':'apiVersion: v1\nkind: Pod\nmetadata: {name: app}\nspec: {containers: [{envFrom: [{configMapRef: {name: hosts}}]}]}\n---\napiVersion: v1\nkind: Service\nmetadata: {name: db}'});
  await click(/^app .* to db /);
  await edit('k8s/config.yaml',config.replace('8000','8100'));
  await page.locator('#changes').getByText(/supporting declaration changed/i).waitFor();
  await click(/^ConfigMap data · k8s\/config.yaml/);
  await page.getByRole('dialog').getByText(/8100/).first().waitFor();
});

test('a declaration stays attached to its role when revisiting an association',async t=>{
  const {page,click}=await open(t,mixed);
  await method(page,'compose');
  await click('Focus api');
  await click('Manage source');
  await page.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  await page.getByRole('dialog').getByRole('searchbox',{name:'Filter source'}).fill('shared.py');
  await click(/^Add f · shared.py/);
  await click('Save & close');
  await method(page,'compose');
  await click('Focus api');
  await mapTool(page,'Same service on other maps');
  await page.getByText('Create a named link',{exact:true}).click();
  await click('Create link');
  await page.getByText(/Selected source · f · shared.py/).waitFor();
  await click('Close associations');
  await method(page,'kubernetes');
  await focus(page,'default/Pod/api');
  await mapTool(page,'Same service on other maps');
  await click('Link with api');
  await click('Open api · Docker Compose · compose.yaml');
  await page.getByRole('button',{name:/Switch map · compose.yaml/}).waitFor();
  await click('Manage source');
  await page.getByRole('region',{name:'Selected source'}).getByText(/f · shared.py/).waitFor();
});

test('reopening a visit with another variables file requires a new association',async t=>{
  const {page,click,button}=await open(t,{
    'compose.yaml':'services: {client: {environment: [URL]}, staging: {}, production: {}}',
    'k8s/app.yaml':mixed['k8s/pod.yaml'],
  });
  const file=target=>({name:'settings.env',mimeType:'text/plain',buffer:Buffer.from('URL=http://'+target+'/confidential')});
  await mapTool(page,'Configuration');
  await page.getByLabel('Variables file').setInputFiles(file('staging'));
  await click('Apply configuration');
  await button('client to staging').waitFor();
  await click('Focus client');
  const [earlier]=await Promise.all([page.waitForEvent('popup'),page.getByRole('link',{name:'Open declaration'}).click()]);
  await earlier.locator('#file-title').getByText('compose.yaml',{exact:true}).waitFor();
  await mapTool(page,'Same service on other maps');
  await page.getByText('Create a named link',{exact:true}).click();
  await click('Create link');
  await click('Close associations');
  await page.getByText('Map tools',{exact:true}).click();
  assert.equal(await button('Same service on other maps').evaluate(b=>b.classList.contains('linked')),true);
  await page.keyboard.press('Escape');
  await method(page,'kubernetes');
  await button(/^Focus api/).waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click(/^Reopen compose.yaml .*Variables required/);
  await page.getByLabel('Variables file for compose.yaml').setInputFiles(file('production'));
  await click('Reopen configuration');
  await button('client to production').waitFor();
  await earlier.getByRole('button',{name:/^Return to /}).click();
  await page.getByText(/earlier map position has expired/).waitFor();
  assert.equal(await button('Resume client').count(),0);
  await click('Focus client');
  await mapTool(page,'Same service on other maps');
  await click('Link with client');
  const members=page.getByRole('dialog').getByRole('button',{name:/^Unlink client · Docker Compose/});
  assert.equal(await members.count(),2);
  const names=await members.evaluateAll(items=>items.map(e=>e.getAttribute('aria-label')));
  assert.notEqual(names[0],names[1]);
  assert.doesNotMatch(await page.getByRole('dialog').innerText(),/confidential|settings.env/);
  await click(/^Open client · Docker Compose/);
  await page.getByLabel('Variables file for compose.yaml').waitFor();
});

test('catalogue members with identical names expose distinct identities in the map and associations',async t=>{
  const {page,click}=await open(t,{'catalog-info.yaml':`apiVersion: backstage.io/v1alpha1
kind: Component
metadata: {name: billing}
spec: {providesApis: [billing]}
---
apiVersion: backstage.io/v1alpha1
kind: API
metadata: {name: billing}
`});
  await click('default/billing · Component to default/billing · API');
  await click('Focus default/billing · Component');
  await mapTool(page,'Same service on other maps');
  await page.getByText('Create a named link',{exact:true}).click();
  await click('Create link');
  await click('Close associations');
  await click('Focus default/billing · API');
  await mapTool(page,'Same service on other maps');
  await click('Link with default/billing');
  const dialog=page.getByRole('dialog');
  for(const kind of ['Component','API']){
    assert.equal(await dialog.getByRole('button',{name:new RegExp('^Unlink default/billing · '+kind+' · ')}).count(),1);
  }
});

test('exploring a disconnected summary keeps focus on the guidance',async t=>{
  const {page,click}=await open(t,{'compose.yaml':'services: {only: {}}'});
  await click('Focus only');
  await mapFormat(page).selectOption('summary');
  await click('Explore only');
  await page.getByRole('heading',{name:'No connections for only'}).waitFor();
  assert.equal(await page.locator('#graph').evaluate(el=>el===document.activeElement),true);
});
