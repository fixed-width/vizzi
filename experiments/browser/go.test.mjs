import assert from 'node:assert/strict';
import {spawnSync} from 'node:child_process';
import {writeFile} from 'node:fs/promises';
import {join, resolve} from 'node:path';
import {browser, buildHost, repositoryFile, startHost, workspace} from './support.mjs';

if (!process.argv.includes('--no-build')) buildHost();
const semantic = process.argv.includes('--with-gopls');
const source = value => `package main

import (
    _ "example.test/missing"
    "example.test/app/worker"
    "strings"
)

func main() {
    strings.TrimSpace(worker.Message())
    local(${value})
}

func local(value int) {}
`;
const input = await workspace({
  files: {
    'go.mod': 'module example.test/app\ngo 1.24\n',
    'main.go': source(1),
    'a_inactive.go': '//go:build vizzi_inactive\n\npackage main\nimport "example.test/app/worker"\nfunc inactive() { worker.Message() }\n',
    'worker/message.go': 'package worker\nfunc Message() string { return "ready" }\n',
    'worker/other.go': 'package worker\nfunc Other() {}\n',
    'mixed.py': 'def other(): pass\n',
  },
  sourceArguments: semantic ? ['--gopls', process.env.VIZZI_GOPLS ?? 'gopls'] : [],
});
if (process.argv.includes('--debug-host')) input.executable = resolve('target/debug/vizzi');
const git = (...args) => {
  const result = spawnSync('git', ['-C', input.root, ...args], {encoding: 'utf8'});
  assert.equal(result.status, 0, result.stderr);
};
const commit = () => {
  git('add', '.');
  git('-c', 'user.name=Fixture', '-c', 'user.email=fixture@example.invalid', 'commit', '-qm', 'fixture');
};

let host, chrome;
try {
  git('init', '-q');
  commit();
  await writeFile(join(input.root, 'main.go'), source(2));
  commit();
  host = await startHost(input, 1);
  chrome = await browser({desktopBus: false});
  const page = await chrome.newPage({ viewport: {width: 1500, height: 1000} });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  page.setDefaultTimeout(20000);

  await page.goto(host.url + '/browse');
  await page.waitForFunction(() => document.getElementById('snapshot').textContent.length === 8);
  await (await repositoryFile(page, 'go.mod')).click();
  await page.getByText(/Go project: source only/).waitFor();
  await (await repositoryFile(page, 'main.go')).click();
  await page.getByText(/Go: syntax parsed/).waitFor();

  await page.goto(host.url + '/dependencies');
  const reference = page.getByRole('button', {
    name: semantic ? /main\.go → worker, [2-9] references/ : 'main.go → worker, 1 reference',
  });
  await reference.click();
  await page.getByText(semantic ? 'Import or module, language-server definition' : 'Written Go import, captured package match', {exact: false}).first().waitFor();
  if (semantic) await page.getByRole('columnheader', {name: /strings/}).waitFor();

  await page.goto(host.url + '/explore');
  await page.waitForFunction(() => document.querySelector('#visual-source-status').textContent === 'Ready');
  await page.getByRole('banner').getByRole('button', {name: 'Add function', exact: true}).click();
  await page.getByLabel('Find a function', {exact: true}).fill('main');
  await page.getByRole('button', {name: 'Find functions', exact: true}).click();
  await page.locator('[data-add-symbol][data-name="main"]').click();
  const caller = page.locator('[data-view][data-name="main"]');
  await caller.locator('.code-line').first().waitFor();
  assert.equal(await caller.locator('.module-tag').textContent(), 'example.test/app (main)');
  await caller.getByRole('button', {name: 'Actions for Message', exact: true}).click({modifiers: ['Control']});
  const worker = page.locator('[data-view][data-name="Message"]');
  await worker.locator('.code-line').first().waitFor();
  assert.equal(await worker.locator('.module-tag').textContent(), 'example.test/app/worker');
  assert.equal(await page.locator('#workspace-links .link-stroke').getAttribute('data-kind'), semantic ? 'definition' : 'candidate');
  if (semantic) {
    await worker.getByRole('button', {name: 'Actions for Message bubble', exact: true}).click();
    await page.getByRole('menuitem', {name: 'Find references', exact: true}).click();
    const references = page.locator('[data-reference-stack]');
    await references.getByRole('status').filter({hasText: 'Language references'}).waitFor();
    assert.equal(await references.locator('[data-reference-row]').count(), 1);
    await caller.getByRole('button', {name: 'Actions for TrimSpace', exact: true}).click({modifiers: ['Control']});
    await page.locator('[data-view][data-name="TrimSpace"]').locator('.code-line').first().waitFor();
  }
  await caller.getByRole('button', {name: 'Previous function change', exact: true}).click();
  await caller.locator('.code-pane').filter({hasText: 'local(1)'}).waitFor();
  await caller.getByRole('button', {name: 'Return to live', exact: true}).click();
  await caller.locator('.code-pane').filter({hasText: 'local(2)'}).waitFor();
  const comparison = page.locator('[data-comparison-side="older"]');
  await caller.getByRole('button', {name: 'Compare with previous version', exact: true}).click();
  await comparison.locator('.comparison-removed').first().waitFor();
  assert.equal(await comparison.locator('.module-tag').textContent(), 'example.test/app (main)');
  assert.deepEqual(errors, []);
  console.log(`Go ${semantic ? 'with gopls' : 'from captured syntax'} passed Browse, Dependencies, Explore and function history`);
} finally {
  await chrome?.close();
  await host?.close();
  await input.close();
}
