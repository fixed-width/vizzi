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

const compose='services:\n  a: {depends_on: [x]}\n  x: {}\n  y: {depends_on: [b]}\n  b: {}\n';
const kube=name=>'apiVersion: v1\nkind: Service\nmetadata: {name: x, namespace: '+name+'}\n';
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

test('reader groups keep each directed pair and evidence independent',async t=>{
  const {page,click,button}=await open(t,{'compose.yaml':compose});
  await click('a to x');
  await mapFormat(page).selectOption('groups');
  await click('New group');
  const dialog=page.getByRole('dialog',{name:'Edit group'});
  await dialog.getByLabel('Group name').fill('Workers');
  for(const name of ['x','y'])await dialog.getByLabel(name,{exact:true}).check();
  await click('Save group');
  await click('Ungrouped to Workers');
  await page.locator('#graph').getByText('a → x',{exact:true}).waitFor();
  assert.equal(await button('a to b').count(),0);
  assert.equal(await button('a to x').getAttribute('aria-pressed'),'true');
  await click('a to x');
  assert.equal(await page.getByRole('region',{name:'Source evidence'}).isVisible(),false);
  await click('a to x');
  await page.getByRole('article',{name:'a'}).getByText(/depends_on/).first().waitFor();
  await click('Group connections');
  await click('Workers to Ungrouped');
  await click('y to b');
  await page.locator('.group-block summary').filter({hasText:'Workers'}).click();
  await button('Explore x').waitFor();
  await click('Edit Workers');
  await dialog.getByLabel('Group name').fill('Processing');
  await click('Save group');
  await button('Processing to Ungrouped').waitFor();
  await page.getByRole('article',{name:'y'}).getByText(/depends_on/).first().waitFor();
  await click('Revisit a → x · Depends on');
  await page.getByRole('article',{name:'a'}).waitFor();
});

test('systems list includes unopened and broken scopes, with independent names and places',async t=>{
  const {page,click,button}=await open(t,{'compose.yaml':compose,'broken/compose.yaml':'services: [',
    'k8s/staging/map.yaml':kube('shared'),'k8s/production/map.yaml':kube('shared')},390);
  await click('Focus x');
  await connectionType(page).selectOption('startup');
  await page.getByRole('button',{name:/^Switch map/}).click();
  await button('Inputs for k8s/staging').click();
  await page.getByRole('link',{name:'k8s/staging/map.yaml',exact:true}).waitFor();
  await click('All systems');
  await click('Open system k8s/staging');
  await mapFormat(page).selectOption('groups');
  await page.getByText('Namespace · shared',{exact:true}).waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system k8s/production');
  await page.locator('#systems:enabled').waitFor();
  assert.notEqual(await mapFormat(page).inputValue(), 'groups');
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system broken/compose.yaml');
  await page.getByRole('alert').getByText(/Invalid YAML/).waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system compose.yaml');
  await button('Focus x').waitFor();
  assert.equal(await button('Focus x').getAttribute('aria-pressed'),'true');
  assert.equal(await connectionType(page).inputValue(), 'startup');
  assert.ok(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth));
});

test('large scopes defer neighbours and occurrences and find the last incoming site',async t=>{
  const code='services:\n  caller: {depends_on: [svc512]}\n'+Array.from({length:512},(_,i)=>'  svc'+(i+1)+': {}').join('\n');
  const {page,click,button}=await open(t,{'compose.yaml':code});
  await page.getByText(/513 services · 1 connection/).first().waitFor();
  assert.ok(await page.locator('#inventory [data-service]').count()<=64);
  await page.getByRole('searchbox',{name:/^Find (service|resource)$/}).fill('svc512');
  await click('Focus svc512');
  await click('caller to svc512');
  await page.getByRole('article',{name:'caller'}).getByText(/depends_on/).first().waitFor();
  await click('Coverage');
  await page.getByText(/513 nodes · 1 matched reference/).waitFor();
  await click('Close coverage');
  assert.equal(await button('Focus caller').count(),0);
});

test('4097 independent references are counted and the final page opens the correct line',async t=>{
  const code='services:\n  app:\n    environment:\n'+Array.from({length:4097},(_,i)=>'      KEY'+i+': http://db').join('\n')+'\n  db: {}';
  const {page,click}=await open(t,{'compose.yaml':code});
  await click('Focus app');
  await click('app to db');
  await click('Last references');
  await page.getByRole('article',{name:'app'}).locator('.reference-line').getByText(/KEY4096/).first().waitFor();
  assert.equal(await page.getByLabel('Written reference').locator('option').count(),1);
});

test('refresh restores evidence after edits and labels the old pin after moving or removing a declaration',async t=>{
  const {page,click,edit,button}=await open(t,{'compose.yaml':compose,'extra.py':'pass'});
  await click('a to x');
  await click('Pin a');
  await click('Focus x');
  const pin=page.getByRole('article',{name:'Pinned a'});
  const preview=pin.locator('pre');
  await preview.getByText(/depends_on/).first().waitFor();
  const original=await preview.innerText();
  await edit('extra.py','x=1');
  await page.getByRole('article',{name:'a',exact:true}).waitFor();
  assert.equal(await button('Focus x').getAttribute('aria-pressed'),'true');
  await edit('compose.yaml','# moved\n'+compose);
  await reasons(page).getByText(/line 3/).waitFor();
  assert.equal(await preview.innerText(),original);
  await pin.getByText(/Earlier capture/).waitFor();
  assert.equal(await pin.getByRole('link').count(),0);
  await edit('compose.yaml','services: {a: {}, b: {}}');
  await page.getByText(/no longer available/i).first().waitFor();
  assert.equal(await preview.innerText(),original);
  assert.equal(await button('Focus x').count(),0);
});

test('returning to an overlay with variables requires explicit new input',async t=>{
  const {page,click,button}=await open(t,{
    'compose.yaml':'services: {front: {environment: [DEST]}, shared: {}}',
    'compose.dev.yaml':'services: {dev: {}}',
    'k8s/other.yaml':kube('other'),
  });
  await mapTool(page,'Configuration');
  const configuration=page.getByRole('dialog',{name:'Map configuration'});
  await configuration.getByLabel('Overlay').selectOption({label:'compose.dev.yaml'});
  const file={name:'dev.env',mimeType:'text/plain',buffer:Buffer.from('DEST=http://dev/private-value')};
  await configuration.getByLabel('Variables file').setInputFiles(file);
  await click('Apply configuration');
  await click('front to dev');
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system k8s');
  await button(/^Focus x/).waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click(/^Reopen compose.yaml .*Variables required/);
  const dialog=page.getByRole('dialog',{name:'Repository systems'});
  assert.equal(await button('Reopen configuration').isDisabled(),true);
  await dialog.getByLabel('Variables file for compose.yaml').setInputFiles(file);
  await click('Reopen configuration');
  await page.getByRole('article',{name:'front'}).waitFor();
  assert.doesNotMatch(await page.locator('body').innerText(),/private-value/);
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify([localStorage,sessionStorage])),/private-value|dev.env/);
});

test('late pages cannot replace a different system even when a name repeats',async t=>{
  const code='services:\n  caller: {depends_on: [svc512]}\n'+Array.from({length:512},(_,i)=>'  svc'+(i+1)+': {}').join('\n');
  const {page,click,button}=await open(t,{'compose.yaml':code,'other/compose.yaml':'services: {svc512: {}, second: {}}'});
  let release,held;
  const block=new Promise(resolve=>{release=resolve;});
  const waiting=new Promise(resolve=>{held=resolve;});
  await page.route('**/api/architecture/page',async route=>{
    const response=await route.fetch();
    held();
    await block;
    await route.fulfill({response}).catch(()=>{});
  });
  await page.getByRole('searchbox',{name:/^Find (service|resource)$/}).fill('svc512');
  await click('Focus svc512');
  await waiting;
  await switchMap(page,'Compose file',{label:'other/compose.yaml'});
  await button('Focus second').waitFor();
  release();
  await paint(page);
  assert.equal(await button('caller to svc512').count(),0);
  assert.equal(await page.locator('#total').innerText(),'2');
});

test('unchanged evidence, groups, hidden participants and the table camera survive refresh and scope switches',async t=>{
  const code=compose+Array.from({length:80},(_,i)=>'  worker'+i+': {depends_on: [b]}').join('\n');
  const {page,click,edit,button}=await open(t,{'compose.yaml':code,'dev/compose.yaml':compose,'code.rs':'fn first(){}'});
  await mapFormat(page).selectOption('groups');
  await click('New group');
  const dialog=page.getByRole('dialog',{name:'Edit group'});
  await dialog.getByLabel('Group name').fill('Dispatch');
  await dialog.getByLabel('Find members').fill('x');
  await dialog.getByLabel('x',{exact:true}).check();
  await click('Save group');
  await click('Hide y');
  await mapFormat(page).selectOption('table');
  await click('worker79 to b');
  await click('Pin worker79');
  const graph=page.locator('#graph');
  await graph.evaluate(g=>g.scrollTop=g.scrollHeight);
  await paint(page);
  const scroll=()=>graph.evaluate(g=>g.scrollTop);
  const position=await scroll();
  assert.ok(position>0);
  await edit('code.rs','fn changed(){}');
  await page.getByRole('article',{name:'worker79',exact:true}).locator('.reference-line').waitFor();
  assert.equal(await scroll(),position);
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system dev/compose.yaml');
  await page.locator('#systems:enabled').waitFor();
  assert.equal(await button('Restore y').count(),0);
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system compose.yaml');
  await page.locator('#systems:enabled').waitFor();
  assert.equal(await scroll(),position);
  await button('Restore y').waitFor();
  await page.getByRole('article',{name:'Pinned worker79'}).getByText(/Earlier capture/).waitFor();
  await mapFormat(page).selectOption('groups');
  await page.locator('.group-block').getByText('Dispatch',{exact:true}).waitFor();
});

test('a pin remains readable when the last role disappears', async t=>{
  const {page,click,edit}=await open(t,{'compose.yaml':compose});
  await click('a to x');
  await click('Pin a');
  await edit('compose.yaml','services: {}');
  const pin=page.getByRole('article',{name:'Pinned a'});
  await pin.getByText(/Earlier capture/).waitFor();
  await pin.locator('.reference-line').getByText(/depends_on/).first().waitFor();
  await click('Unpin a');
});

test('paged overview retains counts after inspecting a participant and its declaration',async t=>{
  const code='services:\n  caller: {depends_on: [svc0]}\n'+Array.from({length:512},(_,i)=>'  svc'+i+': {}').join('\n');
  const {page,click,button}=await open(t,{'compose.yaml':code});
  await click('Focus caller');
  await click('caller to svc0');
  await click('Overview');
  assert.match(await button('Explore caller').innerText(),/0 incoming · 1 outgoing/);
  assert.doesNotMatch(await page.locator('#graph').innerText(),/undefined/);
});

test('a code candidate and its saved trail return to the same system but do not follow changed source',async t=>{
  const {page,click,edit,button}=await open(t,{
    'compose.yaml':'services: {client: {build: ./ui, environment: {ADDRESS: "http://backend"}}, backend: {build: ./api}}',
    'ui/app.js':"function load(){fetch('http://backend/a');fetch('http://backend/b')}",
    'api/routes.py':"@app.get('/a')\ndef first(): pass\n@app.get('/b')\ndef second(): pass",
    'k8s/other.yaml':kube('team'),
  });
  await click('client to backend');
  await click('Find matching calls');
  const candidate=page.getByRole('combobox',{name:'Code candidate'});
  await candidate.selectOption({index:1});
  await click('Start trail');
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system k8s');
  await button(/^Focus x/).waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system compose.yaml');
  await candidate.waitFor();
  assert.match(await candidate.locator('option:checked').innerText(),/GET .*b/);
  await button(/^Revisit hop .*GET .*b/).waitFor();
  await edit('api/routes.py','def replacement(): pass');
  await page.getByText(/previous code candidate changed/).first().waitFor();
  assert.equal(await button(/^Revisit hop/).count(),0);
});

test('return from a refreshed branch restores the original occurrence and pin separately',async t=>{
  const {page,click,edit}=await open(t,{'compose.yaml':'services: {caller: {depends_on: [db], environment: {STORE: "http://db"}}, db: {}}','app.py':'pass'});
  await click('caller to db');
  const written=reasons(page);
  await written.getByRole('button').nth(1).click();
  await click('Pin caller');
  await click('Focus db');
  await written.getByRole('button').nth(0).click();
  await click('Unpin caller');
  await edit('app.py','changed=1');
  assert.equal(await written.getByRole('button').evaluateAll(buttons=>buttons.findIndex(b=>b.ariaPressed==='true')),0);
  await click('Overview');
  await page.getByRole('article',{name:'Pinned caller'}).getByText(/Earlier capture/).waitFor();
  assert.match(await written.locator('[aria-pressed=true]').innerText(),/STORE/);
});

const numberedServices=count=>'services:\n'+Array.from({length:count},(_,i)=>
  '  service'+String(i).padStart(3,'0')+': {}').join('\n');

test('inventory shows every participant when refresh turns the second page into a full map',async t=>{
  const {page,click,edit}=await open(t,{'compose.yaml':numberedServices(513)});
  await click('Next participants');
  await edit('compose.yaml',numberedServices(512));
  assert.equal(await page.locator('#inventory [data-service]').count(),512);
  assert.equal(await page.locator('#inventory [data-service]').first().getAttribute('data-service'),'service000');
});

test('unpinning in an empty selection survives another edit and a return to that system',async t=>{
  const {page,click,edit}=await open(t,{'compose.yaml':compose,'k8s/app.yaml':kube('test')});
  await click('a to x');
  await click('Pin a');
  await edit('compose.yaml','services: {}');
  await click('Unpin a');
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system k8s');
  await page.locator('#systems:enabled').waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system compose.yaml');
  await page.locator('#systems:enabled').waitFor();
  assert.equal(await page.getByRole('article',{name:'Pinned a'}).count(),0);
  await edit('compose.yaml',compose);
  assert.equal(await page.getByRole('article',{name:'Pinned a'}).count(),0);
});

test('a stale group editor cannot save into a replacement scope with the same names',async t=>{
  const {page,click}=await open(t,{'compose.yaml':compose,'dev/compose.yaml':compose});
  await mapFormat(page).selectOption('groups');
  let release, started;
  const waiting=new Promise(resolve=>{started=resolve;});
  const blocked=new Promise(resolve=>{release=resolve;});
  await page.route('**/api/service-map?*',async route=>{
    const response=await route.fetch();
    started();
    await blocked;
    await route.fulfill({response});
  });
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system dev/compose.yaml');
  await waiting;
  const dialog=page.getByRole('dialog',{name:'Edit group'});
  try {
    await click('New group');
    await dialog.getByLabel('Group name').fill('First system');
    await dialog.getByLabel('x',{exact:true}).check();
  } finally {release();}
  await page.locator('#systems:enabled').waitFor();
  assert.equal(await dialog.isVisible(),false);
  await mapFormat(page).selectOption('groups');
  await page.getByText('Ungrouped',{exact:true}).waitFor();
  assert.doesNotMatch(await page.locator('#graph').innerText(),/First system/);
});

test('expanded group member pages survive exploration, scope changes and refresh',async t=>{
  const {page,button,click,edit}=await open(t,{'compose.yaml':numberedServices(70),'k8s/app.yaml':kube('team'),'file.py':'pass'});
  await mapFormat(page).selectOption('groups');
  await page.locator('.group-block summary').click();
  await click('Next page');
  await click('Explore service042');
  await click('Overview');
  await button('Explore service042').waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system k8s');
  await page.locator('#systems:enabled').waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system compose.yaml');
  await button('Explore service042').waitFor();
  await edit('file.py','print(42)');
  await button('Explore service042').waitFor();
  await edit('compose.yaml',numberedServices(10));
  await button('Explore service000').waitFor();
});

for(const [format,count] of [['grouped',40],['paged',513]]) {
  test('return restores keyboard focus to the '+format+' Explore button',async t=>{
    const {page,click,button}=await open(t,{'compose.yaml':numberedServices(count)});
    if(format==='grouped'){
      await mapFormat(page).selectOption('groups');
      await page.locator('.group-block summary').click();
    }
    const target=button('Explore service006');
    await target.press('Enter');
    await button('Overview').press('Enter');
    await paint(page);
    assert.equal(await target.evaluate(b=>b===document.activeElement),true);
  });
}

test('reopening with different variables never replays a temporary build folder',async t=>{
  const {page,click}=await open(t,{
    'compose.yaml':'services: {app: {build: "$FOLDER", environment: {ADDR: "http://api"}}, api: {build: ./api}}',
    'old/app.js':"fetch('http://api/test')",
    'new/app.js':"fetch('http://api/test')",
    'api/routes.py':"@app.get('/test')\ndef run(): pass",
    'k8s/app.yaml':kube('other'),
  });
  const file=name=>({name:'settings.env',mimeType:'text/plain',buffer:Buffer.from('FOLDER='+name)});
  await mapTool(page,'Configuration');
  await page.getByLabel('Variables file').setInputFiles(file('old'));
  await click('Apply configuration');
  await page.getByText(/Variables · settings.env/).waitFor();
  await click('app to api');
  const client=page.getByRole('textbox',{name:'Client folder'});
  await page.getByText(/Search folders ·/).click();
  assert.equal(await client.inputValue(),'old');
  await click('Find matching calls');
  await page.getByRole('combobox',{name:'Code candidate'}).waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system k8s');
  await page.locator('#systems:enabled').waitFor();
  const searches=[];
  page.on('request',request=>{
    const path=new URL(request.url()).pathname;
    if(path==='/api/service-map/code' ||
        (path==='/api/architecture/relationships' && request.postDataJSON().detail.kind==='code'))searches.push(path);
  });
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click(/^Reopen compose.yaml .*Variables required/);
  await page.getByLabel('Variables file for compose.yaml').setInputFiles(file('new'));
  await click('Reopen configuration');
  await page.locator('#systems:enabled').waitFor();
  await page.getByText(/Search folders ·/).click();
  assert.equal(await client.inputValue(),'new');
  assert.deepEqual(searches,[]);
});

const rpc='syntax = "proto3"; package demo; service Notify { rpc Send(Request) returns (Reply); }';
const rpcSystem={
  'compose.yaml':'services: {cart: {build: ./cart, environment: {ALERTS: "alerts:9090"}}, alerts: {build: ./alerts}}',
  'cart/api.rs':'fn send_order(){ let addr=std::env::var("ALERTS"); let client = NotifyClient::new(addr); client.send(req); }',
  'alerts/handler.py':'class NotifyServicer:\n    def Send(self,req): pass',
  'a.proto':rpc,'b.proto':rpc,'k8s/other.yaml':kube('other'),
};

async function secondContract(t) {
  const fixture=await open(t,rpcSystem);
  const {page,click}=fixture;
  await click('cart to alerts');
  await click('Find matching calls');
  await page.getByRole('combobox',{name:'Code candidate'}).selectOption({index:1});
  await page.getByText('Why this match?',{exact:true}).click();
  await click('RPC contract');
  await page.getByRole('article',{name:'RPC contract'}).getByText('b.proto',{exact:true}).waitFor();
  return fixture;
}

test('RPC bookmark retains the exact second contract when endpoints are identical',async t=>{
  const {page,click}=await secondContract(t);
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system k8s');
  await page.locator('#systems:enabled').waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system compose.yaml');
  const article=page.getByRole('article',{name:'RPC contract'});
  await article.waitFor();
  assert.match(await article.innerText(),/b\.proto/);
});

test('RPC bookmark refuses a changed contract even if the same operation is still offered',async t=>{
  const {page,edit}=await secondContract(t);
  await edit('b.proto',rpc+'\n// updated schema');
  await page.getByText(/previous code candidate changed/).waitFor();
  assert.equal(await page.getByRole('combobox',{name:'Code candidate'}).count(),0);
});

const pagedKube={
  'k8s/system.yaml':[
    'apiVersion: v1\nkind: Service\nmetadata: {name: orders}\nspec: {selector: {app: orders}}',
    'apiVersion: v1\nkind: Pod\nmetadata: {name: client}\nspec: {containers: [{env: [{name: ORDERS, value: "http://orders"}]}]}',
    ...Array.from({length:33},(_,i)=>'apiVersion: v1\nkind: Pod\nmetadata: {name: worker'+String(i).padStart(2,'0')+', labels: {app: orders}}'),
    ...Array.from({length:480},(_,i)=>'apiVersion: v1\nkind: Service\nmetadata: {name: extra'+i+'}'),
  ].join('\n---\n'),
  'ui/app.js':"fetch('http://orders/list')",
  'api/routes.py':"@app.get('/list')\ndef orders(): pass",
};

test('a paged service with no matching workloads can use its own source',async t=>{
  const {page,click}=await open(t,pagedKube);
  await page.getByRole('searchbox',{name:/^Find (service|resource)$/}).fill('extra47');
  await click(/^Focus extra47 ·/);
  assert.equal(await page.getByRole('button',{name:'Choose workload'}).count(),0);
  await click('Manage source');
  await click('Add api');
  await click('Save & close');
  await page.getByRole('link',{name:'Browse source'}).waitFor();
  await mapTool(page,'Code structure');
  await page.getByRole('dialog',{name:/Code structure · extra47/}).waitFor();
});

test('setup reaches a later page of workloads and keeps the selector out of the source list',async t=>{
  const {page,click}=await open(t,pagedKube);
  await mapTool(page,'Link service sources');
  const dialog=page.getByRole('dialog',{name:/Choose source for/});
  const search=dialog.getByRole('searchbox',{name:'Find a service to link'});
  await search.fill('orders');
  await dialog.getByText('No matching services').waitFor();
  await search.fill('worker32');
  await click(/^Set source for worker32/);
  await click('Add api');
  await click('Save & close');
  await page.reload();
  await page.getByRole('searchbox',{name:'Find resource'}).fill('worker32');
  await click(/^Focus worker32/);
  await page.getByText('Saved source · api/',{exact:true}).waitFor();
});

for(const trace of [false,true]){
  test('paged workload choices for '+(trace?'Trace handler':'Choose source')+' include hidden and later matches',async t=>{
    const {page,click}=await open(t,pagedKube);
    const search=page.getByRole('searchbox',{name:/^Find (service|resource)$/});
    await search.fill('worker32');
    await click(/^Hide worker32 /);
    await search.fill('orders');
    await click(/^Focus orders /);
    await connectionType(page).selectOption('address');
    if(trace){
      await click(/^client .* to orders /);
      await page.getByRole('textbox',{name:'Client folder'}).fill('ui');
      await page.getByRole('textbox',{name:'Server folder'}).fill('api');
      await click('Find matching calls');
      await click('Trace handler');
    } else {
      await click('Manage source');
    }
    const dialog=page.getByRole('dialog');
    await dialog.getByText('Choose a matching workload').waitFor();
    assert.equal(await dialog.getByRole('button',{name:/^Inspect worker/}).count(),32);
    await click('Next matching roles');
    await click(/^Inspect worker32 /);
    await dialog.getByRole('heading',{name:/worker32 /}).first().waitFor();
    if(trace)await dialog.locator('.trace-steps').getByText(/orders/).first().waitFor();
    await click('Change workload');
    await click('Previous matching roles');
    await click(/^Inspect worker00 /);
    await dialog.getByRole('heading',{name:/worker00 /}).first().waitFor();
  });
}

test('RPC bookmark restores the second same-line contract by byte column',async t=>{
  const files={...rpcSystem,'a.proto':rpc.replace(' }',' rpc Send(Request) returns (Reply); }')};
  delete files['b.proto'];
  const {page,click}=await open(t,files);
  await click('cart to alerts');
  await click('Find matching calls');
  const candidates=page.getByRole('combobox',{name:'Code candidate'});
  await candidates.selectOption({index:1});
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system k8s');
  await page.locator('#systems:enabled').waitFor();
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system compose.yaml');
  await candidates.waitFor();
  assert.equal(await candidates.evaluate(el=>el.selectedIndex),1);
});

test('RPC bookmark leaves identical candidate evidence for the reader to resolve',async t=>{
  const {page,click}=await secondContract(t);
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system k8s');
  await page.locator('#systems:enabled').waitFor();
  await page.route('**/api/architecture/relationships',async route=>{
    const response=await route.fetch();
    const data=await response.json();
    data.matches.push(data.matches[1]);
    await route.fulfill({response,json:data});
  });
  await page.getByRole('button',{name:/^Switch map/}).click();
  await click('Open system compose.yaml');
  await page.getByText(/previous code candidate is ambiguous/).waitFor();
  assert.equal(await page.getByRole('combobox',{name:'Code candidate'}).count(),0);
});

test('paged workload lookup failure never assigns the service as a fallback role',async t=>{
  const {page,click}=await open(t,pagedKube);
  await page.getByRole('searchbox',{name:/^Find (service|resource)$/}).fill('orders');
  await click(/^Focus orders /);
  await page.route('**/api/architecture/page',async route=>{
    if(route.request().postDataJSON().detail.kind==='implementations'){
      await route.fulfill({status:409,body:'Capture expired.'});
    }else await route.continue();
  });
  await click('Manage source');
  const dialog=page.getByRole('dialog');
  await dialog.getByText('Capture expired.').waitFor();
  assert.equal(await dialog.getByRole('button',{name:'Save & close'}).count(),0);
  await page.unroute('**/api/architecture/page');
  await click('Retry matching roles');
  await dialog.getByText('Choose a matching workload').waitFor();
});

const manyServices = Array.from({length:512},(_,i)=>'  extra'+i+': {}').join('\n');

test('paged direction changes retire excluded evidence and Recent restores the original direction',async t=>{
  const {page,click,button}=await open(t,{
    'compose.yaml':'services:\n  a: {depends_on: [b]}\n  b: {depends_on: [c]}\n  c: {}\n'+manyServices,
  });
  await click('Focus b');
  const direction=page.getByLabel('Direction');
  const details=page.getByRole('region',{name:'Source evidence'});
  for(const [chosen,excluded,from,to] of [['out','in','b','c'],['in','out','a','b']]){
    await direction.selectOption(chosen);
    await click(from+' to '+to);
    await details.getByRole('article',{name:from,exact:true}).waitFor();
    await direction.selectOption(excluded);
    await button(excluded==='in'?'a to b':'b to c').waitFor();
    assert.equal(await details.isVisible(),false);
    await click('Revisit '+from+' → '+to+' · 1 reference');
    assert.equal(await direction.inputValue(),chosen);
    await details.getByRole('article',{name:from,exact:true}).waitFor();
  }
});

test('closing the latest connection does not reopen evidence outside the neighbourhood',async t=>{
  const {page,click}=await open(t,{'compose.yaml':compose});
  await click('a to x');
  await click('Focus y');
  await click('y to b');
  await click('Close y → b · Depends on');
  const details=page.getByRole('region',{name:'Source evidence'});
  assert.equal(await details.isVisible(),false);
  await click('Revisit a → x · Depends on');
  await details.getByRole('article',{name:'a',exact:true}).waitFor();
});

test('a refresh that leaves only self references still allows clearing the filter',async t=>{
  const {page,click,edit,button}=await open(t,{'compose.yaml':compose});
  await connectionType(page).selectOption('startup');
  await mapFormat(page).selectOption('table');
  await edit('compose.yaml','services: {a: {environment: {URL: "http://a"}}}');
  assert.ok(await connectionType(page).isVisible());
  await connectionType(page).selectOption('all');
  await button('a to a').waitFor();
  await click('a to a');
  await page.locator('.reference-line').getByText(/http:\/\/a/).first().waitFor();
});

test('paged summary ranks distinct connections ahead of repeated references',async t=>{
  const {page}=await open(t,{'compose.yaml':`services:
  repeated:
    environment: {A: "http://db", B: "http://db", C: "http://db"}
  db: {}
  hub: {depends_on: [one,two]}
  one: {}
  two: {}
`+manyServices});
  const first=page.getByRole('region',{name:'Connections'}).getByRole('button').first();
  assert.match(await first.innerText(),/^hub\b/);
});
