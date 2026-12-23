import { editResponsibilities, partition } from '/service-responsibilities.js';
import { overviewLayout } from '/service-overview.js';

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

export function componentMap(root, {camera,snapshot,roots,book,transport,preview,displayName,position,explore,browse,read:request}) {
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
  let loading, detail;

  function read(signal, params = {}) {
    return request(signal,{by_declaration:byDeclaration,
      responsibilities:custom?partition(book.saved.groups):undefined,...params});
  }

  function resetEvidence() {
    detail?.abort();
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

  function expand(id, fromDiagram, showConnections = true) {
    const row = list.children[Number(id)];
    if (row.hidden) {
      search.value = '';
      filterList();
    }
    select(id,fromDiagram);
    fillGroup(row, Number(id));
    for (const other of list.querySelectorAll('details[open]')) if (other!==row) other.open=false;
    row.open = true;
    row.querySelector('summary').scrollIntoView({block:'nearest',inline:'nearest'});
    if (showConnections) connectionList(id);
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
    const group = groups[index];
    const counts = [['files','file','files'],['declarations','declaration','declarations'],
      ['types','type or interface','types & interfaces']]
      .filter(([key])=>group[key]).map(([key,one,many])=>describe(group[key],one,many));
    if (group.root!==groupDescription(group)) row.append(element('div','boundary',group.root));
    if (counts.length) row.append(element('small','boundary',counts.join(' · ')));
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
        if (row.open && active===id) {
          connectionList();
          return;
        }
        event.preventDefault();
        expand(id,false);
      };
      list.append(row);
    }
  }

  function connectionList(id) {
    resetEvidence();
    const scoped=id!=null;
    const connections=scoped ? pairs.filter(pair=>pair.from===id || pair.to===id) : visible;
    evidenceHeading(scoped ? 'Connections for '+groups[id].qualified : 'Connections in this diagram',scoped);
    for (const pair of connections) {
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
    // A written reference with no destination has no arrow to select.
    if (scoped) for (const [index,edge] of edges.entries()) {
      if (edge.to!=null || String(edge.from)!==id || !visibleEdge(edge)) continue;
      const row=element('div','component-pair');
      const button=action('Inspect '+title(edge)+' · No match',title(edge),()=>openPair([index]));
      button.dataset.kind=edge.kind;
      row.append(element('span','','No match in selection'),button);
      evidence.append(row);
    }
    if (evidence.childElementCount===1) evidence.append(element('p','boundary','No visible connections.'));
  }

  function evidenceHeading(text,back=true) {
    const heading = element('div','evidence-heading');
    heading.append(element('strong','',text));
    if (back) heading.append(action('Show diagram connections','Diagram connections',()=>connectionList()));
    evidence.append(heading);
    evidence.scrollTop = 0;
    return heading;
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
      if (indices.length===1) {
        heading.append(element('span','',text));
        break;
      }
      const button = action(text,text,() => activate(index));
      button.dataset.edge = index;
      heading.append(button);
    }
    heading.append(info);
    activate(chosen);
  }

  async function loadPage(query,offset = 0) {
    detail?.abort();
    detail = new AbortController();
    const {signal} = detail;
    evidence.querySelector('.component-sites')?.remove();
    const body = element('div','component-sites','Reading references…');
    evidence.append(body);
    try {
      const page = await read(signal,{detail:query,offset});
      if (signal.aborted) return;
      body.replaceChildren();
      for (const {source,target} of page.items) {
        const row=element('div','component-pair');
        const location=position(source);
        const repeat=page.items.some(other=>other.source!==source && other.source.file===source.file && other.source.line===source.line);
        const site=browse('Open in Browse',source.line,source);
        site.setAttribute('aria-label','Open '+location+' in Browse');
        const text=element('span');
        text.append(element('code','',source.spelling),' · ',repeat ? location : source.path+' · line '+source.line);
        row.append(text,site);
        if (target) {
          const name=displayName(target);
          const link=target.kind==='function' ? explore(target) : browse('Open '+name+' in Browse',target.line,target);
          if (target.kind==='function') link.textContent='Explore '+name;
          link.title=position(target);
          row.append(link);
        }
        body.append(row);
      }
      if (offset || page.next!=null) {
        const paging=element('div','component-paging');
        paging.append(element('small','',(offset+1)+'–'+(offset+page.items.length)+' of '+page.matching));
        if (offset) paging.append(pageAction('Previous references','previous',()=>loadPage(query,page.previous)));
        if (page.next!=null) paging.append(pageAction('Next references','next',()=>loadPage(query,page.next)));
        body.append(paging);
      }
      evidence.scrollTop=0;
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
    search.value = '';
    search.disabled = true;
    list.classList.remove('no-match');
    get('coverage').textContent = '';
    status.textContent = 'Reading component boundaries…';
    loading = new AbortController();
    const {signal} = loading;
    try {
      const data = verified ?? await read(signal);
      if (signal.aborted) return;
      if (data.by_declaration !== byDeclaration) throw new Error('Unexpected component grouping.');
      ({groups,edges} = data);
      if (!groups.length) throw new Error('No groups in this selection.');
      // A small service can collapse to a single module with one self-loop.
      // Open the declarations behind it once and respect explicit grouping choices.
      if (initial && !custom && groups.length===1 &&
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
      project();
      candidates.disabled = false;
      search.disabled = false;
      const {partial, unavailable, calls_limited, imports_limited} = data.coverage;
      get('coverage').textContent = [
        stale && 'Review earlier memberships before using this view.',
        custom && 'Ungrouped code keeps its original module or file.',
        edges.some(edge=>edge.kind==='candidate') && 'Call candidates match by name. Runtime targets may differ.',
        partial && 'Some syntax is incomplete.',unavailable && 'Some files lack syntax.',
        calls_limited && 'Some call evidence is missing.',imports_limited && 'Some import scans are incomplete.',
      ].filter(Boolean).join(' ');
    } catch (error) {
      if (!signal.aborted) status.textContent = error.message;
    }
  }

  modules.onclick = () => load(false);
  declarations.onclick = () => load(true);
  const restoreGroups=book.saved?.snapshot===snapshot;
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
  };
}
