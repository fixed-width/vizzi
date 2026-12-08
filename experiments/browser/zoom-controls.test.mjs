import assert from 'node:assert/strict';
import {test} from 'node:test';
import {buildHost,browser,startHost,workspace,paint} from './support.mjs';

if(!process.argv.includes('--no-build'))buildHost();
const input=await workspace({files:{
 'main.rs':'fn rust_entry() { helper(); }\n',
 'alpha.rs':'fn helper() {}\n',
 'beta.rs':'fn helper() {}\n',
 'reader.py':'def python_entry():\n    return 1\n',
}});
let host,chrome;
try {
 host=await startHost(input,1);
 chrome=await browser({desktopBus:false});
 const page=await chrome.newPage({viewport:{width:1440,height:1000}}),errors=[];
 page.on('pageerror',error=>errors.push(error.message));
 const fit=page.getByRole('button',{name:'Zoom to fit',exact:true});
 const zoomOut=page.getByRole('button',{name:'Zoom out',exact:true});
 const zoomIn=page.getByRole('button',{name:'Zoom in',exact:true});
 const readout=page.locator('.map-zoom-level');
 async function checkWidget(map,minimap) {
  const nav=page.getByRole('group',{name:'Map zoom',exact:true});
  assert.equal(await nav.getByRole('button').count(),3);
  assert.equal(await fit.textContent(),'');
  assert.equal(await fit.getAttribute('title'),'Zoom to fit');
  assert.equal(await fit.locator('svg[aria-hidden=true]').count(),1);
  const [canvas,widget,overview]=await Promise.all([map.boundingBox(),nav.boundingBox(),minimap.boundingBox()]);
  assert.ok(widget.x>=canvas.x && widget.y>=canvas.y);
  assert.ok(widget.y+widget.height<overview.y);
  assert.ok(Math.abs(widget.x+widget.width-overview.x-overview.width)<1);
 }
 async function checkZoom(map,camera) {
  await fit.click();
  await paint(page);
  const fitted=await camera();
  await zoomOut.click();
  await paint(page);
  const zoomed=await camera();
  const {width,height}=await map.evaluate(element=>({width:element.clientWidth,height:element.clientHeight}));
  assert.ok(Math.abs(fitted.scale/1.2-zoomed.scale)<.00001);
  for(const [axis,center] of [['x',width/2],['y',height/2]]){
   assert.ok(Math.abs((center-fitted[axis])/fitted.scale-(center-zoomed[axis])/zoomed.scale)<.01);
  }
  await map.press('Home');
  await paint(page);
  assert.deepEqual(await camera(),fitted);
  await zoomOut.evaluate(button=>{for(let i=0;i<50;i++)button.click();});
  await paint(page);
  assert.equal(await readout.textContent(),'0.1%');
  await zoomIn.click();
  await paint(page);
  assert.equal(await readout.textContent(),'0.12%');
  await zoomIn.evaluate(button=>{for(let i=0;i<50;i++)button.click();});
  await paint(page);
  assert.equal(await readout.textContent(),'400%');
 }

 await page.goto(host.url+'/browse');
 const map=page.locator('#map');
 const browseCamera=()=>page.evaluate(()=>vizziMetrics.lastFrame.camera);
 await fit.waitFor();
 await page.waitForFunction(()=>vizziMetrics.lastFrame?.visibleFiles===4);
 await checkWidget(map,page.locator('#map-overview'));
 await checkZoom(map,browseCamera);
 await page.getByRole('searchbox',{name:'Search',exact:true}).fill('no_such_source');
 await page.waitForFunction(()=>document.querySelector('.map-zoom-fit').disabled);
 assert.equal(await page.locator('#map-overview').isVisible(),false);

 await page.goto(host.url+'/explore');
 const canvas=page.locator('#workspace-canvas');
 const taskCamera=()=>page.locator('#workspace-world').evaluate(world=>{
  const transform=new DOMMatrixReadOnly(getComputedStyle(world).transform);
  return {x:transform.e,y:transform.f,scale:transform.a};
 });
 await page.getByText('Keep the caller in view.').waitFor();
 assert.equal(await fit.isDisabled(),true);
 async function addBubble(name,target=page) {
  await target.locator('#visual-source-status').getByText('Ready',{exact:true}).waitFor();
  await target.getByRole('button',{name:'Add bubble',exact:true}).click();
  await target.getByLabel('Find a function',{exact:true}).fill(name);
  await target.getByRole('button',{name:'Find functions',exact:true}).click();
  await target.locator(`[data-add-symbol][data-name="${name}"]`).click();
  const bubble=target.locator(`[data-view][data-name="${name}"]`);
  await bubble.locator('.code-line').first().waitFor();
  return bubble;
 }
 await addBubble('rust_entry');
 await checkWidget(canvas,page.locator('#workspace-overview'));
 await checkZoom(canvas,taskCamera);
 await canvas.press('Home');
 assert.ok((await taskCamera()).scale>1);
 await addBubble('python_entry');
 await fit.click();
 const fitted=await taskCamera();
 await page.reload();
 await page.locator('[data-view] .code-line').first().waitFor();
 assert.deepEqual(await taskCamera(),fitted);
 await page.goto(host.url+'/browse');
 await page.setViewportSize({width:750,height:650});
 await page.goto(host.url+'/explore');
 await page.locator('[data-view] .code-line').first().waitFor();
 await paint(page);
 const resized=await taskCamera();
 assert.ok(resized.scale<fitted.scale);
 await fit.click();
 assert.deepEqual(await taskCamera(),resized);
 const placement=await page.locator('.map-navigation').boundingBox();
 for(const bubble of await page.locator('.fragment').all()){
  const bounds=await bubble.boundingBox();
  assert.ok(bounds.x+bounds.width<placement.x||bounds.y+bounds.height<placement.y);
 }
 await canvas.press('ArrowLeft');
 assert.notDeepEqual(await taskCamera(),resized);
 const manual=await taskCamera();
 await page.setViewportSize({width:800,height:690});
 await paint(page);
 assert.deepEqual(await taskCamera(),manual);
 assert.deepEqual(errors,[]);
 console.log('shared map zoom: both canvases, mixed-language content, layout, limits, keyboard and fitted restoration');

 await test('Browse tiles are selectable during initial framing in a compact pane',async()=>{
  const browse=await chrome.newPage({viewport:{width:600,height:980}});
  try {
   await browse.goto(host.url+'/browse');
   await browse.addStyleTag({content:'.map-surface{flex:none;width:240px;height:222px}'});
   await browse.waitForFunction(()=>vizziMetrics.lastFrame?.visibleFiles===4);
   const map=browse.locator('#map');
   await map.scrollIntoViewIfNeeded();
   await paint(browse);
   const tiles=await map.evaluate(element=>{
    const {camera}=vizziMetrics.lastFrame, surface=element.getBoundingClientRect();
    return vizziMetrics.scene.files.map(({path,rect})=>{
     const x=camera.x+(rect.x+rect.width/2)*camera.scale;
     const y=camera.y+(rect.y+rect.height/2)*camera.scale;
     return {path,x,y,hit:document.elementFromPoint(surface.left+x,surface.top+y)===element};
    });
   });
   assert.equal(tiles.length,4);
   assert.deepEqual(tiles.filter(tile=>!tile.hit),[]);
   const tile=tiles.find(tile=>tile.path==='reader.py');
   await map.click({position:{x:tile.x,y:tile.y}});
   await browse.locator('#file-title').getByText(tile.path,{exact:true}).waitFor();
  } finally {await browse.close();}
 });

 await test('Explore displays ambiguous call choices within a fitted canvas',async()=>{
  const explore=await chrome.newPage({viewport:{width:900,height:1150}});
  try {
   await explore.goto(host.url+'/explore');
   const root=await addBubble('rust_entry',explore);
   await explore.getByRole('button',{name:'Zoom to fit',exact:true}).click();
   const level=explore.locator('.map-zoom-level'),scale=await level.textContent();
   await root.getByRole('button',{name:'Actions for helper',exact:true}).click({modifiers:['Control']});
   const picker=explore.locator('#destination-stack');
   await picker.locator('[data-candidate]').first().waitFor();
   const bounds=await picker.boundingBox(),canvas=await explore.locator('#workspace-canvas').boundingBox();
   assert.ok(bounds.x>=canvas.x && bounds.x+bounds.width<=canvas.x+canvas.width);
   assert.ok(bounds.y>=canvas.y && bounds.y+bounds.height<=canvas.y+canvas.height);
   await picker.locator('[data-path="beta.rs"]').click();
   await explore.locator('[data-view][data-name="helper"] .code-line').first().waitFor();
   assert.equal(await level.textContent(),scale);
  } finally {await explore.close();}
 });

 await test('Explore keeps its zoom controls anchored when Tab focuses an offscreen bubble',async()=>{
  const explore=await chrome.newPage({viewport:{width:800,height:650}});
  try {
   await explore.goto(host.url+'/explore');
   const bubble=await addBubble('rust_entry',explore);
   const canvas=explore.locator('#workspace-canvas'),widget=explore.getByRole('group',{name:'Map zoom',exact:true});
   for(let i=0;i<15;i++)await canvas.press('ArrowLeft');
   assert.ok((await bubble.boundingBox()).x>(await canvas.boundingBox()).width);
   const position=await widget.boundingBox();
   await canvas.press('Tab');
   assert.equal(await bubble.evaluate(element=>element.contains(document.activeElement)),true);
   assert.deepEqual(await widget.boundingBox(),position);
   await widget.getByRole('button',{name:'Zoom to fit',exact:true}).click();
   assert.ok((await bubble.boundingBox()).x<(await canvas.boundingBox()).width);
  } finally {await explore.close();}
 });
}finally{await chrome?.close();await host?.close();await input.close();}
