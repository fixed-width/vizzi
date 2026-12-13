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
  await page.locator('#provider:enabled').waitFor();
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
const method=(page,id)=>page.getByLabel('Discovery method').selectOption(id);

test('source-only capture opens candidates and suggests one exact file without graph edges',async t=>{
  const {page,click}=await open(t,programs,390);
  assert.equal(await page.locator('#provider').inputValue(),'programs');
  assert.equal(await page.locator('#inventory button[data-service]').count(),2);
  assert.equal(await page.getByRole('button',{name:'Relationships'}).isVisible(),false);
  await focus(page,'cmd/app.go');
  assert.equal(await page.getByLabel('Direction').isVisible(),false);
  assert.match(await page.locator('#connection-hint').innerText(),/Implementation/);
  assert.doesNotMatch(await page.locator('#center').innerText(), /cmd\/Program/);
  await click('Implementation');
  const selection=page.getByRole('region',{name:'Selected source'});
  assert.match(await selection.innerText(),/cmd\/app.go/);
  await click('Open implementation');
  await page.getByRole('region',{name:'Source preview'}).getByText(/func main/).first().waitFor();
  await click('Close implementation');
  await focus(page,'tools/__main__.py');
  await click('Implementation');
  assert.match(await selection.innerText(),/tools\/__main__.py/);
  assert.doesNotMatch(await selection.innerText(),/cmd\/app/);
});

test('catalogue-only map keeps API declarations inspectable and groups by system',async t=>{
  const {page,click,button}=await open(t,{'catalog-info.yaml':catalogue});
  assert.equal(await page.locator('#provider').inputValue(),'backstage');
  await click('Consumes API');
  await click(/^default\/api .* to default\/stock /);
  assert.match(await page.getByLabel('Written reference').innerText(),/consumesApis/);
  assert.equal(await button('Find code').count(),0);
  await click('Groups');
  await page.getByText(/System · default\/shop/).first().waitFor();
});

test('one component can link to two deployments, a workload and a source target and unlink independently',async t=>{
  const {page,click,button}=await open(t,mixed);
  const dialog=page.getByRole('dialog',{name:'Associations'});
  await method(page,'backstage');
  await focus(page,'component:default/api');
  await click('Associations');
  await page.getByLabel('Logical service name').fill('Shop API');
  await click('Start association');
  await click('Close associations');
  async function add(id) {
    await focus(page,id);
    await click('Associations');
    await click('Add to Shop API');
    await click('Close associations');
  }
  await method(page,'compose');
  await add('api');
  await page.getByLabel('Compose file').selectOption({label:'staging/compose.yaml'});
  await page.locator('#total').getByText('1',{exact:true}).waitFor();
  await focus(page,'api');
  await click('Associations');
  assert.equal(await button('Add to Shop API').isEnabled(),true);
  assert.doesNotMatch(await dialog.innerText(),/Reader choice.*staging\/compose/);
  await click('Add to Shop API');
  await click('Close associations');
  await method(page,'kubernetes');
  await add('default/Pod/api');
  await method(page,'programs');
  await add('cmd/app.go');
  await page.setViewportSize({width:390,height:850});
  await click('Associations');
  assert.equal(await dialog.getByText(/Reader choice/).count(),5);
  assert.match(await dialog.innerText(),/Entry point in captured syntax/);
  assert.equal(await dialog.evaluate(d=>d.scrollWidth<=d.clientWidth),true);
  await click(/^Unlink api · Docker Compose · staging/);
  assert.equal(await dialog.getByText(/Reader choice/).count(),4);
  await click('Open api · Docker Compose · compose.yaml');
  await button('Focus api').waitFor();
  await page.locator('#role-implementation:visible').waitFor();
  assert.equal(await page.getByLabel('Compose file').locator('option:checked').innerText(),'compose.yaml');
  await click('Associations');
  await click('Remove association Shop API');
  await click('Close associations');
  assert.equal(await page.locator('#inventory button[data-service]').count(),2);
  await method(page,'backstage');
  await button(/^default\/api .* to default\/stock /).waitFor();
});

test('new captures retire manual associations even if the service name survives',async t=>{
  const {page,click,edit}=await open(t,mixed);
  await click('Focus api');
  await click('Associations');
  await click('Start association');
  await click('Close associations');
  await edit('compose.yaml','services: {api: {image: another}}');
  await click('Associations');
  assert.equal(await page.getByText(/Reader choice/).count(),0);
  await page.getByText(/previous capture/i).first().waitFor();
});

test('read effective Compose evidence, the overridden declaration and the chain',async t=>{
  const {page,click}=await open(t,{'compose.yaml':'services:\n  api:\n    extends: {file: compose.base.yml, service: common}\n    environment: {B: "db:20"}\n  db: {}',
    'compose.base.yml':'services:\n  common:\n    environment: {A: "db:10", B: "old:10"}'});
  await click('api to db');
  const select=page.getByLabel('Written reference');
  await select.selectOption({label:'A · line 3'});
  await click(/^Extends · compose.yaml/);
  await page.getByRole('dialog').getByText(/extends:/).first().waitFor();
  await page.keyboard.press('Escape');
  await select.selectOption({label:'B · line 4'});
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

test('a reader can associate a standalone declaration without changing its selection',async t=>{
  const {page,click}=await open(t,mixed);
  await click('Open application');
  await click('Declarations');
  await page.getByRole('dialog').getByRole('searchbox').fill('shared.py');
  await click(/^Add f · shared.py/);
  await click('Open implementation');
  await click('Close implementation');
  await click('Focus api');
  await click('Associations');
  await click('Start association');
  await click('Add application to api');
  await click('Close associations');
  await method(page,'kubernetes');
  await focus(page,'default/Pod/api');
  await click('Associations');
  await click('Add to api');
  await click(/^Inspect source f · shared.py/);
  await page.getByRole('region',{name:'Selected source'}).getByText(/f · shared.py/).waitFor();
});

test('reopening a visit with another variables file requires a new association',async t=>{
  const {page,click,button}=await open(t,{
    'compose.yaml':'services: {client: {environment: [URL]}, staging: {}, production: {}}',
    'k8s/app.yaml':mixed['k8s/pod.yaml'],
  });
  const file=target=>({name:'settings.env',mimeType:'text/plain',buffer:Buffer.from('URL=http://'+target+'/confidential')});
  await click('Configuration');
  await page.getByLabel('Variables file').setInputFiles(file('staging'));
  await click('Apply configuration');
  await button('client to staging').waitFor();
  await click('Focus client');
  await click('Associations');
  await click('Start association');
  await click('Close associations');
  assert.equal(await button('Associations').evaluate(b=>b.classList.contains('linked')),true);
  await method(page,'kubernetes');
  await button(/^Focus api/).waitFor();
  await click('Systems');
  await click(/^Reopen compose.yaml .*Variables required/);
  await page.getByLabel('Variables file for compose.yaml').setInputFiles(file('production'));
  await click('Reopen configuration');
  await button('client to production').waitFor();
  await click('Focus client');
  await click('Associations');
  await click('Add to client');
  const members=page.getByRole('dialog').getByRole('button',{name:/^Open client · Docker Compose/});
  assert.equal(await members.count(),2);
  const names=await members.evaluateAll(items=>items.map(e=>e.getAttribute('aria-label')));
  assert.notEqual(names[0],names[1]);
  assert.doesNotMatch(await page.getByRole('dialog').innerText(),/confidential|settings.env/);
  await members.first().click();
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
  await click('Associations');
  await click('Start association');
  await click('Close associations');
  await click('Focus default/billing · API');
  await click('Associations');
  await click('Add to default/billing');
  const dialog=page.getByRole('dialog');
  for(const kind of ['Component','API']){
    assert.equal(await dialog.getByRole('button',{name:new RegExp('^Open default/billing · '+kind+' · ')}).count(),1);
  }
});
