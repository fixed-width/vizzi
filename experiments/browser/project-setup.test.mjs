import assert from 'node:assert/strict';
import { chmod, readFile, unlink, writeFile } from 'node:fs/promises';
import { join } from 'node:path';
import { browser, buildHost, startHost, workspace } from './support.mjs';

if (!process.argv.includes('--no-build')) buildHost();
const input = await workspace({ files: {
  'main.py': 'import helper\nhelper.greet()\n',
  'helper.py': 'def greet(): pass\n',
  '.venv/lib/site-packages/vendor.py': ' '.repeat(800 * 1024),
  'engine.rs': 'fn run() {}',
  'generated/code.rs': 'fn generated() {}',
  'node_modules/demo/app.js': 'unselected',
}, sourceArguments:['--analysis-input-mib','1'] });
const config = join(input.root, 'vizzi.toml');
const tools = join(input.root, '..');
const fake = join(tools, process.platform === 'win32' ? 'pyright-langserver.exe' : 'pyright-langserver');
await writeFile(fake, '#!/bin/sh\necho error > ran-tool\n');
await chmod(fake, 0o755);
input.env = { ...process.env, PATH: tools };
let chrome, host;
try {
  host = await startHost(input, 1);
  chrome = await browser({desktopBus:false});
  const page = await chrome.newPage();
  const errors = [];
  page.setDefaultTimeout(7000);
  page.on('pageerror', error => errors.push(error.message));
  const button = name => page.getByRole('button', {name, exact:true});
  const status = async () => (await (await fetch(host.url+'/api/status')).json()).readiness;
  const navigation = await page.goto(host.url+'/setup');
  assert.equal(navigation.headers()['cache-control'],'no-store');
  await page.getByRole('heading',{name:'Project setup',exact:true}).waitFor();
  await page.getByText('5 source files', {exact:true}).waitFor();
  assert.equal(await status(), 'not_started');
  const venv = page.getByRole('checkbox',{name:'Exclude .venv',exact:true});
  const provider = page.getByRole('checkbox',{name:'Enable Pyright',exact:true});
  const spool = page.getByRole('checkbox',{name:'Use disk-backed source',exact:true});
  const resources = page.getByRole('region',{name:'Project resources'});
  await resources.getByText(/1 worker.*command line/).waitFor();
  await resources.getByText(/1 file exceeds/).waitFor();
  assert.match(await resources.textContent(),/4 MiB including staging/);
  assert.equal(await spool.isChecked(),false);
  await page.route('**/api/setup/preview', route =>
    route.fulfill({ status:503, body:'Temporary preview failure' }), { times:1 });
  await spool.check();
  await page.getByText('Temporary preview failure').waitFor();
  assert.equal(await button('Save configuration').isDisabled(),true);
  assert.equal(await spool.isEnabled(),true);
  await spool.uncheck();
  await page.locator('#proposed').getByText(/workspace/).waitFor();
  assert.doesNotMatch(await page.locator('#proposed').textContent(),/source-spool-mib/);
  await spool.check();
  await page.locator('#proposed').getByText(/source-spool-mib = 2/).waitFor();
  const added = join(input.root,'new-file.go');
  await writeFile(added,' '.repeat(3 * 1024 * 1024));
  await button('Save configuration').click();
  await page.getByText(/source size changed/i).waitFor();
  await assert.rejects(readFile(config), {code:'ENOENT'});
  await unlink(added);
  await button('Rescan project').click();
  await spool.check();
  await page.locator('#proposed').getByText(/source-spool-mib = 2/).waitFor();
  const matrix = host.url + '/api/dependency-matrix/config';
  const initial = await (await fetch(matrix)).json();
  assert.equal(await venv.isChecked(),false);
  assert.equal(await provider.isChecked(),false);
  await venv.check();
  await resources.getByText(/2 MiB including staging/).waitFor();
  assert.doesNotMatch(await resources.textContent(), /file exceeds/);
  assert.equal(await spool.isChecked(),false);
  await spool.check();
  await provider.check();
  await page.getByText('4 source files', {exact:true}).waitFor();
  const preview = page.locator('#proposed');
  await preview.getByText(/pyright-langserver/).waitFor();
  assert.match(await preview.textContent(),/\.venv/);
  assert.match(await preview.textContent(),/source-spool-mib = 1/);
  assert.doesNotMatch(await preview.textContent(),/generated/);
  await assert.rejects(readFile(config), {code:'ENOENT'});
  await page.setViewportSize({width:390,height:840});
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth <= innerWidth),true);
  await button('Save configuration').click();
  await page.getByText(/Saved.*Relaunch/).waitFor();
  const text = await readFile(config,'utf8');
  assert.match(text,/pyright-langserver/);
  assert.match(text,/\.venv/);
  assert.match(text,/source-spool-mib = 1/);
  assert.doesNotMatch(text,/workers|analysis-input-mib/);
  await assert.rejects(readFile(join(input.root,'ran-tool')),{code:'ENOENT'});
  const saveLimits = revision => fetch(matrix, {
    method:'POST', headers:{Origin:host.url, 'Content-Type':'application/json'},
    body:JSON.stringify({revision,limits:{'max-file-kib':512}}),
  });
  assert.equal((await saveLimits(initial.revision)).status,409);
  await button('Rescan project').click();
  await page.getByText('Saved for next launch', {exact:true}).waitFor();
  await page.locator('#counts').getByText('4 source files', {exact:true}).waitFor();
  assert.equal(await venv.count(),0);
  assert.equal(await provider.count(),0);
  assert.equal(await spool.count(),0);
  await resources.getByText(/Disk backing is saved/).waitFor();
  assert.equal(await button('Save configuration').isDisabled(),true);
  await page.getByRole('checkbox',{name:'Exclude generated',exact:true}).check();
  await page.getByText('3 source files',{exact:true}).waitFor();
  await button('Reset choices').click();
  await page.getByText('Select a suggestion to preview changes.').waitFor();
  assert.equal(await readFile(config,'utf8'),text);
  const revision = (await (await fetch(matrix)).json()).revision;
  assert.equal((await saveLimits(revision)).status,200);
  await page.getByRole('checkbox',{name:'Exclude generated',exact:true}).check();
  await button('Save configuration').click();
  await page.getByText(/configuration changed/i).waitFor();
  const withLimits = await readFile(config,'utf8');
  assert.match(withLimits,/max-file-kib = 512/);
  assert.match(withLimits,/pyright-langserver/);
  assert.doesNotMatch(withLimits,/generated/);
  assert.equal(await status(),'not_started');
  await assert.rejects(readFile(join(input.root,'ran-tool')),{code:'ENOENT'});
  const architecture = page.getByRole('link',{name:'Architecture',exact:true});
  assert.equal(await architecture.count(),0);
  const compose = join(input.root,'compose.yaml');
  await writeFile(compose,'services: {web: {depends_on: [api]}, api: {}}\n');
  const browse = await chrome.newPage();
  await browse.goto(host.url+'/browse');
  await browse.getByRole('link',{name:'Architecture',exact:true}).waitFor({timeout:7000});
  await architecture.waitFor();
  await writeFile(compose,'services: {web: {}}\n');
  await page.waitForFunction(()=>document.querySelector('header').dataset.architecture==='unavailable');
  assert.equal(await architecture.count(),0);
  await browse.close();
  await page.close();
  await host.close();
  host=await startHost({...input,sourceArguments:['--config',config]},1);
  const again=await chrome.newPage();
  again.setDefaultTimeout(7000);
  await again.goto(host.url+'/browse');
  await again.getByLabel('Settings',{exact:true}).click();
  await again.getByRole('link',{name:'Project setup'}).click();
  await again.getByText('4 source files',{exact:true}).first().waitFor();
  assert.equal(await again.getByRole('checkbox',{name:'Exclude .venv'}).count(),0);
  await again.getByText('Configured',{exact:true}).waitFor();
  await again.getByRole('region',{name:'Project resources'}).getByText(/1 MiB.*configuration file/).waitFor();
  await again.getByRole('checkbox',{name:'Exclude generated',exact:true}).check();
  await writeFile(config,withLimits+'# changed elsewhere\n');
  await again.getByRole('button',{name:'Save configuration'}).click();
  await again.getByText(/configuration changed/i).waitFor();
  assert.equal(await readFile(config,'utf8'),withLimits+'# changed elsewhere\n');
  assert.deepEqual(errors,[]);
  console.log('Setup runs before indexing and preserves explicit choices, launch state and concurrent edits');
} finally {
  await chrome?.close();
  await host?.close();
  await input.close();
}

if (process.argv.includes('--with-pyright')) {
  const fixture = await workspace({ files: {
    'app.py': 'from worker import Meter\n\ndef run():\n    meter = Meter()\n    return meter.process(2)\n',
    'worker.py': 'class Meter:\n    def process(self, n): return n + 1\n',
    'other.py': 'class Other:\n    def process(self, n): return n * 2\n',
  } });
  let real, live;
  try {
    const { execFileSync } = await import('node:child_process');
    const { resolve } = await import('node:path');
    execFileSync(resolve('target/release/vizzi'), ['init','--enable','pyright','--write'], {cwd:fixture.root});
    fixture.sourceArguments = ['--config', join(fixture.root,'vizzi.toml')];
    live = await startHost(fixture, 1);
    real = await browser({ desktopBus:false });
    const page = await real.newPage({ viewport:{width:1400,height:960} });
    page.setDefaultTimeout(30000);
    await page.goto(live.url+'/explore');
    await page.waitForFunction(() => document.getElementById('visual-source-status').textContent === 'Ready');
    await page.getByRole('banner').getByRole('button',{ name:'Add function',exact:true }).click();
    await page.getByLabel('Find a function',{exact:true}).fill('run');
    await page.getByRole('button', { name:'Find functions', exact:true }).click();
    await page.locator('[data-add-symbol][data-name="run"]').click();
    const caller = page.locator('[data-view][data-name="run"]');
    await caller.getByRole('button', { name:'Actions for process', exact:true }).click({modifiers:['Control']});
    const target = page.locator('[data-view][data-name="process"]');
    await target.locator('.code-line').first().waitFor();
    assert.match(await target.locator('.fragment-heading strong').textContent(), /Meter::process/);
    assert.equal(await page.locator('#workspace-links .link-stroke').getAttribute('data-kind'), 'definition');
    console.log('The configuration generated by vizzi init resolved a Python method through the installed Pyright server');
  } finally {
    await real?.close();
    await live?.close();
    await fixture.close();
  }
}
