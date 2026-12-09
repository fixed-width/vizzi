import assert from 'node:assert/strict';import {writeFile} from 'node:fs/promises';import {join} from 'node:path';
import {buildHost,browser,startHost,workspace,paint} from './support.mjs';
if(!process.argv.includes('--no-build'))buildHost();
const source='pub fn start() {\n    first(); second(); first(); // first()\n    let message = "first()";\n}\npub fn first() {}\npub fn second() {}\n';
const input=await workspace({files:{
 'lib.rs':source+'pub fn join() {}\npub fn helper() {}\n',
 'launcher.cjs':'function fixture() { path.join("a", "b"); helper(); }\n',
 'helper.ts':'export function helper(): void {}\n',
}});let host,chromium;
try{
 host=await startHost(input,1);chromium=await browser({desktopBus:false});const page=await chromium.newPage({viewport:{width:1440,height:1000}}),errors=[];page.on('pageerror',e=>errors.push(e.message));await page.goto(host.url+'/explore');await page.waitForFunction(()=>document.querySelector('#visual-source-status').textContent === 'Ready');await page.getByRole('banner').getByRole('button',{name:'Add function',exact:true}).click();await page.getByLabel('Find a function',{exact:true}).fill('start');await page.getByRole('button',{name:'Find functions',exact:true}).click();await page.locator('[data-add-symbol][data-name="start"]').click();
 const root=page.locator('[data-view][data-name="start"]');await root.locator('.code-line').first().waitFor();const first=root.getByRole('button',{name:'Actions for first',exact:true}).first();assert.equal(await root.locator('.code-call').count(),3);assert.equal(await root.getByRole('button',{name:'Actions for first',exact:true}).count(),2);const before=await root.evaluate(n=>({left:n.style.left,top:n.style.top,text:n.querySelector('.code-pane').textContent}));
 const box=await first.boundingBox();await page.mouse.move(box.x+10,box.y+box.height/2);await page.mouse.down();await page.mouse.move(box.x+box.width+15,box.y+box.height/2);await page.mouse.up();assert.equal(await page.locator('#call-action-menu').isVisible(),false);assert.ok(await page.evaluate(()=>getSelection().toString().length>0));await page.evaluate(()=>getSelection().removeAllRanges());
 assert.match(await first.evaluate(n=>getComputedStyle(n).textDecorationLine),/underline/);await first.click();assert.equal(await page.getByRole('menuitem',{name:'Open definition',exact:false}).isVisible(),true);assert.equal(await page.locator('[data-view]').count(),1);await first.press('ArrowDown');await page.getByRole('menuitem',{name:'Open definition',exact:false}).press('Escape');assert.equal(await first.evaluate(n=>n===document.activeElement),true);
 await first.click({modifiers:['Control']});await page.locator('[data-view][data-name="first"] .code-line').first().waitFor();assert.equal(await page.locator('#call-action-menu').isVisible(),false);assert.deepEqual(await root.evaluate(n=>({left:n.style.left,top:n.style.top,text:n.querySelector('.code-pane').textContent})),before);
 await root.getByRole('button',{name:'Actions for second',exact:true}).click();await page.getByRole('menuitem',{name:'Open definition',exact:false}).click();await page.locator('[data-view][data-name="second"] .code-line').first().waitFor();assert.equal(await page.locator('[data-view]').count(),3);
 await page.locator('#overview-map rect:has(title:text-matches("start"))').click();await first.focus();const repeat=page.waitForResponse(r=>new URL(r.url()).pathname==='/api/call-definition');await first.press('Control+Enter');await repeat;await paint(page);assert.equal(await page.locator('[data-view]').count(),3);
 await page.getByRole('banner').getByRole('button',{name:'Add function',exact:true}).click();
 await page.getByLabel('Find a function',{exact:true}).fill('fixture');
 await page.getByRole('button',{name:'Find functions',exact:true}).click();
 await page.locator('[data-add-symbol][data-name="fixture"]').click();
 const fixture=page.locator('[data-view][data-name="fixture"]');
 const choices=page.locator('#destination-stack:visible');
 const unrelated=page.locator('[data-view][data-name="join"]');
 await fixture.getByRole('button',{name:'Actions for join',exact:true}).click({modifiers:['Control']});
 await choices.or(unrelated).first().waitFor();
 assert.equal(await unrelated.count(),0,'JavaScript path.join must not open the Rust join');
 assert.equal(await choices.getByRole('heading').textContent(),'path.join');
 assert.equal(await choices.locator('[data-candidate]').count(),0);
 await choices.getByRole('button',{name:'Close choices',exact:true}).click();
 await fixture.getByRole('button',{name:'Actions for helper',exact:true}).click({modifiers:['Control']});
 const helper=page.locator('[data-view][data-name="helper"] .code-line').first();
 await helper.or(choices).first().waitFor();
 assert.match(await helper.textContent({timeout:2000}),/export function helper/);
 await page.locator('#overview-map rect:has(title:text-matches("start"))').click();
 await first.click({button:'right'});await page.screenshot({path:'/tmp/vizzi-inline-calls-light.png'});await page.emulateMedia({colorScheme:'dark'});await page.screenshot({path:'/tmp/vizzi-inline-calls-dark.png'});assert.equal(await page.locator('#call-action-menu').isVisible(),true);await writeFile(join(input.root,'lib.rs'),'pub fn changed() {}\n');await page.locator('#visual-stale').waitFor({state:'visible'});assert.equal(await page.locator('#call-action-menu').isVisible(),false);assert.equal(await root.locator('.code-call:not([aria-disabled="true"])').count(),0);assert.deepEqual(errors,[]);console.log('inline calls: native source identifiers, menu/shortcut/keyboard, exact text, selection drag, stable context, reuse and stale controls');
}finally{await chromium?.close();await host?.close();await input.close();}
