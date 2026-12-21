import { installAppHeader } from '/app-header.js';
import { installAppearance, installCodeLayout } from '/appearance.js';
import { createStartup } from '/startup.js';
import { followChanges } from '/updates.js';
import { fetchRead } from '/read-retry.js';
import { installWorkspaceDelivery } from '/editor-delivery.js';
import { connectionLabel, connectionTitle, inventoryKeys, itemNames, mapCounts, referencePicker } from '/service-map-controls.js';
import { codeSearch } from '/service-operations.js';
import { relationships, supportsRelationships } from '/service-relationships.js';
import { implementationPicker } from '/service-implementation.js';
import { architectureHost } from '/architecture-links.js';
import { declarationAnchor } from '/service-trace.js';
import { operationTrail } from '/operation-trail.js';
import { branchConnections, neighbourhood, overviewLayout, touchesBranch } from '/service-overview.js';
import { visibleMap } from '/service-summary.js';
import { drawGroups, drawIndex } from '/service-groups.js';
import { associations } from '/service-associations.js';
import { systemPicker } from '/service-systems.js';
import { drawSummary } from '/service-summary-view.js';
import { createSourceExcerpt } from '/source-layout.js';

// The hosted view and the local experiment both use service-graph.js.
const get = id => document.getElementById(id);
const graph = get('graph');
const hint = get('connection-hint');
const overviewHelp = hint.textContent;
const evidence = get('evidence');
const mapTools = get('map-tools');
const files = get('file');
const provider = get('provider');
const config = get('config');
const main = document.querySelector('main');
const coverageButton = get('coverage');
const legend = coverageButton.parentElement;
const trail = get('trail');
const direction = get('direction');
const formats = get('overview-format');
const filters = get('filters');
// The diagram uses 13px node names. Below 12px, fit by grouping instead.
const minimumDiagramScale = 12 / 13;
const appHeader=installAppHeader(document.querySelector('header'));
installAppearance(get('theme'));
const excerpts = new Set(), pendingExcerpts = new Set();
let reflow;
installCodeLayout(get('code-layout'), enabled => {
  reflow = enabled;
  for (const excerpt of excerpts) excerpt.setReflow(enabled);
}, report);
installWorkspaceDelivery({ mode: 'architecture', ready: () => true, prepare: async () => ({ commit() {} }) });

let latest, view, method, loading, initial, selection, focusId, roles;
let filter = 'all', overview = true, format = 'diagram';
let hidden = new Set(), shown, summary = {};
let scaleGraph, zoom, scale, fit, bounds, graphWidth, guidance;
let pinRequest, pinnedEvidence, returnView;
let expanded = new Set();
let bindings, automatic=false, connected=false;
let diagramLayout, pairs = new Map();
let custom = new Map(), inventoryOffset = 0, drawing, paging, restoration;
const systems = systemPicker(get('systems-dialog'),{
  current:()=>view, transport,
  activate:(capture,item,file)=>load(capture.snapshot,item.scope,item.overlay,file,item.provider),
});
const open = new Map();
const implementations = implementationPicker({transport, qualifiedName, openPeer,explore:exploreLink,readPage,
  relationships:options=>relations.show(options),
  preview: (name, site, signal, cache) => excerpt(name, site, signal, null, true, cache)});
const mappings=associations(get('associations-dialog'),get('associations'),{
  systems, browse:sourceLink,
  current(){
    const id=overview || !hasNodes(view)?null:focusId;
    return {view,id,title:id!=null?qualifiedName(id):null,method:method.label};
  },
  selected:id=>implementations.selectionFor(view,id,bindings),
  openSource:id=>implementations(view,id,bindings),
  focus(id) {
    if(!Object.hasOwn(view.map?.nodes??{},id))return;
    const next=new Set(hidden);
    next.delete(id);
    setVisibility(next);
    focusService(id,get('associations'));
  },
});
const operations=operationTrail(get('operation-trail'),{
  current:()=>view,qualifiedName,openLink:openPeer,transport,getPin:()=>pinnedEvidence,setPin,
  openMessage:message=>relations.show({message}),
  selected:id=>implementations.selectionFor(view,id,bindings),
  implementation:(id,jump)=>implementations(view,id,bindings,jump),
});
const relations=relationships(get('relationships-dialog'),{
  current:()=>view,qualifiedName,read:relationshipSearch,operations,preview:excerpt,openLink:openPeer,
  selected:id=>implementations.selectionFor(view,id,bindings),
});
const architectureTab=architectureHost({
  lookup:source=>implementations.associations(view,bindings,source),
  async open({id,selected,view:original,match,transient}){
    const valid=()=>!loading && view===original && latest===view.snapshot;
    const matches=transient ? implementations.isTemporary(selected) : implementations.selectionFor(view,id,bindings)===selected;
    if (!valid() || !matches) throw new Error('Selection or capture changed. Refresh Architecture and look up the source again.');
    const dialog=get('implementation');
    if (dialog.open) {
      const closed=new Promise(resolve=>dialog.addEventListener('close',resolve,{once:true}));
      dialog.close();
      await closed;
    }
    if (!valid()) throw new Error('Refresh Architecture and look up the source again.');
    const visible=new Set(hidden);
    visible.delete(id);
    setVisibility(visible);
    focusService(id);
    implementations(view,id,bindings,{selection:selected,group:match.group,direction:'outgoing',
      start:match.source.kind==='function'?declarationAnchor(match.source):undefined});
  },
});

function exploreLink(item) {
  const link=sourceLink('Open in Explore',item.declaration_line,item);
  link.href='/explore#'+new URLSearchParams({architecture:architectureTab,'saved-bubble':item.entity,
    snapshot:view.snapshot,file:item.file,version:item.version,line:item.declaration_line});
  return link;
}

function report(error) {
  get('error').hidden = !error;
  get('error').firstElementChild.textContent = error?.message ?? error ?? '';
}

async function transport(url, options) {
  const response = await fetchRead(url, options);
  if (!response.ok) throw Object.assign(new Error(await response.text()), { status: response.status });
  return response.json();
}

function updateLinks() {
  const button = get('associations');
  if (overview) mapTools.querySelector('div').prepend(button);
  else get('role-implementation').after(button);
  mappings.update();
}

function updateStatus() {
  const old = view && latest !== view.snapshot;
  get('associations').disabled=Boolean(loading) || !view || (!overview && !view.map?.nodes[focusId]?.source);
  get('find-callers').disabled=get('relationships').disabled=Boolean(loading) || !hasNodes(view);
  get('impl-stale').hidden = !old;
  get('systems').disabled = Boolean(loading) || !view;
  get('role-implementation').disabled = get('associations').disabled;
  const suggestion = get('declaration').querySelector('.preview-folder');
  if (suggestion) suggestion.disabled = get('role-implementation').disabled;
  for (const link of document.querySelectorAll('[data-current-source]')) link.hidden = link.dataset.currentSource !== latest;
  provider.disabled = Boolean(loading) || !view;
  files.disabled = Boolean(loading) || !view?.scopes.length;
  get('configure').disabled = Boolean(loading) || !view?.selected;
  get('clear').disabled = Boolean(loading);
  get('refresh').disabled = Boolean(loading) || (!latest && (!initial?.action || initial.busy));
  get('refresh').textContent = old ? 'Refresh to latest' : initial?.action ?? 'Refresh';
  get('status').textContent = loading ? 'Reading service declarations…'
    : old ? 'Files changed'
    : initial?.label ?? (view ? '' : 'Waiting for capture…');
  get('version').textContent = view ? 'Source version ' + view.snapshot.slice(0,8) : '';
}

function hasNodes(result) {
  return !!result?.map && Object.keys(result.map.nodes).length > 0;
}

function guide(message, title) {
  const section=get('connection-guide').content.firstElementChild.cloneNode(true);
  if (title) section.querySelector('h2').textContent=title;
  section.querySelector('p').textContent=message;
  return section;
}

function updateCoverage() {
  const {map, error, selected, overlay} = view;
  const omitted = map?.omissions ?? 0;
  const unresolved = map?.unresolved ?? 0;
  const other = omitted - unresolved;
  const inputs = [method.label, selected?.label, overlay?.label, bindings && 'Variables supplied'];
  get('coverage-info').close();
  get('coverage-reasons').replaceChildren();
  get('landing').hidden = !main.hidden;
  get('guide').replaceChildren();
  if (main.hidden) {
    get('guide').append(guide(error
      ? 'Check Coverage for details or switch maps.'
      : 'For a single application, start with its files, dependencies or calls.',
      error ? 'Can’t read ' + (selected?.label ?? method.label) : undefined));
  }
  (main.hidden ? get('empty-actions') : legend).append(coverageButton);
  coverageButton.textContent = omitted ? 'Coverage · ' + omitted + ' skipped' : 'Coverage';
  coverageButton.title = Object.values(view.coverage).map(reason => reason.label).join(' · ') || 'What this map includes';
  get('stats').textContent = inputs.filter(Boolean).join(' · ') + ' · Capture ' + view.snapshot.slice(0, 8);
  get('visibility-stats').hidden = main.hidden;
  if (main.hidden) get('visibility-stats').textContent = '';
  get('omissions').textContent = map
    ? Object.keys(map.nodes).length + ' nodes · ' + (view.index?.references ?? map.links.length) + ' matched references · ' +
      unresolved + (unresolved === 1 ? ' unresolved reference' : ' unresolved references') +
      ' · ' + other + (other === 1 ? ' other omission' : ' other omissions')
    : error ?? 'No eligible inputs. Check which files were captured and whether the workspace excludes them.';
  get('empty').hidden = !main.hidden || Boolean(error) || (automatic && !omitted);
  get('empty').textContent = selected
    ? (method.scope_label?'No supported declarations in this selection. ':'') + omitted + (omitted === 1 ? ' entry' : ' entries') +
      ' left unmapped, including ' + unresolved + (unresolved === 1 ? ' unresolved reference. ' : ' unresolved references. ')
    : method.empty;
}

function showCoverage() {
  const reasons = get('coverage-reasons');
  reasons.replaceChildren();
  for (const {label, action, count, locations} of Object.values(view.coverage)) {
    const details = element('details');
    const summary = element('summary');
    summary.append(element('strong', '', count), element('span', '', label));
    const body = element('div');
    body.append(element('p', '', action));
    const list = element('ul');
    for (const site of locations) {
      const text = site.line ? site.path + ' · line ' + site.line : site.path;
      const row = element('li');
      row.append(element('span', '', text));
      if (site.line) {
        const link = sourceLink('Open in Browse', site.line, site);
        link.setAttribute('aria-label', 'Open ' + text + ' in Browse');
        row.append(link);
      }
      list.append(row);
    }
    if (locations.length) body.append(list);
    if (locations.length && locations.length < count) {
      body.append(element('small', '', locations.length === 1
        ? 'Showing one example location.' : 'Showing ' + locations.length + ' distinct example locations.'));
    }
    details.append(summary, body);
    reasons.append(details);
  }
  const dialog = get('coverage-info');
  dialog.showModal();
  dialog.scrollTop = 0;
}

async function load(snapshot, file, overlay, variables, requested = view?.provider ?? 'auto') {
  if (loading) return;
  loading = true;
  updateStatus();
  report(null);
  try {
    const query = new URLSearchParams({ snapshot, provider: requested, projection:'adaptive' });
    if (file) query.set('scope', file);
    if (overlay) query.set('overlay', overlay);
    if (variables?.size > 256 * 1024) throw new Error('Variables file exceeds 256 KiB.');
    const options = variables ? {
      method: 'POST', body: variables, redirect: 'error', headers: { 'Content-Type': 'application/octet-stream' },
    } : undefined;
    const result = await transport('/api/service-map?' + query, options);
    const selected = result.providers.find(item => item.id === result.provider);
    if (!selected || (requested !== 'auto' && result.provider !== requested) ||
        result.snapshot !== snapshot || (file && result.selected?.id !== file) ||
        (result.overlay?.id ?? '') !== (overlay || '')) {
      throw new Error('The service map differs from the requested capture.');
    }
    // Detail reads populate full declarations without modifying the inventory counts.
    if(result.index)result.map={...result.index,nodes:{...result.index.nodes},links:[]};
    if (view?.snapshot===snapshot && view.provider===result.provider && view.selected?.id===result.selected?.id &&
        view.overlay?.id===result.overlay?.id && (variables??null)===(bindings??null)) return;
    const compare=hasNodes(view) && view.provider===result.provider && view.selected.id===result.selected?.id &&
      !view.index && !result.index && Object.hasOwn(result.map?.nodes??{},focusId)
      ? {focusId,overview,format} : null;
    if(view?.selected) {
      // An empty projection can still display (and let the reader remove)
      // the last pin. Preserve the last usable map's other coordinates.
      const place=hasNodes(view)?checkpoint():systems.previous(view,bindings);
      if(place)systems.remember(view,bindings,{...place,pin:pinnedEvidence});
    }
    const saved=systems.previous(result,variables);
    drawing?.abort();
    paging?.abort();
    restoration?.abort();
    get('implementation').close();
    get('relationships-dialog').close();
    get('associations-dialog').close();
    get('declaration-preview').close();
    changes([]);
    view = result;
    automatic=requested==='auto';
    connected=view.index?view.index.connected:!!view.map?.links.some(l=>l.from!==l.to);
    if (automatic || connected) appHeader.showArchitecture(connected);
    else appHeader.observe(view.snapshot);
    systems.remember(view,variables,saved);
    inventoryOffset=0;
    custom=new Map();
    diagramLayout = null;
    hidden.clear();
    summary = {};
    discardOverview();
    expanded.clear();
    method = selected;
    provider.replaceChildren(...view.providers.map(item => new Option(item.label, item.id)));
    provider.value = method.id;
    const name = view.selected?.label || method.label;
    get('systems').textContent = name;
    get('systems').title = 'Switch map · ' + name;
    get('systems').setAttribute('aria-label', get('systems').title);
    get('method').textContent = name === method.label ? '' : method.label;
    get('scope-label').textContent = method.scope_label;
    const [item, items] = itemNames(method.id);
    get('inventory-title').textContent = items[0].toUpperCase() + items.slice(1);
    get('search').placeholder = 'Find ' + (item === 'item' ? 'an ' : 'a ') + item + '…';
    get('search').setAttribute('aria-label','Find ' + item);
    get('method-help').textContent = method.help + (view.index
      ? ' This inventory counts all matched references. Neighbours and source references load in pages. Diagram, Table, configured peer suggestions and multi-hop trails need a full graph.'
      : '');
    get('configure').hidden = !method.configuration;
    get('find-callers').hidden = get('relationships').hidden = !hasNodes(view) || !supportsRelationships(view);
    filters.hidden = method.relations.length < 2 || !(view.index?.references ?? view.map?.links.length);
    formats.hidden = !hasNodes(view);
    files.parentElement.hidden=!view.scopes.length || !method.scope_label;
    bindings = variables;
    get('clear').hidden = !view.overlay && !bindings;
    get('configuration').textContent = [
      view.overlay && 'Overlay · ' + view.overlay.label,
      bindings && 'Variables · ' + bindings.name,
    ].filter(Boolean).join(' / ');
    files.replaceChildren(...view.scopes.map(item => new Option(item.label, item.id)));
    if (view.selected) files.value = view.selected.id;
    report(view.error);
    resetEvidence();
    get('search').value = '';
    filter = 'all';
    focusId = null;
    direction.value = 'both';
    overview = true;
    format = view.index?'summary':'diagram';
    get('skip-map').hidden = main.hidden = !hasNodes(view);
    get('count').hidden = main.hidden;
    get('skip-details').hidden = true;
    (main.hidden?get('empty-actions'):get('cards')).prepend(get('pinned'));
    updateCoverage();
    if (main.hidden) {
      updateLinks();
      if(saved){
        setPin(saved.pin);
        changes(['This system has no readable map. Previous locations are no longer available.']);
      }
      return;
    }
    const { nodes, links } = view.map;
    shown = visibleMap(Object.keys(nodes), links, hidden);
    const degree = new Map(Object.keys(nodes).map(id => [id, 0]));
    for (const { from, to } of links) {
      for (const id of [from, to]) degree.set(id, degree.get(id) + 1);
    }
    const labels = new Set(), repeated = new Set();
    for (const {label} of Object.values(nodes)) {
      if (labels.has(label)) repeated.add(label);
      labels.add(label);
    }
    roles = Object.fromEntries(Object.entries(nodes).map(([id, node]) => {
      const detail = node.context ? node.kind + ' · ' + node.context : method.id === 'compose' ? '' : node.kind;
      const name = !node.context && repeated.has(node.label) ? node.label+' · '+node.kind : node.label;
      const qualified = node.context ? node.label + ' · ' + node.context + '/' + node.kind : name;
      return [id, {name, detail, qualified}];
    }));
    filters.replaceChildren(new Option('All connections','all'),
      ...method.relations.map(relation => new Option(relation.filter, relation.id)));
    if(compare)({focusId,overview,format}=compare);
    if (!degree.has(focusId)) focusId = [...degree].sort((a,b) => b[1] - a[1])[0][0];
    expanded.add(focusId);
    get('total').textContent = degree.size;
    if(saved)await resume(saved);
    else render({landing: !view.index && !compare});
  } catch (error) {
    if (view) provider.value = view.provider;
    if (view?.selected) files.value = view.selected.id;
    if (error.status === 404 && file && view.snapshot !== snapshot) {
      const previousPin=pinnedEvidence;
      loading = false;
      await load(snapshot, overlay ? file : undefined, undefined, undefined, requested);
      if(previousPin && main.hidden)setPin(previousPin);
      changes(['The previous selection is no longer available. Check the current inputs.']);
      return;
    }
    report(error);
  } finally {
    loading = false;
    updateStatus();
  }
}

// Scope keys are local to a provider and configuration. Checkpoints hold
// coordinates, never a bindings file or the results of variable expansion.
function checkpoint() {
  const inventory=get('inventory');
  function reference(entry,pair=entry.pair,index=entry.occurrence.selectedIndex,content=entry.content) {
    const {from,to,links,page}=pair;
    const link=links[index];
    const destination=link.target??view.map.nodes[to].source;
    return {from,to,filter:entry.filter,state:entry.state,active:entry===selection,
      support:JSON.stringify(link.evidence??[]),
      kind:link.kind,label:link.label,path:link.source.path,version:link.source.version,line:link.source.line,
      destination:destination.path,targetLine:destination.line,targetVersion:destination.version,
      offset:page?.offset??0,index,code:bindings?null:content.code?.bookmark()};
  }
  return {state:navigation(),snapshot:view.snapshot,custom:new Map(custom),
    hops:bindings?null:operations.bookmark(),
    overview:returnView && {state:returnView.state,search:returnView.search,top:returnView.top,left:returnView.left,
      trail:returnView.trail,pin:returnView.pin,
      tab:returnView.entry && reference(returnView.entry,returnView.pair,returnView.occurrence,returnView.content)},
    search:get('search').value,top:inventory.scrollTop,left:inventory.scrollLeft,
    trail:trail.scrollLeft,evidence:get('evidence').scrollTop,
    tabs:[...open.values()].map(entry=>reference(entry))};
}

function changes(messages) {
  const notice=get('changes');
  notice.hidden=!messages.length;
  notice.replaceChildren();
  if(messages.length)notice.append(element('span','',[...new Set(messages)].join(' ')),
    action('Dismiss changes','×',()=>changes([])));
}

function available(state) {
  const has=id=>Object.hasOwn(roles,id);
  const hidden=new Set([...state.hidden].filter(has));
  const focus=has(state.focusId)?state.focusId:Object.keys(roles).find(id=>!hidden.has(id));
  const expanded=new Set([...state.expanded].filter(has));
  if(focus)expanded.add(focus);
  return {...state,hidden,expanded,focusId:focus,overview:state.overview || focus!==state.focusId,
    format:view.index && state.format!=='groups'?'summary':state.format};
}

async function recheck(tab,signal) {
  const {from,to,kind,path,label}=tab;
  if(!Object.hasOwn(roles,from) || !Object.hasOwn(roles,to))return;
  if(view.index){
    const data=await readPage({kind:'references',from,to,hidden:[],filter:tab.filter,
      offset:tab.offset,locate:{path,kind,label}},signal);
    if(data.selected==null && data.items[tab.index]?.source.version!==tab.version)return;
    return pairPage(tab,data);
  }
  return groupPairs(tab.filter,view.map.links).get(JSON.stringify([from,to]));
}

async function resume(saved) {
  restoration=new AbortController();
  const {signal}=restoration;
  const notes=[];
  const exists=id=>Object.hasOwn(roles,id);
  custom=new Map([...saved.custom].filter(([id])=>exists(id)));
  if(custom.size!==saved.custom.size)notes.push('Missing participants were removed from groups.');
  if(saved.state.focusId && !exists(saved.state.focusId))notes.push('The focused participant is no longer available.');
  if(saved.overview) returnView={...saved.overview,state:available(saved.overview.state)};
  get('search').value=saved.search;
  setPin(saved.pin);
  let active;
  const original=saved.overview?.tab;
  for(const tab of original?[original,...saved.tabs]:saved.tabs) {
    let pair;
    try {pair=await recheck(tab,signal);}
    catch(error){if(signal.aborted)return; notes.push('Could not verify evidence. '+error.message);continue;}
    if(signal.aborted)return;
    const matches=pair?.links.filter(link=>link.kind===tab.kind && link.label===tab.label && link.source.path===tab.path &&
      (link.target??view.map.nodes[tab.to].source).path===tab.destination)??[];
    const exact=pair?.links[tab.index];
    const link=matches.length===1 ? matches[0] : matches.includes(exact) && exact.source.version===tab.version ? exact : null;
    if(!link) {
      notes.push(tab.from+' → '+tab.to+' is ambiguous or no longer available.');
      continue;
    }
    const target=link.target??view.map.nodes[tab.to].source;
    if(JSON.stringify(link.evidence??[])!==tab.support)notes.push('A supporting declaration changed. Check the updated evidence.');
    if(link.source.line!==tab.line || target.line!==tab.targetLine)notes.push('A declaration moved. Check its new location.');
    else if(link.source.version!==tab.version || target.version!==tab.targetVersion)notes.push('A source file changed. Review the updated evidence.');
    filter=tab.filter;
    inspect(pair,tab.kind,link);
    selection.state=available(tab.state);
    if(tab.code)selection.content.code?.recheck(tab.code);
    if(tab===original)Object.assign(returnView,overviewEvidence(selection));
    else if(tab.active)active=selection;
  }
  selection=active;
  if(saved.hops && saved.snapshot===view.snapshot && !view.index)operations.resume(saved.hops);
  else if(saved.hops)notes.push('The previous trail belongs to another capture. Check its candidates again.');
  changes(notes);
  const state=available(saved.state);
  const inventory=get('inventory');
  await restore(state);
  if(signal.aborted)return;
  inventory.scrollTo(saved.left,saved.top);
  trail.scrollLeft=saved.trail;
  // Loaded fragments can change the available height after the first layout.
  const current=drawing;
  await Promise.allSettled([...pendingExcerpts]);
  if(signal.aborted || drawing!==current)return;
  await new Promise(resolve=>requestAnimationFrame(()=>requestAnimationFrame(resolve)));
  if(signal.aborted || drawing!==current)return;
  graph.scrollTo(state.camera.left,state.camera.top);
  get('evidence').scrollTop=saved.evidence;
}

function camera() {
  return {left: graph.scrollLeft, top: graph.scrollTop, zoom};
}

function navigation() {
  return {overview, format, filter, focusId, expanded: new Set(expanded),
    hidden: new Set(hidden), summary: {...summary}, inventoryOffset,
    direction: direction.value, camera: camera()};
}

function restore(state) {
  ({overview, format, filter, focusId} = state);
  expanded = new Set(view.index ? [focusId] : state.expanded);
  inventoryOffset=state.inventoryOffset??0;
  summary = {...state.summary};
  setVisibility(new Set(state.hidden));
  direction.value = state.direction;
  return render({position: state.camera});
}

function overviewEvidence(entry) {
  return {entry,content:entry?.content,occurrence:entry?.occurrence.selectedIndex,
    pair:entry?.pair.page?{...entry.pair}:entry?.pair};
}

// Only the current capture and configuration can own a return destination.
function rememberOverview(origin, id, member = false) {
  if (!overview) return;
  const list = get('inventory');
  returnView = {state: navigation(), origin, id, member, pin: pinnedEvidence,
    ...overviewEvidence(selection), search: get('search').value,
    top: list.scrollTop, left: list.scrollLeft, trail: trail.scrollLeft};
}

function discardOverview() {
  if (returnView?.content && returnView.content !== returnView.entry.content) {
    returnView.content.request.abort();
  }
  returnView = null;
}

function showOverview() {
  if (!returnView) {
    overview = true;
    render();
    return;
  }
  const saved = returnView;
  get('search').value = saved.search;
  selection = saved.entry;
  if (selection && saved.pair?.page && selection.pair.page.offset!==saved.pair.page.offset) {
    selection.replacePage(saved.pair,saved.occurrence);
  } else if (selection && selection.occurrence.selectedIndex !== saved.occurrence) {
    selection.occurrence.selectedIndex = saved.occurrence;
    selection.occurrence.onchange();
  }
  discardOverview();
  if (pinnedEvidence !== saved.pin) setPin(saved.pin);
  restore(saved.state);
  const list = get('inventory');
  list.scrollTo(saved.left, saved.top);
  trail.scrollLeft = saved.trail;
  // Inventory and graph buttons are recreated by render. The toolbar and
  // evidence tabs survive unless the reader explicitly closed a tab.
  const button = saved.origin === list || saved.origin === graph
    ? [...saved.origin.querySelectorAll('[data-service]')].find(item =>
      item.dataset.service === saved.id && item.hasAttribute('data-member') === saved.member)
    : saved.origin;
  (button?.isConnected && button.checkVisibility() ? button : graph).focus({preventScroll:true});
}

function focusService(id, origin = graph, member = false) {
  rememberOverview(origin, id, member);
  focusId = id;
  overview = false;
  format = 'diagram';
  summary = {};
  direction.value = 'both';
  collapseBranches();
}

function collapseBranches() {
  expanded = new Set([focusId]);
  format = view.index?'summary':'diagram';
  if(view.index)summary={};
  render();
  (graph.querySelector('.origin')??graph).focus({preventScroll:true});
}

function expandService(id) {
  const keepDiagramPosition = format === 'diagram';
  format = 'diagram';
  focusId = id;
  expanded.add(id);
  render({keepDiagramPosition});
  (graph.querySelector('.origin')??graph).focus({preventScroll:true});
}

function setVisibility(next) {
  hidden = next;
  diagramLayout = null;
  shown = visibleMap(Object.keys(roles), view.map.links, hidden);
}

function changeVisibility(id) {
  const next = new Set(hidden);
  if (id === undefined) next.clear();
  else if (next.has(id)) next.delete(id);
  else next.add(id);
  setVisibility(next);
  summary = {};
  if (!shown.ids.includes(focusId)) {
    focusId = shown.ids[0];
    expanded.clear();
    if (focusId !== undefined) expanded.add(focusId);
    overview = true;
    discardOverview();
  }
  expanded.delete(id);
  render();
  const target = [...get('inventory').querySelectorAll('[data-visibility]')]
    .find(b => b.dataset.visibility === id);
  (target ?? graph).focus({preventScroll:true});
}

function inventory() {
  const search = get('search').value.toLowerCase().trim();
  const list = get('inventory');
  list.replaceChildren();
  const matches=Object.keys(roles).filter(id=>qualifiedName(id).toLowerCase().includes(search));
  if(!view.index || inventoryOffset>=matches.length)inventoryOffset=0;
  const limit=view.index?64:matches.length;
  const pageIds=matches.slice(inventoryOffset,inventoryOffset+limit);
  const current=(!overview && pageIds.includes(focusId)) ? focusId : pageIds[0];
  for (const id of pageIds) {
    const {name, detail, qualified} = roles[id];
    const row = element('div', 'inventory-row');
    const suppressed = hidden.has(id);
    const label = (suppressed ? 'Restore ' : 'Hide ') + qualified;
    const toggle = action(label, '', () => changeVisibility(id));
    toggle.dataset.visibility = id;
    toggle.title = label;
    const eye = svg('svg', {viewBox:'0 0 24 24', class:'icon', 'aria-hidden':true});
    eye.append(svg('path', {d:'M2 12 Q12 -3 22 12 Q12 27 2 12Z M15 12a3 3 0 1 1-6 0a3 3 0 1 1 6 0'}));
    if (suppressed) eye.append(svg('path', {d:'M3 3L21 21'}));
    toggle.append(eye);
    const button = action('Focus ' + qualified, '', () => focusService(id, list));
    button.disabled = suppressed;
    button.dataset.service = id;
    button.title = qualified + (view.index?'':' · ' + view.map.nodes[id].source.path);
    button.append(icon(), element('span', '', name), element('small', '', detail));
    button.setAttribute('aria-pressed', !overview && id === focusId);
    button.tabIndex = toggle.tabIndex = id === current ? 0 : -1;
    row.append(button, toggle);
    list.append(row);
  }
  if(matches.length>limit) {
    const bar=element('div','catalog-actions');
    const page=by=>{inventoryOffset+=by;inventory();list.scrollTop=0;list.scrollLeft=0;};
    if(inventoryOffset)bar.append(action('Previous participants','Previous',()=>page(-limit)));
    bar.append(element('small','',(inventoryOffset+1)+'–'+Math.min(inventoryOffset+limit,matches.length)+' of '+matches.length));
    if(inventoryOffset+limit<matches.length)bar.append(action('Next participants','Next',()=>page(limit)));
    list.append(bar);
  }
  if (!list.childElementCount) list.append(element('p', 'empty', 'No matching ' + itemNames(method.id)[1] + '.'));
}

function overviewTable(pairs) {
  const table = element('table');
  const head = table.createTHead().insertRow();
  for (const name of ['Node', 'Outgoing relationships']) head.append(element('th', '', name));
  const body = table.createTBody();
  const bySource = Map.groupBy(pairs.values(), pair => pair.from);
  for (const id of shown.ids) {
    const label = qualifiedName(id);
    const row = body.insertRow();
    const name = row.insertCell();
    name.className = 'name';
    const button = action('Explore ' + label, label, () => focusService(id));
    button.dataset.service = id;
    name.append(button, element('small', '', 'Line ' + view.map.nodes[id].source.line));
    const targets = row.insertCell();
    for (const pair of bySource.get(id) ?? []) {
      const button = action(pair.name, qualifiedName(pair.to) + ' · ' + pair.label, () => inspect(pair));
      button.dataset.key = pair.id;
      button.dataset.kind = pair.kind;
      targets.append(button);
    }
    if (!targets.childElementCount) targets.textContent = 'No matches';
  }
  graph.append(table);
}

function resize() {
  if (!scaleGraph) return;
  graphWidth = graph.clientWidth;
  const size = scaleGraph(zoom);
  scale = size.scale;
  fit = size.ratio;
  bounds = size.bounds;
  get('fit').title = fit < minimumDiagramScale ? 'Show a readable summary' : 'Fit the diagram';
  get('in').disabled = scale >= 2;
  get('out').disabled = scale <= 0.3;
}

function changeZoom(value) {
  const frame = graph.querySelector('.frame');
  const x = (graph.scrollLeft + graph.clientWidth / 2 - frame.offsetLeft) / scale;
  const y = (graph.scrollTop + graph.clientHeight / 2 - frame.offsetTop) / scale;
  zoom = value;
  resize();
  graph.scrollTo(x * scale - graph.clientWidth / 2, y * scale - graph.clientHeight / 2);
}

function qualifiedName(id) { return roles[id].qualified; }

function groupPairs(evidenceType, links=shown.links) {
  const pairs = new Map();
  for (const link of links) {
    const kind = link.kind;
    if (evidenceType !== 'all' && evidenceType !== kind) continue;
    const { from, to } = link;
    const id = JSON.stringify([from, to]);
    if (!pairs.has(id)) pairs.set(id, {id, from, to, kind, name: qualifiedName(from) + ' to ' + qualifiedName(to), links: []});
    const pair = pairs.get(id);
    if (pair.kind !== kind) pair.kind = 'both';
    pair.links.push(link);
  }
  for (const pair of pairs.values()) pair.label = connectionLabel(pair, method.relations);
  return pairs;
}

function systemLayout(edges, place, points, step, width) {
  // Filter the arrows after layout so every service stays in the same place.
  if (!diagramLayout) {
    const all = overview && filter === 'all' ? edges : [...groupPairs('all').values()];
    diagramLayout = overviewLayout(shown.ids, all, step, width);
  }
  const layout = overview ? diagramLayout : neighbourhood(diagramLayout, edges, expanded, width);
  return {...layout, origin: focusId};
}

// An arrow can span several screens. Name both ends in the fixed legend.
function describeConnection(event) {
  const pair = pairs.get(event?.target.closest('[data-key]')?.dataset.key);
  hint.hidden = open.size > 0;
  hint.textContent = pair ? qualifiedName(pair.from) + ' → ' + qualifiedName(pair.to) + ' · ' + pair.label : guidance;
}
graph.addEventListener('pointerover', describeConnection);
graph.addEventListener('focusin', describeConnection);
graph.addEventListener('pointerleave', () => describeConnection());
graph.addEventListener('focusout', () => describeConnection());
graph.addEventListener('keydown', event => {
  if (event.key === 'Escape' && returnView) {
    event.preventDefault();
    showOverview();
  }
});

function backToMap() {
  const id = selection?.pair.id;
  const source = [...graph.querySelectorAll('button[data-key]')].find(button => button.dataset.key === id);
  selection = null;
  showEvidence();
  highlight();
  (source ?? graph).focus();
}
get('back-map').onclick = backToMap;
evidence.addEventListener('keydown', event => {
  if (event.key === 'Escape' && !event.defaultPrevented) backToMap();
});

function markBranches(more) {
  for (const node of graph.querySelectorAll('[data-service]')) {
    const id = node.dataset.service;
    node.classList.toggle('expanded', expanded.has(id));
    node.classList.toggle('neighbour', more.has(id));
    const help = more.has(id) ? 'Expand neighbours in place' : 'Show service details';
    node.setAttribute('aria-description', help);
    node.title += ' · ' + help;
  }
}

function previewSite(name,source,extra) {
  const dialog=get('declaration-preview');
  const body=get('declaration-source');
  const request=new AbortController();
  get('declaration-title').textContent=extra?'Service declaration':name;
  function show(label,site){
    body.replaceChildren(excerpt(label,site,request.signal));
    if(extra?.root)body.append(element('p','folder','Suggested folder · '+extra.root));
    if(extra?.suggest_file)body.append(element('p','folder',extra.root_reason+' · '+source.path));
    if(extra?.evidence?.length){
      const bar=element('div','origin-sites');
      for(const e of [{label:'Declaration',site:source},...extra.evidence]){
        const text=e.label+' · '+e.site.path+' · line '+e.site.line;
        const button=action(text,text,()=>show(e.label,e.site));
        button.setAttribute('aria-pressed',e.site===site);
        bar.append(button);
      }
      body.prepend(bar);
    }
  }
  show(name,source);
  dialog.addEventListener('close',()=>{
    request.abort();
    body.replaceChildren();
  },{once:true});
  dialog.showModal();
}

function serviceDetails() {
  const node=view.map.nodes[focusId];
  const {source,root}=node;
  const site = source.path + ' · line ' + source.line;
  const preview = action('Preview declaration', site, () => previewSite(qualifiedName(focusId),source,node));
  preview.title = 'Preview declaration · ' + site;
  preview.setAttribute('aria-haspopup', 'dialog');
  const details = get('declaration');
  details.append(preview, sourceLink('Open declaration', source.line, source));
  const suggested = root && !implementations.selectionFor(view, focusId, bindings);
  get('role-implementation').textContent = suggested ? 'Choose source' : 'View code';
  if (suggested) {
    const path = root === '.' ? 'workspace' : root + '/';
    const folder = action('Preview ' + path, 'Preview ' + path, () => implementations(view,focusId,bindings,undefined,true));
    folder.title = (node.root_reason ?? 'Suggested folder') + ' · ' + path;
    folder.className = 'preview-folder';
    folder.setAttribute('aria-haspopup','dialog');
    details.append(folder);
  }
}

function updateCounts(visible) {
  const nodeCount = shown.ids.length;
  get('count').textContent = overview
    ? mapCounts(view.provider, nodeCount, pairs.size)
    : visible.filter(pair => pair.to === focusId).length + ' incoming · ' +
      visible.filter(pair => pair.from === focusId).length + ' outgoing';
  const visibility = get('visibility');
  visibility.hidden = !hidden.size;
  const hiddenText = hidden.size + (hidden.size === 1 ? ' hidden node' : ' hidden nodes') + ' · ' +
    shown.hiddenPairs + (shown.hiddenPairs === 1 ? ' hidden pair' : ' hidden pairs');
  visibility.querySelector('span').textContent = hiddenText;
  const filtered = filter === 'all' ? 0 : groupPairs('all').size - pairs.size;
  get('visibility-stats').textContent = hiddenText + ' · ' + filtered +
    (filtered === 1 ? ' more pair' : ' more pairs') + ' excluded by evidence type.';
}

async function relationshipSearch(capture,detail,signal,roots={}) {
  if(capture!==view)throw new Error('The selected system changed.');
  if(detail.kind==='code') {
    for(const id of Object.keys(view.map.nodes)){
      const selection=implementations.selectionFor(view,id,bindings);
      if(!Object.hasOwn(roots,id) && selection?.length===1 && !selection[0].file)
        Object.defineProperty(roots,id,{value:selection[0].path,enumerable:true});
    }
  }
  const request={snapshot:view.snapshot,provider:view.provider,scope:view.selected.id,
    overlay:view.overlay?.id,detail,roots};
  if(bindings)request.bindings=await bindings.text();
  signal.throwIfAborted();
  const data=await transport('/api/architecture/relationships',{method:'POST',signal,redirect:'error',
    headers:{'Content-Type':'application/json'},body:JSON.stringify(request)});
  signal.throwIfAborted();
  if(capture!==view || data.snapshot!==capture.snapshot || data.provider!==capture.provider ||
      data.scope!==capture.selected.id || data.overlay!==(capture.overlay?.id??null))
    throw new Error('Evidence belongs to another system or capture.');
  return data;
}

async function readPage(detail,signal) {
  const capture=view;
  const request={snapshot:capture.snapshot,provider:capture.provider,scope:capture.selected.id,
    overlay:capture.overlay?.id,detail:{filter,hidden:[...hidden],...detail}};
  if(bindings) request.bindings=await bindings.text();
  signal.throwIfAborted();
  const data=await transport('/api/architecture/page',{method:'POST',signal,redirect:'error',
    headers:{'Content-Type':'application/json'},body:JSON.stringify(request)});
  signal.throwIfAborted();
  if(view!==capture || data.snapshot!==capture.snapshot || data.provider!==capture.provider ||
      data.scope!==capture.selected.id || data.overlay!==(capture.overlay?.id??null)) {
    throw new Error('Page belongs to another system or capture.');
  }
  return data;
}

function pageContext(signal) {
  return {view, nodes:view.map.nodes, ids:shown.ids, roles, state:summary, custom, basis:view.grouping,
    overview, focusId, focus:focusService, direction:direction.value, filter, signal, read:readPage,
    save(next){
      if(signal.aborted)return;
      custom=next;
      summary={};
      render();
    },
    inspect(row) {
      if(view.index) return openReferences(row);
      const pair=pairs.get(JSON.stringify([row.from,row.to]));
      if(pair)inspect(pair);
    },
    details(node){
      view.map.nodes[focusId]=node;
      get('declaration').replaceChildren();
      serviceDetails();
      updateStatus();
    },
  };
}

function render({keepDiagramPosition = false, position, landing = false} = {}) {
  drawing?.abort();
  paging?.abort();
  drawing=new AbortController();
  const {signal}=drawing;
  if(view.index && format!=='groups')format='summary';
  pairs = groupPairs(filter);
  inventory();
  const nodeCount = shown.ids.length;
  const {visible, more} = overview ? {visible: [...pairs.values()]} :
    branchConnections(pairs.values(), expanded, direction.value);
  updateCounts(visible);
  if(view.index){
    const totals=mapCounts(view.provider, Object.keys(roles).length, view.index.pairs);
    get('count').textContent=totals+' · Paged';
    get('visibility').querySelector('span').textContent=hidden.size+' hidden';
    get('visibility-stats').textContent=hidden.size+' hidden nodes · Counts include the whole selection.';
  }
  filters.value = filter;
  get('service-tools').hidden = overview;
  get('overview').title = returnView ? 'Return to overview (Escape in the diagram)' : 'Show the full selection';
  get('collapse').hidden = overview || !!view.index || expanded.size < 2;
  updateLinks();
  get('center').hidden = !nodeCount;
  get('center').textContent = nodeCount ? qualifiedName(focusId) : '';
  get('center').title = 'Center ' + get('center').textContent;
  get('center').setAttribute('aria-label',get('center').title);
  graph.classList.toggle('whole-map',overview);
  const tabular = overview && format === 'table';
  const options = [];
  if (!view.index && connected) options.push(new Option('Diagram','diagram'));
  if (!connected) options.push(new Option('Overview','diagram'));
  options.push(new Option('Summary','summary'));
  if (overview) {
    options.push(new Option('Groups','groups'));
    if (!view.index) options.push(new Option('Table','table'));
  }
  formats.replaceChildren(...options);
  formats.hidden = options.length <= 1;
  direction.hidden = overview || !connected;
  get('role-implementation').textContent = 'View code';
  get('declaration').replaceChildren();
  if (!overview && !view.index) serviceDetails();
  updateStatus();
  get('zoom').hidden = format !== 'diagram' || !nodeCount || !connected;
  if (landing && nodeCount && connected) {
    // Measure the whole selection before creating individual controls.
    const size = layout(visible, null, systemLayout);
    if (Math.min(graph.clientWidth / size.width, graph.clientHeight / size.height) < minimumDiagramScale) {
      format = 'summary';
      get('zoom').hidden = true;
    }
  }
  formats.value = format;
  if (keepDiagramPosition && format === 'diagram') position = {...camera(), zoom:scale};
  graph.classList.toggle('tabular', tabular);
  graph.classList.toggle('summary', format === 'summary' || format==='groups');
  graph.replaceChildren();
  graph.scrollTo(0, 0);
  scaleGraph = null;
  zoom = position?.zoom ?? null;
  guidance = !connected && format==='diagram'
    ? 'Check Coverage to see what Vizzi could read.'
    : format==='groups'?'Group counts include direct connections only.'
    : view.index?'Select an item to see its connections.'
    : !visible.length ? 'No matching connections. Check the filter or switch maps.'
    : format === 'summary' ? 'Select a count to see the connections.'
    : more?.size ? 'Select + to expand a branch, or an arrow to see the connection.'
    : !overview ? 'Select an arrow to see what connects these services.'
    : method.id === 'backstage' ? 'Select an entry or an arrow to see its catalogue declaration.'
    : method.id === 'kubernetes' ? 'Select a resource to see its manifest, or an arrow to see what connects it.'
    : overviewHelp;
  if (selection && !evidenceInView(selection)) selection = null;
  showEvidence();
  if (!nodeCount) {
    graph.append(element('p', 'empty', 'All nodes are hidden. Restore a node from the inventory or choose Restore all.'));
  } else if (!connected && format==='diagram') {
    graph.append(guide(overview
      ? 'Select a name to see its code. ' + (Object.values(view.coverage)[0]?.label ?? '')
      : 'Use the source controls above to look inside ' + qualifiedName(focusId) + '.',
      overview ? mapCounts(view.provider, nodeCount, 0) : 'No connections for ' + qualifiedName(focusId)));
  } else if (format==='groups' || view.index) {
    const draw=format==='groups'?drawGroups:drawIndex;
    return draw(graph,pageContext(signal)).then(()=>{
      if(signal.aborted)return;
      if(position)graph.scrollTo(position.left,position.top);
      highlight();
    }).catch(error=>{if(!signal.aborted)report(error);});
  } else if (tabular) {
    overviewTable(pairs);
  } else if (format === 'summary') {
    const ids = overview ? shown.ids : [...new Set([...expanded, ...visible.flatMap(p => [p.from, p.to])])];
    drawSummary(graph, {ids, pairs:visible, focus:overview ? null : focusId, roles, relations:method.relations,
      state: summary, inspect, highlight, navigate: (id, button) => {
        if (overview) focusService(id, graph, button.hasAttribute('data-member'));
        else expandService(id);
      }});
  } else {
    scaleGraph = drawGraph(graph, visible, null, overview ? focusService : expandService, inspect, roles, systemLayout);
    if (!overview) markBranches(more);
    resize();
  }
  if (position) graph.scrollTo(position.left, position.top);
  else if (scaleGraph) centreGraph();
  highlight();
}

function centreGraph() {
  const node = graph.querySelector('.origin');
  const fits = bounds && scale <= fit;
  const x = fits ? bounds.x : node.offsetLeft + node.offsetWidth / 2;
  const y = fits ? bounds.y : node.offsetTop;
  graph.scrollTo(x * scale - graph.clientWidth / 2, y * scale - graph.clientHeight / 2);
}

function highlight() {
  for (const node of graph.querySelectorAll('[data-key]')) {
    const selected = node.dataset.key === selection?.pair.id && selection.filter === filter &&
      (view.index || format !== 'summary' || node.dataset.kind === selection.pair.links[selection.occurrence.selectedIndex].kind);
    node.classList.toggle('selected', selected);
    if (node.matches('button')) node.setAttribute('aria-pressed', selected);
  }
}

function evidenceInView(entry) {
  const {pair} = entry;
  return entry.filter === filter && !hidden.has(pair.from) && !hidden.has(pair.to) &&
    (overview || touchesBranch(pair, expanded, direction.value));
}

function showEvidence() {
  evidence.classList.toggle('inspecting',!!selection);
  get('back-map').hidden = !selection;
  get('skip-details').hidden = !selection;
  trail.firstElementChild.textContent = selection ? 'Connection' : 'Recent';
  for (const entry of open.values()) {
    entry.activate.setAttribute('aria-pressed', entry === selection);
    entry.panel.hidden = entry !== selection;
  }
  describeConnection();
}

function resetEvidence() {
  operations.reset();
  get('declaration-preview').close();
  setPin(null);
  for (const entry of open.values()) entry.content.request.abort();
  open.clear();
  selection = null;
  trail.replaceChildren(element('h2', '', 'Recent'));
  get('inspect').replaceChildren();
}

function resolution(link) {
  const info = [];
  if (link.variable_lines.length) {
    const noun = link.variable_lines.length === 1 ? 'line' : 'lines';
    info.push(bindings.name + ' · ' + noun + ' ' + link.variable_lines.join(', '));
  }
  if (link.used_default) info.push('Uses default');
  return info.join(' · ');
}

function referenceContent(pair, link, target) {
  const request = new AbortController();
  const search = element('div');
  const fragments = element('div', 'fragments');
  let preview;
  request.signal.addEventListener('abort', () => preview?.abort(), {once:true});
  function showPair(leftName, left, rightName, right) {
    preview?.abort();
    preview = new AbortController();
    fragments.replaceChildren(
      excerpt(leftName, left, preview.signal),
      excerpt(rightName, right, preview.signal));
  }
  const declarations = () => showPair(qualifiedName(pair.from), link.operation?.client??link.source, qualifiedName(pair.to), link.operation?.server??target);
  if(link.operation) {
    const record={view,link,matches:[link.operation],index:0,client:view.map.nodes[pair.from].root,server:view.map.nodes[pair.to].root};
    search.className='direct-operation';
    search.append(element('span','','Possible HTTP call · '+link.label),
      action('Trace client','Trace client',()=>operations.trace(record,'client')),
      action('Trace handler','Trace handler',()=>operations.trace(record,'server')));
  }
  declarations();
  const code=link.lookup && codeSearch(search, {
    link, view, read:relationshipSearch, callers:relations.show, showPair, declarations, signal: request.signal,operations,
    selected:id=>implementations.selectionFor(view,id,bindings),
  });
  return {request, search, fragments,code};
}

function openPeer(capture, link, site) {
  if (view !== capture || !view.map.links.includes(link)) return;
  const next = new Set(hidden);
  next.delete(link.from);
  next.delete(link.to);
  setVisibility(next);
  filter = link.kind;
  focusService(link.from);
  const pair = pairs.get(JSON.stringify([link.from,link.to]));
  inspect(pair, link.kind, link);
  selection.state = navigation();
  selection.occurrence.focus();
  const code=selection.content.code;
  if (site && code) {
    operations.fromSite(link);
    code.fromSite(site);
  }
  return code;
}

function pairPage(row,data) {
  const {from,to}=row;
  view.map.nodes[from]=data.from;
  view.map.nodes[to]=data.to;
  const links=data.items;
  const label=data.total+' reference'+(data.total===1?'':'s');
  return {id:JSON.stringify([from,to]),from,to,links,label,page:data};
}

async function openReferences(row,offset=0,entry) {
  paging?.abort();
  paging=new AbortController();
  const {signal}=paging;
  const {from,to}=row;
  const key=filter+'/'+JSON.stringify([from,to]);
  if(!entry && open.has(key))return inspect(open.get(key).pair);
  try{
    const data=await readPage({kind:'references',from,to,offset,hidden:[],filter:entry?.filter??filter},signal);
    if(signal.aborted || (entry && entry!==selection))return;
    if(!data.items.length)throw new Error('No references on this page.');
    const pair=pairPage(row,data);
    if(entry)entry.replacePage(pair);
    else inspect(pair);
  }catch(error){if(!signal.aborted)report(error);}
}

function referenceControls(entry,header) {
  const controls=element('span','reference-pages');
  header.append(controls);
  entry.replacePage=(page,index=0)=>{
    Object.assign(entry.pair,page);
    const select=entry.occurrence;
    select.render();
    select.selectedIndex=index;
    show();
    select.onchange();
    select.focus();
  };
  function show(){
    const {pair}=entry;
    const {total,offset,next}=pair.page;
    const move=to=>openReferences(pair,to,entry);
    controls.replaceChildren(element('small','',(offset+1)+'–'+(offset+pair.links.length)+' of '+total));
    if(offset)controls.append(action('First references','First',()=>move(0)),
      action('Previous references','Previous',()=>move(offset-32)));
    if(next!=null)controls.append(action('Next references','Next',()=>move(next)),
      action('Last references','Last',()=>move(Math.floor((total-1)/32)*32)));
  }
  show();
}

function inspect(pair, kind, reference) {
  const fromMap = graph.contains(document.activeElement);
  const key = filter + '/' + pair.id;
  if (!open.has(key)) {
    const panel = element('div');
    get('inspect').append(panel);
    const title = connectionTitle(pair, roles, view.map.nodes);
    const tab = element('span');
    const fullTitle = qualifiedName(pair.from) + ' → ' + qualifiedName(pair.to) + ' · ' + pair.label;
    const activate = action('Revisit ' + fullTitle, title, () => {
      const entry = open.get(key);
      if (entry.state.overview) discardOverview();
      else rememberOverview(activate);
      selection = entry;
      restore(entry.state);
    });
    activate.title = fullTitle;
    tab.append(activate, action('Close ' + fullTitle, '×', () => {
      const entry = open.get(key);
      entry.content.request.abort();
      if (returnView?.entry === entry) {
        returnView.content.request.abort();
        returnView.entry = returnView.content = null;
      }
      tab.remove();
      panel.remove();
      open.delete(key);
      if (selection === entry) {
        selection = [...open.values()].findLast(evidenceInView);
        showEvidence();
      }
      highlight();
      (main.hidden ? coverageButton : selection?.activate ?? graph).focus();
    }));
    trail.append(tab);
    const header = element('div', 'pair-head');
    const occurrence = referencePicker(pair,evidence);
    const entry = {pair, filter, state: navigation(), occurrence, activate, panel};
    open.set(key, entry);
    const origin = element('span', 'resolution');
    const destination = element('span');
    const origins=element('div','origin-sites');
    header.append(occurrence.root, origin, destination,origins);
    if(pair.page)referenceControls(entry,header);
    const body = element('div');
    panel.append(header, body);
    occurrence.onchange = () => {
      occurrence.sync();
      // Retain just the overview's occurrence. Reattaching its source and
      // form before restoring scroll avoids a temporary loading layout.
      const saved = returnView?.entry === entry ? returnView : null;
      if (entry.content && entry.content !== saved?.content) entry.content.request.abort();
      const link = pair.links[occurrence.selectedIndex];
      origin.textContent = resolution(link);
      origins.replaceChildren(...(link.evidence??[]).map(({label,site})=>{
        const text=label+' · '+site.path+' · line '+site.line;
        return action(text,text,()=>previewSite(label,site));
      }));
      const target = link.target ?? view.map.nodes[pair.to].source;
      destination.textContent = '→ ' + target.path + ' · line ' + target.line;
      const reuse = saved?.occurrence === occurrence.selectedIndex && saved.pair.page?.offset===pair.page?.offset;
      entry.content = reuse ? saved.content : referenceContent(pair, link, target);
      body.replaceChildren(entry.content.search, entry.content.fragments);
      if (reuse) updateStatus();
      if (format === 'summary' && entry === selection) highlight();
    };
  }
  selection = open.get(key);
  if(reference && pair.page && pair!==selection.pair) {
    const index=pair.links.indexOf(reference);
    if(pair.page.offset!==selection.pair.page.offset)selection.replacePage(pair,index);
    reference=selection.pair.links[index];
  }
  pair=selection.pair;
  if (reference && pair.links[selection.occurrence.selectedIndex] !== reference) {
    selection.occurrence.selectedIndex = pair.links.indexOf(reference);
    selection.occurrence.onchange();
  } else if (kind && pair.links[selection.occurrence.selectedIndex].kind !== kind) {
    selection.occurrence.selectedIndex = pair.links.findIndex(link => link.kind === kind);
    selection.occurrence.onchange();
  } else if (!selection.content) selection.occurrence.onchange();
  showEvidence();
  highlight();
  if (!loading) {
    evidence.scrollTop = 0;
    if (fromMap && document.activeElement.matches(':focus-visible')) {
      if (selection.panel.querySelector('.code-results:not([hidden])')) evidence.focus();
      else selection.occurrence.focus();
    }
    if (matchMedia('(max-width:700px)').matches) evidence.scrollIntoView({block:'start'});
  }
  const tab = selection.activate.parentElement;
  if (tab.offsetLeft < trail.scrollLeft || tab.offsetLeft + tab.offsetWidth > trail.scrollLeft + trail.clientWidth) {
    trail.scrollLeft = tab.offsetLeft;
  }
}

function setPin(record) {
  pinRequest?.abort();
  pinnedEvidence = record;
  const container = get('pinned');
  container.hidden = !record;
  container.replaceChildren();
  if (!record) return;
  pinRequest = new AbortController();
  container.append(excerpt(record.name, record.descriptor, pinRequest.signal, record.source));
}

function sourceLink(label, line, {file, version, column}) {
  const { snapshot } = view;
  const link = element('a', '', label);
  const params=new URLSearchParams({architecture:architectureTab,'editor-file':file,snapshot,version,line});
  if(column!=null)params.set('architecture-column',column);
  link.href = '/browse#' + params;
  link.dataset.currentSource = snapshot;
  link.hidden = snapshot !== latest;
  if (window.parent === window) {
    link.target = '_blank';
    link.rel = 'noopener';
  }
  return link;
}

function excerpt(name, descriptor, signal, pinnedWindow, implementation = false, cache) {
  const {snapshot}=pinnedWindow??view;
  const { file, version, path, line } = descriptor;
  const pinned = Boolean(pinnedWindow);
  let verified = pinnedWindow ?? (cache?.item === descriptor && cache.source.snapshot === snapshot ? cache.source : null);
  const card = element('article');
  const header = element('div', 'fragment-head');
  const heading = (pinned ? 'Pinned ' : '') + name;
  card.setAttribute('aria-label', heading);
  const verb = pinned ? 'Unpin' : 'Pin';
  const pin = action(verb + ' ' + name, verb, () => {
    setPin(pinned ? null : {name, descriptor, source: verified});
    if (pinned) {
      (main.hidden ? coverageButton : selection?.activate ?? graph).focus();
    }
  });
  pin.disabled = !pinned;
  header.append(element('strong', '', heading));
  header.append(element('small', '', path));
  if(pinned && snapshot!==view.snapshot) {
    header.append(element('small','past-source','Earlier capture · '+snapshot.slice(0,8)+' · line '+line));
  } else header.append(sourceLink('Open in Browse', line, descriptor));
  if (!implementation) header.append(pin);
  const preview = createSourceExcerpt();
  excerpts.add(preview);
  signal.addEventListener('abort', () => {
    excerpts.delete(preview);
    preview.dispose();
  }, {once:true});
  preview.setReflow(reflow);
  card.append(header, preview.code);
  if (verified) {
    preview.show(verified, line);
    return card;
  }
  preview.code.textContent = 'Loading source…';
  const params = new URLSearchParams({ snapshot, file, version, line_start: line, line_count: implementation ? 24 : 6, outline_count: 1, reflow: true });
  if (descriptor.column != null) {
    params.set('column_line', line);
    params.set('column', descriptor.column);
    params.set('prefer_full_line', 'true');
  }
  const ready=transport('/api/window?' + params, {signal}).then(source => {
    if (signal.aborted) return;
    if (source.snapshot !== snapshot || source.file !== file || source.version !== version) {
      throw new Error('Source changed. Refresh the service map.');
    }
    verified = source;
    if (cache) Object.assign(cache, {item:descriptor, source});
    preview.show(verified, line);
    pin.disabled = false;
  }).catch(error => {
    if (!signal.aborted) preview.code.textContent = error.message;
  });
  pendingExcerpts.add(ready);
  ready.finally(()=>pendingExcerpts.delete(ready));
  return card;
}

const startup = createStartup({
  transport, onError: report, onState(state) { initial = state; updateStatus(); },
});
followChanges({
  session: () => ({
    receive(change) {
      latest = change.status.snapshot;
      startup.receive(change.status, change.stream);
      if (!view && latest && !loading) void load(latest);
      updateStatus();
      return true;
    },
    close(error) { if (error) get('status').textContent = 'Reconnecting to workspace…'; },
  }),
});
get('systems').onclick=systems.show;
mapTools.addEventListener('click',event=>{
  if (event.target.closest('button')) mapTools.open=false;
}, true);
get('relationships').onclick=()=>relations.show({mode:'messages'});
get('find-callers').onclick=()=>relations.show({mode:'callers',focus:focusId});
get('refresh').onclick = () => {
  if (!latest) return startup.activate();
  if (automatic && !connected && !hasNodes(view)) return load(latest,undefined,undefined,undefined,'auto');
  return load(latest, view?.selected?.id, view?.overlay?.id, bindings);
};
get('role-implementation').onclick = () => implementations(view, focusId, bindings);
get('implementation').addEventListener('close', () => {
  if (!overview && view?.map?.nodes[focusId]?.source && implementations.selectionFor(view,focusId,bindings)) {
    get('declaration').querySelector('.preview-folder')?.remove();
    get('role-implementation').textContent = 'View code';
  }
});
provider.onchange = () => {
  get('systems-dialog').close();
  load(view.snapshot, undefined, undefined, undefined, provider.value);
};
files.onchange = () => {
  get('systems-dialog').close();
  load(view.snapshot, files.value);
};
get('configure').onclick = () => {
  config.returnValue = '';
  get('base-name').textContent = view.selected.label;
  get('overlay').replaceChildren(new Option('None', ''),
    ...view.scopes.filter(item => item.id !== view.selected.id).map(item => new Option(item.label, item.id)));
  get('overlay').value = view.overlay?.id ?? '';
  get('reuse').hidden = !bindings;
  get('reuse').querySelector('span').textContent = bindings ? 'Keep ' + bindings.name + ' unless replaced' : '';
  get('keep').checked = Boolean(bindings);
  config.showModal();
};
config.onclose = () => {
  const variables = get('bindings').files[0] ?? (get('keep').checked ? bindings : null);
  get('bindings').value = '';
  if (config.returnValue === 'apply') load(view.snapshot, view.selected.id, get('overlay').value, variables);
};
get('clear').onclick = () => load(view.snapshot, view.selected.id);
inventoryKeys(get('inventory'),get('search'));
get('search').oninput = ()=>{inventoryOffset=0;inventory();};
get('overview').onclick = showOverview;
formats.onchange = () => {
  format = formats.value;
  render();
};
filters.onchange = () => {
  filter = filters.value;
  summary = {};
  render({keepDiagramPosition:true});
};
get('restore-all').onclick = () => changeVisibility();
get('center').onclick = () => {
  if (view.index) graph.scrollTo(0,0);
  else if (scaleGraph) centreGraph();
  else graph.querySelector('.hub.origin')?.scrollIntoView({block:'center', inline:'nearest'});
};
get('collapse').onclick = collapseBranches;
direction.onchange = () => { summary = {}; render(); };
coverageButton.onclick = showCoverage;
get('out').onclick = () => changeZoom(Math.max(0.3, scale / 1.2));
get('in').onclick = () => changeZoom(Math.min(2, scale * 1.2));
get('fit').onclick = () => {
  if (fit < minimumDiagramScale) {
    format = 'summary';
    render();
    formats.focus();
  } else {
    changeZoom(fit);
    centreGraph();
  }
};
new ResizeObserver(() => {
  const widthChanged = graphWidth !== graph.clientWidth;
  const previousScale = scale;
  resize();
  if ((widthChanged || scale !== previousScale) && !overview && scaleGraph && !main.hidden) centreGraph();
}).observe(graph);
