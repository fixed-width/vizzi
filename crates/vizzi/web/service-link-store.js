import {sourceRoot as root} from '/service-source.js';

// Map links survive a host restart. Entry points refer to ordinals in one
// source capture, so their separate session record expires with that capture.
export function sourceLinkStore(readPage,onChange) {
  const choices = new Map();
  const entryPoints = new Map();
  const configurations = new WeakMap();
  let sequence=0, host, capture, storageKey;
  const observed=new Map();
  const stored=new Set(), needsReview=new Set(), memoryOnly=new Set();

  function choiceKey(view,id,bindings) {
    if (bindings && !configurations.has(bindings)) configurations.set(bindings, ++sequence);
    return JSON.stringify([view.provider,view.selected.id,
      view.overlay?.id,configurations.get(bindings),id]);
  }

  function selectionFor(view,id,bindings) {
    if (view.snapshot!==capture) return;
    return choices.get(choiceKey(view,id,bindings));
  }

  // Remember how the reader entered a role without assigning its suggested
  // source. Entry ordinals are valid only within the exact source selection.
  function entryPreference(view,id,bindings,items) {
    const key=choiceKey(view,id,bindings);
    const roots=JSON.stringify(items.map(root));
    const saved=entryPoints.get(key);
    return {
      previous:saved?.roots===roots ? saved : undefined,
      remember(offset,identity) {
        if (view.snapshot!==capture) return;
        entryPoints.delete(key);
        if (entryPoints.size>=64) entryPoints.delete(entryPoints.keys().next().value);
        entryPoints.set(key,{roots,offset,identity});
        if (!bindings) writeEntries();
      },
    };
  }

  function assign(view,id,bindings,items) {
    if (capture!==view.snapshot) throw new Error('Choose source again for the current capture.');
    const key=choiceKey(view,id,bindings);
    const saved=items.length ? [...items] : undefined;
    const persisted=!bindings && storeSource(view,id,saved);
    const entry=entryPoints.get(key);
    if (entry && entry.roots!==JSON.stringify(items.map(root))) entryPoints.delete(key);
    if (saved) choices.set(key,saved);
    else choices.delete(key);
    needsReview.delete(key);
    if (persisted) {
      memoryOnly.delete(key);
      if(saved)stored.add(key);
      else stored.delete(key);
    } else {
      stored.delete(key);
      memoryOnly.add(key);
    }
    if (!bindings && entry) writeEntries();
    onChange(id,saved,!persisted);
    return saved;
  }

  const permanent = entries => [...entries].filter(([key])=>JSON.parse(key)[3] == null);
  const entryKey = 'vizzi.architecture.entry-points.v1';
  const limit = 512 * 1024;
  function writeEntries() {
    try {
      const entries=permanent(entryPoints);
      const text=JSON.stringify({host,capture,entries});
      if(!entries.length || text.length>limit)sessionStorage.removeItem(entryKey);
      else sessionStorage.setItem(entryKey,text);
    } catch { /* Entry point preferences are optional. */ }
  }

  // Persist identifiers only. The host verifies folder membership, file versions,
  // exact declarations and workload ownership in one request on reopening a map.
  function readLinks() {
    const text=localStorage.getItem(storageKey);
    if (!text) return new Map();
    if(text.length>limit)throw Error('Source links exceed the storage limit.');
    return new Map(JSON.parse(text));
  }
  function storeSource(view,id,items) {
    // Merge changes to other services, but keep a stale editor from blindly
    // overwriting the same service in a second tab.
    let links;
    try {links=readLinks();} catch {return false;}
    if(JSON.stringify(links.get(id))!==observed.get(id)) {
      throw Error('This source link changed in another tab. Reload the map before saving.');
    }
    try {
      if (items) links.set(id,{declaration:view.map.nodes[id].source.file,roots:items.map(root)});
      else links.delete(id);
      const text=JSON.stringify([...links]);
      if(text.length>limit)return false;
      if(links.size)localStorage.setItem(storageKey,text);
      else localStorage.removeItem(storageKey);
      if(items)observed.set(id,JSON.stringify(links.get(id)));
      else observed.delete(id);
      return true;
    } catch { return false; }
  }

  async function loadSources(stream,view,bindings) {
    if(host!==stream || capture!==view.snapshot) {
      host=stream;
      capture=view.snapshot;
      choices.clear();
      entryPoints.clear();
      stored.clear();
      needsReview.clear();
      memoryOnly.clear();
      try {
        const text=sessionStorage.getItem(entryKey);
        if(text && text.length<=limit) {
          const record=JSON.parse(text);
          if(record.host===host && record.capture===capture) {
            for (const [key,entry] of permanent(record.entries)) {
              if (Number.isSafeInteger(entry?.offset) && entry.offset>=0 && typeof entry.identity==='string')entryPoints.set(key,entry);
            }
          }
        }
      } catch {entryPoints.clear();}
    }
    if(bindings || !view.selected || !view.map)return;
    storageKey='vizzi.architecture.links.v1.'+JSON.stringify([view.workspace,view.provider,view.selected.id,view.overlay?.id]);
    observed.clear();
    const ids=Object.keys(view.map.nodes);
    let links;
    try {links=readLinks();} catch {return 'Saved source links could not be read in this browser.';}
    for(const id of ids) {
      const key=choiceKey(view,id);
      if(!memoryOnly.has(key))choices.delete(key);
      stored.delete(key);
      needsReview.delete(key);
    }
    for(const id of links.keys()) {
      observed.set(id,JSON.stringify(links.get(id)));
      if(!Object.hasOwn(view.map.nodes,id) || memoryOnly.has(choiceKey(view,id)))links.delete(id);
    }
    if(!links.size)return;
    let items;
    try {
      const page=await readPage({kind:'source_links',links:Object.fromEntries(links),filter:'all',hidden:[]},new AbortController().signal);
      items=page.items;
    } catch {
      return 'Could not verify saved source links. Reopen the map to try again.';
    }
    let missing=0;
    for(const id of links.keys()) {
      const key=choiceKey(view,id);
      if(!Object.hasOwn(items,id)) {
        needsReview.add(key);
        missing++;
      } else {
        choices.set(key,items[id]);
        stored.add(key);
      }
    }
    if(missing)return 'Some saved source links need review. Open Map tools → Link service sources.';
  }

  return {
    assign,selectionFor,choiceKey,entryPreference,loadSources,permanent,
    persisted:key=>stored.has(key),
    needsReview:key=>needsReview.has(key),
  };
}
