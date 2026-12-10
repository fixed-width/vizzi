import assert from 'node:assert/strict';import {spawnSync} from 'node:child_process';import {writeFile,mkdir} from 'node:fs/promises';import {join} from 'node:path';
import {buildHost,browser,startHost,workspace,paint} from './support.mjs';
if(!process.argv.includes('--no-build'))buildHost();
let nested='';for(let i=0;i<30;i++)nested+=`mod layer_${i} {\n`;nested+='fn leaf() {}\n'+'}\n'.repeat(30)+'fn outside() {}\n';
const input=await workspace({files:{'src/a.rs':nested,'src/b.rs':'fn other() {}\n'}});
const git=(...args)=>{const r=spawnSync('git',['-C',input.root,'-c','core.hooksPath=/dev/null','-c','user.name=Fixture','-c','user.email=fixture@example.invalid',...args],{encoding:'utf8',env:{...process.env,GIT_CONFIG_GLOBAL:'/dev/null',GIT_CONFIG_NOSYSTEM:'1'}});assert.equal(r.status,0,r.stderr);};
let host,chromium;
try{
 git('init','--quiet','--initial-branch=main','--template=');git('add','.');git('commit','--quiet','-m','base');await writeFile(join(input.root,'src/a.rs'),'// working\n'+nested);
 host=await startHost(input,1);chromium=await browser({desktopBus:false});const page=await chromium.newPage({viewport:{width:1440,height:1000}}),errors=[];page.setDefaultTimeout(8000);page.on('pageerror',e=>errors.push(e.message));
 await page.addInitScript(()=>{
 window.headerAudit={drawn:0,cropped:0};const boxes=new WeakMap(),rect=CanvasRenderingContext2D.prototype.rect,fill=CanvasRenderingContext2D.prototype.fillText;
 CanvasRenderingContext2D.prototype.rect=function(x,y,width,height){boxes.set(this,{x,y,width,height});return rect.call(this,x,y,width,height);};
 CanvasRenderingContext2D.prototype.fillText=function(text,x,y,...args){if(this.canvas.id==='map' && /^[▾▸]/.test(text)){const box=boxes.get(this),m=this.measureText(text);headerAudit.drawn++;if(!box || y-m.actualBoundingBoxAscent<box.y+1.99 || y+m.actualBoundingBoxDescent>box.y+box.height-1.99)headerAudit.cropped++;}return fill.call(this,text,x,y,...args);};
 const Original=window.EventSource;window.streams=[];window.EventSource=class extends Original{
  constructor(url,...args){super(url,...args);this.observers=new Map();streams.push(this);}
  addEventListener(type,callback,...args){if(type==='workspace' || type==='comparison'){this.observers.set(type,callback);super.addEventListener(type,event=>{this.last=JSON.parse(event.data);callback(event);},...args);}else super.addEventListener(type,callback,...args);}
 };window.pendingNotification=(type,pending)=>{const s=[...streams].reverse().find(s=>s.observers.has(type));const next=structuredClone(s.last);next.revision=(BigInt(next.revision)+1n).toString();next.status.pending=pending;s.last=next;s.observers.get(type)({data:JSON.stringify(next)});};});
 await page.goto(host.url+"/browse");await page.waitForFunction(()=>document.querySelector('#snapshot').textContent.length===8);await paint(page);
 assert.equal(await page.locator('#explore-workspace .message-close').count(),0);assert.equal(await page.locator('#status .message-close').count(),0);assert.equal(await page.locator('#coverage').isVisible(),true);
 const ready=await page.locator('#status').textContent();await page.evaluate(()=>{window.textChanges=[];new MutationObserver(()=>textChanges.push(document.querySelector('#status').textContent)).observe(document.querySelector('#status'),{subtree:true,childList:true,characterData:true});pendingNotification('workspace',true);});await paint(page);assert.equal(await page.locator('#status').textContent(),ready);assert.equal(await page.locator('#explore-workspace').getAttribute('aria-busy'),'true');await page.evaluate(()=>pendingNotification('workspace',false));assert.deepEqual(await page.evaluate(()=>textChanges),[]);
 await page.locator('#outline button[data-declaration]').first().focus();await page.keyboard.press('End');await page.keyboard.press('ArrowUp');await paint(page);
 const leaf=page.locator('#outline button[data-declaration]').filter({hasText:'leaf'}),outside=page.locator('#outline button[data-declaration]').filter({hasText:'outside'});assert.match(await leaf.locator('.scope-context').textContent(),/Depth 30.*layer_29/);assert.equal(await leaf.locator('.declaration-name').evaluate(n=>n.getBoundingClientRect().left),await outside.locator('.declaration-name').evaluate(n=>n.getBoundingClientRect().left));assert.ok(await page.locator('#outline').evaluate(n=>n.scrollWidth<=n.clientWidth+1));
 await page.getByRole('button',{name:'Zoom to fit',exact:true}).click();for(const delta of [700,-400,200,-700]){await page.locator('#map').hover();await page.mouse.wheel(0,delta);await paint(page);}
 const audit=await page.evaluate(()=>headerAudit);assert.ok(audit.drawn>0);assert.equal(audit.cropped,0);
 await page.goto(host.url+'/compare');await page.getByRole('button',{name:'Compare with working tree',exact:true}).click();await page.waitForFunction(()=>document.querySelector('#review-workspace').dataset.token && document.querySelector('#review-navigation').getAttribute('aria-busy')==='false');await paint(page);
 assert.equal(await page.locator('#review-workspace .message-close').count(),0);assert.equal(await page.locator('#comparison-labels .message-close').count(),0);assert.equal(await page.locator('#review-status .message-close').count(),0);
 const reviewReady=await page.locator('#review-status').textContent();await page.evaluate(()=>{window.reviewTextChanges=[];new MutationObserver(()=>reviewTextChanges.push(document.querySelector('#review-status').textContent)).observe(document.querySelector('#review-status'),{subtree:true,childList:true,characterData:true});pendingNotification('comparison',true);});await paint(page);assert.equal(await page.locator('#review-status').textContent(),reviewReady);await page.evaluate(()=>pendingNotification('comparison',false));assert.deepEqual(await page.evaluate(()=>reviewTextChanges),[]);
 await page.reload();await page.waitForFunction(()=>document.querySelector('#review-workspace').dataset.token && document.querySelector('#review-navigation').getAttribute('aria-busy')==='false');await page.getByRole('button',{name:'Edit comparison',exact:true}).click();await page.getByLabel('Base revision',{exact:true}).fill('no-such-revision');await page.getByRole('button',{name:'Compare with working tree',exact:true}).click();await page.waitForFunction(()=>!document.querySelector('#comparison-error').hidden);assert.equal(await page.locator('#comparison-error').evaluate(n=>!n.closest('main')),true);await page.getByRole('button',{name:'Dismiss comparison error',exact:true}).click();assert.equal(await page.locator('#comparison-error').isVisible(),false);
 const emptyTab=await chromium.newPage();
 try {
  await emptyTab.route(/\/api\/comparisons\/[^/]+\/files\?/,route=>route.abort());
  await emptyTab.goto(host.url+'/compare');
  await emptyTab.getByText('Couldn’t open the comparison.',{exact:true}).waitFor();
  assert.equal(await emptyTab.locator('#review-status').textContent(),'Comparison failed');
  assert.equal(await emptyTab.locator('#review-workspace').isVisible(),false);
 } finally {await emptyTab.close();}
 assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);await page.setViewportSize({width:600,height:900});await paint(page);assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);await page.setViewportSize({width:1440,height:1000});assert.deepEqual(errors,[]);
 if(process.argv.includes('--screenshots')){const dir=process.argv[process.argv.indexOf('--screenshots')+1];await mkdir(dir,{recursive:true});await page.screenshot({path:join(dir,'review.png')});await page.goto(host.url+"/browse");await page.waitForFunction(()=>document.querySelector('#snapshot').textContent.length===8);await page.locator('#outline button[data-declaration]').first().focus();await page.keyboard.press('End');await page.keyboard.press('ArrowUp');await paint(page);await page.screenshot({path:join(dir,'outline.png')});}
 console.log('refinement browser: external-only dismissal, bounded declaration structure, stable ready labels through pending SSE and zoom controls passed');
}finally{await chromium?.close();await host?.close();await input.close();}
