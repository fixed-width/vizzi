// Run in an isolated VS Code extension host with a temporary fixture workspace.
const vscode = require('vscode');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const path = require('node:path');
const os = require('node:os');
const readline = require('node:readline');
const {spawn} = require('node:child_process');
const {writeSignal}=require('./test-signals.cjs');

async function verify() {
  const root = vscode.workspace.workspaceFolders[0].uri;
  const file = vscode.Uri.joinPath(root,'a.py');
  const document = await vscode.workspace.openTextDocument(file);
  const target = new vscode.Location(file,new vscode.Position(1,4));
  let definitions = 0;
  const registrations = [
    vscode.languages.registerDefinitionProvider({language:'python',scheme:'file'}, {
      provideDefinition(){definitions++;return [target];},
    }),
    vscode.languages.registerReferenceProvider({language:'python',scheme:'file'}, {
      provideReferences(){return [new vscode.Location(file,new vscode.Position(2,11))];},
    }),
  ];
  const storage = await fs.mkdtemp(path.join(os.tmpdir(),'vizzi-extension-native-'));
  let child;
  try {
    const automaticConfig = `workspace.root = "."
storage.cache = ${JSON.stringify(path.join(storage,'browser-cache'))}
server.port = 0
editor.code = "./standalone-editor"

[language-servers]
pyright.executable = "./standalone-pyright"
`;
    await fs.writeFile(path.join(root.fsPath,'vizzi.toml'),automaticConfig);
    const connection = await vscode.commands.executeCommand('vizzi.shareLanguageProviders');
    assert.ok(connection?.connectionFile,'sharing command did not publish a connection');
    const config = path.join(storage,'vizzi.toml');
    await fs.writeFile(config,`workspace.root = ${JSON.stringify(connection.root)}\nstorage.cache = ${JSON.stringify(path.join(storage,'cache'))}\nlimits.workers = 1\n[language-servers]\nvscode.connection = ${JSON.stringify(connection.connectionFile)}\n`);
    child = spawn(process.env.VIZZI_TEST_BINARY,['--config',config,'--stdio'],{stdio:['pipe','pipe','pipe']});
    let error = '';
    child.stderr.on('data',data=>{error+=data;});
    let next = 0;
    const pending = new Map();
    readline.createInterface({input:child.stdout}).on('line',line=>{
      const response = JSON.parse(line);
      const entry = pending.get(response.id);
      if (entry) {pending.delete(response.id);clearTimeout(entry.timer);entry.resolve(response);}
    });
    child.on('exit',code=>{for(const entry of pending.values()){clearTimeout(entry.timer);entry.reject(new Error(`native exit ${code}: ${error}`));}pending.clear();});
    async function request(uri,body) {
      const id = ++next;
      const response = await new Promise((resolve,reject)=>{
        const timer = setTimeout(()=>{pending.delete(id);reject(new Error(`native request timed out: ${uri}: ${error}`));},15000);
        pending.set(id,{resolve,reject,timer});
        child.stdin.write(JSON.stringify({id,uri,method:body?'POST':'GET',body})+'\n');
      });
      assert.equal(response.status,200,response.body);
      return JSON.parse(response.body);
    }
    let status;
    const deadline = Date.now()+10000;
    do {
      status = await request('/api/status');
      assert.ok(Date.now()<deadline,'initial capture did not finish');
      if(status.pending) await new Promise(resolve=>setTimeout(resolve,20));
    } while(status.pending);
    const snapshot = status.snapshot;
    const inventory = await request('/api/structure',{snapshot,query:{kind:'inventory',area:'a.py',search:'run',offset:0}});
    const calls = await request('/api/structure',{snapshot,query:{kind:'calls',symbol:inventory.items[0].symbol.id,area:'a.py',offset:0}});
    const definitionRequest = {snapshot,call:calls.items[0].id};
    async function stableDefinition() {
      const deadline = Date.now()+5000;
      for (;;) {
        const answer = await request('/api/call-definition',definitionRequest);
        if (answer.state !== 'unavailable' || Date.now() >= deadline) return answer;
        if (!/changed during analysis|busy/.test(answer.detail || '')) return answer;
        await new Promise(resolve=>setTimeout(resolve,100));
      }
    }
    const answer = await stableDefinition();
    assert.equal(answer.state,'unique',JSON.stringify(answer));
    assert.equal(answer.invocation.candidates[0].name,'leaf');
    assert.ok(definitions>0);
    async function stableReferences(symbol) {
      const deadline = Date.now() + 5000;
      for (;;) {
        const page = await request('/api/references', { snapshot, symbol, kind: 'references' });
        if (page.precision === 'semantic' || Date.now() >= deadline
            || !/changed during analysis|busy/.test(page.detail || '')) return page;
        await new Promise(resolve => setTimeout(resolve, 100));
      }
    }
    const references = await stableReferences(answer.invocation.candidates[0].id);
    assert.equal(references.precision,'semantic',JSON.stringify(references));
    assert.equal(references.matching,1);

    async function editorDefinition(path, functionName, writtenName) {
      await vscode.workspace.openTextDocument(vscode.Uri.joinPath(root, path));
      const functions = await request('/api/structure', { snapshot, query: {
        kind: 'inventory', area: path, search: functionName, functions_only: true, offset: 0,
      }});
      const owner = functions.items.find(entry => entry.symbol.name === functionName).symbol;
      const written = await request('/api/structure', { snapshot, query: {
        kind: 'calls', symbol: owner.id, area: path, offset: 0,
      }});
      const site = written.items.find(item => item.name === writtenName);
      const deadline = Date.now() + 10000;
      for (;;) {
        const result = await request('/api/call-definition', { snapshot, call: site.id });
        if (result.state === 'unique') return { site, target: result.invocation.candidates[0] };
        assert.ok(Date.now() < deadline, JSON.stringify(result));
        await new Promise(resolve => setTimeout(resolve, 100));
      }
    }
    const alias = await editorDefinition('js/start.ts', 'start', 'launch');
    assert.equal(alias.site.candidate_count, 0);
    assert.equal(alias.target.name, 'executeJob');
    assert.equal(alias.target.source.path, 'js/worker.mjs');
    const receiver = await editorDefinition('js/start.ts', 'start', 'run');
    for (const parent of ['Service', 'Other']) {
      assert.ok(receiver.site.candidates.some(candidate => candidate.parents.includes(parent)));
    }
    assert.deepEqual(receiver.target.parents, ['Service']);
    const typedReferences = await stableReferences(receiver.target.id);
    assert.equal(typedReferences.precision, 'semantic', JSON.stringify(typedReferences));
    assert.ok(typedReferences.items.some(item => item.source.path === 'js/start.ts' && item.site?.name === 'run'));
    assert.equal((await editorDefinition('js/worker.mjs', 'executeJob', 'helper')).target.name, 'helper');
    assert.equal((await editorDefinition('js/view.tsx', 'Card', 'start')).target.name, 'start');
    const installed = await editorDefinition('js/consumer.ts', 'readPackage', 'installedWork');
    assert.equal(installed.target.origin.label, 'fixture-pkg');
    assert.equal(installed.target.origin.version, '2.4.0');
    assert.equal(installed.target.source.path, 'index.ts');
    const installedRefs = await request('/api/references', {
      snapshot, symbol: installed.target.id, capture: installed.target.origin.capture, kind: 'references',
    });
    assert.equal(installedRefs.precision, 'semantic', JSON.stringify(installedRefs));
    assert.ok(installedRefs.items.some(item => item.source.path === 'js/consumer.ts'));

    const edit = new vscode.WorkspaceEdit();
    edit.insert(file,new vscode.Position(0,0),'# unsaved\n');
    await vscode.workspace.applyEdit(edit);
    assert.ok(document.isDirty);
    assert.equal((await request('/api/call-definition',definitionRequest)).state,'unavailable');
    const revert = new vscode.WorkspaceEdit();
    revert.delete(file,new vscode.Range(0,0,1,0));
    await vscode.workspace.applyEdit(revert);
    await document.save();
    await vscode.commands.executeCommand('vizzi.stopSharing');
    assert.equal((await request('/api/call-definition',definitionRequest)).state,'unavailable');
    const replacement = await vscode.commands.executeCommand('vizzi.shareLanguageProviders',root);
    assert.equal(replacement.connectionFile,connection.connectionFile);
    assert.equal((await stableDefinition()).state,'unique');
    const originalOpen = vscode.env.openExternal;
    const opened = [];
    const captureOpen = async uri=>{opened.push(uri.toString());return true;};
    vscode.env.openExternal = captureOpen;
    assert.equal(vscode.env.openExternal,captureOpen,'browser handoff must be intercepted in the isolated test');
    try {
      await vscode.workspace.getConfiguration('vizzi').update('executablePath',
        process.env.VIZZI_TEST_EXTENSION_PATH ? undefined : process.env.VIZZI_TEST_BINARY,
        vscode.ConfigurationTarget.Global);
      const openedWorkspace = await vscode.commands.executeCommand('vizzi.openWorkspace');
      assert.ok(openedWorkspace?.url,'Open Workspace did not start the native server');
      assert.deepEqual(opened,[],'default opening must stay inside the editor');
      const tabs = ()=>vscode.window.tabGroups.all.flatMap(group=>group.tabs)
        .filter(tab=>tab.input instanceof vscode.TabInputWebview && tab.input.viewType.includes('vizzi.workspace'));
      async function waitTabs(count) {
        const deadline = Date.now()+5000;
        while (tabs().length !== count && Date.now()<deadline) await new Promise(resolve=>setTimeout(resolve,20));
        assert.equal(tabs().length,count,JSON.stringify(vscode.window.tabGroups.all.flatMap(group=>group.tabs).map(tab=>({label:tab.label,type:tab.input?.viewType}))));
      }
      await waitTabs(1);
      assert.equal((await fetch(openedWorkspace.url+'api/status')).status,200);
      const again = await vscode.commands.executeCommand('vizzi.openWorkspace');
      assert.equal(again.url,openedWorkspace.url,'reopening must retain the running workspace');
      assert.equal(tabs().length,1,'reopening must reuse the editor tab');
      async function waitInspection(suffix='') {
        const deadline = Date.now()+45000;
        let inspected;
        while (!inspected) {
          inspected = await fs.readFile(process.env.VIZZI_TEST_REPORT+'.webview'+suffix,'utf8').then(JSON.parse,error=>{
            if (error.code !== 'ENOENT') throw error;
          });
          assert.ok(Date.now()<deadline,'webview rendering check did not complete');
          if (!inspected) await new Promise(resolve=>setTimeout(resolve,100));
        }
        assert.ok(inspected.passed,inspected.error);
      }
      if (process.env.VIZZI_TEST_WEBVIEW) {
        await writeSignal(process.env.VIZZI_TEST_REPORT+'.workspace',{url:openedWorkspace.url});
        await waitInspection();
      }
      await vscode.window.showTextDocument(document);
      await vscode.commands.executeCommand('vizzi.openWorkspace');
      await vscode.commands.executeCommand('vizzi.openWorkspaceInBrowser');
      assert.deepEqual(opened,[openedWorkspace.url]);
      await vscode.window.tabGroups.close(tabs()[0]);
      await waitTabs(0);
      assert.equal((await fetch(openedWorkspace.url+'api/status')).status,200,'closing the tab must retain the server');
      await vscode.commands.executeCommand('vizzi.stopSharing');
      const saved=await fetch(openedWorkspace.url+'api/investigation/lookup?path=a.py').then(r=>r.json());
      const returnToEditor=()=>fetch(openedWorkspace.url+'api/editor/open',{method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({snapshot:saved.snapshot,file:saved.file,version:saved.version,line:2})});
      let returned=await returnToEditor();assert.equal(returned.status,200,await returned.clone().text());
      assert.equal(vscode.window.activeTextEditor.document,document);assert.equal(vscode.window.activeTextEditor.selection.active.line,1);
      const dirty=new vscode.WorkspaceEdit();dirty.insert(file,new vscode.Position(0,0),'# unsaved\n');await vscode.workspace.applyEdit(dirty);
      returned=await returnToEditor();assert.equal(returned.status,502);assert.match(await returned.text(),/unsaved changes/);assert.ok(document.isDirty);
      const undo=new vscode.WorkspaceEdit();undo.delete(file,new vscode.Range(0,0,1,0));await vscode.workspace.applyEdit(undo);await document.save();
      returned=await returnToEditor();assert.equal(returned.status,200,await returned.clone().text());

      await vscode.commands.executeCommand('vizzi.openWorkspace');
      await waitTabs(1);
      if (process.env.VIZZI_TEST_WEBVIEW) {
        await writeSignal(process.env.VIZZI_TEST_REPORT+'.reopened',{});
        await waitInspection('-reopened');
      }
      await vscode.commands.executeCommand('vizzi.stopWorkspace');
      await waitTabs(0);
      await assert.rejects(fetch(openedWorkspace.url));
      const restarted = await vscode.commands.executeCommand('vizzi.openWorkspace');
      assert.ok(restarted?.url,'restarting must configure the connection automatically');
      assert.equal((await fetch(restarted.url+'api/status')).status,200);
      assert.equal(await fs.readFile(path.join(root.fsPath,'vizzi.toml'),'utf8'),automaticConfig);
      assert.equal((await stableDefinition()).state,'unique','the independently launched process must reconnect using its original connection path');
    } finally {
      vscode.env.openExternal = originalOpen;
      await vscode.commands.executeCommand('vizzi.stopWorkspace');
    }
    console.log('Vizzi extension host: native TOML launch, shared definitions/references, dirty-buffer rejection, disconnect and reconnect passed.');
  } finally {
    child?.kill();
    await vscode.commands.executeCommand('vizzi.stopWorkspace');
    await vscode.commands.executeCommand('vizzi.stopSharing');
    for(const registration of registrations) registration.dispose();
    await fs.rm(storage,{recursive:true,force:true});
  }
}

async function run() {
  try {
    await verify();
    if (process.env.VIZZI_TEST_REPORT) await fs.writeFile(process.env.VIZZI_TEST_REPORT,JSON.stringify({passed:true}));
  } catch (error) {
    if (process.env.VIZZI_TEST_REPORT) await fs.writeFile(process.env.VIZZI_TEST_REPORT,JSON.stringify({passed:false,error:error.stack}));
    throw error;
  }
}

module.exports = {run};
