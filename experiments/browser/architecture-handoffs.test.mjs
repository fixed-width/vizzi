import {after,before,test} from 'node:test';
import assert from 'node:assert/strict';
import {browser,buildHost,startHost,workspace} from './support.mjs';
import {mapTool} from './architecture-controls.mjs';

let chrome;
before(async()=>{
  if(!process.argv.includes('--no-build'))buildHost();
  chrome=await browser({desktopBus:false});
});
after(()=>chrome?.close());

const files={
  'compose.yaml':'services:\n  worker: {build: ./worker, depends_on: [db]}\n  db: {image: postgres}\n  other: {depends_on: [db]}',
  'worker/main.go':'package main\nfunc main(){\n'+'  remote()\n'.repeat(22)+'  persist()\n}\nfunc persist(){ save() }\nfunc save(){}',
  'other/run.py':'def unrelated(): pass',
};
const button=(page,name)=>page.getByRole('button',{name,exact:typeof name==='string'});
const link=(page,name)=>page.getByRole('link',{name,exact:typeof name==='string'});
async function popup(page,control){
  const [next]=await Promise.all([page.waitForEvent('popup'),control.click()]);
  return next;
}
async function back(page){
  await Promise.all([page.waitForEvent('close'),link(page.getByRole('navigation',{name:'View modes'}),'Architecture').click()]);
}
async function fixture(t,content=files){
  const input=await workspace({files:content});
  const host=await startHost(input,1);
  const context=await chrome.newContext({viewport:{width:1320,height:820}});
  context.setDefaultTimeout(5000);
  const errors=[];
  context.on('page',p=>p.on('pageerror',e=>errors.push(e.message)));
  t.after(async()=>{await context.close();await host.close();await input.close();assert.deepEqual(errors,[]);});
  const page=await context.newPage();
  await page.goto(host.url+'/architecture');
  await page.locator('#systems:enabled').waitFor();
  return {host,context,page,click:name=>button(page,name).click()};
}

test('each departure returns to its own position with a way back to the newer map',async t=>{
  const {page,click}=await fixture(t);
  await click('Focus worker');
  await click('worker to db');
  await click('Pin worker');
  const source=await popup(page,link(page,'Open declaration'));
  await source.locator('#file-title').getByText('compose.yaml',{exact:true}).waitFor();
  await click('Focus other');
  const other=await popup(page,link(page,'Open declaration'));
  await other.locator('#file-title').getByText('compose.yaml',{exact:true}).waitFor();
  await click('Focus db');
  await back(source);
  await click('Resume worker');
  await page.locator('#inventory [aria-pressed=true]').getByText('worker',{exact:true}).waitFor();
  await page.getByRole('article',{name:'Pinned worker'}).waitFor();
  assert.equal(await button(page,'Focus worker').getAttribute('aria-pressed'),'true');
  // Return from a second tab while the first return is still reading its pin.
  const pin=Promise.withResolvers();
  await page.route('**/api/window?*',async route=>{
    await pin.promise;
    await route.continue();
  });
  try {
    await click('Resume db');
    await page.locator('#inventory [aria-pressed=true]').getByText('db',{exact:true}).waitFor();
    await back(other);
    await button(page,'Resume other').waitFor();
    assert.equal(await button(page,'Resume other').isDisabled(),true);
  } finally {
    pin.resolve();
  }
  await page.locator('#systems:enabled').waitFor();
  await click('Resume other');
  await page.locator('#inventory [aria-pressed=true]').getByText('other',{exact:true}).waitFor();
});

test('a direct service entry reveals project calls beyond page one in the active Explore task',async t=>{
  const {page,click,context,host}=await fixture(t);
  const prior=await context.newPage();
  await prior.goto(host.url+'/explore');
  async function open(name){
    await button(prior.getByRole('banner'),'Add function').click();
    await prior.getByLabel('Find a function',{exact:true}).fill(name);
    await button(prior,'Find functions').click();
    await prior.locator('[data-add-symbol][data-name="'+name+'"]').first().click();
    await prior.locator('[data-view][data-name="'+name+'"] .code-line').first().waitFor();
  }
  const saved=async name=>prior.waitForFunction(name=>{
    const key=Object.keys(localStorage).find(k=>k.startsWith('vizzi.visual.tasks.v1.'));
    return key && JSON.parse(localStorage[key]).tasks.some(t=>JSON.parse(t.layout).views.some(v=>v.symbol.name===name));
  },name);
  await prior.waitForFunction(()=>document.querySelector('#visual-source-status').textContent==='Ready');
  await open('unrelated');
  await saved('unrelated');
  await click('Focus worker');
  const explore=await popup(page,link(page,'Explore main'));
  await explore.locator('[data-view][data-name=unrelated]').waitFor();
  const calls=explore.locator('[data-view][data-name=main] .calls-popover');
  await explore.locator('[data-view][data-name=main] .code-line').first().waitFor();
  assert.equal(await calls.isVisible(),false);
  await button(explore.locator('[data-view][data-name=main]'),'Calls').click();
  await button(calls,/^persist · line/).waitFor();
  assert.match(await calls.getByRole('button').first().innerText(),/persist/);
  await button(calls,/^persist · line/).click();
  await explore.locator('[data-view][data-name=persist] .code-line').first().waitFor();
  await saved('persist');
  await open('save');
  await saved('save');
  await back(explore);
  assert.equal(await button(page,'Focus worker').getAttribute('aria-pressed'),'true');
  const state=await prior.evaluate(()=>JSON.parse(localStorage[Object.keys(localStorage).find(k=>k.startsWith('vizzi.visual.tasks.v1.'))]));
  assert.deepEqual(state.tasks.map(t=>JSON.parse(t.layout).views.map(v=>v.symbol.name)),[['unrelated','main','persist'],['unrelated','save']]);
});

test('multiple handlers require an explicit choice and external images offer only evidence',async t=>{
  const {page,click}=await fixture(t,{'compose.yaml':files['compose.yaml'],
    'worker/routes.py':"@api.get('/a')\ndef first(): pass\n@api.get('/b')\ndef second(): pass"});
  await click('Focus worker');
  await click('Choose entry point');
  const dialog=page.getByRole('dialog');
  const explore=await popup(page,link(dialog,/Explore second/));
  await explore.locator('[data-view][data-name=second]').waitFor();
  await back(explore);
  assert.equal(await dialog.isVisible(),false);
  assert.equal(await button(page,'Choose entry point').count(),0);
  await link(page,'Explore second').waitFor();
  await click('Change entry point');
  assert.equal(await link(dialog,/Explore second/).getAttribute('aria-current'),'true');
  const next=await popup(page,link(dialog,/Explore first/));
  await next.locator('[data-view][data-name=first]').waitFor();
  await back(next);
  await link(page,'Explore first').waitFor();
  await page.getByLabel('Direction',{exact:true}).selectOption('out');
  await link(page,'Explore first').waitFor();
  await link(page.getByRole('navigation',{name:'View modes'}),'Browse').click();
  await link(page.getByRole('navigation',{name:'View modes'}),'Architecture').click();
  await link(page,'Explore first').waitFor();
  await click('Focus db');
  assert.equal(await link(page,/^Explore /).count(),0);
  await click('worker to db');
  await page.getByRole('article',{name:'worker',exact:true}).waitFor();
  assert.equal(await button(page,'Start trail').count(),0);
});

test('an embedded temporary configuration warns before losing evidence and allows staying',async t=>{
  const {page,host}=await fixture(t);
  await page.route(host.url+'/embedded',r=>r.fulfill({contentType:'text/html',body:'<iframe width="1200" height="780" src="/architecture" sandbox="allow-forms allow-scripts allow-same-origin"></iframe>'}));
  await page.route(host.url+'/architecture',async route=>{
    const resp=await route.fetch(), headers=resp.headers();
    headers['content-security-policy']=headers['content-security-policy'].replace(/; frame-ancestors [^;]+/,"; frame-ancestors 'self'");
    await route.fulfill({response:resp,headers});
  });
  await page.goto(host.url+'/embedded');
  const frame=page.frameLocator('iframe');
  await mapTool(frame,'Configuration');
  await frame.getByLabel('Variables file').setInputFiles({name:'demo.env',mimeType:'text/plain',buffer:Buffer.from('KEY=private-setting')});
  await button(frame,'Apply configuration').click();
  await frame.getByText(/demo.env/).waitFor();
  await button(frame,'Focus worker').click();
  await button(frame,'worker to db').click();
  await button(frame,'Pin worker').click();
  await link(frame,'Open declaration').click();
  await button(frame,'Stay on map').click();
  await frame.getByRole('article',{name:'Pinned worker'}).waitFor();
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify(sessionStorage)),/demo.env|private-setting/);
});

test('Browse keeps the service scope, opens a declaration and carries the return through Explore',async t=>{
  const {click,page}=await fixture(t);
  await click('Focus worker');
  const browse=await popup(page,link(page,'Browse source'));
  const scope=browse.getByRole('region',{name:'Source for worker'});
  await scope.getByText('worker/main.go',{exact:true}).waitFor();
  assert.doesNotMatch(await scope.innerText(),/other\/run/);
  await button(browse,'Show whole repository').click();
  await browse.getByRole('searchbox',{name:'Search',exact:true}).waitFor();
  await button(browse,'Return to worker source').click();
  await button(scope,'Declarations').click();
  await button(scope,/^Open persist /).click();
  await browse.locator('#file-title').getByText('worker/main.go',{exact:true}).waitFor();
  await link(browse.getByRole('navigation',{name:'View modes'}),'Explore').click();
  await button(browse,'Return to worker').waitFor();
  await Promise.all([browse.waitForEvent('close'),button(browse,'Return to worker').click()]);
  assert.equal(await button(page,'Focus worker').getAttribute('aria-pressed'),'true');
});

test('Explore uses the detected folder before and after saving a source link',async t=>{
  const {page,click}=await fixture(t);
  await click('Focus worker');
  const entry=link(page,'Explore main');
  const label=page.locator('#declaration .saved-source');
  await entry.waitFor();
  assert.equal(await label.innerText(),'Source · worker/');
  assert.match(await label.getAttribute('title'),/Compose build context/);
  const explore=await popup(page,entry);
  await explore.locator('[data-view][data-name=main] .code-line').first().waitFor();
  await back(explore);
  assert.equal(await label.innerText(),'Source · worker/');
  await click('Manage source');
  await click('Save this folder');
  await entry.waitFor();
  assert.equal(await label.innerText(),'Saved source · worker/');
  await click('Preview declaration');
  const declaration=page.getByRole('dialog');
  assert.match(await declaration.innerText(),/Compose build context · worker\//);
  await page.keyboard.press('Escape');
  await click('Manage source');
  await click('Unlink source');
  await entry.waitFor();
  assert.equal(await label.innerText(),'Source · worker/');
});

test('Browse selection preserves two roots, rejects an outdated draft and clears only the current role',async t=>{
  const {click,page}=await fixture(t);
  await click('Focus worker');
  await click('Manage source');
  await click('Save this folder');
  const saved=page.getByText('Saved source · worker/',{exact:true});
  await saved.waitFor();
  async function picker(){
    await click('Manage source');
    const browse=await popup(page,link(page,'Change source'));
    await button(browse,'Add other').click();
    return browse;
  }
  const first=await picker();
  const second=await picker();
  await Promise.all([first.waitForEvent('close'),button(first,'Save for worker').click()]);
  await page.getByText(/Saved source · worker\/ \+ 1 more/).waitFor();
  await button(second,'Save for worker').click();
  await second.getByText(/source choice changed/i).waitFor();
  await button(second,'Cancel').click();
  await button(second,'Discard changes').click();
  const reader=await popup(page,link(page,'Browse source'));
  const scope=reader.getByRole('region',{name:'Source for worker'});
  await scope.getByText('worker/main.go',{exact:true}).waitFor();
  await scope.getByText('other/run.py',{exact:true}).waitFor();
  await back(reader);
  await click('Manage source');
  await click('Unlink source');
  assert.equal(await saved.count(),0);
  await link(page,'Browse source').waitFor();
});

test('a deployment declaration cannot be saved as implementation code',async t=>{
  const {page,click}=await fixture(t);
  await click('Focus db');
  await click('Manage source');
  const browse=await popup(page,link(page,'Link source'));
  const scope=browse.getByRole('region',{name:'Choose source for db'});
  await button(scope,'Files').click();
  await scope.getByText('worker/main.go',{exact:true}).waitFor();
  assert.equal(await button(scope,'Add compose.yaml').count(),0);
  await button(scope,'Add other/run.py').click();
  await Promise.all([browse.waitForEvent('close'),button(browse,'Save for db').click()]);
  await page.getByText('Saved source · other/run.py',{exact:true}).waitFor();
  await click('Focus worker');
  assert.equal(await page.getByText('Saved source · other/run.py',{exact:true}).count(),0);
});

test('finding an unassigned file offers a reviewed link to an eligible role',async t=>{
  const {page,click}=await fixture(t);
  await click('Focus worker');
  const browse=await popup(page,link(page,'Browse source'));
  await browse.locator('#file-title').getByText('worker/main.go',{exact:true}).waitFor();
  await button(browse,'Find in Architecture').click();
  await button(browse,'Choose a service').click();
  await page.getByText(/Link worker\/main.go/).waitFor();
  await click('Focus other');
  await click('Save for other');
  await page.getByText('Saved source · worker/main.go',{exact:true}).waitFor();
  await click('Focus worker');
  assert.equal(await page.getByText('Saved source · worker/main.go',{exact:true}).count(),0);
  const metadata=await popup(page,link(page,'Open declaration'));
  await metadata.locator('#file-title').getByText('compose.yaml',{exact:true}).waitFor();
  await button(metadata,'Find in Architecture').click();
  await metadata.getByText(/cannot be linked as implementation code/).waitFor();
  assert.equal(await button(metadata,'Choose a service').count(),0);
});

test('embedded Browse can save source for the exact service and return to its pin',async t=>{
  const {page,host}=await fixture(t);
  await page.route(host.url+'/embedded',r=>r.fulfill({contentType:'text/html',body:'<iframe width="1200" height="780" src="/architecture" sandbox="allow-forms allow-scripts allow-same-origin"></iframe>'}));
  await page.route(url=>url.origin===host.url && ['/architecture','/browse'].includes(url.pathname),async route=>{
    const response=await route.fetch(),headers=response.headers();
    headers['content-security-policy']=headers['content-security-policy'].replace(/; frame-ancestors [^;]+/,"; frame-ancestors 'self'");
    await route.fulfill({response,headers});
  });
  await page.goto(host.url+'/embedded');
  const frame=page.frameLocator('iframe');
  await button(frame,'Focus worker').click();
  await button(frame,'worker to db').click();
  await button(frame,'Pin worker').click();
  await button(frame,'Manage source').click();
  await link(frame,'Choose in Browse').click();
  await button(frame,'Files').click();
  await button(frame,'Use only worker/main.go').click();
  await button(frame,'Save for worker').click();
  await frame.getByText('Saved source · worker/main.go',{exact:true}).waitFor();
  await frame.getByRole('article',{name:'Pinned worker'}).waitFor();
  assert.equal(await button(frame,'worker to db').getAttribute('aria-pressed'),'true');
});

test('two commands in separate folders open the chosen function rather than the first same-named declaration',async t=>{
  const {page,click}=await fixture(t,{'compose.yaml':files['compose.yaml'],
    'worker/one/main.go':'package main\nfunc main(){first()}',
    'worker/two/main.go':'package main\nfunc main(){second()}'});
  await click('Focus worker');
  await click('Choose entry point');
  const choices=page.getByRole('dialog',{name:'Choose entry point'});
  const target=choices.getByTitle(/Explore main · worker\/two\/main.go/);
  const explore=await popup(page,target);
  await explore.locator('[data-view][data-name=main] .code-line').getByText(/second/).first().waitFor();
  await back(explore);
  await page.getByTitle(/Explore main · worker\/two\/main.go/).waitFor();
  await click('Focus db');
  await click('Focus worker');
  await page.getByTitle(/Explore main · worker\/two\/main.go/).waitFor();
});

test('service actions share the same secondary appearance and keep one primary action in both themes',async t=>{
  const {page,click}=await fixture(t);
  await click('Focus worker');
  const main=link(page,'Explore main');
  await main.waitFor();
  const style=locator=>locator.evaluate(node=>{
    const s=getComputedStyle(node);
    return [s.color,s.backgroundColor,s.borderTopColor,s.borderTopWidth,s.borderRadius,s.textDecorationLine,s.height];
  });
  for(const colorScheme of ['light','dark']){
    await page.emulateMedia({colorScheme});
    const secondary=await style(button(page,'Manage source'));
    for(const item of [link(page,'Open declaration'),link(page,'Browse source'),button(page,'Preview declaration'),button(page,'Overview')]){
      assert.deepEqual(await style(item),secondary);
    }
    assert.notEqual((await style(main))[1],secondary[1]);
    assert.equal((await style(main))[6],secondary[6]);
  }
  await click('Focus db');
  assert.notEqual((await style(link(page,'Open declaration')))[1],(await style(button(page,'Manage source')))[1]);
});

test('denied session storage offers a safe way to remain on the map',async t=>{
  const {page,click}=await fixture(t);
  await click('Focus worker');
  await click('worker to db');
  await click('Pin worker');
  await page.evaluate(()=>{Storage.prototype.setItem=()=>{throw new Error('Storage full');};});
  await link(page.getByRole('navigation',{name:'View modes'}),'Browse').click();
  await click('Stay on map');
  await page.getByRole('article',{name:'Pinned worker'}).waitFor();
});

test('a Kubernetes workload choice follows the workload before offering a source assignment',async t=>{
  const pod=n=>'apiVersion: v1\nkind: Pod\nmetadata: {name: '+n+', labels: {app: basket}}';
  const {page,click}=await fixture(t,{'k8s/system.yaml':[
    'apiVersion: v1\nkind: Service\nmetadata: {name: cart}\nspec: {selector: {app: basket}}',
    pod('green'),pod('blue')].join('\n---\n'),'basket/run.py':'def run(): pass'});
  await click(/^Focus cart /);
  await click('Choose workload');
  await click(/^Inspect blue /);
  await page.locator('#inventory [aria-pressed=true]').getByText('blue',{exact:true}).waitFor();
  await click('Manage source');
  const browse=await popup(page,link(page,'Link source'));
  await button(browse,'Add basket').click();
  await Promise.all([browse.waitForEvent('close'),button(browse,/^Save for blue/).click()]);
  await page.getByText('Saved source · basket/',{exact:true}).waitFor();
  await click(/^Focus green /);
  assert.equal(await link(page,'Browse source').count(),0);
});

test('source selection distinguishes a declaration in a shared file and supports cancel from Browse',async t=>{
  const {page,click}=await fixture(t);
  await click('Focus worker');
  await click('Manage source');
  const browse=await popup(page,link(page,'Choose in Browse'));
  await button(browse,'Declarations').click();
  await button(browse,/^Use only persist · worker\/main.go/).click();
  await Promise.all([browse.waitForEvent('close'),button(browse,'Save for worker').click()]);
  const reader=await popup(page,link(page,'Browse source'));
  const scope=reader.getByRole('region',{name:'Source for worker'});
  await button(scope,/^Open persist/).waitFor();
  assert.equal(await button(scope,/^Open save /).count(),0);
  await back(reader);
  await click('Manage source');
  const changed=await popup(page,link(page,'Change source'));
  await button(changed,'Add other').click();
  await button(changed,'Return to worker').click();
  await button(changed,'Keep editing').click();
  await button(changed,'Remove other').waitFor();
  await Promise.all([changed.waitForEvent('close'),button(changed,'Cancel').click().then(()=>button(changed,'Discard changes').click())]);
  assert.match(await page.locator('#declaration').innerText(),/Saved source · persist/);
});

test('a later-page entry follows the service across reloads and stays local to its configuration and source',async t=>{
  const {page,click}=await fixture(t,{
    'compose.yaml':files['compose.yaml'],
    'compose.alternate.yml':'services: {worker: {depends_on: [db]}}',
    'worker/routes.py':Array.from({length:40},(_,i)=>"@api.get('/"+i+"')\ndef route"+i+"(): pass").join('\n'),
    'alternate/routes.py':"@api.get('/before')\ndef before(): pass\n@api.get('/after')\ndef after(): pass",
  });
  await click('Focus worker');
  await click('Choose entry point');
  await click('Next entry points');
  const dialog=page.getByRole('dialog',{name:'Choose entry point'});
  const source=await popup(page,link(dialog,'Explore route39'));
  await source.locator('[data-view][data-name=route39]').waitFor();
  await back(source);
  const entry=link(page,'Explore route39');
  await entry.waitFor();
  await page.reload();
  await click('Focus worker');
  await entry.waitFor();
  await click('Change entry point');
  await button(dialog,'Previous entry points').waitFor();
  await page.keyboard.press('Escape');
  await entry.waitFor();
  await mapTool(page,'Configuration');
  await page.getByRole('combobox',{name:'Overlay'}).selectOption({label:'compose.alternate.yml'});
  await click('Apply configuration');
  await button(page,'Choose entry point').waitFor();
  assert.equal(await entry.count(),0);
  await mapTool(page,'Clear configuration');
  await entry.waitFor();
  await click('Manage source');
  const picker=await popup(page,link(page,'Choose in Browse'));
  await button(picker,'Use only alternate').click();
  await Promise.all([picker.waitForEvent('close'),button(picker,'Save for worker').click()]);
  await button(page,'Choose entry point').waitFor();
  assert.equal(await entry.count(),0);
});
