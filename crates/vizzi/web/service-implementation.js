import { responsibilityLibrary } from '/service-responsibilities.js';
import { supportsRelationships } from '/service-relationships.js';
import { componentMap } from '/service-components.js';

// A choice belongs to one reader, role, configuration and capture. The map stays mounted.
const get = name => document.getElementById('impl-' + name);
const displayName = item => item.name + (item.name_truncated ? '…' : '');
const position = item => item.path + ' · line ' + item.line + ' · byte ' + (item.column + 1);
const label = item => item.entity ? displayName(item) + ' · ' + position(item) : item.path;
const key = item => item.entity ?? item.file ?? 'folder:' + item.path;
const root = item => item.file ? {file:item.file, version:item.version, entity:item.entity} : {folder:item.path};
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

export function implementationPicker({transport, qualifiedName, preview, openPeer, explore, readPage, relationships}) {
  const dialog = document.getElementById('implementation');
  const input = get('search');
  const results = get('results');
  const kinds = [...get('kinds').children];
  const choices = new Map();
  const plans = responsibilityLibrary();
  const configurations = new WeakMap();
  let sequence = 0, capture, temporary;

  function choiceKey(view,id,bindings) {
    if (bindings && !configurations.has(bindings)) configurations.set(bindings, ++sequence);
    return JSON.stringify([view.provider,view.selected.id,
      view.overlay?.id,configurations.get(bindings),id]);
  }

  function selectionFor(view,id,bindings) {
    if (view.snapshot!==capture) return;
    return choices.get(choiceKey(view,id,bindings));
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

  function inspect(view, origin, bindings, jump, previewSuggested = false) {
    if (origin == null || !Object.hasOwn(view.map?.nodes ?? {},origin)) return;
    if (capture !== view.snapshot) {
      choices.clear();
      capture = view.snapshot;
    }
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
    document.getElementById('implementation-title').textContent =
      'Implementation · ' + qualifiedName(origin);
    get('context').textContent = [...context.filter(Boolean), 'Capture ' + capture.slice(0,8)].join(' · ');

    let roleKey, saved, selection, editing, kind, request, source, timer, page, within, current;
    let disposeMap, role;
    const toggle = get('toggle-map');
    function returnToSource() {
      temporary=null;
      disposeMap?.();
      disposeMap = null;
      get('map').hidden = true;
      dialog.querySelector('.impl-layout').hidden = false;
      toggle.textContent = 'Component map';
    }
    toggle.onclick = () => {
      if (disposeMap) return returnToSource();
      get('map').hidden = false;
      dialog.querySelector('.impl-layout').hidden = true;
      toggle.textContent = 'Back to source';
      const addresses = view.map.links.filter(link => link.from === role && link.lookup);
      if (saved && saved!==choices.get(roleKey)) {
        temporary={id:role,view,selected:saved,transient:true};
      }
      disposeMap = componentMap(get('map'), {
        transport, preview, displayName, position, snapshot:capture, roots:selection.map(root),
        addresses, qualifiedName,explore,jump,
        book:plans(roleKey,selection.map(root),capture),
        relationships:supportsRelationships(view) ? (site,mode)=>relationships({target:role,site,mode,roots:selection.length===1 && !selection[0].file?
          {[role]:selection[0].path}:undefined}) : null,
        openPeer(link,site) {
          dialog.close();
          openPeer(view,link,site);
        },
      });
      jump=null;
    };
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
      get('role').textContent = qualifiedName(id);
      const node = view.map.nodes[id];
      const folder = node.root;
      const initial = node?.suggest_file
        ? [{type:'file', ...node.source, reason:node.root_reason}]
        : folder ? [{type:'folder', path:folder, reason:node.root_reason}] : [];
      // Previewing a build folder should not assign it to this service.
      if (previewSuggested && !saved && id === origin && initial.length) saved = initial;
      setMode(!saved, saved ?? initial);
      if (jump) toggle.click();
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
      get('switch').hidden = get('body').hidden = true;
      get('roles').hidden = false;
      get('roles').replaceChildren(element('strong', '', 'Choose a matching workload'));
      for (const [id, link] of candidates) {
        const name = qualifiedName(id);
        const button = action('Inspect ' + name, name, () => chooseRole(id));
        button.append(element('small', '', link.label + ' · ' + link.source.path + ' · line ' + link.source.line));
        get('roles').append(button);
      }
      if (rolePage && rolePage.total > candidates.size) {
        const {offset,previous,next,total} = rolePage;
        const controls = element('div','catalog-actions');
        controls.append(element('small','',(offset+1)+'–'+(offset+candidates.size)+' of '+total));
        if (offset) controls.append(action('Previous matching roles','Previous',()=>loadCandidates(previous)));
        if (next!=null) controls.append(action('Next matching roles','Next',()=>loadCandidates(next)));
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
      get('edit').hidden = edit;
      toggle.hidden = edit;
      get('apply').hidden = !edit;
      get('cancel').hidden = !edit || !saved;
      kinds[0].hidden = !edit;
      renderSelection();
      changeKind(edit ? 'folders' : items.every(item => item.entity) ? 'declarations' : 'files');
    }

    function renderSelection() {
      const roots = get('roots');
      roots.replaceChildren();
      if (!selection.length) roots.append(element('span', '', 'Add a folder, target, file or declaration.'));
      for (const item of selection) {
        const chip = element('div','impl-chip');
        chip.append(element('strong','',label(item)),element('small','',evidence(item)));
        if (editing) chip.append(action('Remove ' + label(item), '×', () => {
          selection = selection.filter(entry => key(entry) !== key(item));
          updateSelection(item);
        }));
        roots.append(chip);
      }
      get('apply').disabled = !selection.length;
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
        text.append(element('small','',evidence(item)));
        row.append(text);
        if (editing) {
          const added = selection.some(entry => key(entry) === key(item));
          const plus = action('Add ' + name, added ? 'Added' : 'Add', () => {
            selection.push(item);
            updateSelection(item);
          });
          plus.disabled = added || selection.length >= 16;
          row.append(plus);
          if (selection.length && (!added || selection.length > 1)) {
            row.append(action('Use only ' + name, 'Use only', () => {
              selection = [item];
              updateSelection(item);
            }));
          }
        }
        results.append(row);
      }
      results.scrollTop = scroll;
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
      const targetHint = 'Entry files include startup code and declared binary paths.';
      get('hint').textContent = kind === 'targets' ? targetHint : editing
        ? 'Choose the folders or files that implement this service. You can combine up to 16.'
        : saved !== choices.get(roleKey) ? 'Preview only. Edit the selection to save your source choices.'
        : 'Select a file or declaration to preview its code.';
      search();
    }

    function search(offset = 0, delay = 0) {
      cancel();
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

    get('switch').onclick = chooseCandidate;
    get('all').onclick = () => { changeKind('folders'); input.focus(); };
    for (const button of kinds) button.onclick = () => changeKind(button.dataset.kind);
    input.oninput = () => search(0, 160);
    get('support').onchange=()=>search();
    get('edit').onclick = () => { setMode(true, selection); input.focus(); };
    get('cancel').onclick = () => setMode(false, saved);
    get('apply').onclick = () => {
      saved = [...selection];
      choices.set(roleKey, saved);
      setMode(false, saved);
      input.focus();
    };
    dialog.onclose = cancel;
    if (paged) void loadCandidates(0);
    else startSelection(candidates.size);
    dialog.showModal();
  }
  return Object.assign(inspect,{associations,selectionFor,
    isTemporary:selection=>dialog.open && temporary?.selected===selection});
}
