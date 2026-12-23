import {sourceLinkStore} from '/service-link-store.js';
import { responsibilityLibrary } from '/service-responsibilities.js';
import { supportsRelationships } from '/service-relationships.js';
import { diagramCamera } from '/service-map-controls.js';
import { componentMap } from '/service-components.js';
import { serviceInteractions } from '/service-trace.js';
import {sourceRoot as root, sourceTypes} from '/service-source.js';

// Saved roots are resolved against each capture. Previews and entry points stay separate.
const get = name => document.getElementById('impl-' + name);
const displayName = item => item.name + (item.name_truncated ? '…' : '');
const position = item => item.path + ' · line ' + item.line + ' · byte ' + (item.column + 1);
const label = item => item.entity ? displayName(item) + ' · ' + position(item) : item.path;
export const sourcePath = item => item.file ? label(item) : item.path === '.' ? 'Workspace root' : item.path + '/';
export function sourceSummary(items) {
  if (!items?.length) return '';
  return 'Saved source · ' + sourcePath(items[0]) + (items.length>1 ? ' + ' + (items.length-1) + ' more' : '');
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

// Workload selectors are navigation choices. Only their actual implementations
// can take an assignment. Paged maps carry the same flag in their inventory.
export function workloadSelectors(view,provider) {
  if (view.index) return new Set(Object.keys(view.index.nodes).filter(id=>view.index.nodes[id].has_workloads));
  const relations=new Set(provider.relations.filter(r=>r.implementation).map(r=>r.id));
  return new Set((view.map?.links??[]).filter(link=>relations.has(link.kind)).map(link=>link.from));
}

function participants(view, role, provider) {
  const relations = new Set(provider.relations.filter(r => r.implementation).map(r => r.id));
  const matches = new Map();
  for (const link of view.map.links) {
    if (link.from === role && relations.has(link.kind)) matches.set(link.to, link);
  }
  return matches;
}

export function implementationPicker({transport, qualifiedName, preview, openPeer, explore, readPage, relationships, onChange, focusWorkload, browsePicker, browse, currentCapture}) {
  const dialog = document.getElementById('implementation');
  const confirm = get('confirm');
  const camera=diagramCamera(document.getElementById('component-diagram'),
    document.getElementById('component-zoom'),{fitOnOpen:true});
  iconButton(get('prev'),'previous','Previous');
  iconButton(get('next'),'next','Next');
  const input = get('search');
  const results = get('results');
  const kinds=get('kinds');
  for(const [value,label] of Object.entries(sourceTypes))kinds.add(new Option(label,value));
  const {choiceKey,selectionFor,entryPreference,assign,loadSources,permanent,persisted,needsReview} =
    sourceLinkStore(readPage,onChange);
  const groups=new Map();
  const plans=responsibilityLibrary(groups);
  let temporary,editor,sequence=0;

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
      // Opening a location focuses the service. Multiple matching declarations
      // in a file or a temporary trace should not offer that same destination twice.
      const [match]=queried.get(key);
      if (!match || transient && results.some(result=>result.id===id)) continue;
      const label=[qualifiedName(id),match.root,transient && 'Temporary search folder'].filter(Boolean).join(' · ');
      results.push({id,selected,view,transient,label});
    }
    return {results,incomplete};
  }

  function inspect(view, origin, bindings, {destination, jump, draft}) {
    const capture=view.snapshot;
    const serviceTool=!!jump || destination==='components' || destination==='exits';
    const provider = view.providers.find(p => p.id === view.provider);
    let setup=destination==='setup';
    const selectors=workloadSelectors(view,provider);
    const ids=!serviceTool && destination!=='workload' ? Object.keys(view.map.nodes).filter(id=>!selectors.has(id)) : [];
    const savedItems=id=>selectionFor(view,id,bindings);
    if(setup && !ids.includes(origin)){
      origin=ids.find(id=>!savedItems(id) && view.map.nodes[id].root) ?? ids.find(id=>!savedItems(id)) ?? ids[0];
    }
    if (origin == null || !Object.hasOwn(view.map?.nodes ?? {},origin)) return;
    const multiService=ids.length>1 && ids.includes(origin);
    dialog.toggleAttribute('data-picker',multiService);
    dialog.toggleAttribute('data-service-tool',serviceTool);
    dialog.toggleAttribute('data-setup',setup);
    get('filter-services').value='';
    const trace = jump?.resolve ? jump : null;
    const chooseImplementation = !jump || trace?.start.kind === 'server';
    const paged = chooseImplementation && !setup && view.index && selectors.has(origin);
    let candidates = !view.index ? participants(view, origin, provider) : new Map();
    let rolePage;
    const context = [
      trace?.route, provider.label, view.selected.label,
      view.overlay?.label, bindings?.name,
    ];
    const title = document.getElementById('implementation-title');
    title.textContent = 'Choose a workload for ' + qualifiedName(origin);
    get('purpose').hidden = true;
    get('context').removeAttribute('title');
    const description=[...context.filter(Boolean),'Capture '+capture.slice(0,8)].join(' · ');
    get('context').textContent=description;

    let roleKey, selection, kind, request, source, timer, page, within, current;
    let disposeTool, role, original, roleRead, nextId, previewItem;
    const roster=get('services'), serviceList=get('service-list'), serviceFilter=get('filter-services');
    const nextService=get('next-service');
    function drawRoster(offset) {
      if(!multiService)return;
      const query=serviceFilter.value.trim().toLowerCase();
      const matches=query ? ids.filter(id=>qualifiedName(id).toLowerCase().includes(query)) : ids;
      const start=offset??Math.floor(Math.max(0,matches.indexOf(role))/32)*32;
      let linked=0;
      for(const id of ids)if(savedItems(id))linked++;
      get('progress').textContent=linked+' of '+ids.length+' linked';
      serviceList.replaceChildren();
      for(const id of matches.slice(start,start+32)) {
        const node=view.map.nodes[id];
        const name=qualifiedName(id);
        const values=savedItems(id);
        const missing=needsReview(choiceKey(view,id,bindings));
        const row=action('Set source for '+name,'',()=>{if(role!==id)leave(()=>switchRole(id));});
        row.setAttribute('aria-current',String(role===id));
        const path=values ? sourcePath(values[0])+(values.length>1?' + '+(values.length-1):'')
          : missing?'Review link':node.root?'Detected · '+node.root+'/':'Not linked';
        row.title=name+' · '+path;
        row.append(element('code','',name),element('small','',path));
        row.classList.toggle('linked',!!values);
        row.classList.toggle('review-needed',missing);
        serviceList.append(row);
      }
      if(!matches.length)serviceList.append(element('small','','No matching services'));
      if(matches.length>32){
        const nav=element('div','catalog-actions');
        if(start)nav.append(pageAction('Previous services','previous',()=>drawRoster(start-32)));
        if(start+32<matches.length)nav.append(pageAction('Next services','next',()=>drawRoster(start+32)));
        serviceList.append(nav);
      }
      serviceList.scrollTop=0;
      revealService();
    }
    function revealService(){
      const active=serviceList.querySelector('[aria-current=true]');
      if(active && active.offsetTop+active.offsetHeight>serviceList.clientHeight)serviceList.scrollTop=active.offsetTop;
    }
    serviceFilter.oninput=()=>drawRoster(0);
    function switchRole(id) {
      cancel();
      serviceFilter.value='';
      origin=id;
      setup=true;
      dialog.toggleAttribute('data-setup',true);
      chooseRole(id);
    }
    function pickerControls() {
      roster.hidden=!multiService;
      dialog.toggleAttribute('data-linking',!roster.hidden);
      nextService.hidden=roster.hidden || !nextId;
      nextService.disabled=!selection.length;
      nextService.title=nextId?'Save and continue to '+qualifiedName(nextId):'';
      const browse=get('browse');
      browse.replaceChildren();
      const token=++sequence;
      editor={token,apply(items){
        setSelection(items);
        input.focus();
      }};
      if(view.snapshot===currentCapture() && (window.parent===window || !bindings)){
        browse.append(browsePicker(role,[...selection],token,setup,()=>previewItem));
      }
    }
    nextService.onclick=()=>{
      if(nextId && selection.length && saveSource())switchRole(nextId);
    };
    function changed() {
      return original && (selection.length || savedItems(role)) &&
        (selection.length!==original.length || selection.some((item,i)=>key(item)!==original[i]));
    }
    function sourceHeading() {
      title.textContent = 'Choose source for ' + qualifiedName(role);
      get('purpose').hidden = true;
      get('role').textContent = role !== origin ? qualifiedName(role) : '';
      const assigned=!!savedItems(role);
      const state=get('state');
      dialog.toggleAttribute('data-draft',!!changed());
      const savedState=persisted(roleKey)?'Saved in this browser':'Saved until reload';
      state.textContent = changed() ? 'Unsaved changes' : assigned ? savedState :
        needsReview(roleKey) ? 'Review link' : selection.length ? 'Detected source' : 'Select source';
      const apply=get('apply');
      const removable=assigned || needsReview(roleKey);
      apply.disabled=!selection.length && !removable;
      apply.textContent = !selection.length && removable ? 'Unlink source' : 'Save & close';
      pickerControls();
    }

    function openTool(items) {
      const structure=destination==='components';
      const map=get('map');
      const tool=structure?'Code structure':jump?'Service trace':'Requests, messages & data';
      map.setAttribute('aria-label',tool);
      title.replaceChildren(tool+' · ',
        element('code','',qualifiedName(role)));
      const saved=items===savedItems(role);
      get('context').replaceChildren(saved?'Saved source · ':jump?'Temporary source · ':'Source · ',
        element('code','',items.map(sourcePath).join(', ')));
      get('purpose').hidden=!jump?.route;
      get('purpose').textContent=jump?.route??'';
      map.classList.toggle('direct',!structure);
      map.hidden=false;
      dialog.querySelector('.impl-layout').hidden=true;
      if (!saved) temporary={id:role,view,selected:items,transient:true};
      const addresses=view.map.links.filter(link=>link.from===role && link.lookup);
      const roots=items.map(root);
      const read=async(signal,query={})=>{
        const result=await transport('/api/architecture/components',{
          method:'POST',signal,headers:{'Content-Type':'application/json'},
          body:JSON.stringify({snapshot:capture,roots,peers:addresses.slice(0,128).map(link=>link.lookup),...query}),
        });
        signal.throwIfAborted();
        if (result.snapshot!==capture) throw Error('Evidence belongs to a different capture.');
        return result;
      };
      const options={read,displayName,preview,explore};
      if(structure) {
        disposeTool=componentMap(map,{...options,camera,browse,position,roots,snapshot:capture,transport,
          book:plans(roleKey,roots,capture)});
      } else {
        disposeTool=serviceInteractions(map,{...options,addresses,qualifiedName,jump,
          relationships:supportsRelationships(view) ? (site,mode)=>relationships({target:role,site,mode,
            roots:items.length===1 && !items[0].file?{[role]:items[0].path}:undefined}) : null,
          openPeer(link,site) {
            dialog.close();
            openPeer(view,link,site);
          },
        });
      }
    }
    function clearPreview() {
      source?.abort();
      current = null;
      previewItem=undefined;
      get('preview').replaceChildren();
    }
    function cancel() {
      editor=null;
      original=null;
      temporary=null;
      disposeTool?.();
      disposeTool=null;
      get('map').hidden=true;
      dialog.querySelector('.impl-layout').hidden=false;
      cancelSearch();
    }

    function cancelSearch() {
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
      roleRead?.abort();
      if(view.index && !view.map.nodes[id].source && !trace) {
        editor=null;
        get('body').hidden=true;
        get('roles').hidden=false;
        get('roles').textContent='Reading service declaration…';
        roleRead=new AbortController();
        const {signal}=roleRead;
        try {
          const response=await readPage({kind:'pairs',focus:id,filter:'all',hidden:[]},signal);
          if(signal.aborted || !dialog.open)return;
          if(!response.node?.source)throw Error('Service declaration unavailable.');
          view.map.nodes[id]=response.node;
        } catch(error) {
          if(!signal.aborted)get('roles').replaceChildren(element('p','',error.message),
            action('Retry service','Retry',()=>chooseRole(id)));
          return;
        }
      }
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
      get('switch').hidden = !candidates.size;
      get('roles').hidden = true;
      get('body').hidden = false;
      const items=jump?.selection ?? savedItems(role) ?? suggestedSource(view.map.nodes[id]);
      if(serviceTool) {
        openTool(items);
        return;
      }
      setSelection(items);
      if (draft) {
        selection=draft;
        draft=undefined;
        renderSelection();
      }
      if (dialog.open) input.focus();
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
      dialog.removeAttribute('data-draft');
      get('purpose').hidden = true;
      title.textContent = 'Choose a workload for ' + qualifiedName(origin);
      get('context').textContent=description;
      get('switch').hidden = get('body').hidden = true;
      get('roles').hidden = false;
      get('roles').replaceChildren(element('strong', '', 'Choose a matching workload'));
      for (const [id, link] of candidates) {
        const name = qualifiedName(id);
        const button = action('Inspect ' + name, name, () => chooseRole(id));
        button.append(element('small', '', link.label + ' · ' + link.source.path + ' · line ' + link.source.line));
        const summary=sourceSummary(savedItems(id));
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

    function setSelection(items) {
      within = null;
      if (multiService) {
        const index=ids.indexOf(role);
        nextId=ids.slice(index+1).concat(ids.slice(0,index)).find(id=>!savedItems(id));
      }
      selection = [...items];
      original = items.map(key);
      renderSelection();
      drawRoster();
      changeKind('folders');
    }

    function renderSelection() {
      const roots = get('roots');
      roots.replaceChildren();
      if (!selection.length) roots.append(element('span', '', 'Add a folder, file or declaration to begin.'));
      for (const item of selection) {
        const chip = element('div','impl-chip');
        chip.append(element('code','',sourcePath(item)),element('small','',evidence(item)));
        chip.append(action('Remove ' + label(item), '×', () => {
          selection = selection.filter(entry => key(entry) !== key(item));
          updateSelection(item);
        }));
        roots.append(chip);
      }
      sourceHeading();
      if (kind === 'folders') folderHint();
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
      previewItem=origin?.site??item;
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
        text.append(element('code', '', item.entity ? displayName(item) : (item.path === '.' ? 'Workspace root' : item.path)));
        if (item.entity) text.append(element('span','',position(item)));
        if (item.type!=='folder') text.append(element('small','',evidence(item)));
        row.append(text);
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
      kinds.value=kind;
      const hints = {
        targets:'Entry files contain startup code or a declared binary.',
        files:'Select a name to preview the file. Use + to include it.',
        declarations:'Choose a named function, class or type to narrow the selection.',
      };
      if (kind === 'folders') folderHint();
      else get('hint').textContent = hints[kind] ?? '';
      search();
    }

    function search(offset = 0, delay = 0) {
      cancelSearch();
      if (kind === 'folders' && offset === 0 && !input.value) previewDeclaration();
      page = null;
      results.replaceChildren();
      get('coverage').textContent = '';
      get('prev').hidden = get('next').hidden = true;
      get('status').textContent = 'Reading captured source…';
      request = new AbortController();
      const {signal} = request;
      const query = {snapshot:capture, kind, offset, filter:input.value.trim(),
        include_support:kind==='targets' && get('support').checked,
        roots: within ? [root(within)] : []};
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
            within ? 'Folder' : 'Workspace', files + (files === 1 ? ' source file' : ' source files'),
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
          if (kind !== 'folders' && items.length === 1) {
            show(items[0], results.querySelector('button'));
          }
        } catch (error) {
          if (!signal.aborted) get('status').textContent = error.message;
        }
      }, delay);
    }

    function saveSource() {
      if(view.snapshot!==currentCapture()){
        get('state').textContent='Source changed. Refresh the map before saving.';
        return false;
      }
      try {assign(view,role,bindings,selection);}
      catch(error) {get('state').textContent=error.message;return false;}
      temporary=null;
      return true;
    }
    function leave(proceed) {
      if (!changed()) return proceed();
      const clear = !selection.length;
      get('question').textContent = (clear ? 'Clear saved source for ' : 'Save source for ') + qualifiedName(role) + '?';
      get('pending').textContent = (clear ? savedItems(role) : selection).map(sourcePath).join('\n');
      confirm.querySelector('[value=save]').textContent = clear ? 'Clear saved source' : 'Save source';
      confirm.returnValue = 'edit';
      confirm.onclose = () => {
        if (!dialog.open) return;
        if (confirm.returnValue==='save') {if(!saveSource())return;}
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
    kinds.onchange=()=>changeKind(kinds.value);
    input.oninput = () => search(0, 160);
    get('support').onchange=()=>search();
    get('apply').onclick = () => {if (saveSource()) dialog.close();};
    dialog.onclose = () => {
      editor=null;
      roleRead?.abort();
      dialog.removeAttribute('data-draft');
      dialog.removeAttribute('data-linking');
      serviceList.replaceChildren();
      confirm.close();
      cancel();
    };
    if (paged) void loadCandidates(0);
    else startSelection(candidates.size);
    dialog.showModal();
    if(multiService)revealService();
  }
  function positions() {
    return {groups:permanent(groups)};
  }
  function restore(saved) {
    for (const [key,items] of saved.groups) groups.set(key,items);
  }
  return Object.assign(inspect,{associations,selectionFor,entryPreference,assign,loadSources,positions,restore,
    canAccept:token=>dialog.open && !confirm.open && !get('body').hidden && editor?.token===token,
    applied(token,items){if(dialog.open && editor?.token===token)editor.apply(items);},
    isTemporary:selection=>dialog.open && temporary?.selected===selection});
}
