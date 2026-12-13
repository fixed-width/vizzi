// Run against a release build. Input is an unpacked OpenTelemetry demo archive.
// Use a new host and cache for each navigation, including synthetic fixtures.
import {readFile} from 'node:fs/promises';
import {browser,paint,startHost,workspace} from '../browser/support.mjs';

const [source,runs='5']=process.argv.slice(2);
if(!source)throw new Error('Provide an unpacked OpenTelemetry demo source directory');
const chrome=await browser({desktopBus:false});
const workers=n=>['services:','  collector: {}','  detached: {}',
  ...Array.from({length:n},(_,i)=>'  worker-'+i+': {environment: {URL: "http://collector:9000"}}')].join('\n');
const refs=n=>['services:','  collector: {}','  sender:','    environment:',
  ...Array.from({length:n},(_,i)=>'      DEST'+i+': http://collector')].join('\n');
const cases=[
  ['otel',{source},'otel-collector',20],
  ...[102,512,513].map(n=>['nodes-'+n,{files:{'compose.yaml':workers(n-2)}},'collector',n]),
  ...[4096,4097].map(n=>['references-'+n,{files:{'compose.yaml':refs(n)}},'collector',2]),
];
async function sample([name,fixture,participant,expected],projection) {
  const input=await workspace(fixture);
  const host=await startHost(input,2);
  const page=await chrome.newPage({viewport:{width:1440,height:900}});
  page.setDefaultTimeout(15000);
  try {
    await page.route('**/api/service-map?*',route=>{
      const url=new URL(route.request().url());
      if(projection==='full')url.searchParams.delete('projection');
      else url.searchParams.set('projection',projection);
      return route.continue({url:url.href});
    });
    const timing={name,projection};
    async function time(key,action){
      const start=performance.now();
      await action();
      await paint(page);
      timing[key]=Math.round((performance.now()-start)*10)/10;
    }
    const response=page.waitForResponse(r=>r.url().includes('/api/service-map?'));
    await time('overview',async()=>{
      await page.goto(host.url+'/architecture');
      await page.locator('#provider:enabled').waitFor();
    });
    const body=await (await response).body();
    timing.bytes=body.length;
    const data=JSON.parse(body);
    if(data.error)return {...timing,error:data.error};
    const graph=data.index??data.map;
    if(Object.keys(graph.nodes).length!==expected)throw new Error('Participant count differs');
    timing.references=graph.references??graph.links.length;
    const click=id=>page.locator('#'+id).evaluate(b=>b.click());
    await time('inventory',async()=>{
      await click('systems');
      await page.locator('.system-row').first().waitFor();
    });
    await page.locator('#systems-dialog').evaluate(d=>d.close());
    await time('expand',async()=>{
      await page.getByRole('button',{name:'Focus '+participant,exact:true}).evaluate(b=>b.click());
      await page.locator('#declaration a').waitFor();
    });
    await time('refresh',async()=>{
      await click('refresh');
      await page.locator('#refresh:enabled').waitFor();
    });
    if(process.platform==='linux'){
      const status=await readFile('/proc/'+host.pid+'/status','utf8');
      timing.peakMiB=Math.round(Number(status.match(/VmHWM:\s*(\d+)/)[1])/102.4)/10;
    }
    return timing;
  } finally {
    await page.close();
    await host.close();
    await input.close();
  }
}
try{
  for(let i=0;i<Number(runs);i++)for(const fixture of cases)for(const mode of ['full','compact']) {
    console.log(JSON.stringify(await sample(fixture,mode)));
  }
}finally{await chrome.close();}
