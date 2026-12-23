import { mapTool, switchMap } from './architecture-controls.mjs';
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
  const input=await workspace({files:{'compose.yaml':'services: {orders: {depends_on: [db]}, db: {}}',...files}});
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
  return {page,button,click,edit,root:input.root};
}

const layered={
  'app/web/orders.py':'def order():\n    price()\ndef pay():\n    charge()',
  'app/logic/items.py':'def price():\n    store()\n    store()',
  'app/logic/bills.py':'def charge():\n    store()',
  'app/data/db.py':'def store():\n    save_to_disk()',
};
async function inspectRole({page,click}){
  await click('Focus orders');
  await click('Manage source');
  await click('Add app');
  await click('Save & close');
  await mapTool(page,'Code structure');
}
const editor=page=>page.getByRole('dialog',{name:'Edit code groups'});
async function add({page,click},name,members,shared=false){
  const dialog=editor(page);
  await dialog.getByLabel('Group name').fill(name);
  if(shared)await dialog.getByLabel('Shared code').check();
  for (const member of members){
    await dialog.getByRole('button',{name:member.includes('/')?'Files':'Declarations',exact:true}).click();
    await dialog.getByRole('checkbox',{name:'Assign '+member,exact:member.includes('/')}).check();
  }
}

test('split a file across responsibilities, inspect a shared connection, switch views and remove a group',async t=>{
  const ctx=await open(t,layered);
  const {page,click,button}=ctx;
  await inspectRole(ctx);
  const list=page.locator('#component-groups');
  const diagram=page.getByRole('region',{name:'Component diagram'});
  const reader=page.getByRole('region',{name:'Component evidence'});
  await diagram.getByRole('button',{name:'Explore db',exact:true}).click();
  await reader.getByText(/Connections for db/).waitFor();
  await click('Group code');
  await add(ctx,'Orders',['order ·','app/logic/items.py']);
  await click('New group');
  await add(ctx,'Payment',['pay ·','app/logic/bills.py']);
  await click('New group');
  await add(ctx,'Database',['app/data/db.py'],true);
  await click('Apply to diagram');
  await click('Explore Database');
  await reader.getByText(/Connections for Database/).waitFor();
  await list.getByText('Shared code').waitFor();
  await click('Orders to Database');
  await reader.getByText('Call candidate × 2',{exact:true}).waitFor();
  const sites=reader.getByRole('link',{name:/Open .*app\/logic\/items.py .* in Browse/});
  await sites.nth(1).waitFor();
  assert.equal(await reader.getByRole('link',{name:'Explore store'}).count(),2);
  assert.doesNotMatch(await reader.innerText(),/bills.py/);
  await click('By module');
  await page.locator('#component-diagram').getByRole('button',{name:'Explore db',exact:true}).waitFor();
  assert.equal(await diagram.getByRole('button',{name:'Explore Database'}).count(),0);
  assert.equal(await sites.count(),0);
  await click('By declaration');
  await button('Explore price').waitFor();
  await click('My groups');
  await button('Explore Orders').waitFor();
  await click('Edit code groups');
  await click('Edit Database');
  await click('Remove group');
  await click('Apply to diagram');
  await button('Orders to db').waitFor();
  assert.equal(await button('Explore Database').count(),0);
  await click('By module');
  await page.locator('#component-diagram').getByRole('button',{name:'Explore db',exact:true}).waitFor();
});

test('refresh holds moved and missing members for review and preserves unchanged members',async t=>{
  const ctx=await open(t,layered,390);
  const {page,click,button,edit}=ctx;
  await inspectRole(ctx);
  await click('Group code');
  await add(ctx,'Checkout',['order ·','pay ·','app/data/db.py']);
  await click('Apply to diagram');
  await button('Explore Checkout').waitFor();
  await click('Close implementation');
  await edit('app/web/orders.py','\n\ndef order():\n    price()\ndef refund(): pass');
  await click('Focus orders');
  await mapTool(page,'Code structure');
  await click('My groups');
  const dialog=editor(page);
  await dialog.getByText(/Missing.*pay/).waitFor();
  await dialog.getByText(/Changed.*order/).waitFor();
  assert.equal(await button('Apply to diagram').isDisabled(),true);
  assert.equal(await dialog.evaluate(d=>d.scrollWidth<=d.clientWidth),true);
  await click(/^Confirm order/);
  await click(/^Remove member pay/);
  await click('Apply to diagram');
  await click('Explore Checkout');
  await page.locator('details[open]').getByText(/2 declarations/).waitFor();
  await page.locator('#component-evidence').getByText(/Connections for Checkout/).waitFor();
  await click('Edit code groups');
  await click('Remove group');
  await click('Apply to diagram');
  await page.locator('#component-diagram').getByRole('button',{name:'Explore db',exact:true}).waitFor();
});

test('role choices stay separate on Compose and Kubernetes, including cancellation',async t=>{
  const ctx=await open(t,{'compose.yaml':'services: {api: {build: ./app}}',
    'k8s/s.yaml':'apiVersion: v1\nkind: Pod\nmetadata: {name: api}', 'app/start.go':'package api\nfunc Run(){ save() }\nfunc save(){}'});
  const {page,click,button}=ctx;
  await click('Focus api');
  await click('Manage source');
  await click('Save & close');
  await mapTool(page,'Code structure');
  await click('Group code');
  await add(ctx,'Request',['Run ·']);
  await click('Apply to diagram');
  await button('Explore Request').waitFor();
  await click('Close implementation');
  await switchMap(page,'Discovery method','kubernetes');
  await click(/^Focus api · default/);
  await click('Manage source');
  await click('Add app');
  await click('Save & close');
  await mapTool(page,'Code structure');
  await click('Group code');
  assert.equal(await editor(page).getByLabel('Group name').inputValue(),'');
  await add(ctx,'Kube only',['app/start.go']);
  await click('Cancel code groups');
  await click('Close implementation');
  await switchMap(page,'Discovery method','compose');
  await click('Focus api');
  await mapTool(page,'Code structure');
  await click('My groups');
  await button('Explore Request').waitFor();
  assert.equal(await button('Explore Kube only').count(),0);
});

test('paged member choices remain scoped to exact declarations and edits are transactional',async t=>{
  const ctx=await open(t,{'app/worker.js':Array.from({length:36},(_,i)=>'function job'+i+'(){}').join('\n')});
  const {page,click,button}=ctx;
  await inspectRole(ctx);
  await click('Group code');
  const dialog=editor(page);
  await dialog.getByLabel('Group name').fill('Daily');
  await click('Next choices');
  await dialog.getByRole('checkbox',{name:/Assign job35 ·/}).check();
  await dialog.getByLabel('Filter members').fill('job0');
  await dialog.getByRole('checkbox',{name:/Assign job0 ·/}).check();
  await click('Apply to diagram');
  await click('Explore Daily');
  await page.locator('details[open]').getByText(/2 declarations/).waitFor();
  await click('Edit code groups');
  await dialog.getByLabel('Group name').fill('Cancelled');
  await click('Cancel code groups');
  await button('Explore Daily').waitFor();
  await click('Close implementation');
  await click('Manage source');
  await page.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  await click(/^Use only job0 ·/);
  await click('Save & close');
  await mapTool(page,'Code structure');
  await click('Group code');
  await dialog.getByRole('button',{name:'Files',exact:true}).click();
  assert.equal(await dialog.getByRole('checkbox',{name:'Assign app/worker.js'}).isDisabled(),true);
  assert.equal(await dialog.getByLabel('Group name').inputValue(),'');
});

test('regrouping clears the old arrow and keeps the exact source destination on its new arrow',async t=>{
  const ctx=await open(t,{'app/tasks.py':'def launch():\n    deliver()\ndef deliver(): pass'});
  const {page,click}=ctx;
  await inspectRole(ctx);
  await click('By module');
  const evidence=page.locator('#component-evidence');
  const site=evidence.getByRole('link',{name:/Open .*tasks.py .* in Browse/});
  await evidence.getByRole('button',{name:/^Inspect .*tasks to tasks/}).click();
  const original=await site.getAttribute('href');
  await click('By declaration');
  await page.getByRole('button',{name:'launch to deliver',exact:true}).waitFor();
  assert.equal(await site.count(),0);
  await click('launch to deliver');
  assert.equal(await site.getAttribute('href'),original);
  await evidence.getByRole('link',{name:'Explore deliver'}).waitFor();
});

test('a Java type overrides its file for imports and retains the import site',async t=>{
  const ctx=await open(t,{
    'app/front/Client.java':'package front; import back.Flag; class Client {}',
    'app/back/Flag.java':'package back; public @interface Flag {}',
    'app/back/Other.java':'package back; class Other {}',
  });
  const {page,click}=ctx;
  await inspectRole(ctx);
  await click('Group code');
  await add(ctx,'Domain',['app/back/Flag.java','app/back/Other.java']);
  await click('New group');
  await add(ctx,'Configuration',['Flag ·']);
  await click('Apply to diagram');
  await click('front to Configuration');
  const reader=page.locator('#component-evidence');
  const site=reader.getByRole('link',{name:/Open .*Client.java .* in Browse/});
  const target=reader.getByRole('link',{name:'Open Flag in Browse'});
  await site.waitFor();
  assert.match(await target.getAttribute('title'),/app\/back\/Flag.java/);
  assert.notEqual(await site.getAttribute('href'),await target.getAttribute('href'));
});
