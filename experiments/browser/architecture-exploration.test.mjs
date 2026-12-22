import {after, before, test} from 'node:test';
import assert from 'node:assert/strict';
import {browser, buildHost, paint, startHost, workspace} from './support.mjs';
import {connectionType, mapFormat, mapTool} from './architecture-controls.mjs';

let chrome;
before(async () => {
  if (!process.argv.includes('--no-build')) buildHost();
  chrome = await browser({desktopBus:false});
});
after(async () => chrome?.close());

const project = {
  'compose.yaml': `services:
  reader: {depends_on: [store]}
  worker: {depends_on: [queue, store]}
  store: {}
  queue: {}
  sender: {depends_on: [queue]}
`,
  'compose.test.yml': 'services:\n  worker: {environment: {API: "http://test"}}\n  test: {}\n',
  'k8s/team/api.yaml': 'apiVersion: v1\nkind: Service\nmetadata: {name: api}\nspec: {selector: {app: one}}',
  'k8s/team/pod.yaml': 'apiVersion: v1\nkind: Pod\nmetadata: {name: server, labels: {app: one}}',
  'k8s/other/app.yaml': 'apiVersion: v1\nkind: Pod\nmetadata: {name: another}',
};

async function open(t,files=project) {
  const input=await workspace({files});
  const host=await startHost(input,1);
  const context=await chrome.newContext({viewport:{width:1440,height:900}});
  const page=await context.newPage();
  const errors=[];
  page.setDefaultTimeout(4500);
  page.on('pageerror',e=>errors.push(e.message));
  t.after(async()=>{
    await context.close();
    await host.close();
    await input.close();
    assert.deepEqual(errors,[]);
  });
  const button=name=>page.getByRole('button',{name,exact:typeof name==='string'});
  const click=name=>button(name).click();
  const graph=page.getByRole('region',{name:'Connections'});
  const visit=async name=>{
    await page.getByRole('navigation',{name:'View modes'}).getByRole('link',{name,exact:true}).click();
    await page.getByRole('link',{name,exact:true}).and(page.locator('[aria-current=page]')).waitFor();
  };
  await page.goto(host.url+'/architecture');
  await graph.waitFor();
  return {page,button,click,graph,visit};
}

test('direction follows the selected service even when its neighbours were expanded earlier',async t=>{
  const {page,button,click}=await open(t);
  await click('Focus store');
  const direction=page.getByLabel('Direction',{exact:true});
  assert.doesNotMatch(await page.locator('#scene').innerText(),/Incoming arrows|direct connections|Select an arrow/);
  await click('Explore worker');
  assert.equal(await button('worker to queue').count(),0);
  const labels=()=>direction.locator('option').allTextContents();
  assert.deepEqual(await labels(),['Both directions (2)','Incoming only (0)','Outgoing only (2)']);
  await click('Expand worker');
  await button('worker to queue').waitFor();
  await click('Collapse worker');
  assert.equal(await button('worker to queue').count(),0);
  assert.equal(await button('Focus worker').getAttribute('aria-pressed'),'true');
  await click('Expand worker');
  await button('reader to store').waitFor();
  await direction.selectOption('in');
  assert.equal(await button('worker to store').count(),0);
  assert.equal(await button('Explore store').count(),0);
  assert.match(await page.locator('#connection-hint').innerText(),/No incoming .*worker/);
  await direction.selectOption('out');
  assert.equal(await button('reader to store').count(),0);
  await button('worker to store').waitFor();
  await button('worker to queue').waitFor();
  await direction.selectOption('both');
  await button('reader to store').waitFor();
  await click('Collapse branches');
  assert.deepEqual(await labels(),['Both directions (2)','Incoming only (0)','Outgoing only (2)']);
  assert.equal(await button('reader to store').count(),0);
});

test('self references count once in both directions and explain the overlap',async t=>{
  const {page,click}=await open(t,{
    'compose.yaml':'services: {worker: {depends_on: [db], environment: {SELF: "http://worker"}}, db: {}}',
  });
  await click('Focus worker');
  const direction=page.getByLabel('Direction',{exact:true});
  assert.deepEqual(await direction.locator('option').allTextContents(),['Both directions (2)','Incoming only (1)','Outgoing only (2)']);
  await click('Explain connection filters');
  assert.match(await page.getByRole('dialog').innerText(),/self-reference/i);
});

test('matching a service on another map is explained in Map tools and leaves connections unchanged',async t=>{
  const {page,click,button}=await open(t);
  await click('Focus worker');
  assert.equal(await button('Link across maps').count(),0);
  await mapTool(page,'Same service on other maps');
  const dialog=page.getByRole('dialog',{name:'Same service on other maps'});
  await click('Choose map k8s/team');
  await click('Link server · default/Pod');
  assert.equal(await button('Open worker · Docker Compose · compose.yaml').count(),0);
  assert.match(await dialog.innerText(),/Current/);
  assert.equal(await page.locator('#systems').innerText(),'compose.yaml');
  await click('Open server · default/Pod · Kubernetes · k8s/team');
  await button('Focus server · default/Pod').waitFor();
  await mapTool(page,'Same service on other maps');
  await click('Open worker · Docker Compose · compose.yaml');
  await button('worker to store').waitFor();
  await button('worker to queue').waitFor();
  await mapTool(page,'Same service on other maps');
  await button('Delete link worker').waitFor();
  await click('Close associations');
});

test('connection filter explains configuration and indicates empty categories',async t=>{
  const {page,click}=await open(t);
  const filter=connectionType(page);
  assert.match(await filter.locator('option[value=address]').innerText(),/Addresses.*0/);
  await filter.selectOption('address');
  assert.match(await page.locator('#connection-hint').innerText(),/address/i);
  await click('Explain connection filters');
  const help=page.getByRole('dialog');
  assert.equal(await help.locator('code').filter({hasText:'depends_on'}).innerText(),'depends_on');
  assert.match(await help.innerText(),/address/i);
  await page.keyboard.press('Escape');
  await filter.selectOption('all');
});

test('drag, wheel and the shared zoom controls move the diagram without changing views',async t=>{
  const {page,click,button,graph}=await open(t);
  const box=await graph.boundingBox();
  const left=async()=> (await button('Explore worker').boundingBox()).x;
  const before=await left();
  await page.mouse.move(box.x+15,box.y+15);
  await page.mouse.down();
  await page.mouse.move(box.x+85,box.y+25);
  await page.mouse.up();
  assert.ok(Math.abs(await left()-before-70)<1);
  const level=page.getByRole('group',{name:'Map zoom'});
  const initial=await level.innerText();
  await page.mouse.wheel(0,-135);
  await paint(page);
  assert.notEqual(await level.innerText(),initial);
  await click('Zoom to fit');
  assert.equal(await mapFormat(page).inputValue(),'diagram');
  assert.ok(Math.abs(await left()-before)<1);
});

test('a fitted diagram stays in view when evidence opens',async t=>{
  const {page,click,graph}=await open(t);
  await page.setViewportSize({width:1350,height:740});
  await click('Focus store');
  await click('Explore worker');
  await click('Expand worker');
  await click('Zoom to fit');
  await click('worker to store');
  await page.locator('article .reference-line').first().waitFor();
  await paint(page);
  const area=await graph.boundingBox();
  for(const node of await graph.locator('.node').all()){
    const box=await node.boundingBox();
    assert.ok(box.y>=area.y && box.y+box.height<=area.y+area.height);
  }
});

test('groups survive a server restart and identify members on the diagram',async t=>{
  const input=await workspace({files:project});
  let host=await startHost(input,1);
  const page=await chrome.newPage({viewport:{width:1440,height:900}});
  page.setDefaultTimeout(4500);
  t.after(async()=>{await page.close();await host.close();await input.close();});
  const click=name=>page.getByRole('button',{name,exact:true}).click();
  await page.goto(host.url+'/architecture');
  await mapFormat(page).selectOption('groups');
  await click('New group');
  const dialog=page.getByRole('dialog');
  await dialog.getByLabel('Group name').fill('Storage');
  for(const id of ['queue','store'])await dialog.getByLabel(id,{exact:true}).check();
  await click('Save group');
  await mapFormat(page).selectOption('diagram');
  const members=page.locator('#graph .node').filter({hasText:'Storage'});
  assert.equal(await members.count(),2);
  await page.goto('about:blank');
  const port=Number(new URL(host.url).port);
  await host.close();
  host=await startHost(input,1,port);
  await page.goto(host.url+'/architecture');
  await members.first().waitFor();
  assert.equal(await members.count(),2);
  await mapFormat(page).selectOption('groups');
  await page.locator('.group-block summary').filter({hasText:'Storage'}).click();
  await click('Edit Storage');
  await click('Remove group');
  await page.reload();
  await page.getByRole('button',{name:'Explore store'}).waitFor();
  assert.equal(await members.count(),0);
});

test('groups stay with their map, and temporary configuration groups stay out of local storage',async t=>{
  const {page,click,button}=await open(t);
  async function group(name) {
    await mapFormat(page).selectOption('groups');
    await click('New group');
    const dialog=page.getByRole('dialog');
    await dialog.getByLabel('Group name').fill(name);
    await dialog.getByLabel('worker',{exact:true}).check();
    await click('Save group');
    await mapFormat(page).selectOption('diagram');
    await button('Explore worker').getByText(name,{exact:true}).waitFor();
  }
  await group('Base team');
  await mapTool(page,'Configuration');
  await page.getByRole('combobox',{name:'Overlay'}).selectOption({label:'compose.test.yml'});
  await click('Apply configuration');
  await button('Explore test').waitFor();
  assert.doesNotMatch(await button('Explore worker').innerText(),/Base team/);
  await group('Overlay team');
  await mapTool(page,'Configuration');
  await page.getByLabel('Variables file').setInputFiles({name:'private.env',mimeType:'text/plain',buffer:Buffer.from('SECRET=123')});
  await click('Apply configuration');
  await page.getByText(/private.env/).first().waitFor();
  await group('Ephemeral team');
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify(localStorage)),/Ephemeral team|private.env/);
  await mapTool(page,'Clear configuration');
  await button('Explore worker').getByText('Base team',{exact:true}).waitFor();
});

test('YAML previews and code labels retain syntax, and ordinary variables do not inflate coverage warnings',async t=>{
  const {page,click}=await open(t,{'compose.yaml':[
    'services:',
    '  app:',
    '    depends_on: [db] # a deliberately long comment with enough words to wrap across a narrow preview without changing the source bytes',
    '    environment: {LOG_LEVEL: debug, RETRIES: 3}',
    '  db: {}',
  ].join('\n')});
  await click('app to db');
  assert.equal(await page.locator('.reasons code').innerText(),'depends_on');
  const source=page.getByRole('article',{name:'app',exact:true}).locator('pre');
  await source.locator('.syntax-attribute').filter({hasText:'depends_on'}).waitFor();
  const line=source.locator('.reference-line');
  assert.notEqual(await line.locator('.syntax-attribute').first().evaluate(n=>getComputedStyle(n).color),
    await line.locator('.syntax-string').first().evaluate(n=>getComputedStyle(n).color));
  assert.ok(await line.locator('.reflow-segment').count()>1);
  await click('Pin app');
  await page.getByRole('article',{name:'Pinned app'}).locator('.syntax-attribute').first().waitFor();
  await click(/^Coverage/);
  const coverage=page.getByRole('dialog');
  assert.equal(await page.locator('#coverage').innerText(),'Coverage');
  assert.doesNotMatch(await coverage.innerText(),/LOG_LEVEL|skipped|2 other omissions/);
  await coverage.getByText('How Vizzi builds this map').click();
  await coverage.locator('code').filter({hasText:'depends_on'}).first().waitFor();
  await coverage.getByText('Other environment variables').click();
  await coverage.locator('code').filter({hasText:'LOG_LEVEL'}).waitFor();
  const text=await page.getByRole('dialog').innerText();
  assert.match(text,/LOG_LEVEL/);
  assert.match(text,/RETRIES/);
  assert.doesNotMatch(text,/debug/);
});

test('one connection keeps one recent entry across filters',async t=>{
  const {page,click}=await open(t);
  await click('worker to store');
  await connectionType(page).selectOption('startup');
  await click('worker to store');
  assert.equal(await page.getByRole('button',{name:/^Revisit worker → store/}).count(),1);
  assert.doesNotMatch(await page.locator('#evidence').innerText(),/pin this rule/i);
  await click('Close worker → store · Depends on');
  assert.equal(await page.getByRole('button',{name:/^Revisit worker → store/}).count(),0);
});

test('hiding an unrelated service leaves the focused diagram and zoom in place',async t=>{
  const {page,click,graph}=await open(t);
  await click('Focus store');
  await click('Zoom in');
  const boxes=async()=>{
    await paint(page);
    return graph.locator('.node,.edge').evaluateAll(items=>items.map(item=>[item.ariaLabel,item.getBoundingClientRect().toJSON()]));
  };
  const initial=await boxes();
  await click('Hide queue');
  assert.deepEqual(await boxes(),initial);
  await click('Restore queue');
  assert.deepEqual(await boxes(),initial);
  await click('Hide sender');
  await click('Restore all');
  assert.deepEqual(await boxes(),initial);
  await click('Explore worker');
  await click('Hide queue');
  assert.equal(await graph.getByText('queue',{exact:true}).count(),0);
});

test('the method filters maps until a source is chosen, and files open in Browse',async t=>{
  const {page,button,click}=await open(t);
  const dialog=page.getByRole('dialog');
  await click(/^Switch map/);
  await page.getByLabel('Discovery method').selectOption('kubernetes');
  await paint(page);
  assert.ok(await dialog.isVisible());
  await button('Open system k8s/team').waitFor();
  assert.equal(await button('Open system compose.yaml').count(),0);
  await click('Inputs for k8s/team');
  await click('Preview k8s/team/api.yaml');
  await dialog.getByRole('article').getByText(/kind: Service/).first().waitFor();
  const link=dialog.getByRole('link',{name:'k8s/team/api.yaml'});
  const [browse]=await Promise.all([page.waitForEvent('popup'),link.click()]);
  await browse.locator('#file-title').getByText('k8s/team/api.yaml',{exact:true}).waitFor();
  await browse.close();
  await click('Open system k8s/team');
  await button('Focus api · default/Service').waitFor();
  await click(/^Switch map/);
  await page.getByLabel('Discovery method').selectOption('compose');
  await page.keyboard.press('Escape');
  assert.ok(await button('Focus api · default/Service').isVisible());
});

test('overlay names are explicit before merging and both declarations remain inspectable',async t=>{
  const {page,button,click}=await open(t);
  await mapTool(page,'Configuration');
  await page.getByRole('combobox',{name:'Overlay',exact:true}).selectOption({label:'compose.test.yml'});
  const dialog=page.getByRole('dialog');
  await dialog.getByText(/worker/).first().waitFor();
  assert.ok(await button('Open separately').isVisible());
  await click('Apply configuration');
  await button('Focus test').waitFor();
  assert.match(await button('Explore worker').innerText(),/Both files/);
  assert.match(await button('Explore test').innerText(),/Overlay/);
  assert.match(await button('Explore store').innerText(),/Base/);
  await click('Focus worker');
  await click('Preview declaration');
  await click(/Overlay declaration · compose.test.yml/);
  await dialog.locator('.reference-line').getByText(/worker:/).first().waitFor();
  await page.keyboard.press('Escape');
  await mapTool(page,'Configuration');
  await click('Open separately');
  await button(/^Switch map · compose.test.yml/).waitFor();
  assert.equal(await button('Focus reader').count(),0);
  assert.doesNotMatch(await button('Focus worker').innerText(),/Both files/);
});

test('returning through the header restores the selected map, focus, filters, pin and evidence',async t=>{
  const {page,button,click,visit}=await open(t);
  await click(/^Switch map/);
  await click('Open system k8s/team');
  await click('Focus api · default/Service');
  await page.getByLabel('Direction',{exact:true}).selectOption('out');
  await connectionType(page).selectOption('selector');
  await click('api · default/Service to server · default/Pod');
  await click('Pin api · default/Service');
  await page.getByRole('searchbox',{name:'Find resource'}).fill('api');
  await visit('Browse');
  await visit('Architecture');
  await button(/^Switch map · k8s\/team/).waitFor();
  await page.getByRole('article',{name:/^Pinned api/}).locator('.reference-line').waitFor();
  assert.equal(await button('Focus api · default/Service').getAttribute('aria-pressed'),'true');
  assert.equal(await connectionType(page).inputValue(),'selector');
  assert.equal(await page.getByLabel('Direction',{exact:true}).inputValue(),'out');
  assert.equal(await page.getByRole('searchbox',{name:'Find resource'}).inputValue(),'api');
  assert.equal(await button('api · default/Service to server · default/Pod').getAttribute('aria-pressed'),'true');
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify(sessionStorage)),/selector: \{app|kind: Service/);
});

test('returning to a configured map never stores temporary file names or contents',async t=>{
  const {page,button,click,visit}=await open(t);
  await mapTool(page,'Configuration');
  await page.getByLabel('Variables file').setInputFiles({name:'personal.env',mimeType:'text/plain',buffer:Buffer.from('DEMO=keep-this-private')});
  await click('Apply configuration');
  await page.getByText(/personal.env/).waitFor();
  await click('Focus store');
  await page.getByRole('navigation',{name:'View modes'}).getByRole('link',{name:'Browse'}).click();
  await click('Continue');
  await page.locator('header[data-app-view=source]').waitFor();
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify([localStorage,sessionStorage])),/personal.env|keep-this-private/);
  await visit('Architecture');
  await button('Focus store').waitFor();
  await page.getByText(/select the variables file again/i).waitFor();
  assert.equal(await button('Focus store').getAttribute('aria-pressed'),'true');
});

test('close controls retain accessible names with an X in the map dialogs',async t=>{
  const {page,click,button}=await open(t);
  await click(/^Switch map/);
  assert.equal(await button('Close systems').innerText(),'×');
  await click('Close systems');
  await click('Focus store');
  await mapTool(page,'Same service on other maps');
  assert.equal(await button('Close associations').innerText(),'×');
});

test('switching views restores expanded branches, recent maps, user links and zoom without source text',async t=>{
  const {page,button,click,graph,visit}=await open(t, {...project,'src/app.py':'def private_body(): return 57'});
  await click(/^Switch map/);
  await click('Open system k8s/team');
  await click('Focus server · default/Pod');
  await click(/^Switch map/);
  await click('Open system compose.yaml');
  await click('Focus store');
  await click('Explore worker');
  await click('Expand worker');
  await click('Manage source');
  await click('Choose source');
  await click('Add src');
  await click('Save & view code');
  await page.getByRole('dialog').getByText(/private_body/).first().waitFor();
  await click('Close implementation');
  await mapTool(page,'Same service on other maps');
  await page.getByText('Create a named link',{exact:true}).click();
  await click('Create link');
  await click('Close associations');
  await click('Zoom in');
  await click('Hide sender');
  await paint(page);
  const before=await button('Explore worker').boundingBox();
  await visit('Explore');
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify(sessionStorage)),/private_body/);
  await visit('Architecture');
  await button('Restore sender').waitFor();
  await button('Explore reader').waitFor();
  await paint(page);
  assert.deepEqual(await button('Explore worker').boundingBox(),before);
  await click('Manage source');
  await click('View code');
  await button('Edit selection').waitFor();
  await click('Close implementation');
  await mapTool(page,'Same service on other maps');
  await button('Delete link worker').waitFor();
  await click('Close associations');
  await click(/^Switch map/);
  await click('Open system k8s/team');
  await graph.getByRole('button',{name:'Explore server · default/Pod'}).waitFor();
  assert.equal(await button('Focus server · default/Pod').getAttribute('aria-pressed'),'true');
});

test('an overlay, matching call and trail can be revisited after reading another view',async t=>{
  const {page,click,button,visit}=await open(t,{
    'compose.yaml':'services: {web: {build: ./web, depends_on: [cache]}, api: {build: ./api}, cache: {}}',
    'compose.dev.yaml':'services: {web: {environment: {API: "http://api"}}}',
    'web/load.js':"function load(){fetch('http://api/items')}",
    'api/app.py':"@app.get('/items')\ndef serve(): return 123456",
  });
  await mapTool(page,'Configuration');
  await page.getByRole('combobox',{name:'Overlay'}).selectOption({label:'compose.dev.yaml'});
  await click('Apply configuration');
  await click('web to api');
  await click('Find matching calls');
  await click('Start trail');
  await visit('Browse');
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify(sessionStorage)),/return 123456|function load/);
  await visit('Architecture');
  await button(/^Revisit hop .*items/).waitFor();
  await page.getByRole('combobox',{name:'Code candidate'}).waitFor();
  await button('Trace handler').waitFor();
  assert.match(await button('Explore web').innerText(),/Both files/);
});

for (const route of ['Open declaration','Open in Browse']) {
  test(route+' returns through the header to the original service, connection and pin',async t=>{
    const {page,click,button}=await open(t);
    await click('Focus store');
    await click('worker to store');
    await click('Pin worker');
    const pin=page.getByRole('article',{name:'Pinned worker'});
    await pin.getByText(/sender:/).first().waitFor();
    const original=await pin.locator('pre').innerText();
    if(route==='Open in Browse') await click('Preview declaration');
    const container=route==='Open in Browse'?page.getByRole('dialog'):page;
    const [browse]=await Promise.all([page.waitForEvent('popup'),container.getByRole('link',{name:route}).click()]);
    browse.setDefaultTimeout(4000);
    await browse.locator('#file-title').getByText('compose.yaml',{exact:true}).waitFor();
    const architecture=browse.getByRole('navigation',{name:'View modes'}).getByRole('link',{name:'Architecture'});
    await Promise.all([browse.waitForEvent('close'),architecture.click()]);
    await page.bringToFront();
    if(route==='Open in Browse') {
      assert.ok(await page.getByRole('dialog').isVisible());
      await page.keyboard.press('Escape');
    }
    assert.equal(await pin.locator('pre').innerText(),original);
    assert.equal(await button('Focus store').getAttribute('aria-pressed'),'true');
    assert.equal(await button('worker to store').getAttribute('aria-pressed'),'true');
  });
}

test('a source tab whose map closed opens a fresh map even when another map is available',async t=>{
  const {page,button,click}=await open(t);
  await click('Focus store');
  const other=await page.context().newPage();
  await other.goto(page.url());
  await other.getByRole('button',{name:'Focus worker',exact:true}).click();
  const [browse]=await Promise.all([other.waitForEvent('popup'),other.getByRole('link',{name:'Open declaration'}).click()]);
  browse.setDefaultTimeout(5000);
  await browse.locator('#file-title').getByText('compose.yaml',{exact:true}).waitFor();
  await other.close();
  await browse.getByRole('navigation',{name:'View modes'}).getByRole('link',{name:'Architecture'}).click();
  await browse.getByRole('button',{name:'Focus worker',exact:true}).waitFor();
  assert.equal(await button('Focus store').getAttribute('aria-pressed'),'true');
  await browse.close();
});

test('selecting the active arrow again collapses details without losing the pin or the recent connection',async t=>{
  const {page,button,click}=await open(t);
  const edge=button('worker to store');
  const details=page.getByRole('region',{name:'Source evidence'});
  await edge.click();
  await details.getByRole('article',{name:'worker'}).waitFor();
  await edge.click();
  assert.equal(await edge.getAttribute('aria-pressed'),'false');
  assert.equal(await details.isVisible(),false);
  await edge.press('Enter');
  await click('Pin worker');
  await edge.press('Enter');
  assert.equal(await details.isVisible(),false);
  assert.ok(await edge.evaluate(el=>el===document.activeElement));
  await click('Revisit worker → store · Depends on');
  await details.getByRole('article',{name:'Pinned worker'}).waitFor();
  await click('Unpin worker');
  await mapFormat(page).selectOption('table');
  await edge.click();
  assert.equal(await details.isVisible(),false);
});

test('an overlay marks added and repeated dependencies independently of the shared services',async t=>{
  const {page,button,click,graph}=await open(t,{
    'docker-compose.yml': 'services: {vote: {depends_on: [redis]}, result: {depends_on: [db]}, seed: {depends_on: [vote]}, redis: {}, db: {}}',
    'result/docker-compose.test.yml': 'services: {vote: {depends_on: [redis, db]}, result: {depends_on: [redis, db]}, redis: {}, db: {}}',
  });
  assert.equal(await button('vote to redis').innerText(),'Depends on');
  await mapTool(page,'Configuration');
  await page.getByLabel('Overlay').selectOption({label:'result/docker-compose.test.yml'});
  await click('Apply configuration');
  const key=page.getByRole('group',{name:'Connection origins'});
  await key.waitFor();
  assert.match(await key.innerText(),/Added by overlay/);
  for(const id of ['vote','result','redis','db'])assert.match(await button('Explore '+id).innerText(),/Both files/);
  for(const [pair,badge] of [['vote to redis','Both'],['result to db','Both'],
      ['vote to db','Added'],['result to redis','Added'],['seed to vote','Base']]){
    const edge=button(pair);
    assert.match(await edge.innerText(),new RegExp(badge),pair);
    assert.match(await edge.innerText(),/Depends on/);
  }
  await click('Focus vote');
  const added=button('vote to db');
  assert.match(await added.innerText(),/Added/);
  await added.click();
  const detail=page.getByRole('region',{name:'Source evidence'});
  assert.match(await detail.innerText(),/Added by overlay/);
  await click('vote to redis');
  assert.match(await detail.innerText(),/Both files/);
  await click('Overview');
  await mapFormat(page).selectOption('table');
  assert.match(await added.innerText(),/Added/);
  await mapFormat(page).selectOption('summary');
  const group=button('2 outgoing Dependencies for vote');
  assert.match(await group.innerText(),/Mixed/);
  const groupColor=await group.evaluate(node=>getComputedStyle(node).borderColor);
  await group.click();
  assert.match(await added.innerText(),/Added/);
  const repeated=button('vote to redis');
  assert.match(await repeated.innerText(),/Both/);
  assert.notEqual(groupColor,await repeated.evaluate(node=>getComputedStyle(node).borderColor));
  await mapTool(page,'Clear configuration');
  await key.waitFor({state:'hidden'});
  await mapFormat(page).selectOption('diagram');
  assert.equal(await added.count(),0);
  assert.equal(await button('vote to redis').innerText(),'Depends on');
  assert.equal(await graph.getByText('Added',{exact:true}).count(),0);
});

test('long address names leave space for an overlay badge and the arrow',async t=>{
  const {page,click,button}=await open(t,{
    'compose.yaml':'services: {app: {depends_on: [db]}, db: {}, cache: {}}',
    'compose.extra.yml':'services: {app: {environment: {WWWWWWWWWWWWWWWW: "http://cache"}}}',
  });
  await mapTool(page,'Configuration');
  await page.getByLabel('Overlay').selectOption({label:'compose.extra.yml'});
  await click('Apply configuration');
  const edge=button('app to cache');
  await edge.waitFor();
  assert.match(await edge.innerText(),/Added/);
  assert.match(await edge.innerText(),/W{16}/);
  assert.ok(await edge.evaluate(node=>node.scrollWidth<=node.clientWidth && node.offsetHeight<36));
});

test('overlay references keep the chosen source visible in a long list',async t=>{
  const {page,click,button}=await open(t,{
    'compose.yaml':'services: {app: {depends_on: [db], environment: {ONE: "http://db", TWO: "http://db"}}, db: {}}',
    'compose.extra.yml':'services: {app: {environment: {THREE: "http://db", FOUR: "http://db"}}}',
  });
  await mapTool(page,'Configuration');
  await page.getByLabel('Overlay').selectOption({label:'compose.extra.yml'});
  await click('Apply configuration');
  await button('Focus app').getByText('Both files').waitFor();
  await click('app to db');
  const picker=page.getByRole('combobox',{name:'Written reference'});
  await picker.selectOption({label:'Overlay · FOUR · line 1'});
  await page.getByRole('region',{name:'Source evidence'}).getByText('Added by overlay',{exact:true}).waitFor();
  await picker.selectOption({label:'Base · ONE · line 1'});
  await page.getByRole('region',{name:'Source evidence'}).getByText('Base only',{exact:true}).waitFor();
});

test('a dependency repeated by the overlay is shared even when its condition changes',async t=>{
  const {page,button,click}=await open(t,{
    'compose.yaml':'services: {worker: {depends_on: {db: {condition: service_healthy}}, environment: {URL: "http://old"}}, db: {}, old: {}, cache: {}}',
    'compose.test.yml':'services: {worker: {depends_on: [db], environment: {URL: "http://cache"}}, db: {}, cache: {}}',
  });
  await mapTool(page,'Configuration');
  await page.getByRole('combobox',{name:'Overlay'}).selectOption({label:'compose.test.yml'});
  await click('Apply configuration');
  const shared=button('worker to db');
  await button('Explore worker').getByText('Both files').waitFor();
  assert.match(await shared.getAttribute('aria-description'),/Both files/);
  assert.match(await button('worker to cache').getAttribute('aria-description'),/Added by overlay/);
  assert.equal(await button('worker to old').count(),0);
  await shared.click();
  const details=page.getByRole('region',{name:'Source evidence'});
  assert.match(await details.innerText(),/Both files · Overlay takes precedence/);
  await click(/^Overridden setting · compose.yaml/);
  await page.getByRole('dialog').getByText(/service_healthy/).first().waitFor();
  await page.keyboard.press('Escape');
  await mapFormat(page).selectOption('table');
  assert.match(await shared.getAttribute('aria-description'),/Both files/);
  await mapFormat(page).selectOption('summary');
  const group=button('1 outgoing Dependencies for worker');
  assert.equal(await group.getAttribute('aria-description'),'Both files');
  await group.click();
  assert.equal(await shared.getAttribute('aria-description'),'Both files');
});

test('overlay arrows, arrowheads, service labels and selected reasons share layer colours',async t=>{
  const {page,button,click,graph}=await open(t,{
    'compose.yaml':'services: {base: {depends_on: [target]}, shared: {depends_on: [target]}, target: {}}',
    'compose.add.yml':'services: {extra: {depends_on: [target]}, shared: {environment: {URL: "http://target"}}}',
  });
  await mapTool(page,'Configuration');
  await page.getByRole('combobox',{name:'Overlay'}).selectOption({label:'compose.add.yml'});
  await click('Apply configuration');
  await button('Focus extra').waitFor();
  for (const scheme of ['light','dark']) {
    await page.emulateMedia({colorScheme:scheme});
    const colors=[];
    for (const name of ['base','extra','shared']) {
      const service=button('Explore '+name);
      const color=await service.locator('small').evaluate(n=>getComputedStyle(n).color);
      colors.push(color);
      const edge=button(name+' to target');
      const inks=await edge.evaluate(node=>{
        const arrow=[...document.querySelectorAll('#graph .wires g')].find(g=>g.dataset.key===node.dataset.key);
        return [getComputedStyle(node).borderTopColor,getComputedStyle(arrow.querySelector('path')).stroke,
          getComputedStyle(arrow.querySelector('.head')).fill];
      });
      assert.deepEqual(inks,[color,color,color],scheme+' '+name);
    }
    assert.equal(new Set(colors).size,3);
    const mixed=button('shared to target');
    assert.match(await mixed.innerText(),/Both/);
    assert.equal(await mixed.evaluate(node=>node.scrollWidth<=node.clientWidth),true);
    await connectionType(page).selectOption('address');
    assert.match(await mixed.innerText(),/Added/);
    await connectionType(page).selectOption('startup');
    assert.match(await mixed.innerText(),/Base/);
    await connectionType(page).selectOption('all');
    for (const [index,name] of ['base','extra'].entries()) {
      await click(name+' to target');
      assert.equal(await page.locator('#inspect .resolution:visible').evaluate(n=>getComputedStyle(n).color),colors[index]);
    }
    await click('shared to target');
    const reasons=page.getByRole('group',{name:'Connection reasons'});
    for(const [index,label] of ['depends_on','URL'].entries()) {
      await reasons.getByRole('button',{name:new RegExp(label)}).click();
      assert.equal(await page.locator('#inspect .resolution:visible').evaluate(n=>getComputedStyle(n).color),colors[index]);
    }
    await click('Back to map');
    assert.equal(await graph.getByRole('button',{pressed:true}).count(),0);
  }
});

test('Map tools shows the internal calls of a single module and separates interactions from other calls',async t=>{
  const {page,click,button}=await open(t,{
    'compose.yaml':'services: {worker: {build: ./worker, depends_on: [db]}, db: {}}',
    'worker/app.py':'def main():\n'+'    log.debug("notice")\n'.repeat(40)+'    persist()\ndef persist():\n    query = "insert"\n    db.execute(query)\n',
  });
  await click('Focus worker');
  await click('Manage source');
  assert.equal(await button('Code structure').count(),0);
  assert.equal(await button('Requests, messages & data').count(),0);
  await page.keyboard.press('Escape');
  await mapTool(page,'Code structure');
  const dialog=page.getByRole('dialog');
  await button('main to persist').waitFor();
  assert.equal(await button('By declaration').getAttribute('aria-pressed'),'true');
  const zoom=dialog.getByRole('group',{name:'Map zoom'});
  const fitted=await zoom.innerText();
  await zoom.getByRole('button',{name:'Zoom in'}).click();
  assert.notEqual(await zoom.innerText(),fitted);
  await zoom.getByRole('button',{name:'Zoom to fit'}).click();
  assert.equal(await zoom.innerText(),fitted);
  await click('Group code');
  const groups=page.getByRole('dialog',{name:'Edit code groups'});
  assert.match(await groups.innerText(),/only this diagram/i);
  assert.equal(await groups.getByRole('button',{name:'Apply to diagram'}).isDisabled(),true);
  await click('Cancel code groups');
  await click('By module');
  await dialog.getByRole('button',{name:'Explore app',exact:true}).waitFor();
  await click('Close implementation');
  await mapTool(page,'Requests, messages & data');
  const filter=dialog.getByLabel('Filter interactions');
  await dialog.getByRole('button',{name:/^Inspect Possible data access/}).waitFor();
  assert.equal(await filter.inputValue(),'interactions');
  const preview=dialog.getByRole('article',{name:'execute',exact:true});
  await preview.locator('.reference-line').getByText(/db.execute/).first().waitFor();
  assert.match(await preview.innerText(),/query = "insert"/);
  await dialog.locator('.component-items code').filter({hasText:/^persist$/}).waitFor();
  assert.equal(await button(/^Inspect Unresolved call/).count(),0);
  await click('Trace callers');
  await dialog.getByRole('region',{name:'Possible operation'}).getByText(/persist/).first().waitFor();
  await click('Back to interactions');
  await filter.selectOption('call');
  await dialog.getByRole('button',{name:/^Inspect Unresolved call/}).first().waitFor();
  await click('Close implementation');
  await click('Manage source');
  await button('Save worker/').waitFor();
});

test('one start opens its calls directly and selecting a call shows its code without map controls',async t=>{
  const {page,button,click}=await open(t,{
    'compose.yaml':'services:\n  worker: {build: ./worker, depends_on: [db]}\n  db: {image: postgres}',
    'worker/main.go':'package main\nfunc main(){ save() }\nfunc save(){ log.Print("saved") }',
  });
  const dialog=page.getByRole('dialog');
  await click('Focus db');
  await click('Manage source');
  await click('Choose source');
  assert.match(await dialog.innerText(),/No source folder.*db/);
  await dialog.getByText(/image: postgres/).first().waitFor();
  await click('Close implementation');
  await click('Focus worker');
  await click('Manage source');
  await click('Preview worker/');
  await dialog.getByText(/func main/).first().waitFor();
  const primary=await button('Follow calls').boundingBox();
  const secondary=await button('Code structure').boundingBox();
  assert.ok(Math.abs(primary.y+primary.height/2-secondary.y-secondary.height/2)<2);
  await click('Follow calls');
  const path=dialog.getByRole('region',{name:'Possible operation'});
  await path.getByRole('button',{name:/^Step .*save/}).click();
  await path.locator('.reference-line').getByText(/func save/).first().waitFor();
  assert.equal(await dialog.getByRole('region',{name:'Component diagram'}).count(),0);
  assert.equal(await button('Group code').count(),0);
  await click('Show call site');
  await path.locator('.reference-line').getByText(/func main/).first().waitFor();
  await click('Back to entry points');
  await dialog.getByLabel('Filter entry points').waitFor();
  await click('Back to source');
  assert.ok(await button('Follow calls').evaluate(el=>el===document.activeElement));
  await dialog.getByText(/func main/).first().waitFor();
  await click('Requests, messages & data');
  await dialog.getByText(/No requests, messages or data access identified/).first().waitFor();
  assert.equal(await button('Trace callers').count(),0);
  await dialog.getByLabel('Filter interactions').selectOption('call');
  await button('Trace callers').waitFor();
  assert.match(await dialog.innerText(),/save → Print/);
  assert.match(await dialog.innerText(),/Unresolved call/);
  assert.match(await dialog.innerText(),/may be local/);
  await click('Trace callers');
  await path.getByText(/save/).first().waitFor();
  assert.match(await path.innerText(),/Possible callers of Print/);
  await click('Back to source');
  await click('Code structure');
  await dialog.getByRole('region',{name:'Component diagram'}).getByRole('button',{name:/Explore/}).first().waitFor();
  await button('Group code').waitFor();
});
