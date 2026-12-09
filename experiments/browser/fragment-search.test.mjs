import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {buildHost,browser,paint,startHost,workspace} from './support.mjs';
if(!process.argv.includes('--no-build'))buildHost();
const types=Array.from({length:30},(_,i)=>`struct process_${i};`).join('');
const prefixes=Array.from({length:30},(_,i)=>`fn process_${String(i).padStart(2,'0')}() {}`).join('');
const padding=Object.fromEntries(Array.from({length:4094},(_,i)=>[`za-padding/${i}.rs`,'// padding\n']));
const scopedPath='zz/scoped.rs',scopedText='fn omitted_start() { omitted_finish(); process(); }\nfn omitted_finish() {}\n';
const cppPath='zz/second.cpp';
const input=await workspace({files:{
 ...padding,'a.rs':types+prefixes+' struct LufsMeter; impl LufsMeter { fn process_sample(&self) {} }',
 'z.rs':'fn process() {}',[scopedPath]:scopedText,[cppPath]:'void another_omitted() {}\nvoid Reader::read_file() {}\nvoid before_read_file() {}\n',
}});let host,chromium;
try{
 host=await startHost(input,1);chromium=await browser({desktopBus:false});const page=await chromium.newPage();await page.goto(host.url+'/explore');await page.waitForFunction(()=>document.querySelector('#visual-source-status').textContent === 'Ready');await page.getByRole('banner').getByRole('button',{name:'Add function',exact:true}).click();
 const path=page.getByLabel('Source file path (optional)',{exact:true});
 const queryInput=page.getByLabel('Find a function',{exact:true});
 const regex=page.getByRole('checkbox',{name:'Regex',exact:true});
 const next=page.getByRole('button',{name:'Next results',exact:true});
 const submit=page.getByRole('button',{name:'Find functions',exact:true});
 const status=page.locator('#fragment-search-status');
 const rows=page.locator('#fragment-results [data-add-symbol]');
 const close=page.locator('#fragment-dialog').getByRole('button',{name:'Close',exact:true});
 assert.equal(await page.locator('#fragment-search-hint').count(),0);
 assert.equal(await queryInput.getAttribute('aria-describedby'),null);
 assert.equal(await close.evaluate(button=>getComputedStyle(button,'::before').content),'"×"');
 const search=async (query,{button=submit,invalid=false}={})=>{
  if(await queryInput.inputValue()!==query)await queryInput.fill(query);
  const file=await path.inputValue(),useRegex=await regex.isChecked();
  const offset=button===next?Number(await next.getAttribute('data-offset')):0;
  const endpoint=file?'/api/file-functions':'/api/structure';
  const result=page.waitForResponse(response=>{
   const request=response.request();
   if(new URL(request.url()).pathname!==endpoint||request.method()!=='POST')return false;
   const body=request.postDataJSON(),options=file?body:body.query;
   return (file?body.path===file:options.kind==='inventory')&&options.offset===offset&&
    options.regex===useRegex&&options.search===(useRegex?query:query.trim());
  });
  await button.click();
  const response=await result;
  if(invalid){
   assert.equal(response.status(),400);
   await status.filter({hasText:'Invalid regular expression'}).waitFor();
   return;
  }
  assert.equal(response.status(),200);
  const data=await response.json();
  await page.waitForFunction(({matching,ids})=>
   !document.querySelector('#more-fragment-results').disabled&&
   document.querySelector('#fragment-search-status').textContent.startsWith(`${matching} matching functions.`)&&
   JSON.stringify([...document.querySelectorAll('#fragment-results [data-add-symbol]')].map(row=>row.dataset.addSymbol))===JSON.stringify(ids),
   {matching:data.matching,ids:data.items.map(({symbol})=>symbol.id)});
  return data;
 };
 const liveResult=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/structure'&&r.request().method()==='POST'&&r.request().postDataJSON().query.search==='process_sample');
 await queryInput.fill('process_sample');
 assert.equal((await liveResult).status(),200);
 await page.locator('[data-add-symbol][data-name="process_sample"]').waitFor();
 await path.fill(scopedPath);
 const first=await search('omitted_start');
 assert.equal(first.coverage.indexed_files,1);
 assert.equal(first.items[0].symbol.source.path,scopedPath);
 await path.fill('missing.rs');
 await page.getByRole('button',{name:'Find functions',exact:true}).click();
 await page.getByText('No captured file at this path.',{exact:true}).waitFor();
 await path.clear();
 const ranked=await search('process');assert.equal(ranked.matching,32);assert.equal(ranked.items[0].symbol.name,'process');await page.waitForFunction(()=>document.querySelector('[data-add-symbol]')?.dataset.name==='process');assert.equal(await page.locator('[data-add-symbol]').count(),24);assert.equal(await page.getByRole('button',{name:'Next results',exact:true}).isVisible(),true);
 const oldQuery='process_01',newQuery='no_matching_function';
 const oldReply=Promise.withResolvers(),newReply=Promise.withResolvers();
 const searchEndpoint='**/api/structure';
 const isRepositorySearch=(request,query)=>new URL(request.url()).pathname==='/api/structure'&&request.postDataJSON()?.query?.search===query;
 const holdResponses=async route=>{
  if(isRepositorySearch(route.request(),oldQuery))await oldReply.promise;
  if(isRepositorySearch(route.request(),newQuery))await newReply.promise;
  await route.continue();
 };
 await page.route(searchEndpoint,holdResponses);
 try{
  await Promise.all([page.waitForRequest(request=>isRepositorySearch(request,oldQuery)),queryInput.fill(oldQuery)]);
  assert.equal(await rows.count(),24);
  await Promise.all([page.waitForRequest(request=>isRepositorySearch(request,newQuery)),queryInput.fill(newQuery)]);
  const oldResponse=page.waitForResponse(response=>isRepositorySearch(response.request(),oldQuery));
  oldReply.resolve();
  await (await oldResponse).finished();
  await paint(page);
  assert.equal(await rows.count(),24);
  assert.equal(await rows.first().getAttribute('data-name'),'process');
  assert.equal(await rows.first().isEnabled(),true);
  assert.match(await status.textContent(),/^32 matching functions\./);
  assert.equal(await next.isVisible(),true);
  assert.equal(await next.isDisabled(),true);
  newReply.resolve();
  await status.filter({hasText:/^0 matching functions\./}).waitFor();
  assert.equal(await rows.count(),0);
  assert.equal(await next.isVisible(),false);
 }finally{
  oldReply.resolve();newReply.resolve();
  await page.unroute(searchEndpoint,holdResponses);
 }
 const abbreviated=await search('ps');assert.deepEqual(abbreviated.items.map(item=>item.symbol.name),['process_sample']);await page.locator('[data-add-symbol][data-name="process_sample"]').waitFor();
 await queryInput.clear();
 assert.equal(await rows.count(),0);
 assert.equal(await status.textContent(),'');
 assert.equal(await regex.count(),1);
 assert.equal(await regex.isChecked(),false);
 await regex.check();
 const pattern='^PROCESS_[0-9]{2}$';
 const firstPage=await search(pattern);
 assert.equal(firstPage.matching,30);
 assert.equal(firstPage.items[0].symbol.name,'process_00');
 const nextPage=await search(pattern,{button:next});
 assert.equal(nextPage.items[0].symbol.name,'process_24');
 assert.equal(await next.isVisible(),false);
 await search('[',{invalid:true});
 assert.equal(await page.locator('[data-add-symbol]').count(),0);
 assert.equal(await next.isVisible(),false);
 await regex.uncheck();
 const qualified=await search('LufsMeter::process_sample');assert.equal(qualified.matching,1);await page.waitForFunction(()=>document.querySelectorAll('[data-add-symbol]').length===1);assert.equal(await page.getByRole('button',{name:'Next results',exact:true}).isVisible(),false);await page.locator('[data-add-symbol][data-name="process_sample"]').click();await page.locator('[data-view][data-name="process_sample"] .code-line').first().waitFor();assert.match(await page.locator('.fragment-heading strong').textContent(),/LufsMeter::process_sample/);

 await page.getByRole('banner').getByRole('button',{name:'Add function',exact:true}).click();
 const global=await search('omitted_start');
 assert.equal(global.matching,0);
 assert.equal(global.coverage.omitted_files,2);
 await queryInput.fill('');
 const cppBrowse=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/file-functions'&&r.request().method()==='POST'&&r.request().postDataJSON().path===cppPath&&r.request().postDataJSON().search==='');
 await path.fill(cppPath);
 assert.equal((await cppBrowse).status(),200);
 await page.locator('[data-add-symbol][data-name="another_omitted"]').waitFor();
 assert.equal((await search('another_omitted')).matching,1);
 const cppReply=Promise.withResolvers(),fileEndpoint='**/api/file-functions';
 const isCppAbbreviation=request=>{
  if(new URL(request.url()).pathname!=='/api/file-functions')return false;
  const body=request.postDataJSON();
  return body?.path===cppPath&&body.search==='rf';
 };
 const holdCppResponse=async route=>{
  if(isCppAbbreviation(route.request()))await cppReply.promise;
  await route.continue();
 };
 await page.route(fileEndpoint,holdCppResponse);
 try{
  await queryInput.fill('rf');
  await Promise.all([page.waitForRequest(isCppAbbreviation),queryInput.press('Enter')]);
  assert.equal(await rows.count(),1);
  assert.equal(await rows.first().getAttribute('data-name'),'another_omitted');
  cppReply.resolve();
  await rows.filter({hasText:'Reader::read_file'}).waitFor();
  assert.deepEqual(await rows.evaluateAll(buttons=>buttons.map(button=>button.dataset.name)),['Reader::read_file','before_read_file']);
 }finally{
  cppReply.resolve();
  await page.unroute(fileEndpoint,holdCppResponse);
 }
 await path.fill(scopedPath);
 assert.equal((await search('os')).items[0].symbol.name,'omitted_start');
 await regex.check();
 await search('[',{invalid:true});
 const scoped=await search('^omitted_(start|missing)$');
 assert.equal(scoped.matching,1);
 assert.deepEqual(scoped.coverage,first.coverage);
 assert.equal(scoped.items[0].symbol.source.path,scopedPath);
 await page.locator('[data-add-symbol][data-name="omitted_start"]').click();
 const start=page.locator('[data-view][data-name="omitted_start"]');
 await start.getByRole('button',{name:'Actions for omitted_finish',exact:true}).waitFor();
 await page.getByRole('banner').getByRole('button',{name:'Add function',exact:true}).click();
 await path.fill(cppPath);
 const cpp=await search('^read_file$');
 assert.equal(cpp.matching,1);
 assert.equal(cpp.items[0].symbol.name,'Reader::read_file');
 await page.getByRole('button',{name:/^Reader::read_file /}).waitFor();
 await regex.uncheck();
 await search('another_omitted');
 await close.click();
 await start.getByRole('button',{name:'Actions for omitted_finish',exact:true}).click({modifiers:['Control']});
 const finish=page.locator('[data-view][data-name="omitted_finish"]');
 await finish.locator('.code-line').first().waitFor();
 await start.getByRole('button',{name:'Calls',exact:true}).click();
 await start.getByRole('button',{name:'process · line 1',exact:true}).click();
 await page.locator('[data-view][data-name="process"] .code-line').first().waitFor();
 await page.getByRole('button',{name:'Zoom to fit',exact:true}).click();
 await finish.getByRole('button',{name:'Actions for omitted_finish bubble',exact:true}).click();
 await page.getByRole('menuitem',{name:'Find callers',exact:true}).click();
 const references=page.locator('[data-reference-stack]');
 await references.getByRole('status').filter({hasText:'Name-based candidates'}).waitFor();
 assert.equal(await references.locator('[data-reference-row]').count(),1);
 assert.match(await references.locator('[data-reference-row]').textContent(),/omitted_start/);
 await page.getByRole('banner').getByRole('button',{name:'Add function',exact:true}).click();
 await path.fill(scopedPath);
 const prior=await search('omitted_start');
 const refreshedName='added_after_refresh';
 const updatedSource=scopedText.replace('omitted_finish();','let updated = 2; omitted_finish();')+`fn ${refreshedName}() {}\n`;
 await writeFile(join(input.root,scopedPath),updatedSource);
 await page.waitForFunction(()=>document.querySelector('[data-name="omitted_start"] .code-pane')?.textContent.includes('updated'));
 await page.waitForFunction(()=>document.querySelectorAll('#workspace-links path.link-stroke[data-state="current"]').length===2);
 const refreshedReply=Promise.withResolvers();
 const isRefreshedSearch=request=>new URL(request.url()).pathname==='/api/file-functions'&&request.postDataJSON()?.search===refreshedName;
 const holdRefreshedSearch=async route=>{
  if(isRefreshedSearch(route.request()))await refreshedReply.promise;
  await route.continue();
 };
 await page.route(fileEndpoint,holdRefreshedSearch);
 try{
  const [request]=await Promise.all([page.waitForRequest(isRefreshedSearch),queryInput.fill(refreshedName)]);
  assert.notEqual(request.postDataJSON().snapshot,prior.snapshot);
  const retained=rows.filter({hasText:'omitted_start'});
  await retained.click();
  assert.equal(await page.locator('#fragment-dialog').isVisible(),true);
  assert.equal(await retained.isVisible(),true,'rejecting a stale row keeps the pending search active');
  refreshedReply.resolve();
  await rows.filter({hasText:refreshedName}).click();
  await page.locator(`[data-view][data-name="${refreshedName}"] .code-line`).first().waitFor();
 }finally{
  refreshedReply.resolve();
  await page.unrouteAll({behavior:'wait'});
 }
 console.log('fragment search: stable live Rust/C++ lookup, CamelHumps, regex, ranking, paging, calls and stale-row rejection during refresh');
}finally{await chromium?.close();await host?.close();await input.close();}
