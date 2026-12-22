import { responsibilityLibrary } from '/service-responsibilities.js';
import { supportsRelationships } from '/service-relationships.js';
import { componentMap } from '/service-components.js';
import {sourceRoot as root} from '/service-source.js';

// A choice belongs to one reader, role, configuration and capture. The map stays mounted.
const get = name => document.getElementById('impl-' + name);
const displayName = item => item.name + (item.name_truncated ? '…' : '');
const position = item => item.path + ' · line ' + item.line + ' · byte ' + (item.column + 1);
const label = item => item.entity ? displayName(item) + ' · ' + position(item) : item.path;
const sourcePath = item => item.file ? label(item) : item.path === '.' ? 'Workspace root' : item.path + '/';
export function sourceSummary(items, label='Saved source') {
  if (!items?.length) return '';
  return label + ' · ' + sourcePath(items[0]) + (items.length>1 ? ' + ' + (items.length-1) + ' more' : '');
}
const key = item => item.entity ?? item.file ?? 'folder:' + item.path;
export function suggestedSource(node) {
  if (node.suggest_file) return [{type:'file',...node.source,reason:node.root_reason}];
  return node.root ? [{type:'folder',path:node.root,reason:node.root_reason}] : [];
}
function evidence(item) {
  if (item.entity) return item.kind + (item.kind_truncated ? '…' : '') + ' · ' + item.language;
  const reason = [item.purpose,item.reason ?? item.target ?? item.language ?? 'Captured folder'].filter(Boolean).join(' · ');
  return item.encoding === 'unsupported' ? reason + ' · Unsupported encoding' : reason;
}

function participants(view, role, provider) {
  const relations = new Set(provider.relations.filter(r => r.implementation).map(r => r.id));
  const matches = new Map();
  for (const link of view.map.links) {
    if (link.from === role && relations.has(link.kind)) matches.set(link.to, link);
  }
  return matches;
}

export function implementationPicker({transport, qualifiedName, preview, openPeer, explore, readPage, relationships, onChange, focusWorkload}) {
  const dialog = document.getElementById('implementation');
  const confirm = get('confirm');
  iconButton(get('prev'),'previous','Previous');
  iconButton(get('next'),'next','Next');
  const input = get('search');
  const results = get('results');
  const kinds = [...get('kinds').children];
  const choices = new Map();
  const entryPoints = new Map();
  const groups = new Map();
  const plans = responsibilityLibrary(groups);
  const configurations = new WeakMap();
  let sequence = 0, host, capture, temporary;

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
        if (!bindings) writeSources();
      },
    };
  }

  function assign(view,id,bindings,items) {
    if (capture!==view.snapshot) throw new Error('Choose source again for the current capture.');
    const key=choiceKey(view,id,bindings);
    const saved=items.length ? [...items] : undefined;
    const entry=entryPoints.get(key);
    if (entry && entry.roots!==JSON.stringify(items.map(root))) entryPoints.delete(key);
    if (saved) choices.set(key,saved);
    else choices.delete(key);
    if (!bindings) storeSource(key,saved);
    onChange(id,saved,!!saved && !stored.has(key));
    return saved;
  }

  // Source assignments survive a reload independently of the map's position.
  // The fourth key component identifies a temporary variables file.
  const permanent = entries => [...entries].filter(([key])=>JSON.parse(key)[3] == null);
  const stored = new Map();
  const storageKey = 'vizzi.architecture.sources.v1';
  const limit = 512 * 1024;
  function loadSources(stream, snapshot) {
    if (host===stream && capture===snapshot) return;
    host=stream;
    capture=snapshot;
    choices.clear();
    entryPoints.clear();
    stored.clear();
    try {
      const text=sessionStorage.getItem(storageKey);
      if (!text || text.length>limit) return;
      const record=JSON.parse(text);
      if (record.host!==host || record.capture!==capture) {
        sessionStorage.removeItem(storageKey);
        return;
      }
      for (const [id,items] of permanent(record.choices)) {
        if (Array.isArray(items) && items.length && items.length<=16 &&
            items.every(item=>typeof item?.path==='string')) {
          choices.set(id,items);
          stored.set(id,items);
        }
      }
      for (const [key,entry] of permanent(record.entryPoints??[])) {
        if (Number.isSafeInteger(entry?.offset) && entry.offset>=0 && typeof entry.identity==='string') entryPoints.set(key,entry);
      }
    } catch { choices.clear(); stored.clear(); entryPoints.clear(); }
  }

  function writeSources() {
    try {
      const record={host,capture,choices:[...stored]};
      const entries=permanent(entryPoints);
      if (entries.length) {
        const text=JSON.stringify({...record,entryPoints:entries});
        // An optional navigation preference must never displace a saved link.
        if (text.length<=limit) {
          try {sessionStorage.setItem(storageKey,text);return true;} catch { /* Retry with links only. */ }
        }
      }
      const text=JSON.stringify(record);
      if (text.length>limit) return false;
      if (stored.size) sessionStorage.setItem(storageKey,text);
      else sessionStorage.removeItem(storageKey);
      return true;
    } catch { return false; }
  }

  function storeSource(id,items) {
    const replacing=stored.delete(id);
    if (items) stored.set(id,items);
    if (writeSources()) return;
    // Keep other saved roles if this selection exceeds the storage budget.
    stored.delete(id);
    if (replacing) writeSources();
  }

  // Several roles can deliberately point at the same file. Reuse the native
  // grouping request for identical selections without combining their identities.
  async function associations(view,bindings,source) {
    if (!view || view.snapshot!==source.snapshot) throw new Error('Architecture is showing another capture. Refresh deliberately to change captures.');
    const results=[], queried=new Map();
    let incomplete=false;
    const {file,version,entity,line,column}=source;
    const scopes=Object.keys(view.map?.nodes ?? {}).map(id=>({id,selected:selectionFor(view,id,bindings)}));
    if (temporary?.view===view && dialog.open) scopes.push(temporary);
    for (const {id,selected,transient} of scopes) {
      if (!selected || !selected.some(item=>item.file ? item.file===file : item.path==='.' || source.path?.startsWith(item.path+'/'))) continue;
      const roots=selected.map(root);
      const key=JSON.stringify(roots);
      if (!queried.has(key)) {
        try {
          const page=await transport('/api/architecture/components',{method:'POST',headers:{'Content-Type':'application/json'},
            body:JSON.stringify({snapshot:view.snapshot,roots,detail:{kind:'locations',file,version,entity,line,column}})});
          if(page.snapshot!==view.snapshot)throw new Error('Source location is from another capture.');
          queried.set(key,page.items);
        } catch(error) {
          if(error.status===409) throw error;
          incomplete=true;
          queried.set(key,[]);
        }
      }
      for(const match of queried.get(key)){
        const name=qualifiedName(id);
        const label=[name,match.label,match.root,transient && 'Temporary search folder'].filter(Boolean).join(' · ');
        results.push({id,selected,view,match,transient,label});
      }
    }
    return {results,incomplete};
  }

  function inspect(view, origin, bindings, jump, previewSuggested = false, destination) {
    if (origin == null || !Object.hasOwn(view.map?.nodes ?? {},origin)) return;
    const trace = jump?.resolve ? jump : null;
    const provider = view.providers.find(p => p.id === view.provider);
    const chooseImplementation = !jump || trace?.start.kind === 'server';
    const paged = chooseImplementation && view.index && provider.relations.some(r => r.implementation);
    let candidates = !view.index ? participants(view, origin, provider) : new Map();
    let rolePage;
    const context = [
      trace?.route, provider.label, view.selected.label,
      view.overlay?.label, bindings?.name,
    ];
    const title = document.getElementById('implementation-title');
    title.textContent = 'Choose a workload for ' + qualifiedName(origin);
    get('purpose').hidden = true;
    get('context').textContent = [...context.filter(Boolean), 'Capture ' + capture.slice(0,8)].join(' · ');

    let roleKey, saved, selection, editing, kind, request, source, timer, page, within, current;
    let disposeMap, role, original, returnFocus;
    const toggle = get('toggle-map');
    function changed() {
      return editing && (selection.length || choices.has(roleKey)) &&
        (selection.length!==original.length || selection.some((item,i)=>key(item)!==original[i]));
    }
    function sourceHeading() {
      title.textContent = (editing ? 'Choose source for ' : 'Source · ') + qualifiedName(origin);
      get('purpose').hidden = false;
      get('purpose').textContent = editing ? 'Select the code that belongs to this service.'
        : 'Follow calls to see what a command or request handler might do.';
      get('entries').hidden = get('exits').hidden = editing;
      get('hint').hidden = !editing;
      get('role').textContent = role !== origin ? qualifiedName(role) : '';
      const assigned = choices.has(roleKey);
      const state = get('state');
      dialog.toggleAttribute('data-draft',!!changed());
      if (editing) {
        state.textContent = changed() ? 'Unsaved changes' :
          assigned ? 'Saved source' : selection.length ? 'Detected source' : 'Select source';
      } else if (saved !== choices.get(roleKey)) {
        state.textContent = 'Temporary preview';
      } else {
        state.textContent = stored.has(roleKey) ? 'Saved in this tab' : 'Saved until reload';
      }
      const apply=get('apply');
      apply.hidden = !editing;
      get('save').hidden = editing || !previewSuggested || assigned;
      apply.disabled = !selection.length && !assigned;
      apply.textContent = !selection.length && assigned ? 'Clear saved source' : 'Save & view code';
    }
    function returnToSource() {
      temporary=null;
      disposeMap?.();
      disposeMap = null;
      get('map').hidden = true;
      dialog.querySelector('.impl-layout').hidden = false;
      toggle.textContent = 'Component map';
    }
    function openMap(startOn) {
      returnFocus = startOn ? get(startOn) : toggle;
      const task = startOn==='entries' ? 'Follow calls' : startOn==='exits' ? 'Find exits' : 'Component map';
      title.textContent = task + ' · ' + qualifiedName(origin);
      get('purpose').hidden = !startOn;
      get('purpose').textContent = startOn==='entries'
        ? 'Inspect possible calls in the selected code.'
        : 'Select a request, write or call to trace what led to it.';
      get('save').hidden = get('entries').hidden = get('exits').hidden = true;
      get('map').classList.toggle('direct',!!startOn);
      get('map').hidden = false;
      dialog.querySelector('.impl-layout').hidden = true;
      toggle.textContent = 'Back to source';
      const addresses = view.map.links.filter(link => link.from === role && link.lookup);
      if (saved && saved!==choices.get(roleKey)) {
        temporary={id:role,view,selected:saved,transient:true};
      }
      disposeMap = componentMap(get('map'), {
        transport, preview, displayName, position, snapshot:capture, roots:selection.map(root),
        addresses, qualifiedName,explore,jump,startOn, nextAction:startOn ? get('continue') : null,
        book:plans(roleKey,selection.map(root),capture),
        relationships:supportsRelationships(view) ? (site,mode)=>relationships({target:role,site,mode,roots:selection.length===1 && !selection[0].file?
          {[role]:selection[0].path}:undefined}) : null,
        openPeer(link,site) {
          dialog.close();
          openPeer(view,link,site);
        },
      });
      jump=null;
      if (startOn) toggle.focus({preventScroll:true});
    }
    toggle.onclick = () => {
      if (!disposeMap) return openMap();
      returnToSource();
      sourceHeading();
      returnFocus.focus({preventScroll:true});
    };
    get('entries').onclick = () => openMap('entries');
    get('exits').onclick = () => openMap('exits');
    function clearPreview() {
      source?.abort();
      current = null;
      get('preview').replaceChildren();
    }
    function cancel() {
      returnToSource();
      clearTimeout(timer);
      request?.abort();
      clearPreview();
    }

    async function chooseRole(id) {
      if (destination==='workload' && id!==origin) {
        dialog.close();
        focusWorkload(id);
        return;
      }
      role = id;
      roleKey = choiceKey(view,id,bindings);
      if (trace) {
        get('body').hidden = get('switch').hidden = true;
        get('roles').hidden = false;
        get('roles').textContent = 'Checking the selected source…';
        request = new AbortController();
        const {signal} = request;
        try {
          const selection = await trace.resolve(id,signal);
          if (signal.aborted) return;
          jump={...trace,selection};
        } catch(error) {
          if (!signal.aborted) get('roles').textContent=error.message;
          return;
        }
      }
      saved = jump?.selection ?? choices.get(roleKey);
      get('switch').hidden = !candidates.size;
      get('roles').hidden = true;
      get('body').hidden = false;
      const node = view.map.nodes[id];
      const initial = suggestedSource(node);
      // Previewing a build folder should not assign it to this service.
      if (previewSuggested && !saved && id === origin && initial.length) saved = initial;
      setMode(!saved, saved ?? initial);
      if (jump || (saved && ['exits','components'].includes(destination))) openMap(destination==='exits'?'exits':undefined);
      else if (dialog.open) input.focus();
    }

    async function loadCandidates(offset) {
      cancel();
      const list = get('roles');
      get('switch').hidden = get('body').hidden = true;
      list.hidden = false;
      list.textContent = 'Checking matching roles…';
      request = new AbortController();
      const {signal} = request;
      try {
        const page = await readPage({kind:'implementations', focus:origin, offset, filter:'all', hidden:[]},signal);
        if (signal.aborted || !dialog.open) return;
        if (page.focus !== origin || (page.total && !page.items.length)) {
          throw new Error('The role selection has changed. Refresh Architecture.');
        }
        rolePage = {...page, offset};
        candidates = new Map(page.items.map(link => [link.to, link]));
        startSelection(page.total);
      } catch (error) {
        if (!signal.aborted && dialog.open) {
          list.replaceChildren(element('p','',error.message),
            action('Retry matching roles','Retry',()=>loadCandidates(offset)));
        }
      }
    }

    function chooseCandidate() {
      cancel();
      editing = false;
      dialog.removeAttribute('data-draft');
      get('purpose').hidden = true;
      title.textContent = 'Choose a workload for ' + qualifiedName(origin);
      get('switch').hidden = get('body').hidden = true;
      get('roles').hidden = false;
      get('roles').replaceChildren(element('strong', '', 'Choose a matching workload'));
      for (const [id, link] of candidates) {
        const name = qualifiedName(id);
        const button = action('Inspect ' + name, name, () => chooseRole(id));
        button.append(element('small', '', link.label + ' · ' + link.source.path + ' · line ' + link.source.line));
        const summary=sourceSummary(choices.get(choiceKey(view,id,bindings)));
        if (summary) button.append(element('small','',summary));
        get('roles').append(button);
      }
      if (rolePage && rolePage.total > candidates.size) {
        const {offset,previous,next,total} = rolePage;
        const controls = element('div','catalog-actions');
        controls.append(element('small','',(offset+1)+'–'+(offset+candidates.size)+' of '+total));
        if (offset) controls.append(pageAction('Previous matching roles','previous',()=>loadCandidates(previous)));
        if (next!=null) controls.append(pageAction('Next matching roles','next',()=>loadCandidates(next)));
        get('roles').append(controls);
      }
      if (dialog.open) get('roles').querySelector('button').focus();
    }

    function startSelection(total) {
      if (trace?.start.kind === 'server' && total === 1) chooseRole(candidates.keys().next().value);
      else if (chooseImplementation && total) chooseCandidate();
      else chooseRole(origin);
    }

    function setMode(edit, items) {
      editing = edit;
      within = null;
      selection = [...items];
      original = items.map(key);
      get('edit').hidden = edit;
      toggle.hidden = edit;
      get('cancel').hidden = !edit || !saved;
      kinds[0].hidden = !edit;
      renderSelection();
      changeKind(edit ? 'folders' : items.every(item => item.entity) ? 'declarations' : 'files');
    }

    function renderSelection() {
      const roots = get('roots');
      roots.replaceChildren();
      if (!selection.length) roots.append(element('span', '', 'Add a folder, file or declaration to begin.'));
      for (const item of selection) {
        const chip = element('div','impl-chip');
        chip.append(element('strong','',label(item)),element('small','',evidence(item)));
        if (editing) chip.append(action('Remove ' + label(item), '×', () => {
          selection = selection.filter(entry => key(entry) !== key(item));
          updateSelection(item);
        }));
        roots.append(chip);
      }
      sourceHeading();
      if (editing && kind === 'folders') folderHint();
    }

    function updateSelection(item) {
      renderSelection();
      if (page) renderRows();
      const row = [...results.children].find(node => node.dataset.key === key(item));
      (row?.querySelector('button:enabled') ?? input).focus({preventScroll:true});
    }

    function show(item, button, origin) {
      clearPreview();
      current = key(item);
      for (const row of results.children) row.classList.toggle('current', row.contains(button));
      if (item.encoding === 'unsupported') {
        get('preview').append(element('strong', '', item.path),
          element('p', '', 'Source is not UTF-8. Text preview is unavailable.'));
        return;
      }
      source = new AbortController();
      if(item.evidence?.length){
        const bar=element('div','origin-sites');
        for(const evidence of [{label:'Entry point',site:item},...item.evidence]){
          const {label,site}=evidence;
          const title=label+' · '+site.path+' · line '+site.line;
          const tab=action(title,title,()=>show(item,button,site===item?null:evidence));
          tab.setAttribute('aria-pressed',(origin?.site??item)===site);
          bar.append(tab);
        }
        get('preview').append(bar);
      }
      get('preview').append(preview(origin?.label ?? (item.entity ? displayName(item) : item.language), origin?.site??item, source.signal));
    }

    function renderRows() {
      const scroll = results.scrollTop;
      results.replaceChildren();
      for (const item of page.items) {
        const row = element('div','impl-row');
        const name = label(item);
        row.dataset.key = key(item);
        row.classList.toggle('current', current === key(item));
        const text = item.type === 'folder' ? action('Browse ' + name, '', () => {
          within = item;
          changeKind('files');
          input.focus();
        }) : action('Preview ' + name, '', event => show(item, event.currentTarget));
        text.className = 'impl-name';
        text.append(element('strong', '', item.entity ? displayName(item) : (item.path === '.' ? 'Workspace root' : item.path)));
        if (item.entity) text.append(element('span','',position(item)));
        if (item.type!=='folder') text.append(element('small','',evidence(item)));
        row.append(text);
        if (editing) {
          const added = selection.some(entry => key(entry) === key(item));
          const plus = action((added?'Deselect ':'Add ') + name, added ? '✓' : '+', () => {
            if (added) selection = selection.filter(entry=>key(entry)!==key(item));
            else selection.push(item);
            updateSelection(item);
          });
          plus.className = 'impl-include-item';
          plus.setAttribute('aria-pressed',added);
          plus.title = (added?'Remove from selection · ':'Add to selection · ') + name;
          plus.disabled = !added && selection.length >= 16;
          row.prepend(plus);
          if (selection.length && (!added || selection.length > 1)) {
            const only=action('Use only ' + name, 'Use only', () => {
              selection = [item];
              updateSelection(item);
            });
            only.className='impl-only';
            row.append(only);
          }
        }
        results.append(row);
      }
      results.scrollTop = scroll;
    }

    function folderHint() {
      const node = view.map.nodes[role];
      if (!selection.length && !node.root && !node.suggest_file) {
        get('hint').textContent = 'No source folder suggested for ' + qualifiedName(role) + '. ' +
          (view.provider === 'compose' ? 'An image may come from another repository. ' : '') +
          'Add a folder only if it contains this service’s code.';
      } else {
        get('hint').textContent = 'Select a name to browse. Use + to include a whole folder.';
      }
    }

    function previewDeclaration() {
      const node = view.map.nodes[role];
      if (!node.source) return;
      source = new AbortController();
      get('preview').append(preview('Declaration',node.source,source.signal));
    }

    function changeKind(next) {
      kind = next;
      get('include').hidden=kind!=='targets';
      get('support').checked=false;
      if (kind === 'folders') within = null;
      get('within').hidden = !within;
      get('within').querySelector('strong').textContent = within?.path ?? '';
      input.value = '';
      input.placeholder = kind === 'declarations' ? 'Filter by name or path' : 'Filter by path';
      for (const tab of kinds) tab.setAttribute('aria-pressed',tab.dataset.kind === kind);
      const hints = {
        targets:'Entry files contain startup code or a declared binary.',
        files:'Select a name to preview the file. Use + to include it.',
        declarations:'Choose a named function, class or type to narrow the selection.',
      };
      if (editing && kind === 'folders') folderHint();
      else get('hint').textContent = hints[kind] ?? '';
      search();
    }

    function search(offset = 0, delay = 0) {
      cancel();
      if (editing && kind === 'folders' && offset === 0 && !input.value) previewDeclaration();
      page = null;
      results.replaceChildren();
      get('coverage').textContent = '';
      get('prev').hidden = get('next').hidden = true;
      get('status').textContent = 'Reading captured source…';
      request = new AbortController();
      const {signal} = request;
      const query = {snapshot:capture, kind, offset, filter:input.value.trim(),
        include_support:kind==='targets' && get('support').checked,
        roots: editing ? (within ? [root(within)] : []) : selection.map(root)};
      timer = setTimeout(async () => {
        try {
          const response = await transport('/api/architecture/sources', {
            method:'POST', headers:{'Content-Type':'application/json'}, body:JSON.stringify(query), signal,
          });
          if (signal.aborted) return;
          if (response.snapshot !== capture) throw new Error('Source belongs to another capture. Refresh Architecture.');
          page = response;
          const {files, partial, unavailable, matching, next, items} = page;
          get('coverage').textContent = [
            editing ? (within ? 'Folder' : 'Workspace') : 'Selection', files + (files === 1 ? ' source file' : ' source files'),
            partial && partial + ' with partial syntax', unavailable && unavailable + ' without syntax',
            response.hidden_support && response.hidden_support+' support targets hidden',
            response.target_omissions && response.target_omissions+' manifest omissions',
          ].filter(Boolean).join(' · ');
          get('status').textContent = matching ? (offset+1) + '–' + (offset+items.length) + ' of ' + matching
            : 'No matching ' + kind + (kind === 'targets' ? '. Try Files or Declarations.' : '.');
          get('prev').hidden = !offset;
          get('next').hidden = next == null;
          get('prev').onclick = () => { search(response.previous); input.focus(); };
          get('next').onclick = () => { search(next); input.focus(); };
          renderRows();
          results.scrollTop = 0;
          if (kind !== 'folders' && items.length && (!editing || items.length === 1)) {
            show(items[0], results.querySelector('button'));
          }
        } catch (error) {
          if (!signal.aborted) get('status').textContent = error.message;
        }
      }, delay);
    }

    function saveSource() {
      saved=assign(view,role,bindings,selection);
      temporary=null;
    }
    function leave(proceed) {
      if (!changed()) return proceed();
      const clear = !selection.length;
      get('question').textContent = (clear ? 'Clear saved source for ' : 'Save source for ') + qualifiedName(role) + '?';
      get('pending').textContent = (clear ? choices.get(roleKey) : selection).map(sourcePath).join('\n');
      confirm.querySelector('[value=save]').textContent = clear ? 'Clear saved source' : 'Save source';
      confirm.returnValue = 'edit';
      confirm.onclose = () => {
        if (!dialog.open) return;
        if (confirm.returnValue==='save') saveSource();
        else if (confirm.returnValue!=='discard') return;
        proceed();
      };
      confirm.showModal();
    }
    get('switch').onclick = () => leave(chooseCandidate);
    get('close').onclick = () => leave(()=>dialog.close());
    dialog.oncancel = event => {
      event.preventDefault();
      leave(()=>dialog.close());
    };
    get('all').onclick = () => { changeKind('folders'); input.focus(); };
    for (const button of kinds) button.onclick = () => changeKind(button.dataset.kind);
    input.oninput = () => search(0, 160);
    get('support').onchange=()=>search();
    get('edit').onclick = () => { setMode(true, selection); input.focus(); };
    get('cancel').onclick = () => setMode(false, saved);
    get('save').onclick = () => {
      saveSource();
      sourceHeading();
      get('entries').focus();
    };
    get('apply').onclick = () => {
      saveSource();
      if (!saved) return dialog.close();
      setMode(false, saved);
      get('entries').focus();
    };
    dialog.onclose = () => {
      dialog.removeAttribute('data-draft');
      confirm.close();
      cancel();
    };
    if (paged) void loadCandidates(0);
    else startSelection(candidates.size);
    dialog.showModal();
  }
  function positions() {
    return {groups:permanent(groups)};
  }
  function restore(saved) {
    for (const [key,items] of saved.groups) groups.set(key,items);
  }
  return Object.assign(inspect,{associations,selectionFor,entryPreference,assign,loadSources,positions,restore,
    isTemporary:selection=>dialog.open && temporary?.selected===selection});
}
