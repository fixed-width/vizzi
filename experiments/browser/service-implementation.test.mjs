import { connectionType, mapTool, reasons, switchMap } from './architecture-controls.mjs';
import { after, before, test } from 'node:test';
import assert from 'node:assert/strict';
import { writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, startHost, workspace } from './support.mjs';

let chrome;
before(async () => {
  if (!process.argv.includes('--no-build')) buildHost();
  chrome = await browser({desktopBus:false});
});
after(async () => chrome?.close());

async function fixture(t, files, width = 1280) {
  const input = await workspace({files});
  const host = await startHost(input, 1);
  const page = await chrome.newPage({viewport:{width, height:820}});
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.setDefaultTimeout(5000);
  t.after(async () => {
    await page.close();
    await host.close();
    await input.close();
    assert.deepEqual(errors, []);
  });
  const click = name => page.getByRole('button', {name,exact:true}).click();
  const dialog = page.getByRole('dialog');
  const results = dialog.getByRole('region', {name:'Source results'});
  const preview = dialog.getByRole('region', {name:'Source preview'});
  const roots = dialog.getByRole('region', {name:'Selected source'});
  const choose = async name => {
    await click('Focus ' + name);
    await click('Manage source');
    await page.getByRole('button',{name:/^(Choose source|View code)$/}).click();
  };
  await page.goto(host.url + '/architecture');
  await page.locator('#systems:enabled').waitFor();
  assert.equal(await page.getByRole('button', {name:'Open application'}).count(), 0);
  return {page, click, dialog, results, preview, roots, choose, root:input.root};
}

function roleFixture(t,files,width) {
  return fixture(t,{'compose.yaml':'services: {app: {depends_on: [store]}, store: {}}',...files},width);
}

const workerFiles = {
  'compose.yaml':'services: {worker: {build: ./worker, depends_on: [db]}, db: {}}',
  'worker/main.go':'package main\nfunc main(){ println("private body") }',
  'worker/utils.py':'def helper(): pass',
};

test('closing an edited source choice offers to save it and marks the service across reloads',async t=>{
  const {page,click,choose,results,roots}=await fixture(t,workerFiles);
  await choose('worker');
  await click('Browse worker');
  await click('Use only worker/main.go');
  await click('Close implementation');
  const prompt=page.getByRole('dialog',{name:'Save source for worker?'});
  assert.ok(await prompt.isVisible());
  await click('Keep editing');
  assert.match(await roots.innerText(),/worker\/main.go/);
  await page.keyboard.press('Escape');
  await prompt.getByRole('button',{name:'Save source'}).click();
  const saved=page.getByText('Saved source · worker/main.go',{exact:true});
  await saved.waitFor();
  for(const action of ['Focus worker','Explore worker']){
    assert.match(await page.getByRole('button',{name:action,exact:true}).getAttribute('aria-description'),/worker\/main.go/);
  }
  await page.reload();
  await click('Focus worker');
  await saved.waitFor();
  await click('Manage source');
  await click('View code');
  await results.getByText('worker/main.go',{exact:true}).waitFor();
  assert.doesNotMatch(await results.innerText(),/utils.py/);
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify(sessionStorage)),/private body/);
  await click('Edit selection');
  await click('Use only worker');
  await click('Close implementation');
  await click('Discard changes');
  await saved.waitFor();
  await click('Manage source');
  await click('View code');
  await click('Edit selection');
  await click('Remove worker/main.go');
  await click('Clear saved source');
  await click('Manage source');
  await page.getByRole('button',{name:'Preview worker/'}).waitFor();
  assert.equal(await saved.count(),0);
  await page.reload();
  await click('Focus worker');
  await click('Manage source');
  await page.getByRole('button',{name:'Choose source'}).waitFor();
});

test('previewing code stays temporary until explicitly saved, including at phone width',async t=>{
  const {page,click,dialog}=await fixture(t,workerFiles,390);
  const symbol=()=>page.locator('#inventory [data-service=worker] svg').evaluate(svg=>svg.innerHTML);
  const suggested=await symbol();
  await click('Focus worker');
  await click('Manage source');
  await click('Preview worker/');
  await click('Close implementation');
  await click('Manage source');
  await click('Choose source');
  await click('Browse worker');
  await click('Preview worker/utils.py');
  await click('Close implementation');
  await click('Manage source');
  await click('Preview worker/');
  assert.ok(await dialog.getByRole('button',{name:'Save source'}).isVisible());
  // The dialog recentres as the preview loads. Compare both in one frame.
  const row=dialog.getByRole('group',{name:'Source actions'});
  const centres=await row.getByRole('button',{name:/^(Follow calls|Code structure)$/}).evaluateAll(buttons=>
    buttons.map(button=>{
      const {y,height}=button.getBoundingClientRect();
      return y+height/2;
    }));
  assert.equal(centres.length,2);
  assert.ok(Math.abs(centres[0]-centres[1])<2);
  assert.equal(await symbol(),suggested);
  await click('Save source');
  await dialog.getByText('Saved in this browser',{exact:true}).waitFor();
  assert.notEqual(await symbol(),suggested);
  assert.equal(await dialog.evaluate(d=>d.scrollWidth<=d.clientWidth),true);
  await page.keyboard.press('Escape');
  await page.getByText('Saved source · worker/',{exact:true}).waitFor();
  const view=page.getByRole('button',{name:'Manage source'});
  await view.and(page.locator(':focus')).waitFor();
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true);
  await view.click();
  await click('Unlink source');
  assert.equal(await symbol(),suggested);
});

test('unsaved source changes survive Escape in the prompt and denied storage stays explicit',async t=>{
  const {page,click,choose,dialog,roots}=await fixture(t,workerFiles);
  await page.evaluate(()=>{Storage.prototype.setItem=()=>{throw new Error('Storage unavailable');};});
  await choose('worker');
  await click('Browse worker');
  await click('Use only worker/main.go');
  await page.keyboard.press('Escape');
  await page.getByRole('dialog',{name:'Save source for worker?'}).waitFor();
  await page.keyboard.press('Escape');
  await roots.getByText('worker/main.go',{exact:true}).waitFor();
  await click('Save & view code');
  await dialog.getByText('Saved until reload').waitFor();
  await click('Close implementation');
  await click('Manage source');
  await click('View code');
  await roots.getByText('worker/main.go',{exact:true}).waitFor();
});

test('saving replacement code shows the selected file on the map and keeps suggestions separate',async t=>{
  const {page,click,choose,dialog,results}=await fixture(t,workerFiles);
  await choose('worker');
  await click('Browse worker');
  await click('Use only worker/utils.py');
  assert.match(await dialog.innerText(),/Unsaved changes/);
  await click('Save & view code');
  await results.getByText('worker/utils.py',{exact:true}).waitFor();
  await click('Close implementation');
  await page.getByText('Saved source · worker/utils.py',{exact:true}).waitFor();
  await click('Focus db');
  assert.equal(await page.getByText('Saved source · worker/utils.py',{exact:true}).count(),0);
  await click('Focus worker');
  await click('Manage source');
  await click('View code');
  await results.getByText('worker/utils.py',{exact:true}).waitFor();
});

test('workload switch offers to save the selection for just that workload',async t=>{
  const pod=name=>'apiVersion: v1\nkind: Pod\nmetadata: {name: '+name+', labels: {app: worker}}';
  const {page,click,dialog,roots}=await fixture(t,{
    'k8s/app.yaml':['apiVersion: v1\nkind: Service\nmetadata: {name: public}\nspec: {selector: {app: worker}}',
      pod('blue'),pod('green')].join('\n---\n'),
    'blue/start.rb':'def run; end',
  });
  await page.getByRole('button',{name:/^Focus public/}).click();
  await click('Manage source');
  await click('Choose source');
  await dialog.getByRole('button',{name:/^Inspect blue/}).click();
  await click('Add blue');
  await click('Change workload');
  const prompt=page.getByRole('dialog',{name:/^Save source for blue/});
  await prompt.getByRole('button',{name:'Save source'}).click();
  await dialog.getByRole('button',{name:/^Inspect blue/}).getByText('Saved source · blue/').waitFor();
  await dialog.getByRole('button',{name:/^Inspect green/}).click();
  assert.doesNotMatch(await roots.innerText(),/blue/);
  await click('Close implementation');
  await page.reload();
  await page.getByRole('button',{name:/^Focus blue/}).click();
  await click('Manage source');
  await click('View code');
  await dialog.getByRole('button',{name:'Preview blue/start.rb'}).waitFor();
});

test('reload keeps saved sources separate from temporary variables and other overlay choices',async t=>{
  const {page,click,choose,dialog,roots}=await fixture(t,{
    ...workerFiles,'compose.test.yml':'services: {worker: {depends_on: [db]}}',
  });
  await choose('worker');
  await click('Save & view code');
  await click('Close implementation');
  const configure=async temporary=>{
    await mapTool(page,'Configuration');
    await dialog.getByLabel('Overlay').selectOption({label:'compose.test.yml'});
    if (temporary) await dialog.getByLabel('Variables file').setInputFiles({
      name:'private.env',mimeType:'text/plain',buffer:Buffer.from('VALUE=private-value')});
    await click('Apply configuration');
    await page.getByText(temporary?/Variables · private.env/:/^Overlay · compose.test.yml$/).waitFor();
  };
  await configure(false);
  await choose('worker');
  await click('Browse worker');
  await click('Use only worker/utils.py');
  await click('Save & view code');
  await click('Close implementation');
  await configure(true);
  await choose('worker');
  await click('Browse worker');
  await click('Use only worker/main.go');
  await click('Save & view code');
  await dialog.getByText('Saved until reload').waitFor();
  await page.reload();
  await choose('worker');
  await dialog.getByText('Saved in this browser').waitFor();
  assert.equal(await roots.getByText('worker/',{exact:true}).count(),1);
  await click('Close implementation');
  await configure(false);
  await choose('worker');
  await roots.getByText('worker/utils.py').waitFor();
  assert.doesNotMatch(await page.evaluate(()=>JSON.stringify(sessionStorage)),/private.env|private-value|worker\/main.go/);
});

test('a service can select targets and exact declarations without a build', async t => {
  const {page,click,dialog,results,preview,roots,choose} = await roleFixture(t, {
    'commands/server.go':'package main\nfunc main() {}\nfunc serve() {}',
    'commands/task.rs':'fn main() {}\nfn retry() {}',
    'other.py':'def clear(): pass',
  },390);
  await choose('app');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('targets');
  await results.getByText('commands/server.go',{exact:true}).waitFor();
  await results.getByText('commands/task.rs',{exact:true}).waitFor();
  assert.doesNotMatch(await results.innerText(), /other.py/);
  await click('Add commands/task.rs');
  await click('Save & view code');
  await preview.getByText(/retry/).first().waitFor();
  assert.match(await roots.innerText(), /Entry point in captured syntax/);
  assert.equal(await dialog.evaluate(d => d.scrollWidth <= d.clientWidth), true);
  await click('Edit selection');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  await dialog.getByRole('searchbox',{name:'Filter source'}).fill('serve');
  await click('Use only serve · commands/server.go · line 3 · byte 6');
  await click('Save & view code');
  await preview.locator('.reference-line').waitFor();
  assert.match(await preview.locator('.reference-line').innerText(), /func serve/);
  const url = new URL(await preview.getByRole('link', {name:'Open in Browse'}).getAttribute('href'),page.url());
  const params = new URLSearchParams(url.hash.slice(1));
  assert.equal(params.get('line'),'3');
  assert.ok(params.get('snapshot') && params.get('version'));
  assert.doesNotMatch(await results.innerText(), /main ·|retry|task.rs/);
  await page.keyboard.press('Escape');
  await choose('app');
  await preview.getByText(/serve/).first().waitFor();
  assert.doesNotMatch(await roots.innerText(), /task.rs/);
});

test('three roles can share one binary and change their roots independently', async t => {
  const {page,click,dialog,results,roots,choose} = await fixture(t, {
    'compose.yaml': 'services:\n  api: {build: ./app}\n  daily: {build: ./app}\n  watch: {build: {dockerfile: app/Dockerfile}}',
    'app/main.go':'package main\nfunc main() {}',
    'app/extra/other.go':'package extra\nfunc Other() {}',
    'lib/log.py':'def log(): pass',
  });
  for (const role of ['api','daily','watch']) {
    await choose(role);
    await dialog.getByRole('heading',{name:'Choose source for '+role,exact:true}).waitFor();
    assert.match(await roots.innerText(),role === 'watch' ? /Compose Dockerfile directory/ : /Compose build context/);
    await dialog.getByRole('combobox',{name:'Source type'}).selectOption('targets');
    await click('Use only app/main.go');
    if (role === 'api') {
      await dialog.getByRole('combobox',{name:'Source type'}).selectOption('folders');
      await click('Add lib');
    }
    await click('Save & view code');
    await results.getByText('app/main.go',{exact:true}).waitFor();
    assert.equal((await results.innerText()).includes('lib/log.py'), role === 'api');
    assert.doesNotMatch(await results.innerText(),/extra/);
    await click('Close implementation');
  }
  await choose('api');
  await results.getByText('lib/log.py',{exact:true}).waitFor();
  await click('Edit selection');
  await click('Remove lib');
  await click('Cancel changes');
  await results.getByText('lib/log.py',{exact:true}).waitFor();
  await click('Close implementation');
  assert.equal(await page.getByRole('button',{name:/^Focus (api|daily|watch)$/}).count(),3);
  await choose('daily');
  await results.getByText('app/main.go',{exact:true}).waitFor();
  assert.doesNotMatch(await results.innerText(),/log.py|extra/);
});

test('the Service offers every matching workload and remembers choices on the workload', async t => {
  const pod = name => 'apiVersion: v1\nkind: Pod\nmetadata: {name: ' + name + ', labels: {app: store}}';
  const {page,click,dialog,results,roots} = await fixture(t, {
    'k8s/app.yaml': ['apiVersion: v1\nkind: Service\nmetadata: {name: public}\nspec: {selector: {app: store}}',
      pod('green'),pod('blue')].join('\n---\n'),
    'workers/job.rb':'def perform; end',
  });
  await page.getByRole('button',{name:/^Focus public/}).click();
  await click('Manage source');
  await click('Choose source');
  await dialog.getByRole('button',{name:/^Inspect green/}).waitFor();
  assert.match(await dialog.innerText(), /k8s.*Capture/);
  await dialog.getByRole('button',{name:/^Inspect blue/}).click();
  await click('Add workers');
  await click('Save & view code');
  await results.getByText('workers/job.rb',{exact:true}).waitFor();
  await click('Change workload');
  await dialog.getByRole('button',{name:/^Inspect green/}).click();
  assert.doesNotMatch(await roots.innerText(), /workers/);
  await click('Close implementation');
  await page.getByRole('button',{name:/^Focus blue/}).click();
  await click('Manage source');
  await click('View code');
  await results.getByText('workers/job.rb',{exact:true}).waitFor();
  await click('Close implementation');
  assert.equal(await page.getByRole('button',{name:/^Focus public/}).count(),1);
});

test('capture changes keep old previews separate and clear old choices on refresh', async t => {
  const {page,click,root,preview,roots,choose} = await roleFixture(t,{'a.py':'def start(): pass'});
  await choose('app');
  await page.getByRole('combobox',{name:'Source type'}).selectOption('files');
  await click('Add a.py');
  await click('Save & view code');
  await preview.getByText(/start/).first().waitFor();
  await writeFile(join(root,'a.py'),'def changed(): pass');
  await page.locator('#refresh').getByText('Refresh to latest').waitFor();
  assert.equal(await preview.getByRole('link').count(),0);
  assert.match(await preview.innerText(), /start/);
  await click('Close implementation');
  await click('Refresh to latest');
  await page.locator('#refresh:enabled').waitFor();
  await choose('app');
  assert.doesNotMatch(await roots.innerText(),/a.py/);
  await page.getByRole('combobox',{name:'Source type'}).selectOption('files');
  await click('Preview a.py');
  await preview.getByText(/changed/).first().waitFor();
});

test('browsing a folder narrows a paged picker without selecting unrelated paths', async t => {
  const files = Object.fromEntries(Array.from({length:35}, (_,i) =>
    ['apps/unit/part-' + String(i).padStart(2,'0') + '.py', 'def run' + i + '(): pass']));
  files['backup/apps/unit/old.py'] = 'def unrelated(): pass';
  const {click,dialog,preview,results,roots,choose} = await roleFixture(t, files);
  await choose('app');
  await click('Browse apps/unit');
  await dialog.getByText('1–32 of 35',{exact:true}).waitFor();
  await click('Next');
  await dialog.getByText('33–35 of 35',{exact:true}).waitFor();
  await click('Add apps/unit/part-34.py');
  assert.deepEqual(await dialog.evaluate(d=>d.contains(document.activeElement)), true);
  await click('Previous');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  await dialog.getByRole('searchbox',{name:'Filter source'}).fill('run0');
  await click('Add run0 · apps/unit/part-00.py · line 1 · byte 5');
  assert.doesNotMatch(await results.innerText(), /backup/);
  await click('All folders');
  await click('Add backup');
  await click('Save & view code');
  await results.getByText('backup/apps/unit/old.py',{exact:true}).waitFor();
  assert.match(await roots.innerText(), /run0/);
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  await dialog.getByText('1–3 of 3',{exact:true}).waitFor();
  await click('Preview run34 · apps/unit/part-34.py · line 1 · byte 5');
  await preview.getByText(/run34/).first().waitFor();
});

test('a role in another deployment configuration has its own source choice', async t => {
  const {page,click,choose,results,roots,dialog} = await fixture(t,{
    'compose.yaml':'services: {api: {build: ./a}}',
    'compose.extra.yaml':'services: {api: {build: ./b}}',
    'a/app.rs':'fn first() {}',
    'b/app.rs':'fn second() {}',
  });
  await choose('api');
  await click('Save & view code');
  await results.getByText('a/app.rs',{exact:true}).waitFor();
  await click('Close implementation');
  await mapTool(page,'Configuration');
  await dialog.getByLabel('Overlay').selectOption({label:'compose.extra.yaml'});
  await click('Apply configuration');
  await page.getByText('Overlay · compose.extra.yaml',{exact:true}).waitFor();
  await choose('api');
  assert.match(await dialog.innerText(),/compose.yaml · compose.extra.yaml · Capture/);
  assert.equal(await roots.getByText('b/',{exact:true}).count(),1);
  await click('Save & view code');
  await results.getByText('b/app.rs',{exact:true}).waitFor();
  await click('Close implementation');
  await mapTool(page,'Clear configuration');
  await page.locator('#configuration').getByText(/Overlay/).waitFor({state:'hidden'});
  await choose('api');
  await results.getByText('a/app.rs',{exact:true}).waitFor();
});

test('a rejected scope offers no implementation and a valid role rejects stale evidence', async t => {
  const {page,click,dialog,results,preview,choose} = await roleFixture(t, {
    'compose.bad.yaml':'services: {app: {}, app: {}}',
    'tools/job.py':'def task(): pass',
  });
  await switchMap(page,'Compose file',{label:'compose.bad.yaml'});
  await page.getByRole('alert').getByText(/Duplicate service name/).waitFor();
  assert.equal(await page.getByRole('button',{name:'View code',exact:true}).count(),0);
  await switchMap(page,'Compose file',{label:'compose.yaml'});
  let busy = true;
  await page.route('**/api/architecture/sources', async route => {
    const query = route.request().postDataJSON();
    if (query.kind !== 'declarations') return route.continue();
    if (busy) {
      busy = false;
      return route.fulfill({status:429,body:'Source read capacity is busy'});
    }
    if (query.filter === 'task') {
      const response = await route.fetch();
      return route.fulfill({json:{...await response.json(),snapshot:'stale'}});
    }
    return route.continue();
  });
  await choose('app');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  await click('Preview task · tools/job.py · line 1 · byte 5');
  await preview.getByText(/task/).first().waitFor();
  await dialog.getByRole('searchbox',{name:'Filter source'}).fill('task');
  await dialog.getByText(/Source belongs to another capture/).waitFor();
  assert.equal(await results.getByRole('button').count(),0);
  assert.equal(await preview.getByRole('link').count(),0);
  await dialog.getByRole('searchbox',{name:'Filter source'}).fill('');
  await click('Add task · tools/job.py · line 1 · byte 5');
  await click('Save & view code');
  await preview.getByText(/task/).first().waitFor();
});

test('same-line declarations beyond the first window fragment open at their byte positions', async t => {
  const prefix = '/*' + 'é'.repeat(850) + '*/ function ';
  const first = 'load() { return 123; }';
  const secondPrefix = prefix + first + prefix;
  const text = '// heading\r\n' + secondPrefix + 'load() { return 456; }' + '\n'.repeat(24);
  const {page,click,results,preview,choose} = await roleFixture(t, {'cli.js':text});
  await choose('app');
  await preview.getByRole('article',{name:'Declaration'}).locator('.reference-line').waitFor();
  const fragments = [];
  page.on('request', request => {
    const url = new URL(request.url());
    if (url.pathname === '/api/window') fragments.push(url.searchParams);
  });
  await page.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  const rows = results.getByRole('button',{name:/^Preview load · cli.js/});
  await rows.first().click();
  await preview.locator('.reference-line').waitFor();
  assert.match(await preview.locator('.reference-line').innerText(), /load\(\).*123/);
  await rows.nth(1).click();
  await preview.locator('.reference-line').waitFor();
  assert.match(await preview.locator('.reference-line').innerText(), /load\(\).*456/);
  assert.notEqual(await rows.first().getAttribute('aria-label'),await rows.nth(1).getAttribute('aria-label'));
  assert.deepEqual(fragments.map(p => [p.get('column_line'),Number(p.get('column'))]),
    [['2',Buffer.byteLength(prefix)],['2',Buffer.byteLength(secondPrefix)]]);
});

test('non-UTF-8 entry files remain selectable with an explicit preview explanation', async t => {
  const {page,click,preview,results,choose} = await roleFixture(t, {'bin/__main__.py':Buffer.from([0xff,0xfe,97,0])});
  await choose('app');
  await preview.getByRole('article',{name:'Declaration'}).locator('.reference-line').waitFor();
  const reads = [];
  page.on('request', request => { if (request.url().includes('/api/window?')) reads.push(request.url()); });
  await page.getByRole('combobox',{name:'Source type'}).selectOption('targets');
  await click('Add bin/__main__.py');
  await click('Save & view code');
  await results.getByText('bin/__main__.py',{exact:true}).waitFor();
  await preview.getByText(/not UTF-8/).waitFor();
  assert.match(await preview.innerText(), /preview is unavailable/i);
  assert.equal(await preview.getByRole('link').count(), 0);
  assert.deepEqual(reads, []);
});

test('a truncated name can be found by its suffix and selected without a large label', async t => {
  const name = 'a'.repeat(127) + 'é'.repeat(800) + 'done';
  const {click,dialog,preview,roots,results,choose} = await roleFixture(t, {'lib.py':'def ' + name + '(): pass'});
  await choose('app');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  await dialog.getByRole('searchbox',{name:'Filter source'}).fill('done');
  const add = results.getByRole('button',{name:/^Add /});
  await add.waitFor();
  assert.ok((await add.getAttribute('aria-label')).includes('a'.repeat(127) + '…'));
  assert.doesNotMatch(await results.innerText(),/done/);
  await add.click();
  await click('Save & view code');
  await preview.getByRole('article').waitFor();
  assert.match(await roots.innerText(), /a…/);
  assert.match(await preview.locator('strong').innerText(), /a…$/);
});

test('component map opens a package in place and separates imports from calls', async t => {
  const {page,click,choose,dialog,results} = await fixture(t, {
    'compose.yaml':'services: {app: {build: ./src}}',
    'src/go.mod':'module example.com/sample\n',
    'src/api/app.go':'package api\nimport "example.com/sample/store"\nfunc Run() { store.Write(); store.Write() }',
    'src/store/ports.go':'package store\ntype Writer interface { Write() }\n',
    'src/store/work.go':'package store\nfunc Write() { }',
    'src/idle.h':'int noop();',
  });
  const reads = [];
  page.on('request',r => {if(r.url().endsWith('/api/architecture/components')) reads.push(r.postDataJSON());});
  await choose('app');
  await click('Save & view code');
  await results.getByText('src/api/app.go',{exact:true}).waitFor();
  assert.ok(reads.length>0 && reads.every(r=>r.detail?.kind==='entries'));
  reads.length=0;
  await click('Code structure');
  const diagram = dialog.getByRole('region',{name:'Component diagram'});
  const evidence = dialog.getByRole('region',{name:'Component evidence'});
  const node = diagram.getByRole('button',{name:'Explore example.com/sample/store'});
  await node.waitFor();
  assert.equal(reads.length,1);
  assert.equal(await diagram.locator('.node').count(),3);
  assert.equal(await node.locator('strong').innerText(),'store');
  assert.match(await node.getAttribute('title'),/example\.com\/sample\/store/);
  assert.match(await evidence.innerText(),/Import × 1/);
  assert.match(await evidence.innerText(),/Call candidate × 2/);
  const box = await node.boundingBox();
  await node.click();
  const group = dialog.locator('details[open]');
  await group.getByText('Go package',{exact:true}).waitFor();
  await click('2 files in example.com/sample/store');
  await evidence.getByText('src/store/work.go',{exact:true}).first().waitFor();
  await click('1 type or interface in example.com/sample/store');
  await evidence.locator('.reference-line').getByText(/Writer/).first().waitFor();
  assert.deepEqual(await node.boundingBox(),box);
  await diagram.getByRole('button',{name:'example.com/sample/api to example.com/sample/store'}).click();
  await evidence.getByRole('button',{name:'Import × 1'}).click();
  await evidence.locator('.reference-line').getByText(/import/).first().waitFor();
  await evidence.getByRole('button',{name:'Call candidate × 2'}).click();
  await evidence.getByText(/call target is unverified/).waitFor();
  const calls = evidence.getByRole('button',{name:/^Inspect store.Write/});
  await calls.nth(1).click();
  assert.notEqual(await calls.first().getAttribute('aria-label'),await calls.nth(1).getAttribute('aria-label'));
  await click('Target declaration');
  await evidence.locator('.reference-line').getByText(/func Write/).first().waitFor();
  const candidates = dialog.getByRole('checkbox',{name:'Show call candidates'});
  await candidates.uncheck();
  assert.match(await diagram.innerText(),/Import × 1/);
  assert.doesNotMatch(await dialog.innerText(),/Call candidate ×|Target declaration|Call site/);
  assert.equal(await diagram.locator('.node').count(),3);
  await candidates.check();
  assert.match(await diagram.innerText(),/Mixed × 3/);
  await evidence.getByRole('button',{name:/^Inspect Import × 1/}).click();
  await evidence.locator('.reference-line').getByText(/import/).first().waitFor();
  await click('Back to source');
  await results.getByText('src/api/app.go',{exact:true}).waitFor();
  await click('Close implementation');
  await click('Manage source');
  await page.getByRole('button',{name:'View code',exact:true}).waitFor();
});

test('single-file component map opens a declaration cycle, hidden members and an isolate', async t => {
  const code='def run():\n    save()\ndef save():\n    run()\n' +
    Array.from({length:36},(_,i)=>'def task'+i+'(): pass').join('\n');
  const {click,dialog,choose} = await roleFixture(t, {'command.py':code},390);
  await choose('app');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('files');
  await click('Add command.py');
  await click('Save & view code');
  await click('Code structure');
  const diagram=dialog.getByRole('region',{name:'Component diagram'});
  const evidence=dialog.getByRole('region',{name:'Component evidence'});
  await diagram.getByRole('button',{name:'Explore command'}).press('Enter');
  await click('38 declarations in command');
  await evidence.getByText(/6 hidden/).waitFor();
  await click('Next members');
  await evidence.getByRole('button',{name:/^Inspect task35 /}).click();
  await evidence.locator('.reference-line').getByText(/task35/).first().waitFor();
  await click('By declaration');
  await diagram.getByRole('button',{name:'run to save'}).waitFor();
  await diagram.getByRole('button',{name:'save to run'}).waitFor();
  await dialog.getByRole('searchbox',{name:'Find component'}).fill('task35');
  await dialog.locator('summary').filter({hasText:'task35'}).click();
  await diagram.getByRole('button',{name:'Explore task35'}).waitFor();
  assert.equal(await dialog.evaluate(d=>d.scrollWidth<=d.clientWidth),true);
  await click('By module');
  await diagram.getByRole('button',{name:'Explore command'}).waitFor();
});

test('switching Kubernetes workloads closes component details and keeps source choices separate',async t=>{
  const pod=name=>'apiVersion: v1\nkind: Pod\nmetadata: {name: '+name+', labels: {role: runner}}';
  const {page,click,dialog}=await fixture(t,{
    'k8s/app.yaml':['apiVersion: v1\nkind: Service\nmetadata: {name: jobs}\nspec: {selector: {role: runner}}',pod('first'),pod('second')].join('\n---\n'),
    'lib/worker.rb':'module Tasks\n def run; end\nend',
    'other/thing.c':'void task() {}',
  });
  await page.getByRole('button',{name:/^Focus jobs/}).click();
  await click('Manage source');
  await click('Choose source');
  for (const [role,folder,name] of [['first','lib','Tasks'],['second','other','other/thing.c']]){
    await dialog.getByRole('button',{name:new RegExp('^Inspect '+role)}).click();
    await click('Add '+folder);
    await click('Save & view code');
    await click('Code structure');
    const diagram=dialog.getByRole('region',{name:'Component diagram'});
    await diagram.getByRole('button',{name:'Explore '+name}).click();
    assert.equal(await diagram.locator('.node').count(),1);
    await click('Change workload');
    assert.equal(await diagram.count(),0);
  }
});

test('component evidence follows nested imports, annotation types and file-level Ruby references', async t => {
  const {click,dialog,choose} = await roleFixture(t, {
    'src/Front.cs':'namespace Front {\n#if LOCAL\n using Back;\n#endif\n class Client {}\n}',
    'src/Back.cs':'namespace Back { public delegate void Notify(); }',
    'src/views/Page.java':'package views;\nimport tags.Visible;\nclass Page {}',
    'src/tags/Visible.java':'package tags;\npublic @interface Visible {}',
    'src/start.rb':"require_relative 'jobs'\nmodule Boot\n def self.launch; end\nend\nBoot.launch()",
    'src/jobs.rb':'module Jobs\nend\ndef helper; end',
  });
  await choose('app');
  await click('Add src');
  await click('Save & view code');
  await click('Code structure');
  const diagram = dialog.getByRole('region',{name:'Component diagram'});
  const evidence = dialog.getByRole('region',{name:'Component evidence'});
  const inspect = async (name,pattern) => {
    await diagram.getByRole('button',{name,exact:true}).click();
    await evidence.locator('.reference-line').getByText(pattern).first().waitFor();
  };
  await inspect('Front to Back', /using/);
  await inspect('views to tags', /import/);
  await click('Explore tags');
  await click('1 type or interface in tags');
  await evidence.locator('.reference-line').getByText(/Visible/).first().waitFor();
  await inspect('src/start.rb to src/jobs.rb', /require_relative/);
  await inspect('src/start.rb to Boot', /launch/);
  await click('Target declaration');
  await evidence.locator('.reference-line').getByText(/def/).first().waitFor();
});

test('entry points keep registrations, unresolved callbacks and multiple hook implementations inspectable',async t=>{
  const {click,dialog,choose}=await roleFixture(t,{
    'src/worker.py':"def accept(event):\n    producer.publish('sent',event)\nqueue.subscribe('jobs', accept)\nloop.set_callback(resolve())\nif __name__ == '__main__':\n    loop.run()",
    'src/contract.py':'@hookspec\ndef process(item): pass',
    'src/a.py':'@hookimpl\ndef process(item): return item',
    'src/b.py':'@hookimpl(specname="process")\ndef other(item): return item',
  },390);
  await choose('app');
  await click('Add src');
  await click('Save & view code');
  await click('Code structure');
  const evidence=dialog.getByRole('region',{name:'Component evidence'});
  const filter=evidence.getByRole('combobox',{name:'Filter entry points'});
  const source=evidence.getByRole('combobox',{name:'Related source'});
  await click('Entry points');
  await filter.selectOption('hook_contract');
  await evidence.locator('.reference-line').getByText(/hookspec/).first().waitFor();
  assert.equal(await source.locator('option').count(),3);
  await source.selectOption('2');
  await evidence.locator('.reference-line').getByText(/other/).first().waitFor();
  await filter.selectOption('subscriber');
  await evidence.locator('.reference-line').getByText(/subscribe/).first().waitFor();
  await source.selectOption('1');
  await evidence.locator('.reference-line').getByText(/def accept/).first().waitFor();
  await filter.selectOption('callback');
  await evidence.getByText(/Unresolved callback/).waitFor();
  assert.equal(await source.count(),0);
  await click('Interactions');
  await evidence.getByRole('combobox',{name:'Filter interactions'}).selectOption('publication');
  await evidence.locator('.reference-line').getByText(/publish/).first().waitFor();
  assert.equal(await dialog.evaluate(d=>d.scrollWidth<=d.clientWidth),true);
});

test('a network exit opens the exact configured peer, and a broker setting alone supplies no publication',async t=>{
  const {page,click,choose,dialog}=await fixture(t,{
    'compose.yaml':"services:\n  web:\n    build: ./src\n    environment:\n      - OTHER=http://catalog\n      - API=http://catalog\n      - BROKER=events:9092\n  catalog: {}\n  events: {}",
    'src/web.js':"export function load(){fetch(process.env.API + '/items');}",
  });
  await choose('web');
  await click('Save & view code');
  await click('Code structure');
  await click('Interactions');
  const evidence=dialog.getByRole('region',{name:'Component evidence'});
  await evidence.getByRole('combobox',{name:'Filter interactions'}).selectOption('network');
  await evidence.getByRole('button',{name:'Open peer catalog · API'}).waitFor();
  assert.doesNotMatch(await evidence.textContent(),/Publication|OTHER|BROKER/);
  await click('Open peer catalog · API');
  await reasons(page).waitFor();
  assert.match(await reasons(page).getByRole('button',{pressed:true}).innerText(),/API · line 6/);
  await page.getByRole('article',{name:'catalog',exact:true}).waitFor();
});

test('a Kubernetes implementation uses the chosen workload’s addresses, even under a selector filter',async t=>{
  const pod=(name,destination)=>'apiVersion: v1\nkind: Pod\nmetadata: {name: '+name+', labels: {job: sync}}\nspec:\n  containers:\n    - env: [{name: ENDPOINT, value: "http://'+destination+':8000"}]';
  const service=name=>'apiVersion: v1\nkind: Service\nmetadata: {name: '+name+'}';
  const {page,dialog,click}=await fixture(t,{
    'k8s/app.yaml':[service('front')+'\nspec: {selector: {job: sync}}',pod('blue','west'),pod('green','east'),service('west'),service('east')].join('\n---\n'),
    'src/worker.py':"def sync(): requests.get(os.getenv('ENDPOINT') + '/items')",
  });
  await page.getByRole('button',{name:/^Focus front/}).click();
  await connectionType(page).selectOption('selector');
  await click('Manage source');
  await click('Choose source');
  await dialog.getByRole('button',{name:/^Inspect green/}).click();
  await click('Add src');
  await click('Save & view code');
  await click('Code structure');
  await click('Interactions');
  const peer=dialog.getByRole('button',{name:/^Open peer east/});
  await peer.waitFor();
  assert.equal(await dialog.getByRole('button',{name:/^Open peer west/}).count(),0);
  await peer.click();
  await page.getByRole('article',{name:/^east/}).waitFor();
  await page.getByRole('article',{name:/^green/}).waitFor();
});

test('a handler lists competing targets and each target can reopen the registration',async t=>{
  const {click,dialog,choose}=await roleFixture(t,{
    'src/install.js':"router.post('/save', save);",
    'src/first.js':'function save() { return 1; }',
    'src/second.js':'function save() { return 2; }',
  });
  await choose('app');
  await click('Add src');
  await click('Save & view code');
  await click('Code structure');
  await click('Entry points');
  const evidence=dialog.getByRole('region',{name:'Component evidence'});
  await evidence.getByRole('combobox',{name:'Filter entry points'}).selectOption('handler');
  await evidence.getByText('2 possible targets',{exact:true}).waitFor();
  await click('Explore src/first.js');
  await click('1 entry point in src/first.js');
  await evidence.getByText(/registration in another component/).waitFor();
  await evidence.getByRole('combobox',{name:'Related source'}).selectOption('1');
  await evidence.locator('.reference-line').getByText(/router/).first().waitFor();
});

test('method routers preserve each registration and the selected function owns the entire chain', async t => {
  const routes=Array.from({length:140},(_,n)=>'.route("/item/'+n+'", get(view))').join('\n');
  const {click,dialog,choose}=await roleFixture(t,{
    'app.rs':'fn router(){ app\n.route("/work", get(view).post(edit))\n'+routes+'; }\nfn view() {}\nfn edit() {}',
  });
  await choose('app');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('declarations');
  const results=dialog.getByRole('region',{name:'Source results'});
  for (const name of ['router','view','edit']) {
    await results.getByRole('button',{name:new RegExp('^Add '+name+' ·')}).click();
  }
  await click('Save & view code');
  await click('Code structure');
  await click('By declaration');
  await click('Explore router');
  await click('142 entry points in router');
  const evidence=dialog.getByRole('region',{name:'Component evidence'});
  const related=evidence.getByRole('combobox',{name:'Related source'});
  await evidence.getByRole('button',{name:/^Inspect Handler registration · GET \/work/}).click();
  assert.match(await related.innerText(),/Possible target · view/);
  await evidence.getByRole('button',{name:/^Inspect Handler registration · POST \/work/}).click();
  assert.match(await related.innerText(),/Possible target · edit/);
  await related.selectOption('1');
  await evidence.locator('.reference-line').getByText(/edit/).first().waitFor();
});

test('exits keep the peer for fetch with dynamic options but hide the URL in chained labels',async t=>{
  const {page,click,choose,dialog}=await fixture(t,{
    'compose.yaml':'services: {app: {build: ./src, environment: {API: "https://store"}}, store: {}}',
    'src/client.js':"function load(opts){fetch('https://store/items?token=private', opts).then(done);}",
  });
  await choose('app');
  await click('Save & view code');
  await click('Code structure');
  const pending=page.waitForResponse(r=>r.url().endsWith('/api/architecture/components')&&r.request().postDataJSON().detail?.kind==='exits');
  await click('Interactions');
  const data=await (await pending).json();
  assert.doesNotMatch(JSON.stringify(data),/private|https:/);
  const evidence=dialog.getByRole('region',{name:'Component evidence'});
  const filter=evidence.getByLabel('Filter interactions');
  await filter.selectOption('call');
  await evidence.getByRole('button',{name:/^Inspect Unresolved call · then/}).waitFor();
  await filter.selectOption('network');
  await evidence.getByRole('button',{name:/^Inspect Network request · fetch/}).click();
  await click('Open peer store · API');
  await page.getByRole('article',{name:'store',exact:true}).waitFor();
});

test('large component lists open late groups without mounting all evidence controls', async t => {
  const code = Array.from({length: 513}, (_, i) => 'def task' + i + '(): pass').join('\n');
  const {click, dialog, choose} = await roleFixture(t, {'command.py': code});
  await choose('app');
  await dialog.getByRole('combobox',{name:'Source type'}).selectOption('files');
  await click('Add command.py');
  await click('Save & view code');
  await click('Code structure');
  await click('By declaration');
  const groups = dialog.locator('#component-groups');
  await groups.locator('summary').filter({hasText: 'task512'}).waitFor();
  assert.equal(await groups.locator('button').count(), 0);
  await dialog.getByRole('searchbox', {name: 'Find component'}).fill('task512');
  await groups.locator('summary').filter({hasText: 'task512'}).click();
  await dialog.getByRole('button', {name: 'Explore task512'}).waitFor();
  assert.equal(await groups.locator('.component-counts').count(), 1);
});
