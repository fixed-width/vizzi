const fs = require('node:fs/promises');
const path = require('node:path');
const {savedSource,sourceRepresentation,offsetFirstLine} = require('./editor-source.cjs');
const {isJavaArchive,javaAttachment,verifyJavaDocument} = require('./java-archive.cjs');

const FILE_BYTES = 4 * 1024 * 1024;
const ARCHIVES_PER_LOOKUP = 4;
const PACKAGE_SOURCE_SUFFIXES = new Set(['.js','.jsx','.mjs','.cjs','.ts','.tsx','.mts','.cts']);
function within(root, file) {
  const relative = path.relative(root,file);
  return relative !== '' && !relative.startsWith(`..${path.sep}`) && relative !== '..' && !path.isAbsolute(relative);
}
function inInstallation(root, file) {
  return within(root,file) && path.relative(root,file).split(path.sep).includes('node_modules');
}
function installedPackageSource(root, file) {
  return PACKAGE_SOURCE_SUFFIXES.has(path.extname(file)) && inInstallation(root,file);
}
function goDependency(root, file) {
  return path.extname(file) === '.go' && (!within(root, file) || path.relative(root, file).split(path.sep).includes('vendor'));
}
function validPosition(document, position) {
  if (!position || !Number.isInteger(position.line) || !Number.isInteger(position.character)
      || position.line < 0 || position.line >= document.lineCount || position.character < 0) return false;
  const line = document.lineAt(position.line).text;
  const at = position.character;
  return at <= line.length && !(at > 0 && /[\uD800-\uDBFF]/.test(line[at-1]) && /[\uDC00-\uDFFF]/.test(line[at] || ''));
}

function createProvider(vscode, root, editorRoot = root) {
  let epoch = 0;
  let disposed = false;
  const changed = () => {epoch++;};
  const watcher = vscode.workspace.createFileSystemWatcher(new vscode.RelativePattern(editorRoot,'**/*'));
  const subscriptions = [watcher, watcher.onDidChange(changed), watcher.onDidCreate(changed), watcher.onDidDelete(changed),
    vscode.workspace.onDidChangeTextDocument(changed), vscode.workspace.onDidChangeConfiguration(changed)];
  async function clean() {
    let files = 0;
    let total = 0;
    for (const document of vscode.workspace.textDocuments) {
      if (document.uri.scheme !== 'file') continue;
      let file = document.uri.fsPath;
      if (!within(root,file)) {
        try {file = await fs.realpath(file);} catch {continue;}
      }
      if (!within(root,file)) continue;
      if (++files > 8192) throw new Error('Editor workspace exceeds file allowance');
      if (document.isDirty) throw new Error('Save workspace buffers before using Vizzi editor analysis');
      const bytes = await savedSource(file);
      total += bytes.length;
      if (total > 128*1024*1024) throw new Error('Editor workspace exceeds byte allowance');
      if (!sourceRepresentation(bytes,document.getText())) {
        throw new Error('Editor buffers differ from saved source; synchronise the editor before retrying');
      }
    }
  }
  async function verifyDocument(document,file,expected) {
    if (document.isDirty) throw new Error('Save dependency and workspace buffers before using Vizzi editor analysis');
    const editorText = document.getText();
    const source = sourceRepresentation(await savedSource(file),editorText);
    if (!source || document.isDirty || document.getText() !== editorText
        || expected && (source.text !== expected.text || source.firstLineOffset !== expected.firstLineOffset)) {
      throw new Error('Editor buffers differ from saved source; synchronise the editor before retrying');
    }
    return source;
  }
  async function functionRange(document,position,firstLineOffset) {
    let symbols;
    try {symbols = await vscode.commands.executeCommand('vscode.executeDocumentSymbolProvider',document.uri);}
    catch {return;}
    if (!Array.isArray(symbols)) return;
    if (symbols.length>8192) return;
    const stack = [...symbols];
    let visited = 0;
    const before = (a,b)=>a.line<b.line || a.line===b.line && a.character<=b.character;
    while (stack.length && ++visited<=8192) {
      const symbol = stack.pop();
      if (!symbol) continue;
      if (Array.isArray(symbol.children)) {
        if (stack.length+symbol.children.length>8192) return;
        stack.push(...symbol.children);
      }
      if (![vscode.SymbolKind.Method,vscode.SymbolKind.Function].includes(symbol.kind)) continue;
      const range = symbol.range, selection = symbol.selectionRange;
      if (!range || !selection || ![range.start,range.end,selection.start,selection.end].every(p=>validPosition(document,p))) continue;
      if (selection.start.line!==selection.end.line || !before(range.start,selection.start)
          || !before(selection.end,range.end) || !before(selection.start,position)
          || !before(position,selection.end) || position.character===selection.end.character) continue;
      const name = document.lineAt(selection.start.line).text.slice(selection.start.character,selection.end.character);
      if (!name || Buffer.byteLength(name)>128) continue;
      const point = value=>offsetFirstLine(value,firstLineOffset);
      return {name,range:{start:point(range.start),end:point(range.end)},
        selection:{start:point(selection.start),end:point(selection.end)}};
    }
  }
  async function query(request) {
    if (disposed) throw new Error('Editor sharing stopped');
    if (!['definition','references','dependency-definition','dependency-references'].includes(request.method)) throw new Error('Unsupported editor operation');
    const dependency = request.method.startsWith('dependency-');
    const method = dependency?request.method.slice('dependency-'.length):request.method;
    const archive = request.archiveBinary !== undefined;
    if (typeof request.path !== 'string') throw new Error('Invalid editor source path');
    if (archive) {
      if (!dependency || !path.isAbsolute(request.path) || typeof request.archiveBinary !== 'string'
          || Buffer.byteLength(request.path)>4096 || !path.isAbsolute(request.archiveBinary)
          || Buffer.byteLength(request.archiveBinary)>4096 || typeof request.providerUri !== 'string'
          || Buffer.byteLength(request.providerUri)>16*1024) throw new Error('Invalid Java archive source request');
    } else if (dependency) {
      const rust = !within(root,request.path) && path.extname(request.path)==='.rs';
      if (!path.isAbsolute(request.path) || (!rust && !goDependency(root,request.path) && !installedPackageSource(root,request.path))) {
        throw new Error('Dependency queries require captured Rust, Go or installed package source');
      }
    } else if (request.path.includes('\\') || path.isAbsolute(request.path)
        || request.path.split('/').some(part=>!part || part === '.' || part === '..')) throw new Error('Invalid editor source path');
    if (typeof request.text !== 'string' || Buffer.byteLength(request.text) > FILE_BYTES) throw new Error('Editor source exceeds allowance');
    const file = dependency?request.path:path.join(root,request.path);
    if ((!dependency && !within(root,file)) || await fs.realpath(file) !== file) throw new Error('Editor source path escapes the workspace or uses a symlink');
    const before = epoch;
    await clean();
    let uri = vscode.Uri.file(dependency?file:path.join(editorRoot,request.path));
    if (archive) {
      uri = vscode.Uri.parse(request.providerUri,true);
      if (!isJavaArchive(uri)) throw new Error('Invalid Java archive source URI');
    } else if (request.providerUri !== undefined) {
      if (!dependency || !installedPackageSource(root,file) || typeof request.providerUri !== 'string') {
        throw new Error('Invalid package resolution path');
      }
      uri = vscode.Uri.parse(request.providerUri, true);
      if (uri.scheme !== 'file'
          || (!inInstallation(root,uri.fsPath) && !inInstallation(editorRoot,uri.fsPath))
          || await fs.realpath(uri.fsPath).catch(()=>null) !== file) {
        throw new Error('Package resolution path changed; reopen it from its caller');
      }
    }
    const document = await vscode.workspace.openTextDocument(uri);
    let source;
    if (archive) await verifyJavaDocument(vscode,document,request,request.text);
    else source = await verifyDocument(document,file);
    if ((source?.text ?? document.getText()) !== request.text) throw new Error('Editor query differs from captured source');
    const point = offsetFirstLine(request.position,-(source?.firstLineOffset ?? 0));
    if (!validPosition(document,point)) throw new Error('Invalid editor source position');
    const position = new vscode.Position(point.line,point.character);
    const command = method === 'definition' ? 'vscode.executeDefinitionProvider' : 'vscode.executeReferenceProvider';
    const raw = await vscode.commands.executeCommand(command,uri,position);
    if (!Array.isArray(raw)) throw new Error('No language provider answered the editor request');
    if (raw.length > 256) throw new Error('Editor result exceeds location allowance');
    const locations = [];
    const seen = new Set();
    let outside = 0;
    let bytes = 0;
    const archiveDocuments = new Map();
    const witnesses = [archive ? {doc:document,archive:request,text:request.text} :
      {doc:document,file,source,alias:request.providerUri === undefined ? undefined : uri.fsPath}];
    for (const location of raw) {
      const target = location.targetUri || location.uri;
      const start = (location.targetSelectionRange || location.targetRange || location.range)?.start;
      if (!target || !start) throw new Error('Invalid editor location');
      if (document.languageId === 'java' && isJavaArchive(target)) {
        const uri = target.toString();
        const key = `${uri}:${start.line}:${start.character}`;
        if ((method === 'references' && archive && uri === request.providerUri
              && start.line === position.line && start.character === position.character) || seen.has(key)) continue;
        seen.add(key);
        if (!archiveDocuments.has(uri)) {
          if (archiveDocuments.size >= ARCHIVES_PER_LOOKUP) {outside++; continue;}
          const attachment = await javaAttachment(vscode,target);
          archiveDocuments.set(uri,null);
          if (attachment) {
            const doc = await vscode.workspace.openTextDocument(target);
            if (doc.isDirty || doc.languageId !== 'java') throw new Error('Invalid Java archive target document');
            const text = doc.getText();
            const size = Buffer.byteLength(text);
            if (size <= 2*1024*1024) {
              const witness = {doc,archive:attachment,text,size};
              archiveDocuments.set(uri,witness);
              witnesses.push(witness);
            }
          }
        }
        const matched = archiveDocuments.get(uri);
        if (!matched) {outside++; continue;}
        const {doc,archive:attachment,text,size} = matched;
        if (!validPosition(doc,start)) throw new Error('Invalid Java archive target position');
        bytes += size;
        if (bytes > 8*1024*1024) throw new Error('Editor target text exceeds allowance');
        locations.push({...attachment,text,position:{line:start.line,character:start.character}});
        continue;
      }
      if (target.scheme !== 'file') {outside++; continue;}
      if (!within(root,target.fsPath) && !within(editorRoot,target.fsPath) && path.extname(target.fsPath)!=='.rs' && !goDependency(root,target.fsPath)) {outside++;continue;}
      const packageAlias = inInstallation(root,target.fsPath) || inInstallation(editorRoot,target.fsPath);
      const canonical = await fs.realpath(target.fsPath).catch(error=>{
        if (packageAlias && ['ENOENT','ENOTDIR'].includes(error.code)) return null;
        throw error;
      });
      if (!canonical) {outside++; continue;}
      const external = !within(root,canonical);
      const installed = installedPackageSource(root,canonical);
      if (packageAlias && !installed) {outside++; continue;}
      if (external && path.extname(canonical)!=='.rs' && !goDependency(root,canonical)) {outside++; continue;}
      if (!external && !installed) {
        const editorPath = path.join(editorRoot,path.relative(root,canonical));
        if (target.fsPath !== canonical && target.fsPath !== editorPath) throw new Error('Editor target path uses a symlink');
      }
      if (method === 'references' && canonical === file
          && start.line === position.line && start.character === position.character) continue;
      const key = `${canonical}:${start.line}:${start.character}`;
      if (seen.has(key)) continue;
      seen.add(key);
      const doc = await vscode.workspace.openTextDocument(target);
      if (!validPosition(doc,start)) throw new Error('Invalid editor target position');
      const targetSource = await verifyDocument(doc,canonical);
      const {text,firstLineOffset} = targetSource;
      const size = Buffer.byteLength(text);
      bytes += size;
      if (size > FILE_BYTES || bytes > 8 * 1024 * 1024) throw new Error('Editor target text exceeds allowance');
      const declaration = external && method==='definition' && doc.languageId==='rust' ? await functionRange(doc,start,firstLineOffset):undefined;
      locations.push({path:canonical,position:offsetFirstLine(start,firstLineOffset),text,
        ...(declaration?{declaration}:{}), ...(installed?{providerUri:target.toString()}:{})});
      const alias = installed || (goDependency(root,canonical) && target.fsPath !== canonical);
      witnesses.push({doc,file:canonical,source:targetSource,alias:alias?target.fsPath:undefined});
    }
    await clean();
    for (const witness of witnesses) {
      if (witness.archive) {
        await verifyJavaDocument(vscode,witness.doc,witness.archive,witness.text);
        continue;
      }
      if (witness.alias && await fs.realpath(witness.alias).catch(()=>null) !== witness.file) {
        throw new Error('Package resolution path changed during editor analysis');
      }
      await verifyDocument(witness.doc,witness.file,witness.source);
    }
    if (before !== epoch || disposed) throw new Error('Editor workspace or configuration changed during analysis; retry navigation');
    return {epoch,locations,outside};
  }
  return {query,dispose(){disposed=true;for(const subscription of subscriptions) subscription.dispose();}};
}

module.exports = {createProvider,savedSource};
