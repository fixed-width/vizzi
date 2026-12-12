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
    await click('Implementation');
  };
  await page.goto(host.url + '/architecture');
  await page.locator('#provider:enabled').waitFor();
  assert.equal(await page.getByRole('button', {name:'Open application'}).count(), 1);
  return {page, click, dialog, results, preview, roots, choose, root:input.root};
}

test('standalone targets and exact declarations open without a deployment or build', async t => {
  const {page,click,dialog,results,preview,roots} = await fixture(t, {
    'commands/server.go':'package main\nfunc main() {}\nfunc serve() {}',
    'commands/task.rs':'fn main() {}\nfn retry() {}',
    'other.py':'def clear(): pass',
  },390);
  await click('Open application');
  await click('Targets');
  await results.getByText('commands/server.go',{exact:true}).waitFor();
  await results.getByText('commands/task.rs',{exact:true}).waitFor();
  assert.doesNotMatch(await results.innerText(), /other.py/);
  await click('Add commands/task.rs');
  await click('Open implementation');
  await preview.getByText(/retry/).first().waitFor();
  assert.match(await roots.innerText(), /Entry point in captured syntax/);
  assert.equal(await dialog.evaluate(d => d.scrollWidth <= d.clientWidth), true);
  await click('Edit selection');
  await click('Declarations');
  await dialog.getByRole('searchbox').fill('serve');
  await click('Use only serve · commands/server.go · line 3 · byte 6');
  await click('Open implementation');
  await preview.locator('.reference-line').waitFor();
  assert.match(await preview.locator('.reference-line').innerText(), /func serve/);
  const url = new URL(await preview.getByRole('link', {name:'Open in Browse'}).getAttribute('href'),page.url());
  const params = new URLSearchParams(url.hash.slice(1));
  assert.equal(params.get('line'),'3');
  assert.ok(params.get('snapshot') && params.get('version'));
  assert.doesNotMatch(await results.innerText(), /main ·|retry|task.rs/);
  await page.keyboard.press('Escape');
  await click('Open application');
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
    await dialog.getByText(role,{exact:true}).first().waitFor();
    assert.match(await roots.innerText(),role === 'watch' ? /Compose Dockerfile directory/ : /Compose build context/);
    await click('Targets');
    await click('Use only app/main.go');
    if (role === 'api') {
      await click('Folders');
      await click('Add lib');
    }
    await click('Open implementation');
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
  await click('Implementation');
  await dialog.getByRole('button',{name:/^Inspect green/}).waitFor();
  assert.match(await dialog.innerText(), /k8s.*Capture/);
  await dialog.getByRole('button',{name:/^Inspect blue/}).click();
  await click('Add workers');
  await click('Open implementation');
  await results.getByText('workers/job.rb',{exact:true}).waitFor();
  await click('Change role');
  await dialog.getByRole('button',{name:/^Inspect green/}).click();
  assert.doesNotMatch(await roots.innerText(), /workers/);
  await click('Close implementation');
  await page.getByRole('button',{name:/^Focus blue/}).click();
  await click('Implementation');
  await results.getByText('workers/job.rb',{exact:true}).waitFor();
  await click('Close implementation');
  assert.equal(await page.getByRole('button',{name:/^Focus public/}).count(),1);
});

test('capture changes keep old previews separate and clear old choices on refresh', async t => {
  const {page,click,root,preview,roots} = await fixture(t,{'a.py':'def start(): pass'});
  await click('Open application');
  await click('Files');
  await click('Add a.py');
  await click('Open implementation');
  await preview.getByText(/start/).first().waitFor();
  await writeFile(join(root,'a.py'),'def changed(): pass');
  await page.locator('#refresh').getByText('Refresh to latest').waitFor();
  assert.equal(await preview.getByRole('link').count(),0);
  assert.match(await preview.innerText(), /start/);
  await click('Close implementation');
  await click('Refresh to latest');
  await page.locator('#refresh:enabled').waitFor();
  await click('Open application');
  assert.doesNotMatch(await roots.innerText(),/a.py/);
  await click('Files');
  await click('Preview a.py');
  await preview.getByText(/changed/).first().waitFor();
});

test('browsing a folder narrows a paged picker without selecting unrelated paths', async t => {
  const files = Object.fromEntries(Array.from({length:35}, (_,i) =>
    ['apps/unit/part-' + String(i).padStart(2,'0') + '.py', 'def run' + i + '(): pass']));
  files['backup/apps/unit/old.py'] = 'def unrelated(): pass';
  const {click,dialog,preview,results,roots} = await fixture(t, files);
  await click('Open application');
  await click('Browse apps/unit');
  await dialog.getByText('1–32 of 35',{exact:true}).waitFor();
  await click('Next');
  await dialog.getByText('33–35 of 35',{exact:true}).waitFor();
  await click('Add apps/unit/part-34.py');
  assert.deepEqual(await dialog.evaluate(d=>d.contains(document.activeElement)), true);
  await click('Previous');
  await click('Declarations');
  await dialog.getByRole('searchbox').fill('run0');
  await click('Add run0 · apps/unit/part-00.py · line 1 · byte 5');
  assert.doesNotMatch(await results.innerText(), /backup/);
  await click('All folders');
  await click('Add backup');
  await click('Open implementation');
  await results.getByText('backup/apps/unit/old.py',{exact:true}).waitFor();
  assert.match(await roots.innerText(), /run0/);
  await click('Declarations');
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
  await click('Open implementation');
  await results.getByText('a/app.rs',{exact:true}).waitFor();
  await click('Close implementation');
  await click('Configuration');
  await dialog.getByLabel('Overlay').selectOption({label:'compose.extra.yaml'});
  await click('Apply configuration');
  await page.getByText('Overlay · compose.extra.yaml',{exact:true}).waitFor();
  await choose('api');
  assert.match(await dialog.innerText(),/compose.yaml · compose.extra.yaml · Capture/);
  assert.equal(await roots.getByText('b',{exact:true}).count(),1);
  await click('Open implementation');
  await results.getByText('b/app.rs',{exact:true}).waitFor();
  await click('Close implementation');
  await click('Clear configuration');
  await page.locator('#clear').waitFor({state:'hidden'});
  await choose('api');
  await results.getByText('a/app.rs',{exact:true}).waitFor();
});

test('standalone selection survives a rejected map and never adopts another capture', async t => {
  const {page,click,dialog,results,preview} = await fixture(t, {
    'compose.yaml':'services: {app: {}, app: {}}',
    'tools/job.py':'def task(): pass',
  });
  await page.getByRole('alert').getByText(/Duplicate service name/).waitFor();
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
  await click('Open application');
  await click('Declarations');
  await click('Preview task · tools/job.py · line 1 · byte 5');
  await preview.getByText(/task/).first().waitFor();
  await dialog.getByRole('searchbox').fill('task');
  await dialog.getByText(/Source belongs to another capture/).waitFor();
  assert.equal(await results.getByRole('button').count(),0);
  assert.equal(await preview.getByRole('link').count(),0);
  await dialog.getByRole('searchbox').fill('');
  await click('Add task · tools/job.py · line 1 · byte 5');
  await click('Open implementation');
  await preview.getByText(/task/).first().waitFor();
});

test('same-line declarations beyond the first window fragment open at their byte positions', async t => {
  const prefix = '/*' + 'é'.repeat(850) + '*/ function ';
  const first = 'load() { return 123; }';
  const secondPrefix = prefix + first + prefix;
  const text = '// heading\r\n' + secondPrefix + 'load() { return 456; }' + '\n'.repeat(24);
  const {page,click,results,preview} = await fixture(t, {'cli.js':text});
  const fragments = [];
  page.on('request', request => {
    const url = new URL(request.url());
    if (url.pathname === '/api/window') fragments.push(url.searchParams);
  });
  await click('Open application');
  await click('Declarations');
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
  const {page,click,preview,results} = await fixture(t, {'bin/__main__.py':Buffer.from([0xff,0xfe,97,0])});
  const reads = [];
  page.on('request', request => { if (request.url().includes('/api/window?')) reads.push(request.url()); });
  await click('Open application');
  await click('Targets');
  await click('Add bin/__main__.py');
  await click('Open implementation');
  await results.getByText('bin/__main__.py',{exact:true}).waitFor();
  await preview.getByText(/not UTF-8/).waitFor();
  assert.match(await preview.innerText(), /preview is unavailable/i);
  assert.equal(await preview.getByRole('link').count(), 0);
  assert.deepEqual(reads, []);
});

test('a truncated name can be found by its suffix and selected without a large label', async t => {
  const name = 'a'.repeat(127) + 'é'.repeat(800) + 'done';
  const {click,dialog,preview,roots,results} = await fixture(t, {'lib.py':'def ' + name + '(): pass'});
  await click('Open application');
  await click('Declarations');
  await dialog.getByRole('searchbox').fill('done');
  const add = results.getByRole('button',{name:/^Add /});
  await add.waitFor();
  assert.ok((await add.getAttribute('aria-label')).includes('a'.repeat(127) + '…'));
  assert.doesNotMatch(await results.innerText(),/done/);
  await add.click();
  await click('Open implementation');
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
  await click('Open implementation');
  await results.getByText('src/api/app.go',{exact:true}).waitFor();
  assert.equal(reads.length,0);
  await click('Component map');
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
  await page.getByRole('button',{name:'Implementation',exact:true}).waitFor();
});

test('single-file component map opens a declaration cycle, hidden members and an isolate', async t => {
  const code='def run():\n    save()\ndef save():\n    run()\n' +
    Array.from({length:36},(_,i)=>'def task'+i+'(): pass').join('\n');
  const {click,dialog} = await fixture(t, {'command.py':code},390);
  await click('Open application');
  await click('Files');
  await click('Add command.py');
  await click('Open implementation');
  await click('Component map');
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
  await click('Implementation');
  for (const [role,folder,name] of [['first','lib','Tasks'],['second','other','other/thing.c']]){
    await dialog.getByRole('button',{name:new RegExp('^Inspect '+role)}).click();
    await click('Add '+folder);
    await click('Open implementation');
    await click('Component map');
    const diagram=dialog.getByRole('region',{name:'Component diagram'});
    await diagram.getByRole('button',{name:'Explore '+name}).click();
    assert.equal(await diagram.locator('.node').count(),1);
    await click('Change role');
    assert.equal(await diagram.count(),0);
  }
});

test('component evidence follows nested imports, annotation types and file-level Ruby references', async t => {
  const {click,dialog} = await fixture(t, {
    'src/Front.cs':'namespace Front {\n#if LOCAL\n using Back;\n#endif\n class Client {}\n}',
    'src/Back.cs':'namespace Back { public delegate void Notify(); }',
    'src/views/Page.java':'package views;\nimport tags.Visible;\nclass Page {}',
    'src/tags/Visible.java':'package tags;\npublic @interface Visible {}',
    'src/start.rb':"require_relative 'jobs'\nmodule Boot\n def self.launch; end\nend\nBoot.launch()",
    'src/jobs.rb':'module Jobs\nend\ndef helper; end',
  });
  await click('Open application');
  await click('Add src');
  await click('Open implementation');
  await click('Component map');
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
