import assert from 'node:assert/strict';
import {buildHost,browser,startHost,workspace} from './support.mjs';
if(!process.argv.includes('--no-build'))buildHost();
const input=await workspace({files:{'compose.yaml':'services: {web: {depends_on: [api]}, api: {}}','a.py':'def first_leaf(): pass\ndef first(): first_leaf()\ndef second_leaf(): pass\ndef second(): second_leaf()\nfrom .util import helper\n','__init__.py':'','util.py':'def helper(): pass\n'}});let host,chrome;

async function mountEditorFrame(tab, height) {
 const fixture=host.url+'/editor-fixture';
 await tab.route(fixture,route=>route.fulfill({contentType:'text/html',body:
  `<iframe title="Vizzi" width="1250" height="${height}" sandbox="allow-scripts allow-same-origin allow-forms allow-downloads"></iframe>`}));
 const views=new Set(['/', '/present', '/browse', '/architecture', '/dependencies', '/explore', '/setup', '/compare']);
 await tab.route(url=>url.origin===host.url && views.has(url.pathname),async route=>{
  const response=await route.fetch();
  const headers=response.headers();
  headers['content-security-policy']=headers['content-security-policy'].replace(/; frame-ancestors [^;]+/,"; frame-ancestors 'self'");
  await route.fulfill({response,headers});
 });
 await tab.goto(fixture);
 await tab.evaluate(async()=>{
  const {createDeliveryClient}=await import('/workspace-delivery.mjs');
  const frame=document.querySelector('iframe');
  let port;
  const client=createDeliveryClient({send:message=>port.postMessage(message),timeout:4000});
  window.addEventListener('message',event=>{
   const {protocol,version,type,document}=event.data ?? {};
   if(event.source!==frame.contentWindow || event.origin!==location.origin || protocol!=='vizzi-delivery-connect' || type!=='hello')return;
   port?.close();
   const channel=new MessageChannel();
   port=channel.port1;
   port.onmessage=({data})=>{
    client.receive(data);
    if(data.type==='connected')window.editorMode=data.mode;
   };
   frame.contentWindow.postMessage({protocol,version,type:'attach',document,challenge:crypto.randomUUID()},location.origin,[channel.port2]);
  });
  window.deliver=action=>client.deliver(action);
  frame.src='/present';
 });
 return tab.frameLocator('iframe');
}

async function verifyShallowReveal() {
 const tab=await chrome.newPage({viewport:{width:1300,height:500}});
 try {
  await tab.addInitScript(()=>document.addEventListener('DOMContentLoaded',()=>{
   const source=document.getElementById('source');
   if(source)source.style.height='0';
  }));
  const frame=await mountEditorFrame(tab,120);
  const result=await tab.evaluate(()=>window.deliver({kind:'reveal'}));
  assert.deepEqual(result,{state:'applied'});
  const selected=frame.getByRole('link',{name:'Browse',exact:true});
  await selected.waitFor({timeout:3000});
  assert.equal(await selected.getAttribute('aria-current'),'page');
  assert.equal(await frame.locator('#source').evaluate(source=>source.clientHeight),0);
 } finally {await tab.close();}
}

async function verifyMapAndMatrixDelivery(call, snapshot) {
 const tab=await chrome.newPage({viewport:{width:1300,height:920}});
 tab.setDefaultTimeout(5000);
 let matrixRequests=0;
 tab.on('request',request=>{if(new URL(request.url()).pathname==='/api/dependency-matrix')matrixRequests++;});
 try {
  const frame=await mountEditorFrame(tab,850);
  const deliver=action=>tab.evaluate(action=>window.deliver(action),action);
  assert.deepEqual(await deliver({kind:'reveal'}),{state:'applied'});
  const matrixLink=frame.getByRole('link',{name:'Dependencies',exact:true});
  const architecture=frame.getByRole('link',{name:'Architecture',exact:true});
  const openArchitecture=async()=>{
   await architecture.click();
   await tab.waitForFunction(()=>window.editorMode==='architecture',{},{timeout:3000});
   assert.equal(await architecture.getAttribute('aria-current'),'page');
  };
  await openArchitecture();
  assert.deepEqual(await deliver({kind:'reveal'}),{state:'applied'});
  assert.equal(await architecture.getAttribute('aria-current'),'page');
  assert.equal(matrixRequests,0);
  const openMatrix=async()=>{
   await matrixLink.click();
   await tab.waitForFunction(()=>window.editorMode==='matrix',{},{timeout:3000});
   assert.equal(await matrixLink.getAttribute('aria-current'),'page');
  };
  await openMatrix();
  assert.deepEqual(await deliver({kind:'reveal'}),{state:'applied'});
  assert.equal(await matrixLink.getAttribute('aria-current'),'page');

  await frame.getByRole('button',{name:'a.py → util.py, 1 reference',exact:true}).click();
  await frame.getByRole('button',{name:'a.py:5',exact:true}).click();
  const evidence=frame.getByRole('link',{name:'Open in Browse',exact:true});
  const url=new URL(await evidence.getAttribute('href'),host.url);
  assert.equal(url.pathname,'/browse');
  const anchor=new URLSearchParams(url.hash.slice(1));
  const fileAction={kind:'file',snapshot,file:anchor.get('editor-file'),version:anchor.get('version'),line:5};
  assert.notEqual(await evidence.getAttribute('target'),'_blank');
  await evidence.click();
  const title=frame.locator('#file-title').getByText('a.py',{exact:true});
  await title.waitFor();
  const imported=frame.locator('#source [data-line="5"] .source-text');
  await imported.waitFor();
  assert.equal(await imported.textContent(),'from .util import helper');

  await openMatrix();
  await evidence.waitFor();
  assert.equal(matrixRequests,1);
  await frame.getByRole('link',{name:'Open util.py in Browse',exact:true}).click();
  await frame.locator('#file-title').getByText('util.py',{exact:true}).waitFor();

  const openSetup=async()=>{
   await frame.getByLabel('Settings',{exact:true}).click();
   await frame.getByRole('link',{name:'Project setup'}).click();
   await tab.waitForFunction(()=>window.editorMode==='setup',null,{timeout:3000});
   await frame.getByRole('heading',{name:'Project setup',exact:true}).waitFor();
  };
  for(const open of [openMatrix,openArchitecture,openSetup]){
   await open();
   assert.deepEqual(await deliver(fileAction),{state:'applied'});
   await title.waitFor();
   await open();
   assert.deepEqual(await deliver({kind:'call',snapshot,call}),{state:'applied'});
   await frame.locator('[data-name="first_leaf"] .code-line').first().waitFor();
  }
  await openSetup();
  assert.deepEqual(await deliver({kind:'reveal'}),{state:'applied'});
  assert.equal(await tab.evaluate(()=>window.editorMode),'setup');
  assert.deepEqual(await deliver({kind:'review'}),{state:'applied'});
  assert.equal(await frame.getByRole('link',{name:'Compare',exact:true}).getAttribute('aria-current'),'page');

  const legacy=await chrome.newPage();
  try {
   const exploreUrl=host.url+'/explore?reading=kept';
   const verifyOpenedFile=async()=>{
    await legacy.waitForURL(host.url+'/browse?reading=kept',{timeout:5000});
    await legacy.locator('#file-title').getByText('a.py',{exact:true}).waitFor();
    assert.equal(await legacy.locator('#source [data-line="5"] .source-text').textContent(),'from .util import helper');
   };
   await legacy.goto(exploreUrl+url.hash);
   await verifyOpenedFile();

   await legacy.goto(exploreUrl);
   await legacy.getByRole('link',{name:'Explore',exact:true}).waitFor();
   await legacy.evaluate(fragment=>{location.hash=fragment;},url.hash);
   await verifyOpenedFile();
  } finally {await legacy.close();}
 } finally {await tab.close();}
}

try {
 host=await startHost(input,1);chrome=await browser({desktopBus:false});
 await verifyShallowReveal();
 const post=async(path,body)=>{const response=await fetch(host.url+path,{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify(body)});assert.ok(response.ok,await response.clone().text());return response.json();};
 await post('/api/workspace/start',{});let status;const deadline=Date.now()+10000;
 do{status=await fetch(host.url+'/api/status').then(r=>r.json());assert.ok(Date.now()<deadline);if(status.pending)await new Promise(r=>setTimeout(r,20));}while(status.pending);
 async function call(name){const functions=await post('/api/structure',{snapshot:status.snapshot,query:{kind:'inventory',area:'a.py',search:name,offset:0,functions_only:true}});const symbol=functions.items.map(x=>x.symbol).find(s=>s.name===name);assert.ok(symbol);const result=await post('/api/structure',{snapshot:status.snapshot,query:{kind:'calls',symbol:symbol.id,area:'a.py',offset:0}});return result.items[0].id;}
 const first=await call('first'),second=await call('second');
 await verifyMapAndMatrixDelivery(first,status.snapshot);
 const link=call=>'#editor-call='+call+'&snapshot='+status.snapshot;
 const direct=await chrome.newPage(),directErrors=[];
 direct.on('pageerror',error=>directErrors.push(error.message));
 await direct.goto(host.url+'/'+link(first));
 assert.deepEqual(directErrors,[]);
 await direct.locator('[data-name="first_leaf"] .code-line').first().waitFor({timeout:10000});
 assert.equal(new URL(direct.url()).pathname,'/explore');
 assert.equal(new URL(direct.url()).hash,'');
 assert.deepEqual(directErrors,[]);
 await direct.close();
 async function page(){const value=await chrome.newPage();value.setDefaultTimeout(10000);value.errors=[];value.on('pageerror',error=>value.errors.push(error.message));await value.goto(host.url+'/explore');await value.waitForFunction(()=>document.querySelector('#visual-source-status').textContent === 'Ready');return value;}
 const newest=await page();let held,release;const blocked=new Promise(r=>{held=r;});
 await newest.route('**/api/editor/call',async route=>{if(route.request().postDataJSON().query.call===first){await new Promise(r=>{release=r;held();});await route.fulfill({status:500,body:'obsolete failure'}).catch(()=>{});}else await route.continue();});
 await newest.evaluate(hash=>{location.hash=hash;},link(first));await blocked;
 await newest.evaluate(hash=>{location.hash=hash;},link(second));await newest.locator('[data-name="second_leaf"] .code-line').first().waitFor();release();
 await newest.waitForTimeout(100);assert.equal(await newest.locator('[data-name="first"]').count(),0);assert.equal(await newest.locator('#visual-error').isVisible(),false);assert.deepEqual(newest.errors,[]);await newest.close();
 const manual=await page();let manualRelease,manualStarted;const waiting=new Promise(r=>{manualStarted=r;});
 await manual.route('**/api/editor/call',async route=>{await new Promise(r=>{manualRelease=r;manualStarted();});await route.fulfill({status:500,body:'cancelled lookup failed'}).catch(()=>{});});
 await manual.evaluate(hash=>{location.hash=hash;},link(first));await waiting;
 await manual.getByRole('banner').getByRole('button',{name:'Add function',exact:true}).click();await manual.getByLabel('Find a function',{exact:true}).fill('second');await manual.getByRole('button',{name:'Find functions',exact:true}).click();await manual.locator('[data-add-symbol][data-name="second"]').click();manualRelease();
 await manual.locator('[data-name="second"] .code-line').first().waitFor();await manual.waitForTimeout(100);assert.equal(await manual.locator('[data-name="first"]').count(),0);assert.equal(await manual.locator('#visual-error').isVisible(),false);assert.deepEqual(manual.errors,[]);await manual.close();
 console.log('browser delivery: shallow editor reveal, matrix evidence, architecture and matrix routing, newest legacy action and manual navigation cancellation');
} finally {await chrome?.close();await host?.close();await input.close();}
