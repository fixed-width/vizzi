const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs/promises');
const os = require('node:os');
const path = require('node:path');
const {pathToFileURL} = require('node:url');
const {createProvider} = require('./providers.cjs');

async function fixture(t,{name='a.py',text='# 😀\ndef leaf(): pass\ndef run(): leaf()\n',languageId='python',bom=false}={}) {
  const root = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), 'vizzi-providers-')));
  t.after(()=>fs.rm(root,{recursive:true,force:true}));
  const saved = bom?'\ufeff'+text:text;
  await fs.writeFile(path.join(root,name),saved);
  const events = new Map();
  const event = name => callback => {events.set(name,callback);return {dispose(){}};};
  class Position { constructor(line,character){this.line=line;this.character=character;} }
  const uri = {scheme:'file',fsPath:path.join(root,name),toString(){return this.fsPath;}};
  const doc = {uri,languageId,version:1,isDirty:false,getText:()=>text, lineCount:text.split('\n').length,
    lineAt:line=>({text:text.split(/\r?\n/)[line]})};
  let execute = async()=>[{uri,range:{start:new Position(1,4)}}];
  const vscode = {Position,SymbolKind:{Method:5,Function:11},RelativePattern:class{},Uri:{file:()=>uri},
    workspace:{textDocuments:[doc],openTextDocument:async()=>doc,
      onDidChangeTextDocument:event('text'),onDidChangeConfiguration:event('config'),
      createFileSystemWatcher:()=>({onDidChange:event('fs'),onDidCreate:event('create'),onDidDelete:event('delete'),dispose(){}})},
    commands:{executeCommand:async(...args)=>execute(...args)}};
  const provider = createProvider(vscode,root);
  t.after(()=>provider.dispose());
  const request = {method:'definition',path:name,text:saved,position:{line:2,character:11}};
  return {root,text,events,doc,provider,request,setExecute:fn=>{execute=fn;},vscode,uri};
}

test('definitions and references query existing providers with UTF-16 positions and target text', async t => {
  const f = await fixture(t);
  f.setExecute(async(command,uri,position)=>{
    assert.equal(command,'vscode.executeDefinitionProvider');
    assert.equal(uri.fsPath,f.uri.fsPath);
    assert.deepEqual([position.line,position.character],[2,11]);
    return [{targetUri:uri,targetSelectionRange:{start:{line:1,character:4}}}];
  });
  const result = await f.provider.query(f.request);
  assert.equal(result.locations[0].text,f.text);
  assert.deepEqual(result.locations[0].position,{line:1,character:4});
  f.setExecute(async(command)=>{assert.equal(command,'vscode.executeReferenceProvider');return [];});
  assert.deepEqual((await f.provider.query({...f.request,method:'references'})).locations,[]);
});

test('C# definitions and references translate UTF-8 BOM columns and preserve exact saved bytes', async t => {
  const text = 'class Counter { /* 😀 */ static void Run() => Leaf();\r\n static void Leaf() {} }';
  const f = await fixture(t,{name:'Counter.cs',text,languageId:'csharp',bom:true});
  const run = text.indexOf('Run'), call = text.indexOf('Leaf');
  const declaration = text.split('\n')[1].indexOf('Leaf');
  f.setExecute(async(command,uri,position)=>{
    assert.equal(command,'vscode.executeDefinitionProvider');
    assert.deepEqual([position.line,position.character],[0,call]);
    return [{uri,range:{start:{line:1,character:declaration}}}];
  });
  const request = {...f.request,position:{line:0,character:call+1}};
  const expected = {path:f.uri.fsPath,text:'\ufeff'+text,position:{line:1,character:declaration}};
  assert.deepEqual((await f.provider.query(request)).locations,[expected]);
  f.setExecute(async(command,uri,position)=>{
    assert.equal(command,'vscode.executeReferenceProvider');
    assert.deepEqual([position.line,position.character],[1,declaration]);
    return [declaration,call,run].map((character,i)=>({uri,range:{start:{line:i===0?1:0,character}}}));
  });
  const references = {...f.request,method:'references',position:expected.position};
  assert.deepEqual((await f.provider.query(references)).locations,[
    {...expected,position:{line:0,character:call+1}},
    {...expected,position:{line:0,character:run+1}},
  ]);
  await assert.rejects(f.provider.query({...request,text}),/captured/);
  await assert.rejects(f.provider.query({...request,position:{line:0,character:0}}),/position/);
  await assert.rejects(f.provider.query({...request,position:{line:0,character:text.indexOf('😀')+2}}),/position/);
  f.setExecute(async()=>{await fs.writeFile(f.uri.fsPath,text);return [];});
  await assert.rejects(f.provider.query(request),/saved source/);
});

test('Java archive definitions and follow-up queries recheck the editor source attachment', async t => {
  const f = await fixture(t);
  f.doc.languageId = 'java';
  const archive = path.join(f.root,'helper-sources.jar');
  const binary = path.join(f.root,'helper.jar');
  await fs.writeFile(archive,'source archive');
  await fs.writeFile(binary,'binary archive');
  const providerUri = 'jdt://contents/helper.jar/demo/Helper.class?project';
  const uri = {scheme:'jdt',authority:'contents',toString:()=>providerUri};
  const text = 'package demo;\nclass Helper { static int answer() { return 1; } }\n';
  const target = {...f.doc,uri,getText:()=>text,lineAt:line=>({text:text.split('\n')[line]})};
  f.vscode.Uri.parse = value=>{assert.equal(value,providerUri);return uri;};
  f.vscode.workspace.openTextDocument = async value=>value===uri?target:f.doc;
  let attachment = archive;
  f.setExecute(async(command,value,arg)=>{
    if (command==='java.execute.workspaceCommand') {
      assert.equal(value,'java.project.resolveSourceAttachment');
      assert.deepEqual(JSON.parse(arg),{classFileUri:providerUri});
      return {attributes:{jarPath:binary,sourceAttachmentPath:attachment}};
    }
    return value===uri?[{uri:f.uri,range:{start:{line:2,character:11}}}]:[
      {targetUri:uri,targetSelectionRange:{start:{line:1,character:26}}}
    ];
  });
  const answer = await f.provider.query(f.request);
  assert.equal(answer.outside,0);
  assert.deepEqual(answer.locations[0],{path:archive,archiveBinary:binary,providerUri,text,position:{line:1,character:26}});
  const request = {...answer.locations[0],method:'dependency-references'};
  assert.equal((await f.provider.query(request)).locations[0].path,f.uri.fsPath);
  attachment = undefined;
  await assert.rejects(f.provider.query(request),/attachment/i);
  assert.deepEqual(await f.provider.query(f.request),{epoch:0,locations:[],outside:1});
});

test('the Java reference lookup limit counts archive documents and retains every position in an admitted document', async t => {
  const f = await fixture(t);
  f.doc.languageId = 'java';
  const archive = path.join(f.root,'helper-sources.jar');
  const binary = path.join(f.root,'helper.jar');
  await fs.writeFile(archive,'source archive');
  await fs.writeFile(binary,'binary archive');
  const uris = Array.from({length:5},(_,n)=>({scheme:'jdt',authority:'contents',
    toString:()=>`jdt://contents/helper.jar/demo/Helper${n}.class?project`}));
  const opens = new Map();
  const text = 'package demo;\nclass Helper { static int answer() { return 1; } }\n';
  f.vscode.workspace.openTextDocument = async uri=>{
    if (uri===f.uri) return f.doc;
    opens.set(uri,(opens.get(uri)||0)+1);
    return {...f.doc,uri,getText:()=>text,lineAt:line=>({text:text.split('\n')[line]})};
  };
  f.setExecute(async command=>command==='java.execute.workspaceCommand'
    ? {attributes:{jarPath:binary,sourceAttachmentPath:archive}}
    : [...uris.map(uri=>({uri,range:{start:{line:1,character:26}}})),
      ...[27,28,29,30].map(character=>({uri:uris[0],range:{start:{line:1,character}}}))]);
  const answer = await f.provider.query({...f.request,method:'references'});
  assert.equal(answer.outside,1);
  assert.equal(answer.locations.length,8);
  assert.deepEqual(answer.locations.filter(location=>location.providerUri===uris[0].toString())
    .map(location=>location.position.character),[26,27,28,29,30]);
  assert.deepEqual([...opens.values()],[1,1,1,1]);
});

async function rustDependency(t,f) {
  const directory = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(),'vizzi-provider-rust-')));
  t.after(()=>fs.rm(directory,{recursive:true,force:true}));
  const file = path.join(directory,'option.rs');
  const text = 'pub const fn ok_or_else<E, F>(self, err: F) -> Result<T, E>\nwhere F: [const] FnOnce() -> E + [const] Destruct {\n    match self { Some(v) => Ok(v), None => Err(err()), }\n}\n';
  await fs.writeFile(file,text);
  const uri = {scheme:'file',fsPath:file,toString(){return this.fsPath;}};
  const doc = {uri,languageId:'rust',version:1,isDirty:false,getText:()=>text,lineCount:5,
    lineAt:line=>({text:text.split('\n')[line]})};
  f.vscode.workspace.openTextDocument = async value=>value.fsPath===file?doc:f.doc;
  f.vscode.Uri.file = value=>value===file?uri:f.uri;
  const declaration = {kind:5,name:'ok_or_else',range:{start:{line:0,character:0},end:{line:3,character:1}},
    selectionRange:{start:{line:0,character:13},end:{line:0,character:23}},children:[]};
  return {file,text,uri,doc,declaration};
}

test('external Rust definitions include saved source and exact editor function ranges',async t=>{
  const f = await fixture(t), dependency = await rustDependency(t,f);
  f.setExecute(async command=>command==='vscode.executeDocumentSymbolProvider'?[dependency.declaration]:[
    {uri:dependency.uri,range:{start:{line:0,character:13}}},
  ]);
  const answer = await f.provider.query(f.request);
  assert.equal(answer.outside,0);
  assert.equal(answer.locations[0].path,dependency.file);
  assert.equal(answer.locations[0].text,dependency.text);
  assert.equal(answer.locations[0].declaration.name,'ok_or_else');
  assert.deepEqual(answer.locations[0].declaration.range,dependency.declaration.range);
  dependency.doc.isDirty = true;
  await assert.rejects(f.provider.query(f.request),/Save/);
  dependency.doc.isDirty = false;
  dependency.doc.getText = ()=>dependency.text+'// divergent\n';
  await assert.rejects(f.provider.query(f.request),/saved source/);
});

test('a BOM target has independent captured positions for the location and its function range',async t=>{
  const f = await fixture(t), dependency = await rustDependency(t,f);
  const text = '\ufeff'+dependency.text;
  await fs.writeFile(dependency.file,text);
  f.setExecute(async command=>command==='vscode.executeDocumentSymbolProvider'?[dependency.declaration]:[
    {uri:dependency.uri,range:{start:{line:0,character:13}}},
  ]);
  const {locations:[target]} = await f.provider.query(f.request);
  assert.equal(target.text,text);
  assert.deepEqual(target.position,{line:0,character:14});
  assert.deepEqual(target.declaration.range,{start:{line:0,character:1},end:{line:3,character:1}});
  assert.deepEqual(target.declaration.selection,{start:{line:0,character:14},end:{line:0,character:24}});
});

test('dependency queries use their captured canonical Rust path and reject stale source',async t=>{
  const f = await fixture(t), dependency = await rustDependency(t,f);
  f.setExecute(async(command,uri)=>{
    assert.equal(command,'vscode.executeDefinitionProvider');
    assert.equal(uri.fsPath,dependency.file);
    return [{uri:f.uri,range:{start:{line:1,character:4}}}];
  });
  const request = {...f.request,method:'dependency-definition',path:dependency.file,text:dependency.text,
    position:{line:2,character:20}};
  assert.equal((await f.provider.query(request)).locations[0].path,f.uri.fsPath);
  f.setExecute(async(command,uri)=>{
    assert.equal(command,'vscode.executeReferenceProvider');
    assert.equal(uri.fsPath,dependency.file);
    return [{uri:f.uri,range:{start:{line:2,character:11}}}];
  });
  assert.equal((await f.provider.query({...request,method:'dependency-references'})).locations[0].path,f.uri.fsPath);
  await assert.rejects(f.provider.query({...request,text:'older bytes'}),/captured/);
  await assert.rejects(f.provider.query({...request,path:f.uri.fsPath}),/captured Rust, Go or installed package/);
});

test('package aliases retain the provider URI while escaping links count as outside', {skip:process.platform==='win32'}, async t=>{
  const f = await fixture(t);
  const physical = path.join(f.root,'node_modules','.pnpm','fixture@1','node_modules','fixture');
  const link = path.join(f.root,'node_modules','fixture');
  const workspacePackage = path.join(f.root,'packages','local');
  const escaping = path.join(f.root,'node_modules','local');
  const text = 'export function work() {}\n';
  for (const folder of [physical,workspacePackage]) {
    await fs.mkdir(folder,{recursive:true});
    await fs.writeFile(path.join(folder,'entry.ts'),text);
  }
  await fs.symlink(physical,link,'dir');
  await fs.symlink(workspacePackage,escaping,'dir');
  const file = path.join(physical,'entry.ts');
  const uri = candidate => ({scheme:'file',fsPath:candidate,toString:()=>pathToFileURL(candidate).href});
  const alias = uri(path.join(link,'entry.ts'));
  const selection = {start:{line:0,character:16}};
  f.vscode.workspace.openTextDocument = async target=>target.fsPath===alias.fsPath
    ? {uri:alias,isDirty:false,getText:()=>text,lineCount:2,lineAt:()=>({text})}
    : f.doc;
  f.vscode.Uri.parse = value=>{assert.equal(value,alias.toString());return alias;};
  f.setExecute(async()=>[
    {uri:uri(path.join(escaping,'entry.ts')),range:selection},
    {uri:alias,range:selection},
  ]);
  const result = await f.provider.query(f.request);
  assert.equal(result.outside,1);
  assert.equal(result.locations[0].path,file);
  assert.equal(result.locations[0].providerUri,alias.toString());
  f.setExecute(async(command,target)=>{
    assert.equal(command,'vscode.executeReferenceProvider');
    assert.equal(target.fsPath,alias.fsPath);
    return [{uri:f.uri,range:{start:{line:2,character:11}}}];
  });
  const follow = {...f.request,method:'dependency-references',path:file,providerUri:alias.toString(),text,position:selection.start};
  assert.equal((await f.provider.query(follow)).locations[0].path,f.uri.fsPath);
  await fs.unlink(link);
  await fs.symlink(workspacePackage,link,'dir');
  await assert.rejects(f.provider.query(follow),/resolution path|alias/i);
});

test('dependency text changing while function ranges are queried is rejected',async t=>{
  const f = await fixture(t), dependency = await rustDependency(t,f);
  f.setExecute(async command=>{
    if (command==='vscode.executeDocumentSymbolProvider') {
      const changed = dependency.text+'// saved during lookup\n';
      await fs.writeFile(dependency.file,changed);
      dependency.doc.getText = ()=>changed;
      return [dependency.declaration];
    }
    return [{uri:dependency.uri,range:{start:{line:0,character:13}}}];
  });
  await assert.rejects(f.provider.query(f.request),/saved source/);
});

test('nonregular external source is rejected without waiting for a FIFO writer', {skip:process.platform==='win32'},async t=>{
  const {execFileSync} = require('node:child_process');
  const f = await fixture(t), dependency = await rustDependency(t,f);
  await fs.rm(dependency.file);
  execFileSync('mkfifo',[dependency.file]);
  f.setExecute(async()=>[{uri:dependency.uri,range:{start:{line:0,character:13}}}]);
  let release;
  const deadline = new Promise((_,reject)=>{
    release = setTimeout(()=>{
      reject(new Error('External source waited for a FIFO writer'));
      fs.open(dependency.file,'w').then(handle=>handle.close()).catch(()=>{});
    },2000);
  });
  try {await assert.rejects(Promise.race([f.provider.query(f.request),deadline]),/regular file/);}
  finally {clearTimeout(release);}
});

test('dirty buffers, divergent query bytes, invalid paths and concurrent edits are rejected', async t => {
  const f = await fixture(t);
  f.doc.isDirty = true;
  await assert.rejects(f.provider.query(f.request), /Save/);
  f.doc.isDirty = false;
  await assert.rejects(f.provider.query({...f.request,text:'different'}), /captured/);
  await assert.rejects(f.provider.query({...f.request,path:'../other'}), /path/);
  for (const event of ['text','config','fs']) {
    f.setExecute(async()=>{f.events.get(event)({document:f.doc});return [];});
    await assert.rejects(f.provider.query(f.request), /changed/);
  }
});

test('external and non-file targets are reported outside and large results fail explicitly', async t => {
  const f = await fixture(t);
  f.setExecute(async()=>[{uri:{scheme:'virtual'},range:{start:{line:0,character:0}}},
    {uri:{scheme:'file',fsPath:path.join(f.root,'..','outside.py')},range:{start:{line:0,character:0}}}]);
  const answer = await f.provider.query(f.request);
  assert.equal(answer.outside,2);
  assert.deepEqual(answer.locations,[]);
  f.setExecute(async()=>Array(257).fill({}));
  await assert.rejects(f.provider.query(f.request), /allowance/);
});

test('a workspace opened through an alias uses its editor URI and returns canonical native paths', {skip:process.platform==='win32'}, async t => {
  const f = await fixture(t);
  const alias = path.join(f.root,'alias');
  await fs.symlink(f.root,alias,'dir');
  const editorFile = path.join(alias,'a.py');
  const uri = {scheme:'file',fsPath:editorFile,toString(){return editorFile;}};
  f.doc.uri = uri;
  f.vscode.Uri.file = file => {assert.equal(file,editorFile);return uri;};
  f.setExecute(async(_command,queryUri)=>{assert.equal(queryUri.fsPath,editorFile);return [{uri,range:{start:{line:1,character:4}}}];});
  const provider = createProvider(f.vscode,f.root,alias);
  t.after(()=>provider.dispose());
  const result = await provider.query(f.request);
  assert.equal(result.locations[0].path,path.join(f.root,'a.py'));
});

test('oversized saved source reports the resource limit before requesting analysis', async t => {
  const f = await fixture(t);
  await fs.writeFile(f.uri.fsPath,'x'.repeat(4*1024*1024+1));
  await assert.rejects(f.provider.query(f.request), /source exceeds allowance/);
});

test('Go library definitions and follow-up references use verified saved dependency source', async t => {
  const text = 'package main\nimport "example.test/lib"\nfunc main() { lib.Run() }\n';
  const f = await fixture(t, {name: 'main.go', text, languageId: 'go'});
  const library = await fs.realpath(await fs.mkdtemp(path.join(os.tmpdir(), 'vizzi-go-library-')));
  t.after(() => fs.rm(library, {recursive: true, force: true}));
  const fsPath = path.join(library, 'lib.go');
  const libraryText = 'package lib\nfunc Run() {}\n';
  await fs.writeFile(fsPath, libraryText);
  const uri = {scheme: 'file', fsPath};
  const doc = {
    ...f.doc, uri, lineCount: 3, getText: () => libraryText,
    lineAt: line => ({text: libraryText.split('\n')[line]}),
  };
  f.vscode.Uri.file = file => file === fsPath ? uri : f.uri;
  f.vscode.workspace.openTextDocument = async value => value === uri ? doc : f.doc;
  const location = (uri, line, character) => ({uri, range: {start: {line, character}}});
  f.setExecute(async (command, input) => {
    if (input === uri) {
      assert.equal(command, 'vscode.executeReferenceProvider');
      return [location(f.uri, 2, 18)];
    }
    assert.equal(command, 'vscode.executeDefinitionProvider');
    return [location(uri, 1, 5)];
  });
  const result = await f.provider.query({...f.request, position: {line: 2, character: 18}});
  assert.deepEqual(result.locations, [{path: fsPath, text: libraryText, position: {line: 1, character: 5}}]);
  const request = {...result.locations[0], method: 'dependency-references'};
  assert.equal((await f.provider.query(request)).locations[0].path, f.uri.fsPath);
  await fs.writeFile(fsPath, 'package changed\n');
  await assert.rejects(f.provider.query(request), /saved source/);
});
