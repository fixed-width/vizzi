import assert from 'node:assert/strict';
import {writeFile} from 'node:fs/promises';
import {join} from 'node:path';
import {buildHost,browser,startHost,workspace,paint,repositoryFile} from './support.mjs';
if(!process.argv.includes('--no-build'))buildHost();
const source='pub fn start() {\r\n    let value = processor.run(first_argument, second_argument, third_argument, fourth_argument);\r\n}\r\npub fn run() {}\r\n';
const prose='Several words with spaces and a 🙂 marker show how a narrow pane wraps a long line.';
const documents={
 'README': `${prose}\r\nSecond line`,
 'guide.md': `# ${prose} With \`inline code\` intact.\r\n\r\n> \`\`\`text\r\n> ${prose}\r\n> \`\`\``,
 'example.json': '{"items":["first item","second item","third item","fourth item","fifth item"]}\r\n',
 'Example.java': 'class Example { void run() { combine(first_argument, second_argument, third_argument, fourth_argument); } }\r\n',
};
const brokenJson=`{\r\n  "earlier": true,\r\n  "editing": broken,\r\n  "later": "${prose}"\r\n}\r\n`;
const input=await workspace({files:{'lib.rs':source,'draw.py':'def draw():\n    return combine("literal, [ stays ]", first_argument, second_argument, third_argument) and ready\n\ndef combine(*args):\n    return args\n','setup.cpp':'void setup() {\n    transform(first_argument, second_argument, third_argument, fourth_argument);\n}\n','broken.json':brokenJson,...documents},sourceArguments:['--c-family-root','.']});let host,chromium;
try {
 host=await startHost(input,1);chromium=await browser({desktopBus:false});const page=await chromium.newPage({viewport:{width:1600,height:1100}}),errors=[],requests=[];page.on('pageerror',e=>errors.push(e.message));page.on('request',r=>{if(new URL(r.url()).pathname==='/api/window')requests.push(r.url());});
 await page.goto(host.url+'/explore');await page.waitForFunction(()=>document.querySelector('#visual-source-status').textContent === 'Ready');
 for(const name of ['start','draw','setup']){await page.getByRole('banner').getByRole('button',{name:'Add function',exact:true}).click();await page.getByLabel('Find a function',{exact:true}).fill(name);await page.getByRole('button',{name:'Find functions',exact:true}).click();await page.locator(`[data-add-symbol][data-name="${name}"]`).click();await page.locator(`[data-view][data-name="${name}"] .code-line`).first().waitFor();}
 const root=page.locator('[data-view][data-name="start"]');
 for(const name of ['start','draw','setup']){const view=page.locator(`[data-view][data-name="${name}"]`);assert.ok(await view.locator('.reflow-segment').count()>await view.locator('.code-line').count(),name+' reflows');}
 assert.ok(requests.every(url=>new URL(url).searchParams.get('reflow')==='true'));
 await page.getByRole('button',{name:'Zoom to fit',exact:true}).click();await paint(page);const count=requests.length,before=await root.evaluate(n=>({left:n.style.left,top:n.style.top}));const grip=root.getByRole('button',{name:'Resize bubble',exact:true});await grip.focus();for(let i=0;i<6;i++)await grip.press('ArrowLeft');await paint(page);assert.equal(requests.length,count,'resize stays local');assert.deepEqual(await root.evaluate(n=>({left:n.style.left,top:n.style.top})),before);
 await root.getByRole('button',{name:'Actions for run',exact:true}).click({modifiers:['Control']});await page.locator('[data-view][data-name="run"] .code-line').first().waitFor();assert.equal(await page.locator('#destination-stack').isVisible(),false);
 await page.locator('#workspace-settings > summary').click();await page.getByLabel('Code layout',{exact:true}).selectOption('original');assert.equal(await root.locator('.reflow-segment').count(),await root.locator('.code-line').count());await page.locator('#workspace-settings > summary').click();await page.waitForFunction(()=>Object.keys(localStorage).filter(k=>k.startsWith('vizzi.visual.tasks.v1.')).some(k=>(s=>JSON.parse(s.tasks.find(t=>t.id===s.active).layout))(JSON.parse(localStorage[k])).views.length===4&&(s=>JSON.parse(s.tasks.find(t=>t.id===s.active).layout))(JSON.parse(localStorage[k])).views.some(v=>v.symbol.name==='start'&&v.w===344&&v.reading.anchor)));
 await page.reload();await page.locator('[data-view][data-name="start"] .code-line').first().waitFor();assert.equal(await page.locator('[data-view]').count(),4);assert.equal(await page.getByLabel('Code layout',{exact:true}).inputValue(),'original');await page.locator('#workspace-settings > summary').click();await page.getByLabel('Code layout',{exact:true}).selectOption('smart');await page.locator('#workspace-settings > summary').click();assert.ok(await root.locator('.reflow-segment').count()>await root.locator('.code-line').count());
 await page.getByRole('button',{name:'Zoom to fit',exact:true}).click();await paint(page);await page.screenshot({path:'/tmp/vizzi-reflow-languages-light.png'});await page.emulateMedia({colorScheme:'dark'});await page.screenshot({path:'/tmp/vizzi-reflow-languages-dark.png'});
 await writeFile(join(input.root,'lib.rs'),'pub fn changed() {}\n');await page.locator('#visual-stale').waitFor({state:'visible'});await root.getByRole('button',{name:'Resize bubble',exact:true}).press('ArrowRight');await paint(page);assert.equal(await root.locator('.code-call:not([aria-disabled="true"])').count(),0);assert.deepEqual(errors,[]);
 await page.getByRole('navigation',{name:'View modes'}).getByRole('link',{name:'Browse',exact:true}).click();
 const pane=page.locator('#source');
 await pane.evaluate(node=>node.style.width='320px');
 for(const [file,text] of Object.entries(documents)){
  await (await repositoryFile(page,file)).click();
  await page.waitForFunction(file=>document.querySelector('#file-title').textContent===file,file);
  const line=pane.locator('[data-line="1"]');
  await line.locator('.reflow-segment').nth(1).waitFor();
  assert.equal(await line.locator('.source-text').textContent(),text.split('\r\n')[0]);
  if(file==='guide.md'){
   const fenced=pane.locator('[data-line="4"]');
   assert.equal(await fenced.locator('.source-text').textContent(),`> ${prose}`);
   assert.equal(await fenced.locator('.reflow-segment').count(),1);
  }
 }
 await (await repositoryFile(page,'broken.json')).click();
 await page.waitForFunction(()=>document.querySelector('#file-title').textContent==='broken.json');
 await pane.locator('[data-line="2"] .syntax-constant').getByText('true',{exact:true}).waitFor();
 await paint(page);
 assert.equal(await pane.locator('[data-line="4"] .source-text').textContent(),`  "later": "${prose}"`);
 assert.equal(await pane.locator('[data-line="4"] .reflow-segment').count(),1);
 await (await repositoryFile(page,'README')).click();
 await page.waitForFunction(()=>document.querySelector('#file-title').textContent==='README');
 await pane.locator('[data-line="1"] .reflow-segment').nth(1).waitFor();
 const copied=await pane.evaluate(node=>{
  const range=document.createRange(),selection=getSelection();
  range.setStart(node.querySelector('[data-line="1"] .source-text'),0);
  const end=node.querySelector('[data-line="2"] .source-text');
  range.setEnd(end,end.childNodes.length);
  selection.removeAllRanges();
  selection.addRange(range);
  const clipboardData=new DataTransfer();
  document.dispatchEvent(new ClipboardEvent('copy',{bubbles:true,cancelable:true,clipboardData}));
  selection.removeAllRanges();
  return clipboardData.getData('text/plain');
 });
 assert.equal(copied,documents.README);
 assert.deepEqual(errors,[]);
 console.log('reflow workspace: mixed Rust/Python/C++, local resize, call actions, settings and source anchors, plus Java, JSON, Markdown and plain text in Browse');
} finally {await chromium?.close();await host?.close();await input.close();}
