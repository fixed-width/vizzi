import { editResponsibilities, partition } from '/service-responsibilities.js';
import { overviewLayout } from '/service-overview.js';
import { boundaryLabel, categoryFilter, renderBoundary } from '/service-boundaries.js';
import { operationViewer, declarationAnchor } from '/service-trace.js';

const labels = {
  import:'Import', re_export:'Re-export', include:'Include', require:'Require', module:'Module',
  bound:'Bound call', candidate:'Call candidate', unresolved_call:'Unresolved call',
};
const diagramGroupLimit=18;
const title = edge => labels[edge.kind] + ' × ' + edge.count;
const describe = (count, one, many) => count + ' ' + (count === 1 ? one : many);

function groupDescription(group) {
  if(group.basis==='shared')return 'Shared code';
  if(group.basis==='responsibility')return 'Custom group';
  if(group.basis==='declaration')return group.root;
  return group.explanation;
}

function diagramRoles(groups) {
  const suffixes = groups.map(({basis,label}) => {
    if (['declaration','responsibility','shared'].includes(basis)) return label;
    const separator = basis === 'file' ? /[/]/ : /::|[/.]/;
    return label.split(separator).at(-1) || label;
  });
  const counts = new Map();
  for (const suffix of suffixes) counts.set(suffix,(counts.get(suffix) ?? 0) + 1);
  return groups.map((group,i) => {
    const name = counts.get(suffixes[i]) === 1 ? suffixes[i] : group.label;
    const detail = group.basis==='declaration' && name===group.label ? ''
      : group.qualified===group.label ? groupDescription(group) : group.root;
    return {name,detail,qualified:group.qualified,type:'code'};
  });
}

// One connector per ordered pair. Selecting it reveals all the typed sets of occurrences.
function connections(groups, edges, visible) {
  const pairs = new Map();
  for (const [index, edge] of edges.entries()) {
    if (edge.to == null || !visible(edge)) continue;
    const from = String(edge.from), to = String(edge.to);
    const id = from + '/' + to;
    if (!pairs.has(id)) pairs.set(id, {id,from,to,indices:[],count:0,
      name:groups[from].qualified + ' to ' + groups[to].qualified});
    const pair = pairs.get(id);
    pair.indices.push(index);
    pair.count += edge.count;
    pair.kind = pair.indices.length === 1 ? edge.kind : 'mixed';
    pair.label = (labels[pair.kind] ?? 'Mixed') + ' × ' + pair.count;
  }
  return [...pairs.values()];
}

export function componentMap(root, {camera,snapshot,roots,book,transport,preview,displayName,position,addresses,qualifiedName,openPeer,explore,jump,startOn,nextAction,relationships}) {
  const peers = addresses.slice(0,128).map(link=>link.lookup);
  const get = name => root.querySelector('#component-' + name);
  const diagram = get('diagram'), list = get('groups'), search = get('search');
  const evidence = get('evidence'), status = get('status');
  const modules = root.querySelector('#by-module'), declarations = root.querySelector('#by-declaration');
  const responsibilities=root.querySelector('#by-responsibility');
  const edit=root.querySelector('#edit-responsibilities');
  let custom=false, closeEditor;
  function editor(){
    closeEditor=editResponsibilities({snapshot,roots,book,transport,preview,displayName,position,read,
      commit(data){closeEditor=null;load(false,!!book.saved,data);}});
  }
  const manual=root.querySelector('#manual-grouping');
  manual.onclick=edit.onclick=editor;
  responsibilities.onclick=()=>{
    if (!book.saved || book.saved.snapshot!==snapshot) editor();
    else load(false,true);
  };
  const candidates = get('candidates');
  candidates.checked = true;
  const visibleEdge = edge => candidates.checked || edge.kind !== 'candidate';
  let groups, edges, pairs, visible, roles, active, byDeclaration, compact;
  let loading, detail, fragment;
  let previousCamera, previous, tracePreview;
  function rememberSource(name,item,signal,cache={}) {
    previous={name,item,cache};
    return preview(name,item,signal,cache);
  }
  const operation=operationViewer({panel:get('operation'),evidence,diagram,list,read,displayName,groups:()=>groups,startOn,
    preview(name,item,signal,cache){
      tracePreview={name,item,cache};
      return preview(name,item,signal,cache);
    },
    candidates,addresses,qualifiedName,openPeer,explore,
    centreStep(id){
      previousCamera ??= {active,position:camera.position()};
      select(id,false);
    },
    restoreCamera(){
      tracePreview=null;
      if (!previousCamera || !groups) return;
      active=previousCamera.active;
      draw(previousCamera.position);
      select(active,true);
      previousCamera=null;
    },
  });

  function read(signal, params = {}) {
    return transport('/api/architecture/components', {
      method:'POST', signal, headers:{'Content-Type':'application/json'},
      body:JSON.stringify({snapshot, roots, peers, by_declaration:byDeclaration,
        responsibilities:custom?partition(book.saved.groups):undefined, ...params}),
    }).then(data => {
      if (data.snapshot !== snapshot) throw new Error('Component evidence belongs to a different capture.');
      return data;
    });
  }

  function resetEvidence() {
    operation.close(false);
    nextAction?.replaceChildren();
    detail?.abort();
    fragment?.abort();
    evidence.replaceChildren();
  }

  function draw(position) {
    diagram.replaceChildren();
    visible = compact ? pairs.filter(p => p.from === active || p.to === active).slice(0,12) : pairs;
    const ids = compact ? [...new Set([active,...visible.flatMap(p => [p.from,p.to])])] : Object.keys(groups);
    status.textContent = compact ? 'Focused diagram · ' + describe(groups.length - ids.length,'group','groups') + ' hidden · All groups in list'
      : describe(groups.length,byDeclaration?'declaration':'group',byDeclaration?'declarations':'groups')+
        ' · '+describe(pairs.length,'connection','connections');
    const scaleGraph = drawGraph(diagram,visible,null,id => expand(id,true),pair => {
      expand(pair.from,true,false);
      openPair(pair.indices);
    },roles,(edges,place,points,step,width) => ({
      ...overviewLayout(ids,edges,step,width),origin:active,
    }));
    for (const node of diagram.querySelectorAll('.node')) {
      const group = groups[node.dataset.service];
      node.title = group.qualified + ' · ' + groupDescription(group);
    }
    camera.attach(scaleGraph,position,false);
  }

  function select(id, fromDiagram) {
    const changed = active !== id;
    active = id;
    for (const row of list.children) row.classList.toggle('current',row.dataset.id === id);
    if (changed && compact) draw();
    for (const node of diagram.querySelectorAll('.node')) node.classList.toggle('origin',node.dataset.service === id);
    if (!fromDiagram) {
      const node=diagram.querySelector('.origin')?.getBoundingClientRect();
      const box=diagram.getBoundingClientRect();
      if(node && (node.left<box.left || node.right>box.right || node.top<box.top || node.bottom>box.bottom))camera.center();
    }
  }

  function expand(id, fromDiagram, members = true) {
    const row = list.children[Number(id)];
    if (row.hidden) {
      search.value = '';
      filterList();
    }
    select(id,fromDiagram);
    fillGroup(row, Number(id));
    row.open = true;
    row.querySelector('summary').scrollIntoView({block:'nearest',inline:'nearest'});
    if (members) {
      const group = groups[id];
      openMembers(Number(id),group.declarations ? 'declarations' : 'files');
    }
  }

  function filterList() {
    const term = search.value.trim().toLowerCase();
    for (const row of list.children) {
      const group = groups[row.dataset.id];
      row.hidden = ![group.qualified,group.root,group.explanation].some(value => value.toLowerCase().includes(term));
    }
    const empty = ![...list.children].some(row=>!row.hidden);
    search.setAttribute('aria-description', empty ? 'No matching components' : '');
    list.classList.toggle('no-match',empty);
  }
  search.oninput = filterList;
  function fillGroup(row, index) {
    if (row.childElementCount > 1) return;
    const group = groups[index], id = String(index);
    const basis = element('div','boundary',group.root);
    const counts = element('div','component-counts');
    for (const [kind,one,many] of [['entries','entry point','entry points'],['exits','interaction','interactions'],
      ['files','file','files'],['declarations','declaration','declarations'],['types','type or interface','types & interfaces']]) {
      if (!group[kind]) continue;
      const text = describe(group[kind],one,many);
      const button = action(text + ' in ' + group.qualified,text,() => {
        select(id,false);
        openMembers(index,kind);
      });
      button.dataset.list = kind;
      counts.append(button);
    }
    row.append(basis,counts);
    const related = element('div','component-links');
    for (const [n,edge] of edges.entries()) {
      if (!visibleEdge(edge) || (edge.from !== index && edge.to !== index)) continue;
      const incoming = edge.from !== index;
      const peer = incoming ? edge.from : edge.to;
      const name = peer == null ? 'No match' : peer === index ? 'Internal' : groups[peer].qualified;
      const text = title(edge) + (incoming ? ' ← ' : ' → ') + name;
      const button = action(text,text,() => {
        select(id,false);
        openPair([n]);
      });
      button.dataset.kind = edge.kind;
      related.append(button);
    }
    row.append(related.childElementCount ? related : element('small','boundary','No visible relationships'));
  }

  function renderGroups() {
    for (const [index, group] of groups.entries()) {
      const id = String(index);
      const row = element('details','component');
      row.dataset.id = id;
      row.dataset.basis=group.basis;
      const summary = element('summary');
      const name=element('strong');
      if(['shared','responsibility'].includes(group.basis))name.textContent=group.label;
      else name.append(element('code','',group.label));
      summary.append(name,element('small','',groupDescription(group)));
      row.append(summary);
      summary.onclick = event => {
        if (row.open) return;
        event.preventDefault();
        expand(id,false);
      };
      list.append(row);
    }
  }

  function connectionList() {
    resetEvidence();
    const heading = visible.length ? 'Connections in this diagram' : 'No visible connections. Open a group to inspect its members.';
    evidence.append(element('strong','evidence-heading',heading));
    for (const pair of visible) {
      const row = element('div','component-pair');
      const endpoints=element('span');
      endpoints.append(element('code','',groups[pair.from].qualified),' → ',element('code','',groups[pair.to].qualified));
      row.append(endpoints);
      for (const index of pair.indices) {
        const edge = edges[index];
        const button = action('Inspect ' + title(edge) + ' · ' + pair.name, title(edge), () => {
          expand(pair.from,true,false);
          openPair(pair.indices,index);
        });
        button.dataset.kind = edge.kind;
        row.append(button);
      }
      evidence.append(row);
    }
    evidence.scrollTop = 0;
  }

  function evidenceHeading(text) {
    const heading = element('div','evidence-heading');
    heading.append(element('strong','',text));
    if (!startOn && visible.length) heading.append(action('Show diagram connections','Connections',connectionList));
    evidence.append(heading);
    evidence.scrollTop = 0;
    return heading;
  }

  function openMembers(index,kind) {
    resetEvidence();
    const title = {entries:'Entry points',exits:'Interactions',files:'Files', declarations:'Declarations', types:'Types & interfaces'}[kind];
    const heading = evidenceHeading(startOn ? kind==='entries' ? 'Choose a starting point' : 'Show'
      : title + ' · ' + (groups[index]?.qualified ?? 'All components'));
    if (kind === 'entries' || kind === 'exits') {
      const populate = categoryFilter(heading,kind,category=>loadPage({kind,index,category}));
      loadPage({kind,index,category:kind==='exits'?'interactions':undefined},0,populate,startOn==='entries');
    } else loadPage({kind,index});
  }

  function openPair(indices,chosen = indices[0]) {
    resetEvidence();
    const first = edges[indices[0]];
    const to = first.to == null ? 'No match in selection' : groups[first.to].qualified;
    const heading = evidenceHeading(groups[first.from].qualified + ' → ' + to);
    const info = element('small');
    function activate(index) {
      for (const button of heading.querySelectorAll('[data-edge]')) button.setAttribute('aria-pressed', button.dataset.edge === String(index));
      const edge = edges[index];
      info.textContent = edge.to == null && edge.kind !== 'unresolved_call'
        ? 'No unique destination for this written reference in the selected components.'
        : edge.explanation;
      loadPage({kind:'occurrences',index});
    }
    for (const index of indices) {
      const text = title(edges[index]);
      const button = action(text,text,() => activate(index));
      button.dataset.edge = index;
      heading.append(button);
    }
    heading.append(info);
    activate(chosen);
  }

  async function loadPage(query,offset = 0,populate,followSingle=false) {
    detail?.abort();
    fragment?.abort();
    nextAction?.replaceChildren();
    detail = new AbortController();
    const {signal} = detail;
    evidence.querySelector('.component-page')?.remove();
    const body = element('div','component-page','Reading evidence…');
    evidence.append(body);
    try {
      const page = await read(signal,{detail:query,offset});
      if (signal.aborted) return;
      populate?.(page.categories ?? {});
      if (!page.items.length) {
        body.textContent=query.category==='interactions'
          ? 'No requests, messages or data access identified.'+(page.categories?.call?' Choose Other calls to inspect the remaining sites.':'')
          : 'No entries for this selection.';
        return;
      }
      const members = element('div','component-members');
      const reader = element('div','component-preview');
      const items = element('div','component-items');
      const paging = element('div','component-paging');
      const hidden = page.matching - page.items.length;
      paging.append(element('small','', (offset+1) + '–' + (offset+page.items.length) + ' of ' + page.matching + (hidden ? ' · ' + hidden + ' hidden' : '')));
      if (offset) paging.append(pageAction('Previous members','previous',() => loadPage(query,page.previous)));
      if (page.next != null) paging.append(pageAction('Next members','next',() => loadPage(query,page.next)));
      members.append(items,paging);
      body.replaceChildren(members,reader);
      const name = item => item.entity ? displayName(item) : (item.spelling || item.path);
      const showSource = (container,item) => {
        fragment?.abort();
        fragment = new AbortController();
        container.replaceChildren(item.encoding === 'unsupported'
          ? element('p','','Source is not UTF-8. Text preview is unavailable.')
          : rememberSource(name(item),item,fragment.signal));
      };
      const show = (entry,i,target=false) => {
        for (const [n,row] of [...items.children].entries()) row.setAttribute('aria-pressed',n===i);
        const item = target ? entry.target : entry.source;
        reader.replaceChildren();
        reader.scrollTop = 0;
        if (entry.boundary) {
          if (!startOn) select(String(entry.boundary.group),false);
          const {group,index}=entry.boundary;
          renderBoundary(reader,entry,{addresses,qualifiedName,openPeer,showSource,displayName,relationships,startOn,nextAction,
            follow:choice=>operation.start({kind:query.kind,group,index,choice},query.kind==='entries'?'outgoing':'incoming')});
          return;
        }
        if (entry.target) {
          const site = edges[query.index]?.kind==='import' ? 'Import site' : 'Call site';
          const switchTo = target ? site : 'Target declaration';
          reader.append(action(switchTo,switchTo,() => show(entry,i,!target)));
        }
        const container = element('div');
        if (item.kind==='function') {
          reader.append(action('Follow operation','Follow operation',()=>operation.start(declarationAnchor(item),'outgoing')),explore(item));
        }
        reader.append(container);
        showSource(container,item);
      };
      for (const [i,entry] of page.items.entries()) {
        const item = entry.source;
        const site = item.column == null ? item.language : position(item);
        const kind = entry.boundary && boundaryLabel(entry.boundary);
        const label = kind && kind !== name(item) ? kind + ' · ' + name(item) : name(item);
        const owner=query.kind==='exits' && entry.boundary?.owner;
        const button = action('Inspect ' + label + (owner?' in '+owner:'') + ' · ' + site,'',() => show(entry,i));
        const title=element('strong');
        if(owner)title.append(element('code','',owner),' → ');
        else if(kind && kind!==name(item))title.append(kind+' · ');
        title.append(element('code','',name(item)));
        const location=element('small');
        if(owner)location.append(kind+' · ');
        if(item.kind)location.append(item.kind+' · ');
        if(item.path && item.line) {
          location.append(element('code','',item.path),' · line '+item.line);
          if(item.column!=null && page.items.some(other=>other!==entry && other.source.file===item.file && other.source.line===item.line)) {
            location.append(' · byte '+(item.column+1));
          }
        } else location.append(site);
        button.append(title,location);
        items.append(button);
      }
      show(page.items[0],0);
      const first=page.items[0].boundary;
      // Only the initial unfiltered list can establish a single starting point.
      if (followSingle && page.matching===1 && !first.additional &&
          (first.targets.length===1 || ['command','public_function','hook_implementation'].includes(first.kind))) {
        operation.start({kind:'entries',group:first.group,index:first.index},'outgoing');
      } else if (offset || startOn && populate) items.firstChild.focus({preventScroll:true});
    } catch (error) {
      if (!signal.aborted) body.textContent = error.message;
    }
  }

  function project() {
    const open = new Set([...list.children].filter(row=>row.open).map(row=>row.dataset.id));
    const scroll = list.scrollTop;
    list.replaceChildren();
    resetEvidence();
    pairs = connections(groups,edges,visibleEdge);
    compact = groups.length > diagramGroupLimit || pairs.length > 24;
    active ??= pairs[0]?.from ?? '0';
    renderGroups();
    for (const row of list.children) {
      row.open = open.has(row.dataset.id);
      if (row.open) fillGroup(row, Number(row.dataset.id));
      row.classList.toggle('current',row.dataset.id === active);
    }
    filterList();
    list.scrollTop = scroll;
    draw();
    connectionList();
  }
  candidates.onchange = project;

  async function load(expandDeclarations,byResponsibility=false,verified,initial=false) {
    loading?.abort();
    // Back to evidence restores the mounted source without another preview call.
    if (!get('operation').hidden && tracePreview) previous=tracePreview;
    resetEvidence();
    byDeclaration = expandDeclarations;
    custom=byResponsibility;
    modules.setAttribute('aria-pressed',!byDeclaration && !custom);
    responsibilities.setAttribute('aria-pressed',custom);
    manual.hidden=!!book.saved;
    responsibilities.hidden=edit.hidden=!book.saved;
    const stale=book.saved && book.saved.snapshot!==snapshot;
    edit.textContent=stale?'Review groups':'Edit groups';
    edit.setAttribute('aria-label',stale?'Review code groups':'Edit code groups');
    declarations.setAttribute('aria-pressed',byDeclaration);
    camera.detach();
    diagram.replaceChildren();
    list.replaceChildren();
    active = null;
    candidates.disabled = true;
    for (const kind of ['entries','exits']) get(kind).disabled = true;
    search.value = '';
    search.disabled = true;
    list.classList.remove('no-match');
    get('coverage').textContent = '';
    status.textContent = 'Reading component boundaries…';
    if (startOn) evidence.textContent = startOn==='entries' ? 'Finding starting points…' : 'Finding requests, messages and data access…';
    loading = new AbortController();
    const {signal} = loading;
    try {
      const data = verified ?? await read(signal);
      if (signal.aborted) return;
      if (data.by_declaration !== byDeclaration) throw new Error('Unexpected component grouping.');
      ({groups,edges} = data);
      if (!groups.length) throw new Error('No groups in this selection.');
      // A small service can collapse to a single module with one self-loop.
      // Open the calls behind it once. Explicit views and trace coordinates win.
      if (initial && !startOn && !jump && !custom && groups.length===1 &&
          groups[0].declarations>1 && groups[0].declarations<=diagramGroupLimit &&
          edges.some(edge=>edge.from===edge.to && ['bound','candidate'].includes(edge.kind))) {
        return load(true);
      }
      const names = new Set(), duplicates = new Set();
      for (const {label} of groups) {
        if (names.has(label)) duplicates.add(label);
        names.add(label);
      }
      for (const group of groups) group.qualified = duplicates.has(group.label) ? group.label + ' · ' + group.root : group.label;
      roles = diagramRoles(groups);
      if (!startOn) project();
      if (previous && !jump) {
        // Numeric group and edge indices are local to a projection. Carry
        // only the selected immutable source window across a regrouping.
        const {name,item,cache}=previous;
        const heading=element('div','evidence-heading');
        heading.append(element('strong','','Previous source'),
          action('Dismiss previous source','Dismiss',()=>{previous=null;connectionList();}));
        if(item.kind==='function'){
          heading.append(action('Follow operation','Follow operation',()=>operation.start(declarationAnchor(item),'outgoing')),explore(item));
        }
        fragment=new AbortController();
        const card=element('div','retained-source');
        card.append(heading,preview(name,item,fragment.signal,cache));
        evidence.prepend(card);
      }
      candidates.disabled = false;
      search.disabled = false;
      for (const kind of ['entries','exits']) {
        const count = groups.reduce((sum,group) => sum + group[kind],0);
        get(kind).textContent = kind==='entries' ? 'Entry points · '+count : 'Interactions';
        get(kind).disabled = !count;
        get(kind).onclick = () => openMembers(undefined,kind);
      }
      const {partial, unavailable, calls_limited, imports_limited,boundaries_limited} = data.coverage;
      get('coverage').textContent = [
        !startOn && stale && 'Review earlier memberships before using this view.',
        !startOn && custom && 'Ungrouped code keeps its original module or file.',
        !startOn && edges.some(edge=>edge.kind==='candidate') && 'Call candidates match by name. Runtime targets may differ.',
        partial && 'Some syntax is incomplete.',unavailable && 'Some files lack syntax.',
        calls_limited && 'Some call evidence is missing.',imports_limited && 'Some import scans are incomplete.',
        boundaries_limited && 'Some entry and exit evidence is missing.',
        addresses.length > peers.length && 'Only the first 128 configured addresses were checked.',
      ].filter(Boolean).join(' ');
      if (startOn) {
        if (get(startOn).disabled) {
          evidence.textContent = startOn==='entries' ? 'No entry points found in this source.'
            : 'No requests, messages or data access identified.';
        } else openMembers(undefined,startOn);
      }
      if (jump) {
        const destination=jump;
        jump=null;
        if (destination.group!=null && groups[destination.group]) expand(String(destination.group),false);
        if (destination.start) operation.start(destination.start,destination.direction,destination.focus);
      }
    } catch (error) {
      if (!signal.aborted) (startOn ? evidence : status).textContent = error.message;
    }
  }

  modules.onclick = () => load(false);
  declarations.onclick = () => load(true);
  const restoreGroups=!jump && !startOn && book.saved?.snapshot===snapshot;
  load(false,restoreGroups,undefined,true);
  return () => {
    closeEditor?.();
    manual.onclick=edit.onclick=responsibilities.onclick=null;
    loading?.abort();
    resetEvidence();
    camera.detach();
    list.replaceChildren();
    diagram.replaceChildren();
    modules.onclick = declarations.onclick = search.oninput = candidates.onchange = null;
    get('entries').onclick = get('exits').onclick = null;
  };
}
