import { diagramCamera } from '/service-map-controls.js';
import { installAppHeader } from '/app-header.js';
import { installAppearance, installCodeLayout } from '/appearance.js';
import { createStartup } from '/startup.js';
import { followChanges } from '/updates.js';
import { fetchRead } from '/read-retry.js';
import { installWorkspaceDelivery } from '/editor-delivery.js';
import {
  configurationText, connectionLabel, connectionLayer, connectionOrigins, connectionTitle, explainFilters, inventoryKeys, layerLabels,
  itemNames, mapCounts, participantNames, mapPositionCodec, referenceLayer, referencePicker, updateFilters,
} from '/service-map-controls.js';
import { codeSearch } from '/service-operations.js';
import { relationships, supportsRelationships } from '/service-relationships.js';
import { implementationPicker, sourceSummary, sourcePath, suggestedSource } from '/service-implementation.js';
import { serviceEntries } from '/service-entries.js';
import { eligibleLocation, sourceRoot } from '/service-source.js';
import { architectureHost, departure, takeInlineChoice } from '/architecture-links.js';
import { declarationAnchor } from '/service-trace.js';
import { operationTrail } from '/operation-trail.js';
import { branchConnections, neighbourhood, overviewLayout, touchesBranch } from '/service-overview.js';
import { visibleMap } from '/service-summary.js';
import { drawGroups, drawIndex, readerGroups } from '/service-groups.js';
import { associations } from '/service-associations.js';
import { systemPicker } from '/service-systems.js';
import { drawSummary } from '/service-summary-view.js';
import { createSourceExcerpt } from '/source-layout.js';

// The hosted view and the local experiment both use service-graph.js.
const get = id => document.getElementById(id);
const graph = get('graph');
const hint = get('connection-hint');
const evidence = get('evidence');
const mapTools = get('map-tools');
const provider = get('provider');
const config = get('config');
const main = document.querySelector('main');
const coverageButton = get('coverage');
const legend = coverageButton.parentElement;
const trail = get('trail');
for(const [layer,origin] of Object.entries(connectionOrigins)) {
  const key=element('span','',origin.label);
  key.dataset.layer=layer;
  get('layer-key').append(key);
}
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

let latest, view, method, loading, initial, selection, focusId, roles, stream;
let filter = 'all', overview = true, format = 'diagram';
let hidden = new Set(), shown, summary = {};
let scaleGraph, guidance;
const diagram=diagramCamera(graph,get('zoom'));
let pinRequest, pinnedEvidence, returnView;
let expanded = new Set();
let bindings, automatic=false, connected=false;
let diagramLayout, branchLayout, pairs = new Map(), entryRead;
let groupsTemporary=false, custom = new Map(), inventoryOffset = 0, drawing, paging, restoration;
const systems = systemPicker(get('systems-dialog'),{
  current:()=>view, transport, browse:sourceLink, latest:()=>latest,
  preview:(name,site,signal)=>excerpt(name,site,signal,null,true),
  activate:(capture,item,file)=>load(capture.snapshot,item.scope,item.overlay,file,item.provider),
});
const open = new Map();
const implementations = implementationPicker({transport, qualifiedName, openPeer,explore:exploreLink,readPage,
  onChange:sourceChanged, browsePicker, currentCapture:()=>latest,
  focusWorkload(id){
    const visible=new Set(hidden);
    visible.delete(id);
    setVisibility(visible);
    get('search').value='';
    focusService(id);
  },
  relationships:options=>relations.show(options),
  preview: (name, site, signal, cache) => excerpt(name, site, signal, null, true, cache)});
const mappings=associations(get('associations-dialog'),get('associations'),{
  systems, transport,
  current(){
    const id=overview || !hasNodes(view)?null:focusId;
    return {view,id,title:id!=null?qualifiedName(id):null,method:method.label};
  },
  selected:id=>implementations.selectionFor(view,id,bindings),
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
  returnTo:offerPosition,
  saveSource:acceptSource,
  propose:proposeLocation,
  async lookup(source) {
    const result=await implementations.associations(view,bindings,source);
    return {...result,system:[view.selected.label,view.overlay?.label].filter(Boolean).join(' · ')};
  },
  async open({id,selected,view:original,match,transient}){
    const valid=()=>!loading && view===original && latest===view.snapshot;
    const matches=transient ? implementations.isTemporary(selected) : implementations.selectionFor(view,id,bindings)===selected;
    if (!valid() || !matches) throw new Error('Selection or capture changed. Refresh Architecture and look up the source again.');
    const dialog=get('implementation');
    if (dialog.open && dialog.hasAttribute('data-draft')) throw new Error('Finish editing the source selection in Architecture first.');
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

function updateStatus() {
  const old = view && latest !== view.snapshot;
  get('associations').disabled=Boolean(loading) || !view || (!overview && !view.map?.nodes[focusId]?.source);
  get('find-callers').disabled=get('relationships').disabled=Boolean(loading) || !hasNodes(view);
  get('impl-stale').hidden = !old;
  get('systems').disabled = Boolean(loading) || !view;
  const resume=get('resume-map');
  if(resume)resume.disabled=!!loading;
  get('link-sources').disabled=Boolean(loading) || !hasNodes(view);
  get('structure').disabled=get('interactions').disabled=get('associations').disabled;
  get('manage-source').disabled = get('role-implementation').disabled = get('associations').disabled;
  const suggestion = get('source-preview').querySelector('.preview-folder');
  if (suggestion) suggestion.disabled = get('role-implementation').disabled;
  for (const link of document.querySelectorAll('[data-current-source]')) link.hidden = link.dataset.currentSource !== latest;
  provider.disabled = Boolean(loading) || !view;
  get('configure').disabled = get('configuration').disabled = Boolean(loading) || !view?.selected;
  get('clear').disabled = Boolean(loading);
  get('refresh').disabled = Boolean(loading) || (!latest && (!initial?.action || initial.busy));
  const refresh=get('refresh');
  const label=old ? 'Refresh to latest' : initial?.action ?? 'Refresh';
  if (label==='Refresh') iconButton(refresh,'refresh',label);
  else {
    refresh.removeAttribute('aria-label');
    refresh.title=refresh.textContent=label;
  }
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
  // Ordinary environment settings are useful when diagnosing a missing
  // address, but they are expected inputs and need no warning.
  const omitted = Math.max(0,(map?.omissions ?? 0) - (view.coverage.non_address?.count ?? 0));
  const unresolved = map?.unresolved ?? 0;
  const other = Math.max(0,omitted - unresolved);
  get('coverage-info').close();
  get('coverage-reasons').replaceChildren();
  get('coverage-other').replaceChildren();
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
  coverageButton.title = coverageWarnings().map(reason => reason.label).join(' · ') || 'What this map includes';
  const stats=get('stats');
  stats.replaceChildren(method.label);
  for (const scope of [selected,overlay]) {
    if(scope)stats.append(' · ',element('code','',scope.label));
  }
  if(bindings)stats.append(' · Variables supplied');
  stats.append(' · Capture ',element('code','',view.snapshot.slice(0,8)));
  get('visibility-stats').hidden = main.hidden;
  get('visibility-stats').textContent = '';
  get('omissions').textContent = map ? [
    Object.keys(map.nodes).length + ' nodes',
    (view.index?.references ?? map.links.length) + ' matched references',
    unresolved && unresolved + (unresolved === 1 ? ' unresolved reference' : ' unresolved references'),
    other && other + (other === 1 ? ' other omission' : ' other omissions'),
  ].filter(Boolean).join(' · ') : error ?? 'No eligible inputs. Check which files were captured and whether the workspace excludes them.';
  get('empty').hidden = !main.hidden || Boolean(error) || (automatic && !omitted);
  get('empty').textContent = selected
    ? (method.scope_label?'No supported declarations in this selection. ':'') + omitted + (omitted === 1 ? ' entry' : ' entries') +
      ' left unmapped, including ' + unresolved + (unresolved === 1 ? ' unresolved reference. ' : ' unresolved references. ')
    : method.empty;
}

function coverageWarnings() {
  return Object.values(view.coverage).filter(reason=>reason!==view.coverage.non_address);
}

function showCoverage() {
  const reasons = get('coverage-reasons');
  reasons.replaceChildren();
  const other=get('coverage-other');
  other.replaceChildren();
  for (const [key,{label, action, count, locations}] of Object.entries(view.coverage)) {
    const ordinary=key==='non_address';
    const details = element('details');
    const summary = element('summary');
    const title=element('span');
    title.append(configurationText(ordinary?'Other environment variables':label));
    summary.append(element('strong', '', count),title);
    const body = element('div');
    const advice=element('p');
    advice.append(configurationText(ordinary?'These values did not match a URL or host and port.':action));
    body.append(advice);
    const list = element('ul');
    for (const site of locations) {
      const text = site.line ? site.path + ' · line ' + site.line : site.path;
      const row = element('li');
      const location=element('span');
      if(site.setting)location.append(element('code','',site.setting),' · ');
      location.append(element('code','',site.path),site.line?' · line '+site.line:'');
      row.append(location);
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
    (ordinary?other:reasons).append(details);
  }
  const dialog = get('coverage-info');
  dialog.showModal();
  dialog.scrollTop = 0;
}

async function load(snapshot, file, overlay, variables, requested = view?.provider ?? 'auto', position) {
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
    if (!position && view?.snapshot===snapshot && view.provider===result.provider && view.selected?.id===result.selected?.id &&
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
    const saved=position ?? systems.previous(result,variables);
    drawing?.abort();
    paging?.abort();
    restoration?.abort();
    get('service-analysis').hidden=true;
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
    groupsTemporary=false;
    custom=new Map();
    diagramLayout = branchLayout = null;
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
    const [item, items] = itemNames(method.id);
    get('inventory-title').textContent = items[0].toUpperCase() + items.slice(1);
    get('search').placeholder = 'Find ' + (item === 'item' ? 'an ' : 'a ') + item + '…';
    get('search').setAttribute('aria-label','Find ' + item);
    get('method-help').replaceChildren(configurationText(method.help),view.index
      ? ' This inventory counts all matched references. Neighbours and source references load in pages. Diagram, Table, configured peer suggestions and multi-hop trails need a full graph.'
      : '');
    get('configure').hidden = !method.configuration;
    get('find-callers').hidden = get('relationships').hidden = !hasNodes(view) || !supportsRelationships(view);
    filters.hidden = method.relations.length < 2;
    get('filter-tools').hidden = !(view.index?.references ?? view.map?.links.length);
    formats.hidden = !hasNodes(view);
    bindings = variables;
    get('clear').hidden = get('configuration').hidden = !view.overlay && !bindings;
    main.classList.toggle('layered',!!view.overlay);
    get('layer-key').hidden = !view.overlay;
    get('configuration').textContent = [
      view.overlay && 'Overlay · ' + view.overlay.label,
      bindings && 'Variables · ' + bindings.name,
    ].filter(Boolean).join(' / ');
    get('configuration').title = get('configuration').textContent;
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
    get('link-sources').hidden=main.hidden;
    get('skip-details').hidden = true;
    (main.hidden?get('empty-actions'):get('cards')).prepend(get('pinned'));
    updateCoverage();
    if (main.hidden) {
      mappings.update();
      if(saved){
        setPin(saved.pin);
        changes(['This system has no readable map. Previous locations are no longer available.']);
      }
      return;
    }
    // Keep the previous inventory inert while saved links are rechecked.
    main.inert=true;
    let sourceWarning;
    try {sourceWarning=await implementations.loadSources(stream,view,bindings);}
    finally {main.inert=false;}
    custom=readerGroups(view,variables).load()??new Map();
    const { nodes, links } = view.map;
    shown = visibleMap(Object.keys(nodes), links, hidden);
    const degree = new Map(Object.keys(nodes).map(id => [id, 0]));
    for (const { from, to } of links) {
      for (const id of [from, to]) degree.set(id, degree.get(id) + 1);
    }
    const describe=participantNames(nodes);
    roles = Object.fromEntries(Object.entries(nodes).map(([id, node]) => {
      const layer = layerLabels[node.layer];
      const detail = layer ?? (node.context ? node.kind + ' · ' + node.context : method.id === 'compose' ? '' : node.kind);
      const {name,qualified}=describe(node);
      const savedSource=sourceSummary(implementations.selectionFor(view,id,bindings));
      return [id, {name, detail, qualified, layer:node.layer, savedSource}];
    }));
    filters.replaceChildren(new Option('All connections','all'),
      ...method.relations.map(relation => new Option(relation.filter, relation.id)));
    if(compare)({focusId,overview,format}=compare);
    if (!degree.has(focusId)) focusId = [...degree].sort((a,b) => b[1] - a[1])[0][0];
    expanded.add(focusId);
    get('total').textContent = degree.size;
    if(saved)await resume(saved);
    else render({landing: !view.index && !compare});
    if(sourceWarning) changes([get('changes').querySelector('span')?.textContent,sourceWarning].filter(Boolean));
  } catch (error) {
    if (view) provider.value = view.provider;
    if (error.status === 404 && file && view && view.snapshot !== snapshot) {
      const previousPin=pinnedEvidence;
      loading = false;
      await load(snapshot, overlay ? file : undefined, undefined, undefined, requested);
      if(previousPin && main.hidden)setPin(previousPin);
      changes(['The previous selection is no longer available. Check the current inputs.']);
      return;
    }
    if (position || (!view && file)) throw error;
    report(error);
  } finally {
    loading = false;
    updateStatus();
  }
}

// Scope keys are local to a provider and configuration. Checkpoints hold
// coordinates, never a bindings file or the results of variable expansion.
function checkpoint(live=false) {
  const inventory=get('inventory');
  function reference(entry,pair=entry.pair,index=entry.occurrence.selectedIndex,content=entry.content) {
    const {from,to,links,page}=pair;
    const link=links[index];
    const destination=link.target??view.map.nodes[to].source;
    return {from,to,filter:entry.filter,state:entry.state,active:entry===selection,
      support:JSON.stringify(link.evidence??[]),
      kind:link.kind,label:link.label,path:link.source.path,version:link.source.version,line:link.source.line,
      destination:destination.path,targetLine:destination.line,targetVersion:destination.version,
      offset:page?.offset??0,index,code:bindings && !live?null:content.code?.bookmark()};
  }
  return {state:navigation(),snapshot:view.snapshot,groupsTemporary,custom:new Map(custom),collapsed:evidence.hidden,
    hops:bindings && !live?null:operations.bookmark(),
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

function departurePosition() {
  if (!hasNodes(view)) return;
  const place={...checkpoint(true),pin:pinnedEvidence};
  const name=overview ? view.selected.label : qualifiedName(focusId);
  const {snapshot,provider,selected,overlay}=view;
  return {name,snapshot,provider,scope:selected.id,overlay:overlay?.id,system:systems.active(),
    place:JSON.parse(JSON.stringify(place,mapPositionCodec.encode),mapPositionCodec.decode)};
}

function offerPosition(saved) {
  const bar=get('return-position');
  bar.replaceChildren();
  const current=departurePosition();
  const dismiss=action('Dismiss return position','×',()=>{bar.hidden=true;});
  const unavailable=()=>!saved || saved.snapshot!==view.snapshot ||
    (saved.system!==systems.active() && JSON.parse(saved.system)[3]!=null);
  bar.hidden=false;
  if (unavailable()) {
    bar.replaceChildren(element('span','','The earlier map position has expired or needs its original configuration.'),dismiss);
    return;
  }
  if (saved.system===current?.system && JSON.stringify(saved.place,mapPositionCodec.encode)===
      JSON.stringify(current.place,mapPositionCodec.encode)) {
    bar.hidden=true;
    return;
  }
  const resumeButton=action('Resume '+saved.name,'Resume '+saved.name,async()=>{
    if (loading || unavailable()) return;
    const previous=departurePosition();
    bar.hidden=true;
    try {
      await load(saved.snapshot,saved.scope,saved.overlay,saved.system===systems.active()?bindings:undefined,saved.provider,saved.place);
      // A second source tab can return while this map is reading its pin.
      if (!resumeButton.isConnected) return;
      if (previous) offerPosition(previous);
      (overview ? graph : get('service-name')).focus({preventScroll:true});
    } catch(error) {report(error);}
  });
  resumeButton.id='resume-map';
  resumeButton.disabled=!!loading;
  bar.append(element('span','','You moved on since opening the source.'),resumeButton,dismiss);
}

function available(state) {
  const has=id=>Object.hasOwn(roles,id);
  const hidden=new Set([...state.hidden].filter(has));
  const focus=has(state.focusId)?state.focusId:Object.keys(roles).find(id=>!hidden.has(id));
  const expanded=new Set([...state.expanded].filter(has));
  if(focus && focus!==state.focusId)expanded.add(focus);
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
  groupsTemporary=!!saved.groupsTemporary;
  if(bindings || groupsTemporary)custom=new Map([...saved.custom].filter(([id])=>exists(id)));
  if([...saved.custom.keys()].some(id=>!exists(id)))notes.push('Missing participants were removed from groups.');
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
  setDetailsCollapsed(!selection && !!saved.collapsed);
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
  return {left: graph.scrollLeft, top: graph.scrollTop, ...diagram.position()};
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

function selectService(id) {
  if (focusId===id && format==='diagram') return;
  const keepDiagramPosition = format === 'diagram';
  format = 'diagram';
  focusId = id;
  render({keepDiagramPosition});
  (graph.querySelector('.origin')??graph).focus({preventScroll:true});
}

function visibleServices() {
  return new Set([...activeBranches(),focusId]);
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
  const branches = activeBranches();
  const excluded = (link,ids) => ids.has(link.from) || ids.has(link.to);
  const preserveCamera = !overview && format === 'diagram' && !branches.has(id) &&
    !view.map.links.some(link => (filter === 'all' || filter === link.kind) &&
      touchesBranch(link,branches,direction.value) && excluded(link,hidden)!==excluded(link,next));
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
  render({keepDiagramPosition:preserveCamera});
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
    const {name, qualified} = roles[id];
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
    if (roles[id].layer) button.dataset.layer = roles[id].layer;
    button.title = qualified + (view.index?'':' · ' + view.map.nodes[id].source.path);
    button.append(icon(), element('span', '', name), serviceDetail(roles[id]));
    markSource(button);
    button.setAttribute('aria-pressed', !overview && id === focusId);
    button.tabIndex = toggle.tabIndex = id === current ? 0 : -1;
    row.append(button, toggle);
    list.append(row);
  }
  if(matches.length>limit) {
    const bar=element('div','catalog-actions');
    const page=by=>{inventoryOffset+=by;inventory();list.scrollTop=0;list.scrollLeft=0;};
    if(inventoryOffset)bar.append(pageAction('Previous participants','previous',()=>page(-limit)));
    bar.append(element('small','',(inventoryOffset+1)+'–'+Math.min(inventoryOffset+limit,matches.length)+' of '+matches.length));
    if(inventoryOffset+limit<matches.length)bar.append(pageAction('Next participants','next',()=>page(limit)));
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
    if (roles[id].layer) name.dataset.layer = roles[id].layer;
    const button = action('Explore ' + label, label, () => focusService(id));
    button.dataset.service = id;
    markSource(button);
    name.append(button, element('small', '', (roles[id].layer ? roles[id].detail + ' · ' : '') + 'Line ' + view.map.nodes[id].source.line));
    const targets = row.insertCell();
    for (const pair of bySource.get(id) ?? []) {
      const button = action(pair.name, qualifiedName(pair.to) + ' · ' + pair.label, () => selectConnection(pair));
      button.dataset.key = pair.id;
      button.dataset.kind = pair.kind;
      if (pair.layer) {
        button.dataset.layer = pair.layer;
        button.prepend(element('span','connection-origin',pair.badge));
        button.setAttribute('aria-description',pair.description);
        button.title=pair.description;
      }
      targets.append(button);
    }
    if (!targets.childElementCount) targets.textContent = 'No matches';
  }
  graph.append(table);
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
  for (const pair of pairs.values()) {
    pair.label = connectionLabel(pair, method.relations);
    if (view.overlay) {
      pair.layer = connectionLayer(pair.links);
      const origin=connectionOrigins[pair.layer];
      pair.badge = origin.badge;
      pair.description = pair.label + ' · ' + origin.label;
    }
  }
  return pairs;
}

function activeBranches() {
  return direction.value === 'both' ? expanded : new Set([focusId]);
}

function systemLayout(edges, place, points, step, width) {
  // Reserve room for the origin badge, including when changing filters.
  if (view.overlay) step+=44;
  // Branches keep the full map’s coordinates even when unrelated nodes are hidden.
  if (!overview) {
    branchLayout ??= overviewLayout(Object.keys(roles), [...groupPairs('all',view.map.links).values()],step,width);
    return {...neighbourhood(branchLayout,edges,visibleServices(),width), origin:focusId};
  }
  diagramLayout ??= overviewLayout(shown.ids, filter === 'all' ? edges : [...groupPairs('all').values()],step,width);
  if (!hidden.size) branchLayout = diagramLayout;
  return {...diagramLayout, origin:focusId};
}

// An arrow can span several screens. Name both ends in the fixed legend.
function describeConnection(event) {
  const pair = pairs.get(event?.target.closest('[data-key]')?.dataset.key);
  hint.hidden = open.size > 0;
  hint.textContent = pair ? qualifiedName(pair.from) + ' → ' + qualifiedName(pair.to) + ' · ' + (pair.description ?? pair.label) : guidance;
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

// Programmatic inspection (restoring a map or following a trail) must
// always open the requested reference, even if it is already selected.
function selectConnection(pair, kind) {
  if (selection?.pair.id === pair.id && selection.filter === filter &&
      (!kind || kind === selection.pair.links[selection.occurrence.selectedIndex].kind)) {
    return backToMap();
  }
  inspect(pair,kind);
}

function setDetailsCollapsed(collapsed) {
  evidence.hidden = collapsed;
  const button = get('show-details');
  iconButton(button,collapsed?'up':'down',collapsed?'Show saved details':'Hide saved details');
  button.setAttribute('aria-expanded', !collapsed);
}
get('show-details').onclick = () => setDetailsCollapsed(!evidence.hidden);

function backToMap() {
  const id = selection?.pair.id;
  const source = [...graph.querySelectorAll('button[data-key]')].find(button =>
    button.dataset.key === id && button.getAttribute('aria-pressed') === 'true');
  selection = null;
  showEvidence();
  highlight();
  if (pinnedEvidence || !get('operation-trail').hidden) setDetailsCollapsed(true);
  (source ?? graph).focus();
}
iconButton(get('back-map'),'back','Back to map');
get('back-map').onclick = backToMap;
evidence.addEventListener('keydown', event => {
  if (event.key === 'Escape' && !event.defaultPrevented) backToMap();
});

function markBranches(more) {
  const direct=[...pairs.values()].filter(pair=>pair.from===focusId || pair.to===focusId);
  if(direct.some(pair=>!touchesBranch(pair,expanded,'both')))more.add(focusId);
  for (const node of graph.querySelectorAll('.node')) {
    const id = node.dataset.service;
    const opened=expanded.has(id);
    node.classList.toggle('expanded', opened);
    node.setAttribute('aria-pressed',id===focusId);
    if((!opened && !more.has(id)) || (opened && id===focusId && !direct.length))continue;
    const name=(opened?'Collapse ':'Expand ')+qualifiedName(id);
    const toggle=action(name,opened?'−':'+',()=>{
      if(opened)expanded.delete(id);
      else expanded.add(id);
      render({keepDiagramPosition:true});
      const next=[...graph.querySelectorAll('.node')].find(item=>item.dataset.service===id);
      const target=next?.nextElementSibling;
      (target?.matches('.branch-toggle')?target:next??graph.querySelector('.origin')??graph).focus({preventScroll:true});
    });
    toggle.className='branch-toggle';
    toggle.title=name;
    toggle.setAttribute('aria-expanded',String(opened));
    toggle.style.left=node.style.left;
    toggle.style.top=node.style.top;
    node.after(toggle);
  }
}

function previewSite(name,source,extra) {
  const dialog=get('declaration-preview');
  const body=get('declaration-source');
  const request=new AbortController();
  get('declaration-title').textContent=extra?'Service declaration':name;
  function show(label,site){
    body.replaceChildren(excerpt(label,site,request.signal));
    if(extra?.root || extra?.suggest_file) {
      const folder=element('p','folder',(extra.root_reason ?? 'Source')+' · ');
      folder.append(element('code','',sourcePath(suggestedSource(extra)[0])));
      body.append(folder);
    }
    if(extra?.evidence?.length){
      const bar=element('div','origin-sites');
      for(const e of [{label:extra.layer==='both'?'Base declaration':'Declaration',site:source},...extra.evidence]){
        const text=e.label+' · '+e.site.path+' · line '+e.site.line;
        const button=action(text,text,()=>show(e.label,e.site));
        button.setAttribute('aria-pressed',e.site===site);
        if (view.overlay && (e.site.file===view.overlay.id || e.site.file===view.selected.id)) {
          button.dataset.layer = e.site.file===view.overlay.id ? 'overlay' : 'base';
        }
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

// Preserve the branch hint and the map camera when a source choice changes.
const sourceMarkers = new WeakMap();
function markSource(button) {
  const summary=roles[button.dataset.service].savedSource;
  const previous=sourceMarkers.get(button);
  if (previous?.summary===summary || (!previous && !summary)) return;
  const {title,help,symbol}=previous ?? {title:button.title,help:button.getAttribute('aria-description'),
    symbol:button.querySelector(':scope > .icon')};
  const description=[help,summary].filter(Boolean).join(' · ');
  if (description) button.setAttribute('aria-description',description);
  else button.removeAttribute('aria-description');
  button.title=[title,summary].filter(Boolean).join(' · ');
  if (symbol) button.querySelector(':scope > .icon').replaceWith(summary?icon('code'):symbol);
  else button.classList.toggle('has-source',!!summary);
  sourceMarkers.set(button,{title,help,symbol,summary});
}

function sourceChanged(id,items,temporary) {
  roles[id].savedSource=sourceSummary(items);
  if(temporary) changes(['This change to source links lasts until reload. Browser storage is unavailable or the configuration uses temporary variables.']);
  for (const button of main.querySelectorAll('[data-service]')) {
    if (button.dataset.service===id) markSource(button);
  }
  if (!overview && focusId===id && view.map.nodes[id].source) {
    if (get('source-preview').querySelector('.preview-folder')) {
      // Saving a preview removes the button the dialog would normally return to.
      get('implementation').addEventListener('close',event=>{
        if (focusId===id && (document.activeElement===document.body || event.target.contains(document.activeElement))) {
          get('manage-source').focus();
        }
      },{once:true});
    }
    get('declaration').replaceChildren();
    serviceDetails();
  }
}

function sourceSubject(id,mode) {
  const saved=implementations.selectionFor(view,id,bindings);
  return {id,mode,stream,system:systems.active(),snapshot:view.snapshot,name:qualifiedName(id),
    declaration:view.map.nodes[id].source,
    config:[view.selected.label,view.overlay?.label].filter(Boolean).join(' · '),
    saved:saved?.map(sourceRoot)??[],items:saved??suggestedSource(view.map.nodes[id])};
}

let proposal;
async function proposeLocation(site) {
  if(!hasNodes(view) || site.snapshot!==view.snapshot || latest!==site.snapshot)throw new Error('Open the matching capture first.');
  const item=await eligibleLocation(site.snapshot,site);
  if(latest!==site.snapshot || view.snapshot!==site.snapshot)throw new Error('The source changed. Find the location again.');
  proposal={item,snapshot:site.snapshot};
  showProposal();
}

function showProposal(workload=false) {
  const bar=get('proposed-source');
  bar.hidden=!proposal || proposal.snapshot!==view.snapshot || latest!==proposal.snapshot;
  if (bar.hidden) return;
  const {item}=proposal;
  const selected=!overview && !workload && view.map.nodes[focusId]?.source;
  const location=item.entity?item.name+' · '+item.path+' · line '+item.line:item.path;
  const cancel=()=>{proposal=null;bar.hidden=true;};
  bar.replaceChildren(element('span','','Link '+location+(selected?'':' · Select a service or workload')));
  if (selected) {
    const subject=sourceSubject(focusId,'pick');
    const label=(subject.saved.length?'Add to ':'Save for ')+subject.name;
    bar.append(action(label,label,async()=>{
      const items=subject.saved.length?subject.items.filter(v=>(v.entity??v.file)!==(item.entity??item.file)):[];
      try {await acceptSource(subject,[...items,item]);cancel();}
      catch(error){report(error);}
    }));
  }
  bar.append(action('Cancel linking source','×',cancel));
}

async function acceptSource(subject,items) {
  function check() {
    if (subject.mode!=='pick' || !Array.isArray(items) || !items.length || items.length>16 ||
        loading || stream!==subject.stream || subject.snapshot!==latest || view.snapshot!==subject.snapshot ||
        systems.active()!==subject.system || !Object.hasOwn(view.map.nodes,subject.id) ||
        (subject.editor ? window.parent===window && !implementations.canAccept(subject.editor) : overview || focusId!==subject.id) ||
        JSON.stringify(sourceSubject(subject.id,'pick').saved)!==JSON.stringify(subject.saved)) {
      throw new Error('The map or source choice changed. Return to the service and review the new selection.');
    }
  }
  check();
  // An embedded picker may return to the overview of a paged map. Fetch the
  // actual role, independent of the map's current filters and focused service.
  if(!view.map.nodes[subject.id].source && view.index){
    const page=await readPage({kind:'pairs',focus:subject.id,filter:'all',hidden:[]},new AbortController().signal);
    check();
    if(page.node?.source.file!==subject.declaration?.file)throw Error('The service declaration changed.');
    view.map.nodes[subject.id]=page.node;
  }
  const verified=await transport('/api/architecture/sources',{method:'POST',headers:{'Content-Type':'application/json'},
    body:JSON.stringify({snapshot:view.snapshot,kind:'files',roots:items.map(sourceRoot)})});
  if (verified.snapshot!==subject.snapshot || !verified.files) throw new Error('The source is no longer available.');
  check();
  const saved=implementations.assign(view,subject.id,bindings,items);
  if(subject.editor)implementations.applied(subject.editor,saved);
  else get('manage-source').focus({preventScroll:true});
}

const sourceMenu=get('source-menu');
sourceMenu.addEventListener('beforetoggle',event=>{
  if(event.newState!=='open')return;
  const box=get('manage-source').getBoundingClientRect();
  sourceMenu.style.left=Math.max(8,Math.min(box.right-270,innerWidth-278))+'px';
  sourceMenu.style.top=Math.max(8,Math.min(box.bottom+4,innerHeight-330))+'px';
});
sourceMenu.addEventListener('click',event=>{
  if(event.target.closest('a,button'))sourceMenu.hidePopover();
},true);

function browsePicker(id,items,editor,setup,preview) {
  const link=browseService('Open full Browse','pick',id,{items,editor,setup,preview});
  link.setAttribute('aria-label','Open full Browse');
  link.id='picker-browse';
  return link;
}

function browseService(label,mode,id=focusId,draft) {
  const link=element('a','',label);
  link.href='/browse#'+new URLSearchParams({architecture:architectureTab,'service-source':mode});
  link.dataset.currentSource=view.snapshot;
  if(window.parent===window){link.target='_blank';link.rel='noopener';}
  link.onclick=event=>{
    if ((draft ? !implementations.canAccept(draft.editor) : focusId!==id) || loading || latest!==view.snapshot) {event.preventDefault();return;}
    const subject=sourceSubject(id,mode);
    if(draft)Object.assign(subject,{items:draft.items,editor:draft.editor,setup:draft.setup,preview:draft.preview()});
    try {
      if (window.parent!==window && (bindings || !takePosition.canRetain())) {
        throw new Error('This panel cannot preserve the map. Use the implementation tools to keep the current selection.');
      }
      departure(link,departurePosition(),subject.name,subject);
    } catch(error) {
      event.preventDefault();
      if(draft)get('impl-status').textContent=error.message;
      else report(error);
    }
  };
  return link;
}

function setSource(items) {
  try {implementations.assign(view,focusId,bindings,items);}
  catch(error){report(error);}
}

function serviceDetails() {
  const node=view.map.nodes[focusId];
  const {source,root}=node;
  const site = source.path + ' · line ' + source.line;
  const preview = action('Preview declaration', '', () => previewSite(qualifiedName(focusId),source,node));
  preview.append(element('code','',source.path),' · line '+source.line);
  preview.title = 'Preview declaration · ' + site;
  preview.setAttribute('aria-haspopup', 'dialog');
  const details = get('declaration');
  const origin=element('span','service-site');
  origin.append(preview);
  const declaration=sourceLink('Open declaration', source.line, source);
  declaration.className='open-declaration';
  details.append(origin,declaration);
  const {savedSource}=roles[focusId];
  const linked=implementations.selectionFor(view,focusId,bindings);
  const items=linked??suggestedSource(node);
  const choices=get('source-choices');
  choices.replaceChildren();
  get('source-preview').replaceChildren();
  const workload=method.relations.some(rel=>rel.implementation && (view.index && node.kind==='Service' ||
    view.map.links.some(link=>link.from===focusId && link.kind===rel.id)));
  showProposal(workload);
  get('service-analysis').hidden=true;
  if (savedSource || (!workload && items.length)) {
    const hint=element('span','saved-source');
    const path=sourcePath(items[0]);
    hint.append(savedSource?'Saved source · ':'Source · ',element('code','',path));
    if(items.length>1)hint.append(' + '+(items.length-1)+' more');
    hint.title=[hint.textContent,!linked && node.root_reason].filter(Boolean).join(' · ');
    origin.prepend(hint);
  }
  if (!workload) {
    if (!linked && items.length) {
      if(node.root_reason)choices.append(element('small','',node.root_reason));
      const path=sourcePath(items[0]);
      const save=action('Save '+path,'Save ',()=>setSource(items));
      save.append(element('code','',path));
      choices.append(save);
    }
    if(items.length) {
      const browse=browseService('Browse source','read');
      browse.className='browse-service';
      details.append(browse);
      get('service-analysis').hidden=false;
      get('service-analysis').querySelector('code').textContent=qualifiedName(focusId);
    }
  }
  get('role-implementation').textContent = linked ? 'Change source' : 'Choose source';
  if(linked) {
    const viewCode=action('View code','View code',()=>implementations(view,focusId,bindings));
    viewCode.setAttribute('aria-haspopup','dialog');
    get('source-preview').append(viewCode,action('Unlink source','Unlink source',()=>setSource([])));
  }
  if (root && !linked) {
    const path = root === '.' ? 'workspace' : root + '/';
    const folder = action('Preview ' + path, 'Preview ', () => implementations(view,focusId,bindings,undefined,true));
    folder.append(element('code','',path));
    folder.title = (node.root_reason ?? 'Detected folder') + ' · ' + path;
    folder.className = 'preview-folder';
    folder.setAttribute('aria-haspopup','dialog');
    get('source-preview').append(folder);
  }
  entryRead?.abort();
  if (workload) {
    const workloadAction=action('Choose workload','Choose workload',()=>implementations(view,focusId,bindings,undefined,false,'workload'));
    workloadAction.className='choose-workload';
    details.append(workloadAction);
  } else if (items.length && !items.some(item=>item.path==='.') && view.snapshot===latest) {
    const entry=element('span','entry-action');
    details.append(entry);
    entryRead=new AbortController();
    void serviceEntries(entry,{transport,snapshot:view.snapshot,items,explore:exploreLink,
      preference:implementations.entryPreference(view,focusId,bindings,items),
      browse:sourceLink,signal:entryRead.signal,name:qualifiedName(focusId)});
  }
}

function updateCounts({incoming,outgoing},all) {
  const nodeCount = shown.ids.length;
  get('count').textContent = overview
    ? mapCounts(view.provider, nodeCount, pairs.size)
    : incoming + ' incoming · ' + outgoing + ' outgoing';
  const visibility = get('visibility');
  visibility.hidden = !hidden.size;
  const hiddenText = hidden.size + (hidden.size === 1 ? ' hidden node' : ' hidden nodes') + ' · ' +
    shown.hiddenPairs + (shown.hiddenPairs === 1 ? ' hidden pair' : ' hidden pairs');
  visibility.querySelector('span').textContent = hiddenText;
  const filtered = all.size - pairs.size;
  get('visibility-stats').textContent = [
    hidden.size && hiddenText,
    filtered && filtered + (filtered===1?' pair':' pairs')+' excluded by connection type',
  ].filter(Boolean).join(' · ');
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
    overview, focusId, focus:focusService, highlight, markSource, direction:direction.value, filter, signal, read:readPage,
    save(next){
      if(signal.aborted)return;
      custom=next;
      groupsTemporary=!readerGroups(view,bindings).save(custom);
      changes(!groupsTemporary ? [] :
        [bindings ? 'Groups for temporary variables last until this map closes.' : 'Could not save groups in browser storage. Changes are temporary.']);
      summary={};
      render();
    },
    inspect(row) {
      const id=JSON.stringify([row.from,row.to]);
      if (selection?.pair.id===id) return backToMap();
      if (view.index) return openReferences(row);
      const pair=pairs.get(id);
      if (pair) inspect(pair);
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
  for (const [id,role] of Object.entries(roles)) role.group=custom.get(id);
  pairs = groupPairs(filter);
  inventory();
  const nodeCount = shown.ids.length;
  const branches = overview ? null : activeBranches();
  const {visible, more} = overview ? {visible: [...pairs.values()]} :
    branchConnections(pairs.values(), branches, direction.value);
  const all = filter === 'all' ? pairs : groupPairs('all');
  const counts = updateFilters(filters,direction,{
    method, all:view.index ? null : all.values(), focus:focusId, filter, branches,
  });
  updateCounts(counts,all);
  if(view.index){
    const totals=mapCounts(view.provider, Object.keys(roles).length, view.index.pairs);
    get('count').textContent=totals+' · Paged';
    get('visibility').querySelector('span').textContent=hidden.size+' hidden';
    get('visibility-stats').textContent=hidden.size+' hidden nodes · Counts include the whole selection.';
  }
  filters.value = filter;
  get('service-tools').hidden = overview;
  get('service-analysis').hidden=true;
  if (overview || view.index) showProposal(true);
  get('overview').title = returnView ? 'Return to overview (Escape in the diagram)' : 'Show the full selection';
  get('collapse').hidden = overview || !!view.index || direction.value!=='both' || expanded.size < 2;
  mappings.update();
  get('service-name').replaceChildren(element('code','',nodeCount ? qualifiedName(focusId) : ''));
  get('center').hidden = overview || !nodeCount || !connected;
  iconButton(get('center'),'center','Center '+get('service-name').textContent);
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
  entryRead?.abort();
  sourceMenu.hidePopover();
  get('role-implementation').textContent = 'Choose source';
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
  if (keepDiagramPosition && format === 'diagram') position = camera();
  diagram.detach();
  graph.classList.toggle('tabular', tabular);
  graph.classList.toggle('summary', format === 'summary' || format==='groups');
  graph.replaceChildren();
  graph.scrollTo(0, 0);
  scaleGraph = null;
  const kind = method.relations.find(item=>item.id===filter)?.filter.toLowerCase();
  guidance = !connected || view.index || format==='groups' || visible.length || (!overview && !branches.size) ? ''
    : !overview && direction.value!=='both'
      ? 'No '+(direction.value==='in'?'incoming':'outgoing')+' connections for '+qualifiedName(focusId)+'. Try both directions.'
    : 'No matching connections. '+(kind ? 'No '+kind+' here. Try All connections.' : 'Try another map.');
  if (selection && !evidenceInView(selection)) selection = null;
  showEvidence();
  if (!nodeCount) {
    graph.append(element('p', 'empty', 'All nodes are hidden. Restore a node from the inventory or choose Restore all.'));
  } else if (!connected && format==='diagram') {
    graph.append(guide(overview
      ? 'Select a name to see its code. ' + (coverageWarnings()[0]?.label ?? '')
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
    const ids = overview ? shown.ids : [...new Set([...visibleServices(), ...visible.flatMap(p => [p.from, p.to])])];
    drawSummary(graph, {ids, pairs:visible, focus:overview ? null : focusId, roles, relations:method.relations,
      state: summary, inspect:selectConnection, highlight, markSource, navigate: (id, button) => {
        if (overview) focusService(id, graph, button.hasAttribute('data-member'));
        else focusService(id);
      }});
  } else {
    scaleGraph = drawGraph(graph, visible, null, overview ? focusService : selectService, selectConnection, roles, systemLayout);
    if (!overview && direction.value==='both') markBranches(more);
    for (const button of graph.querySelectorAll('[data-service]')) markSource(button);
    diagram.attach(scaleGraph,position,overview);
  }
  if (position && !scaleGraph) graph.scrollTo(position.left, position.top);
  highlight();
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
    (overview || touchesBranch(pair, activeBranches(), direction.value));
}

function showEvidence() {
  if (selection) setDetailsCollapsed(false);
  evidence.classList.toggle('inspecting',!!selection);
  get('back-map').hidden = !selection;
  get('skip-details').hidden = !selection;
  trail.firstElementChild.textContent = selection ? 'Connection' : 'Recent';
  // Each filter keeps its own occurrence and evidence. Share one recent
  // tab per directed pair, preferring the active or most recent selection.
  const recent=new Map();
  for (const entry of open.values()) {
    recent.set(entry.pair.id,entry);
    entry.activate.setAttribute('aria-pressed', entry === selection);
    entry.panel.hidden = entry !== selection;
  }
  if(selection)recent.set(selection.pair.id,selection);
  for(const entry of open.values()) {
    if(entry!==recent.get(entry.pair.id))entry.tab.remove();
    else if(!entry.tab.isConnected)trail.append(entry.tab);
  }
  describeConnection();
}

function resetEvidence() {
  setDetailsCollapsed(false);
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
    if(offset)controls.append(pageAction('First references','first',()=>move(0)),
      pageAction('Previous references','previous',()=>move(offset-32)));
    if(next!=null)controls.append(pageAction('Next references','next',()=>move(next)),
      pageAction('Last references','last',()=>move(Math.floor((total-1)/32)*32)));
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
      for (const [entryKey,entry] of open) {
        if(entry.pair.id!==pair.id)continue;
        entry.content.request.abort();
        if (returnView?.entry === entry) {
          returnView.content.request.abort();
          returnView.entry = returnView.content = null;
        }
        entry.tab.remove();
        entry.panel.remove();
        open.delete(entryKey);
      }
      if (selection?.pair.id === pair.id) {
        selection = [...open.values()].findLast(evidenceInView);
        showEvidence();
      }
      highlight();
      (main.hidden ? coverageButton : selection?.activate ?? graph).focus();
    }));
    const header = element('div', 'pair-head');
    const occurrence = referencePicker(pair,evidence,!!view.overlay);
    const entry = {pair, filter, state: navigation(), occurrence, activate, panel, tab};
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
      if (view.overlay) {
        origin.dataset.layer = referenceLayer(link);
        activate.dataset.layer = pair.layer ?? origin.dataset.layer;
      }
      origin.textContent = [connectionOrigins[origin.dataset.layer]?.label, link.also_in_base && 'Overlay takes precedence',
        resolution(link)].filter(Boolean).join(' · ');
      origins.replaceChildren(...(link.evidence??[]).map(({label,site})=>{
        const text=label+' · '+site.path+' · line '+site.line;
        return action(text,text,()=>previewSite(label,site));
      }));
      const target = link.target ?? view.map.nodes[pair.to].source;
      destination.replaceChildren('→ ',element('code','',target.path),' · line '+target.line);
      const reuse = saved?.occurrence === occurrence.selectedIndex && saved.pair.page?.offset===pair.page?.offset;
      entry.content = reuse ? saved.content : referenceContent(pair, link, target);
      body.replaceChildren(entry.content.search, entry.content.fragments);
      if (reuse) updateStatus();
      if (format === 'summary' && entry === selection) highlight();
    };
  }
  selection = open.get(key);
  open.delete(key);
  open.set(key,selection);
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
  const tab = selection.tab;
  if (tab.offsetLeft < trail.scrollLeft || tab.offsetLeft + tab.offsetWidth > trail.scrollLeft + trail.clientWidth) {
    trail.scrollLeft = tab.offsetLeft;
  }
}

function setPin(record) {
  pinRequest?.abort();
  pinnedEvidence = record;
  if (record) setDetailsCollapsed(false);
  const container = get('pinned');
  container.hidden = !record;
  container.replaceChildren();
  if (!record) return;
  pinRequest = new AbortController();
  container.append(excerpt(record.name, record.descriptor, pinRequest.signal, record));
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
    link.addEventListener('click',event=>{
      if (!event.defaultPrevented) departure(link,departurePosition(),link.dataset.returnTo);
    });
  }
  return link;
}

function excerpt(name, descriptor, signal, pinRecord, implementation = false, cache) {
  const pinnedWindow = pinRecord?.source;
  const snapshot = pinnedWindow?.snapshot ?? pinRecord?.snapshot ?? view.snapshot;
  const { file, version, path, line } = descriptor;
  const pinned = Boolean(pinRecord);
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
  iconButton(pin,pinned?'unpin':'pin',verb+' '+name);
  pin.disabled = !pinned;
  header.append(element('strong', '', heading));
  header.append(element('code','fragment-path',path));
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
  // The query, message or URL often appears just before the call using it.
  // Keep the original site for highlighting, column selection and Browse.
  const start=implementation && descriptor.spelling && line ? Math.max(1,line-3) : line;
  const params = new URLSearchParams({ snapshot, file, version, line_start: start, line_count: implementation ? 24 : 6, outline_count: 1, reflow: true });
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
    if (pinRecord) pinRecord.source = source;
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

function mapPosition() {
  if (!hasNodes(view)) return null;
  return {state:navigation(),snapshot:view.snapshot,custom:new Map(custom),tabs:[],
    search:get('search').value,top:get('inventory').scrollTop,left:get('inventory').scrollLeft,
    evidence:0,trail:0};
}

const takePosition = appHeader.rememberPosition(() => {
  if (!view?.selected || !stream) return;
  const target = {stream, snapshot:view.snapshot, provider:view.provider, scope:view.selected.id, overlay:view.overlay?.id};
  // A temporary file may have supplied address or source-folder choices.
  // Keep only map navigation until the reader selects that file again.
  if (bindings) return {...target,needsVariables:true,place:mapPosition()};
  return {...target, place:hasNodes(view) ? {...checkpoint(),pin:pinnedEvidence} : null,
    visits:systems.positions(), links:mappings.positions(), implementations:implementations.positions()};
}, {
  ...mapPositionCodec,
  compact: ({stream,snapshot,provider,scope,overlay,needsVariables}) =>
    ({stream,snapshot,provider,scope,overlay,needsVariables,place:mapPosition()}),
});

// In a single editor frame navigation replaces the only live map. Test
// actual storage capacity while the reader can still decide to stay.
document.addEventListener('click',event=>{
  const link=event.target.closest('a[href]');
  if (!link || link.id==='picker-browse' || !hasNodes(view) || link.target || event.defaultPrevented || event.button ||
      event.ctrlKey || event.metaKey || event.shiftKey || event.altKey) return;
  const editing=get('implementation').matches('[open][data-draft]');
  if (!bindings && !editing && takePosition.canRetain()) return;
  event.preventDefault();
  const warning=get('leave-map');
  warning.querySelector('p').textContent=editing ? 'Leaving now will discard the changes to your source selection.'
    : bindings ? 'You will need to choose the variables file again. Pins and trail steps will be lost.'
    : 'Your browser cannot keep the full map position. Some selections, pins or trail steps may be lost.';
  warning.returnValue='stay';
  warning.onclose=()=>{if (warning.returnValue==='leave') location.assign(link.href);};
  warning.showModal();
});

async function openMap(snapshot) {
  const saved = takePosition();
  const choice = takeInlineChoice();
  if (!saved || saved.stream !== stream || !saved.scope) {
    await load(snapshot);
    return;
  }
  try {
    if (saved.visits && saved.snapshot===snapshot) {
      systems.restore(saved.visits);
      mappings.restore(snapshot,saved.links);
      implementations.restore(saved.implementations);
    }
    await load(snapshot,saved.scope,saved.overlay,undefined,saved.provider,saved.place);
    if (choice) {
      const {subject,items}=choice;
      try {
        if(items)await acceptSource(subject,items);
        if(subject.editor && subject.stream===stream && subject.snapshot===view.snapshot && subject.system===systems.active()) {
          implementations(view,subject.id,bindings,undefined,false,subject.setup?'setup':'edit',items?undefined:subject.items);
        }
      } catch(error){report(error);}
    }
    if (saved.needsVariables) changes(['To restore your configuration, select the variables file again in Map tools.']);
  } catch {
    view = null;
    await load(snapshot,undefined,undefined,undefined,'auto');
    changes(['The previous map could not be restored. Showing the current selection.']);
  }
}

const startup = createStartup({
  transport, onError: report, onState(state) { initial = state; updateStatus(); },
});
followChanges({
  session: () => ({
    receive(change) {
      latest = change.status.snapshot;
      startup.receive(change.status, change.stream);
      if (!view && latest && !loading) {
        stream = change.stream;
        void openMap(latest).then(()=>{
          const params=new URLSearchParams(location.hash.slice(1));
          if(params.has('link-source'))return proposeLocation({file:params.get('link-source'),
            snapshot:params.get('snapshot'),version:params.get('version'),entity:params.get('entity')??undefined});
        }).catch(report);
      }
      updateStatus();
      return true;
    },
    close(error) { if (error) get('status').textContent = 'Reconnecting to workspace…'; },
  }),
});
get('systems').onclick=systems.show;
get('filter-help').onclick = () => explainFilters(get('filter-guide'),method);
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
get('structure').onclick=()=>implementations(view,focusId,bindings,undefined,true,'components');
get('interactions').onclick=()=>implementations(view,focusId,bindings,undefined,true,'exits');
get('role-implementation').onclick = () => implementations(view,focusId,bindings,undefined,false,'edit');
get('link-sources').onclick = () => implementations(view,overview?null:focusId,bindings,undefined,false,'setup');
let overlayRequest;
get('overlay').onchange = async () => {
  overlayRequest?.abort();
  const overlay = get('overlay').value;
  get('overlay-review').hidden = !overlay;
  const status = get('overlap');
  const apply = config.querySelector('[value=apply]');
  apply.disabled = false;
  if (!overlay) return;
  overlayRequest = new AbortController();
  const {signal} = overlayRequest;
  const query = new URLSearchParams({snapshot:view.snapshot,provider:view.provider,scope:view.selected.id,overlay,projection:'compact'});
  status.textContent = 'Checking service names…';
  apply.disabled = true;
  try {
    const result = await transport('/api/service-map?'+query,{signal});
    if (signal.aborted) return;
    if (result.snapshot !== view.snapshot || result.overlay?.id !== overlay || !result.index) {
      throw new Error(result.error ?? 'Could not compare these files.');
    }
    const shared = Object.values(result.index.nodes).filter(node=>node.layer==='both');
    status.textContent = shared.length ? 'In both files ('+shared.length+') · '+shared.map(node=>node.label).join(', ') : 'No shared service names.';
  } catch (error) {
    if (!signal.aborted) status.textContent = error.message;
  } finally {
    if (!signal.aborted) apply.disabled = false;
  }
};
get('separate').onclick = () => config.close('separate');
get('configuration').onclick = get('configure').onclick = () => {
  config.returnValue = '';
  get('base-name').textContent = view.selected.label;
  get('overlay').replaceChildren(new Option('None', ''),
    ...view.scopes.filter(item => item.id !== view.selected.id).map(item => new Option(item.label, item.id)));
  get('overlay').value = view.overlay?.id ?? '';
  get('reuse').hidden = !bindings;
  get('reuse').querySelector('span').textContent = bindings ? 'Keep ' + bindings.name + ' unless replaced' : '';
  get('keep').checked = Boolean(bindings);
  config.showModal();
  get('overlay').onchange();
};
config.onclose = () => {
  overlayRequest?.abort();
  const variables = get('bindings').files[0] ?? (get('keep').checked ? bindings : null);
  get('bindings').value = '';
  if (config.returnValue === 'separate') load(view.snapshot, get('overlay').value);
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
  else if (scaleGraph) diagram.center();
  else graph.querySelector('.hub.origin')?.scrollIntoView({block:'center', inline:'nearest'});
};
get('collapse').onclick = collapseBranches;
direction.onchange = () => { summary = {}; render(); };
coverageButton.onclick = showCoverage;
