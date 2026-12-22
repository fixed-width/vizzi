import {after, before, test} from 'node:test';
import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {browser, buildHost, startHost, workspace} from './support.mjs';

let chrome;
before(async()=>{
  if (!process.argv.includes('--no-build')) buildHost();
  chrome=await browser({desktopBus:false});
});
after(async()=>chrome?.close());

const connected='services: {shop: {depends_on: [db]}, db: {}}';
const isolated='services: {shop: {}, db: {}}';
async function open(t,files){
  const input=await workspace({files});
  const host=await startHost(input,1);
  const page=await chrome.newPage({viewport:{width:1220,height:880}});
  const errors=[];
  page.on('pageerror',e=>errors.push(e.message));
  page.setDefaultTimeout(6000);
  t.after(async()=>{await page.close();await host.close();await input.close();assert.deepEqual(errors,[]);});
  const nav=page.getByRole('navigation',{name:'View modes'});
  const link=nav.getByRole('link',{name:'Architecture',exact:true});
  const ready=async enabled=>{
    await page.locator('header[data-architecture="'+(enabled?'available':'unavailable')+'"]').waitFor();
    assert.equal(await link.count(),Number(enabled));
  };
  return {page,nav,link,ready,load:path=>page.goto(host.url+path),edit:body=>writeFile(join(input.root,'compose.yaml'),body)};
}

test('a standalone app never offers an architecture map or source lookup in primary views',async t=>{
  const {page,link,ready,load}=await open(t,{'main.rs':'fn main(){ run() } fn run(){}','examples/extra.rs':'fn main(){}'});
  const data=[];
  page.on('request',r=>{if(r.url().includes('/api/service-map'))data.push(r.url());});
  await load('/browse');
  await page.waitForFunction(()=>document.querySelector('#snapshot').textContent.length===8);
  assert.equal(await link.count(),0);
  await ready(false);
  assert.equal(await page.getByRole('button',{name:'Find in Architecture'}).count(),0);
  for(const path of ['/explore','/dependencies','/compare','/investigate#saved']){
    await load(path);
    await ready(false);
    if(path==='/explore'){
      await page.getByRole('banner').getByRole('button',{name:'Add function',exact:true}).click();
      await page.getByLabel('Find a function',{exact:true}).fill('run');
      await page.getByRole('button',{name:'Find functions',exact:true}).click();
      await page.locator('[data-add-symbol][data-name="run"]').click();
      await page.getByRole('button',{name:'Actions for run bubble'}).click();
      assert.equal(await page.getByText('Find in Architecture',{exact:true}).count(),0);
    }
  }
  assert.deepEqual(data,[]);
  for(const path of ['/architecture','/dependencies/services']){
    await load(path);
    await page.getByRole('heading',{name:'No service connections found'}).waitFor();
    await ready(false);
    assert.equal(await page.getByRole('button',{name:'Open application'}).count(),0);
    assert.equal(await page.getByRole('button',{name:'View code'}).count(),0);
    for(const dest of ['browse','dependencies','explore'])await page.locator('.architecture-guide a[href="/'+dest+'"]').waitFor();
  }
});

test('navigation follows saved changes in both directions and stays in header order',async t=>{
  const {page,nav,ready,load,edit}=await open(t,{'compose.yaml':isolated,'main.go':'package main\nfunc main(){}'});
  await load('/');
  await ready(false);
  await edit(connected);
  await ready(true);
  assert.deepEqual(await nav.getByRole('link').allTextContents(),['Browse','Explore','Architecture','Dependencies','Compare','Saved locations']);
  await page.getByRole('button',{name:'Find in Architecture'}).waitFor();
  await nav.getByRole('link',{name:'Architecture'}).focus();
  await edit(isolated);
  await ready(false);
  assert.equal(await nav.getByRole('link',{name:'Dependencies'}).evaluate(n=>n===document.activeElement),true);
  assert.equal(await page.getByRole('button',{name:'Find in Architecture'}).count(),0);
  await load('/compare');
  await ready(false);
  await edit(connected);
  await ready(true);
});

test('a late positive answer cannot introduce a stale link',async t=>{
  const {page,ready,link,load,edit}=await open(t,{'compose.yaml':connected});
  let release,signal;
  const held=new Promise(resolve=>{signal=resolve;});
  const resume=new Promise(resolve=>{release=resolve;});
  let requests=0;
  await page.route('**/api/architecture/availability?*',async route=>{
    const result=await route.fetch();
    if(++requests===1){signal();await resume;}
    await route.fulfill({response:result}).catch(()=>{});
  });
  await load('/browse');
  await Promise.race([held,page.waitForTimeout(6000).then(()=>{throw Error('Missing availability probe');})]);
  assert.equal(await link.count(),0);
  await edit(isolated);
  await ready(false);
  release();
  await page.waitForTimeout(100);
  assert.equal(await link.count(),0);
});

test('source evidence alone enables the service workflow without a standalone picker',async t=>{
  const files={'web/client.ts':"fetch('http://shop/items')",'shop/api.py':"@app.get('/items')\ndef items(): pass"};
  const {page,ready,load,link}=await open(t,files);
  await load('/browse');
  await ready(true);
  await link.click();
  await page.getByRole('button',{name:'Focus shop',exact:true}).click();
  assert.equal(await page.getByRole('button',{name:'Open application'}).count(),0);
  await page.getByRole('button',{name:'Manage source'}).click();
  await page.getByRole('button',{name:'Choose source',exact:true}).click();
  await page.getByText('Choose source for shop',{exact:true}).waitFor();
  await page.getByRole('button',{name:'Save & view code'}).click();
  await page.getByRole('button',{name:'Code structure'}).click();
  await page.getByRole('button',{name:'Entry points',exact:true}).click();
  await page.getByLabel('Filter entry points').selectOption('handler');
  await page.locator('#component-evidence').getByText(/items/).first().waitFor();
  assert.equal(await page.getByRole('button',{name:'Find callers'}).count(),0);
  assert.equal(await page.getByRole('button',{name:'Find messages'}).count(),0);
});

test('a pending probe clears navigation and source actions from the previous capture',async t=>{
  const {page,ready,link,load,edit}=await open(t,{'compose.yaml':connected,'main.go':'package main\nfunc main(){}'});
  await load('/browse');
  await ready(true);
  const action=page.getByRole('button',{name:'Find in Architecture'});
  await action.waitFor();
  let release;
  const held=new Promise(resolve=>{release=resolve;});
  await page.route('**/api/architecture/availability?*',async route=>{
    await held;
    await route.continue();
  });
  try{
    await edit(isolated);
    await page.locator('header[data-architecture="pending"]').waitFor();
    assert.equal(await link.count(),0);
    assert.equal(await action.count(),0);
  }finally{release();}
  await ready(false);
});
