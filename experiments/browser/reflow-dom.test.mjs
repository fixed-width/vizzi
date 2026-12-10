import assert from 'node:assert/strict';
import {readFile} from 'node:fs/promises';
import {browser,paint} from './support.mjs';
const chromium=await browser({desktopBus:false});
try {
 const page=await chromium.newPage({viewport:{width:1200,height:900}});
 page.setDefaultTimeout(5000);
 await page.route('http://fixture/**',async route=>{const path=new URL(route.request().url()).pathname;if(path==='/')return route.fulfill({contentType:'text/html',body:'<link rel="stylesheet" href="/reflow-text.css"><link rel="stylesheet" href="/visual.css"><div id="code" class="code-pane" style="flex:none;width:260px;height:220px"></div>'});return route.fulfill({contentType:path.endsWith('.css')?'text/css':'text/javascript',body:await readFile('crates/vizzi/web'+path,'utf8')});});
 await page.goto('http://fixture/');
 await page.evaluate(async()=>{
  const {SourcePane}=await import('/source-pane.js'),{decorateSourceActions}=await import('/call-actions.js');
  const text='    let value = self.run(first_argument, second_argument, third_argument);';
  const at=s=>new TextEncoder().encode(text.slice(0,text.indexOf(s))).length;
  const line={number:1,text,ending:'\r\n',styles:[],left:false,right:false,reflow:{leading:4,points:[{offset:at('first_argument'),anchor:at('first_argument'),priority:1},{offset:at('second_argument'),anchor:at('first_argument'),priority:0},{offset:at('third_argument'),anchor:at('first_argument'),priority:0}]}};
  const actions=[{id:'a'.repeat(64),name:'run',position:{line:1,start:at('run('),end:at('run(')+3}}];
  window.events=[];window.lines=Array.from({length:60},(_,i)=>({...line,number:i+1}));window.pane=new SourcePane(document.querySelector('#code'),(node,line)=>decorateSourceActions(node,line,actions,(site,element,direct)=>window.events.push([site.id,direct])));window.pane.set(window.lines,{top:0,left:0});
 });
 await page.waitForFunction(()=>document.querySelectorAll('.reflow-segment').length>60);
 await paint(page);
 const heightOnly=await page.locator('#code').evaluate(async code=>{
  const first=code.querySelector('.reflow-segment'),width=code.clientWidth;
  const encode=TextEncoder.prototype.encode,measure=CanvasRenderingContext2D.prototype.measureText;
  let encodes=0,measurements=0;
  TextEncoder.prototype.encode=function(...args){encodes++;return encode.apply(this,args);};
  CanvasRenderingContext2D.prototype.measureText=function(...args){measurements++;return measure.apply(this,args);};
  try{
   code.style.height='240px';
   await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(()=>requestAnimationFrame(resolve))));
   return {encodes,measurements,sameWidth:code.clientWidth===width,sameNode:code.querySelector('.reflow-segment')===first};
  }finally{
   TextEncoder.prototype.encode=encode;
   CanvasRenderingContext2D.prototype.measureText=measure;
  }
 });
 assert.deepEqual(heightOnly,{encodes:0,measurements:0,sameWidth:true,sameNode:true});
 const continuation=page.locator('.code-text').first().locator('.reflow-segment').nth(1);
 const indentation=await continuation.evaluate(segment=>parseFloat(segment.style.paddingLeft));
 const originalContinuation=await continuation.elementHandle();
 await page.locator('#code').evaluate(code=>{code.style.width='261px';});
 await paint(page);
 assert.equal(await originalContinuation.evaluate(segment=>segment.isConnected),true,'an equivalent wrap plan keeps its DOM');
 await originalContinuation.dispose();
 const paneWidth=await page.locator('#code').evaluate(code=>{
  code.style.fontSize='8px';code.style.height='241px';return code.clientWidth;
 });
 await paint(page);
 assert.ok(await continuation.evaluate(segment=>parseFloat(segment.style.paddingLeft))<indentation,'font changes invalidate the plan');
 assert.equal(await page.locator('#code').evaluate(code=>code.clientWidth),paneWidth);
 await page.locator('#code').evaluate(code=>{code.style.fontSize='';code.style.height='240px';});
 await paint(page);
 assert.equal(await continuation.evaluate(segment=>parseFloat(segment.style.paddingLeft)),indentation);
 assert.equal(await page.locator('.code-line').count(),60);
 assert.equal(await page.locator('.code-call').count(),1);
 await page.locator('.code-call').click({modifiers:['Control']});assert.deepEqual(await page.evaluate(()=>window.events),[['a'.repeat(64),true]]);
 const copied=await page.evaluate(()=>{const code=document.querySelector('#code'),range=document.createRange();range.selectNodeContents(code);getSelection().removeAllRanges();getSelection().addRange(range);const data=new DataTransfer(),event=new ClipboardEvent('copy',{bubbles:true,cancelable:true,clipboardData:data});document.dispatchEvent(event);return {text:data.getData('text/plain'),prevented:event.defaultPrevented,expected:window.lines.map(l=>l.text+l.ending).join('')};});assert.equal(copied.prevented,true);assert.equal(copied.text,copied.expected);
 const selected=await page.locator('.code-text').first().innerHTML();await page.locator('#code').evaluate(n=>n.style.width='900px');await paint(page);assert.equal(await page.locator('.code-text').first().innerHTML(),selected);await page.evaluate(()=>getSelection().removeAllRanges());await page.waitForFunction(()=>document.querySelectorAll('.reflow-segment').length===60);
 await page.locator('#code').evaluate(n=>{n.scrollTop=n.querySelector('[data-line="20"]').offsetTop;});await page.locator('#code').evaluate(n=>n.style.width='220px');await page.waitForFunction(()=>document.querySelectorAll('.reflow-segment').length>60);const anchor=await page.locator('#code').evaluate(n=>[...n.children].find(r=>r.offsetTop+r.offsetHeight>n.scrollTop)?.dataset.line);assert.equal(anchor,'20');
 await page.evaluate(()=>window.pane.setReflow(false));assert.equal(await page.locator('.reflow-segment').count(),60);assert.ok(await page.locator('#code').evaluate(n=>n.scrollWidth>n.clientWidth));
 await page.evaluate(()=>window.pane.setReflow(true));assert.ok(await page.locator('.reflow-segment').count()>60);assert.equal(await page.locator('.code-text').first().textContent(),await page.evaluate(()=>window.lines[0].text));await page.evaluate(()=>{window.savedReading=window.pane.reading();window.pane.dispose();});
 await page.evaluate(async()=>{const {SourcePane}=await import('/source-pane.js');const original=HTMLCanvasElement.prototype.getContext;HTMLCanvasElement.prototype.getContext=()=>null;window.pane=new SourcePane(document.querySelector('#code'));HTMLCanvasElement.prototype.getContext=original;window.pane.set(window.lines,window.savedReading);});assert.equal(await page.evaluate(()=>window.pane.reading().anchor.line),await page.evaluate(()=>window.savedReading.anchor.line));assert.equal(await page.locator('.reflow-segment').count(),60);await page.evaluate(()=>window.pane.dispose());
 await page.setContent('<div id="source" style="font:12px/20px monospace;--warning-text:rgb(128, 0, 0)"></div>');
 await page.addStyleTag({content:await readFile('crates/vizzi/web/reflow-text.css','utf8')});
 const standalone=await page.locator('#source').evaluate(async source=>{
  const {renderReflowText}=await import('/reflow-text.js');
  const line={text:'  let   value',right:true};
  const plan=[{start:0,end:8,indent:0},{start:8,end:13,indent:0}];
  renderReflowText(source,line,plan,{bytes:2,columns:1,collapseWrapSpace:true});
  const [first,second]=source.children;
  const marker=second.querySelector('.reflow-marker');
  const space=first.querySelector('.reflow-wrap-space');
  return {
   continuationOnNextRow:second.offsetTop===first.offsetTop+first.offsetHeight,
   marker:getComputedStyle(marker,'::before').content,
   wrapSpaceWidth:space.offsetWidth,
   wrapSpaceText:space.textContent,
   margin:getComputedStyle(first.querySelector('.source-margin')).display,
   marginWidth:first.querySelector('.source-margin-remainder').offsetWidth,
   clipColor:getComputedStyle(second.querySelector('.source-clip')).color,
   text:source.textContent,
  };
 });
 assert.equal(standalone.continuationOnNextRow,true);
 assert.equal(standalone.marker,'"↪"');
 assert.equal(standalone.wrapSpaceWidth,0);
 assert.equal(standalone.wrapSpaceText,'   ');
 assert.equal(standalone.margin,'none');
 assert.ok(standalone.marginWidth>0);
 assert.equal(standalone.clipColor,'rgb(128, 0, 0)');
 assert.equal(standalone.text,'  let   value…');
 console.log('source reflow DOM: readable narrow panes, exact CRLF copy, live calls, selection deferral, original mode and source reading anchor');
} finally {await chromium.close();}
