// Optimized interaction observations; run separately from tests and mutation work.
import assert from 'node:assert/strict';import {readFile,writeFile,mkdir} from 'node:fs/promises';import {join,resolve} from 'node:path';import {createHash} from 'node:crypto';import {cpus,platform,totalmem,loadavg} from 'node:os';
import {browser,workspace,startHost,openWorkspace,paint} from './support.mjs';import {summary} from './statistics.mjs';
const [output,source,revision]=process.argv.slice(2);assert.ok(output && source && revision,'Use OUTPUT_DIRECTORY PINNED_SOURCE_DIRECTORY REVISION');await mkdir(output);
const files=Object.fromEntries(Array.from({length:2000},(_,i)=>[`dir${String(i).padStart(4,'0')}/file.rs`,`pub fn example_${i}() {}\n`]));
const definitions=[{name:'2000-directories',files},{name:'lpc-rs',source:resolve(source),revision}];
const sha=bytes=>createHash('sha256').update(bytes).digest('hex');const report={schema:1,hardware:{cpu:cpus()[0].model,logicalCpus:cpus().length,totalMemory:totalmem(),platform:platform(),initialLoad:loadavg()},binarySha256:sha(await readFile('target/release/vizzi')),cases:[],limitations:['One parser worker; optimized native host. Normal watcher/reconciliation remains active.','rAF measures scheduling, not physical presentation. Small cohorts do not qualify tails.','Native RSS excludes browser and Git children; no 16-GB machine qualification.','No agent tests, mutations or other benchmarks overlap these observations; external host activity is uncontrolled.']};
report.sourceSha256=Object.fromEntries(await Promise.all(['map-scene.js','directory-controls.js','messages.js','appearance.js','app.js','theme.css','app.css'].map(async name=>['crates/vizzi/web/'+name,sha(await readFile('crates/vizzi/web/'+name))])));
const chromium=await browser({desktopBus:false});
try{for(const definition of definitions){const input=await workspace({files:definition.files,source:definition.source});let host,session;try{
 host=await startHost(input,1);session=await openWorkspace(chromium,host);const {page}=session;await page.locator('#toggle-repository').click();await paint(page);const snapshot=await page.locator('#snapshot').textContent();
 await page.evaluate(()=>{window.probe={frames:[],tasks:[],last:null,active:true};const tick=t=>{if(!probe.active)return;if(probe.last!==null)probe.frames.push(t-probe.last);probe.last=t;probe.raf=requestAnimationFrame(tick);};probe.raf=requestAnimationFrame(tick);if(PerformanceObserver.supportedEntryTypes.includes('longtask')){probe.observer=new PerformanceObserver(list=>probe.tasks.push(...list.getEntries().map(e=>e.duration)));probe.observer.observe({type:'longtask'});}window.vizziMetrics.drawCpuMs.length=0;});
 const bounds=await page.locator('#map').boundingBox();await page.mouse.move(bounds.x+3,bounds.y+3);await page.mouse.down();for(let i=0;i<90;i++)await page.mouse.move(bounds.x+3+(i%30)*3,bounds.y+3+Math.floor(i/30)*10);await page.mouse.up();await paint(page);
 const pan=await page.evaluate(()=>{probe.active=false;cancelAnimationFrame(probe.raf);probe.tasks.push(...(probe.observer?.takeRecords() ?? []).map(e=>e.duration));probe.observer?.disconnect();return {frames:probe.frames,tasks:probe.tasks,cpu:vizziMetrics.drawCpuMs,drawn:vizziMetrics.lastFrame.visibleFiles};});
 const folder=page.locator('#repository-tree [aria-expanded]').first();await folder.waitFor();
 const latencies=[];for(const action of ['expand','collapse','focus','root','dark','light']){
  const start=performance.now();
  if(action==='expand'){await folder.click();await page.locator('#repository-tree [aria-level="2"]').first().waitFor();}
  if(action==='collapse')await folder.click();
  if(action==='focus')await folder.press('Shift+Enter');
  if(action==='root')await page.getByRole('button',{name:'Repository root',exact:true}).click();
  if(action==='dark' || action==='light')await setTheme(page,action);
  await paint(page);latencies.push({action,ms:performance.now()-start});
 }
 assert.equal(await page.locator('#snapshot').textContent(),snapshot);assert.deepEqual(session.errors,[]);
 const dom=await page.evaluate(()=>({directoryRows:document.querySelectorAll('[role="treeitem"]').length,sourceRows:document.querySelectorAll('.code-line').length,declarations:document.querySelectorAll('#outline button[data-declaration]').length,sceneFiles:vizziMetrics.scene.files.length,groups:vizziMetrics.scene.groups.length,hidden:vizziMetrics.scene.hiddenFiles}));assert.ok(dom.directoryRows<=64 && dom.sourceRows<=96 && dom.declarations<=200 && dom.sceneFiles<=2000 && dom.groups<=4001);
 const memory=await readFile(`/proc/${host.pid}/status`,'utf8');const result={name:definition.name,revision:definition.revision ?? 'generated-2000-directories',frames:summary(pan.frames),drawCpu:summary(pan.cpu),longTasks:pan.tasks,drawnFiles:pan.drawn,latencies,dom,nativeRssBytes:Number(memory.match(/VmRSS:\s+(\d+)/)[1])*1024,nativePeakBytes:Number(memory.match(/VmHWM:\s+(\d+)/)[1])*1024,sourceSnapshotUnchanged:true};report.cases.push(result);await setTheme(page,'dark');await page.screenshot({path:join(output,definition.name+'-dark.png')});console.log(JSON.stringify(result));
 }finally{await session?.close();await host?.close();await input.close();}}
 report.completed=true;
}finally{await chromium.close();await writeFile(join(output,'measurements.json'),JSON.stringify(report,null,2)+'\n');}

async function setTheme(page,value){const select=page.getByLabel('Theme',{exact:true});if(!await select.isVisible())await page.locator('#workspace-settings > summary').click();await select.selectOption(value);await page.keyboard.press('Escape');}
