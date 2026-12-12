import { installAppHeader } from '/app-header.js';
import { installAppearance, installCodeLayout } from '/appearance.js';
import { createStartup } from '/startup.js';
import { followChanges } from '/updates.js';
import { fetchRead } from '/read-retry.js';
import { installWorkspaceDelivery } from '/editor-delivery.js';
import { codeSearch } from '/service-operations.js';
import { overviewLayout } from '/service-overview.js';
import { createSourceExcerpt } from '/source-layout.js';

// The hosted view and the local experiment both use service-graph.js.
const get = id => document.getElementById(id);
const graph = get('graph');
const hint = get('connection-hint');
const guidance = hint.textContent;
const files = get('file');
const provider = get('provider');
const config = get('config');
const main = document.querySelector('main');
const trail = get('trail');
const direction = get('direction');
installAppHeader(document.querySelector('header'));
installAppearance(get('theme'));
const excerpts = new Set();
let reflow;
installCodeLayout(get('code-layout'), enabled => {
  reflow = enabled;
  for (const excerpt of excerpts) excerpt.setReflow(enabled);
}, report);
installWorkspaceDelivery({ mode: 'architecture', ready: () => true, prepare: async () => ({ commit() {} }) });

let latest, view, method, loading, initial, selection, focusId, roles;
let filter = 'all', overview = false, format = 'diagram';
let scaleGraph, zoom, scale, fit;
let pinRequest;
let bindings;
let diagramLayout, pairs = new Map();
const open = new Map();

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
  for (const link of document.querySelectorAll('[data-current-source]')) link.hidden = old;
  provider.disabled = Boolean(loading) || !view;
  files.disabled = Boolean(loading) || !view?.scopes.length;
  get('configure').disabled = Boolean(loading) || !view?.selected;
  get('clear').disabled = Boolean(loading);
  get('refresh').disabled = Boolean(loading) || (!latest && (!initial?.action || initial.busy));
  get('refresh').textContent = old ? 'Refresh to latest' : initial?.action ?? 'Refresh';
  get('status').textContent = loading ? 'Reading service declarations…'
    : old ? 'New source is available · Showing ' + view.snapshot.slice(0, 8)
    : initial?.label ?? (view ? 'Captured source ' + view.snapshot.slice(0, 8) : 'Waiting for capture…');
}

async function load(snapshot, file, overlay, variables, requested = view?.provider ?? 'auto') {
  if (loading) return;
  loading = true;
  updateStatus();
  report(null);
  try {
    const query = new URLSearchParams({ snapshot, provider: requested });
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
    const keepFocus = view?.provider === result.provider && view.selected?.id === result.selected?.id;
    view = result;
    diagramLayout = null;
    method = selected;
    provider.replaceChildren(...view.providers.map(item => new Option(item.label, item.id)));
    provider.value = method.id;
    get('scope-label').textContent = method.scope_label;
    get('method-help').textContent = method.help;
    get('configure').hidden = !method.configuration;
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
    if (!keepFocus) {
      get('search').value = '';
      filter = 'all';
      focusId = null;
      direction.value = 'both';
      overview = false;
      format = 'diagram';
    }
    main.hidden = !view.map || !Object.keys(view.map.nodes).length;
    get('empty').hidden = !main.hidden || Boolean(view.error);
    const omitted = view.map?.omissions ?? 0;
    const unresolved = view.map?.unresolved ?? 0;
    const coverage = omitted + (omitted === 1 ? ' entry' : ' entries') + ' left unmapped, including ' +
      unresolved + (unresolved === 1 ? ' unresolved reference.' : ' unresolved references.');
    get('empty').textContent = view.selected
      ? 'No supported declarations in this selection. ' + coverage + ' ' + method.help : method.empty;
    if (main.hidden) return;
    const { nodes, links } = view.map;
    const degree = new Map(Object.keys(nodes).map(id => [id, 0]));
    for (const { from, to } of links) {
      for (const id of [from, to]) degree.set(id, degree.get(id) + 1);
    }
    roles = Object.fromEntries(Object.entries(nodes).map(([id, node]) => {
      const detail = node.kind + ' · ' + (node.context ?? 'line ' + node.source.line);
      const qualified = node.context ? node.label + ' · ' + node.context + '/' + node.kind : node.label;
      return [id, {name: node.label, detail, qualified}];
    }));
    get('filters').replaceChildren(...[{id:'all',filter:'All'}, ...method.relations].map(relation => {
      const button = action(relation.filter, relation.filter, () => {
        filter = relation.id;
        render({keepDiagramPosition: true});
      });
      button.dataset.filter = relation.id;
      return button;
    }));
    if (!degree.has(focusId)) focusId = [...degree].sort((a,b) => b[1] - a[1])[0][0];
    get('total').textContent = degree.size;
    get('stats').textContent = method.label + ' · ' + degree.size + ' nodes and ' + links.length + ' matched references.';
    get('omissions').textContent = coverage;
    get('coverage').textContent = view.map.unresolved ? 'Coverage · ' + view.map.unresolved + ' unresolved' : 'Coverage';
    render();
  } catch (error) {
    if (view) provider.value = view.provider;
    if (view?.selected) files.value = view.selected.id;
    if (error.status === 404 && file && view.snapshot !== snapshot) {
      loading = false;
      return await load(snapshot, overlay ? file : undefined, undefined, undefined, requested);
    }
    report(error);
  } finally {
    loading = false;
    updateStatus();
  }
}

function focusService(id) {
  focusId = id;
  overview = false;
  direction.value = 'both';
  render();
  graph.focus({ preventScroll: true });
}

function inventory() {
  const search = get('search').value.toLowerCase().trim();
  const list = get('inventory');
  list.replaceChildren();
  for (const id of Object.keys(roles)) {
    const {name, detail, qualified} = roles[id];
    if (!qualified.toLowerCase().includes(search)) continue;
    const button = action('Focus ' + qualified, '', () => focusService(id));
    button.title = qualified + ' · ' + view.map.nodes[id].source.path;
    button.append(icon(), element('span', '', name), element('small', '', detail));
    button.setAttribute('aria-pressed', !overview && id === focusId);
    list.append(button);
  }
  if (!list.childElementCount) list.append(element('p', 'empty', 'No matching services.'));
}

function overviewTable(pairs) {
  const table = element('table');
  const head = table.createTHead().insertRow();
  for (const name of ['Node', 'Outgoing relationships']) head.append(element('th', '', name));
  const body = table.createTBody();
  const bySource = Map.groupBy(pairs.values(), pair => pair.from);
  for (const [id, {qualified: label}] of Object.entries(roles)) {
    const row = body.insertRow();
    const name = row.insertCell();
    name.className = 'name';
    name.append(action('Explore ' + label, label, () => focusService(id)), element('small', '', 'Line ' + view.map.nodes[id].source.line));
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
  const size = scaleGraph(zoom);
  scale = size.scale;
  fit = size.ratio;
  get('in').disabled = scale >= 2;
  get('out').disabled = scale <= 0.3;
}

function changeZoom(value) {
  const x = (graph.scrollLeft + graph.clientWidth / 2) / scale;
  const y = (graph.scrollTop + graph.clientHeight / 2) / scale;
  zoom = value;
  resize();
  graph.scrollTo(x * scale - graph.clientWidth / 2, y * scale - graph.clientHeight / 2);
}

function qualifiedName(id) { return roles[id].qualified; }

function groupPairs(evidenceType) {
  const pairs = new Map();
  for (const link of view.map.links) {
    const kind = link.kind;
    if (evidenceType !== 'all' && evidenceType !== kind) continue;
    const { from, to } = link;
    const id = JSON.stringify([from, to]);
    if (!pairs.has(id)) pairs.set(id, {id, from, to, kind, name: qualifiedName(from) + ' to ' + qualifiedName(to), links: []});
    const pair = pairs.get(id);
    if (pair.kind !== kind) pair.kind = 'both';
    pair.links.push(link);
    pair.label = method.relations.find(item => item.id === pair.kind)?.label ?? 'Mixed';
    if (pair.links.length > 1) pair.label += ' × ' + pair.links.length;
  }
  return pairs;
}

function systemLayout(edges, place, points, step, width) {
  // Filter the arrows after layout so every service stays in the same place.
  if (!diagramLayout) {
    const all = filter === 'all' ? edges : [...groupPairs('all').values()];
    diagramLayout = overviewLayout(Object.keys(roles), all, step, width);
  }
  return {...diagramLayout, origin: focusId};
}

// An arrow can span several screens. Name both ends in the fixed legend.
function describeConnection(event) {
  const pair = pairs.get(event?.target.closest('[data-key]')?.dataset.key);
  if (pair) hint.textContent = qualifiedName(pair.from) + ' → ' + qualifiedName(pair.to) + ' · ' + pair.label;
  else hint.textContent = overview && !pairs.size ? 'No matching connections in this view. Coverage is limited to this snapshot.' : guidance;
}
graph.addEventListener('pointerover', describeConnection);
graph.addEventListener('focusin', describeConnection);
graph.addEventListener('pointerleave', () => describeConnection());
graph.addEventListener('focusout', () => describeConnection());

function render({keepDiagramPosition = false} = {}) {
  pairs = groupPairs(filter);
  inventory();
  for (const button of get('filters').children) button.setAttribute('aria-pressed', filter === button.dataset.filter);
  get('overview').setAttribute('aria-pressed', overview);
  get('center').setAttribute('aria-pressed', !overview);
  get('center').textContent = qualifiedName(focusId);
  get('center').title = qualifiedName(focusId);
  const tabular = overview && format === 'table';
  describeConnection();
  get('overview-format').hidden = !overview;
  get('diagram').setAttribute('aria-pressed', format === 'diagram');
  get('table').setAttribute('aria-pressed', format === 'table');
  direction.hidden = overview;
  get('zoom').hidden = tabular;
  get('declaration').replaceChildren();
  const declaration = view.map.nodes[focusId].source;
  if (!overview) get('declaration').append(sourceLink('Open declaration', declaration.line, declaration));
  const keep = keepDiagramPosition && overview && !tabular;
  const left = graph.scrollLeft, top = graph.scrollTop;
  graph.classList.toggle('tabular', tabular);
  graph.replaceChildren();
  graph.scrollTo(0, 0);
  scaleGraph = null;
  if (!keep) zoom = null;
  const visible = [...pairs.values()].filter(pair => overview ||
    (pair.from === focusId && direction.value !== 'in') ||
    (pair.to === focusId && direction.value !== 'out'));
  const nodeCount = Object.keys(roles).length;
  get('count').textContent = overview
    ? nodeCount + (nodeCount === 1 ? ' node' : ' nodes') +
      ' · ' + pairs.size + (pairs.size === 1 ? ' directed pair' : ' directed pairs')
    : visible.length + ' of ' + pairs.size + ' matching pairs';
  if (tabular) {
    overviewTable(pairs);
  } else {
    scaleGraph = drawGraph(graph, visible, overview ? null : focusId, focusService, inspect, roles,
      overview ? systemLayout : undefined);
    resize();
    const center = graph.querySelector('.origin');
    if (keep) graph.scrollTo(left, top);
    else graph.scrollTo((center.offsetLeft + center.offsetWidth / 2) * scale - graph.clientWidth / 2,
      center.offsetTop * scale - graph.clientHeight / 2);
  }
  highlight();
}

function highlight() {
  for (const node of graph.querySelectorAll('[data-key]')) {
    const selected = node.dataset.key === selection?.pair.id && selection.filter === filter;
    node.classList.toggle('selected', selected);
    if (node.matches('button')) node.setAttribute('aria-pressed', selected);
  }
  for (const entry of open.values()) {
    entry.activate.setAttribute('aria-pressed', entry === selection);
    entry.panel.hidden = entry !== selection;
  }
}

function resetEvidence() {
  unpin();
  for (const entry of open.values()) entry.request?.abort();
  open.clear();
  selection = null;
  trail.replaceChildren(element('h2', '', 'Source evidence'));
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

function inspect(pair) {
  const key = filter + '/' + pair.id;
  if (!open.has(key)) {
    const panel = element('div');
    get('inspect').append(panel);
    const title = roles[pair.from].name + ' → ' + roles[pair.to].name + ' · ' + pair.label;
    const tab = element('span');
    const fullTitle = qualifiedName(pair.from) + ' → ' + qualifiedName(pair.to) + ' · ' + pair.label;
    const activate = action('Revisit ' + fullTitle, title, () => {
      selection = open.get(key);
      ({ overview, format, focusId, filter } = selection);
      direction.value = selection.direction;
      render();
    });
    activate.title = fullTitle;
    tab.append(activate, action('Close ' + fullTitle, '×', () => {
      const entry = open.get(key);
      entry.request?.abort();
      tab.remove();
      panel.remove();
      open.delete(key);
      if (selection === entry) {
        selection = null;
        [...open.values()].at(-1)?.activate.click();
      }
      highlight();
      (selection?.activate ?? get('center')).focus();
    }));
    trail.append(tab);
    const entry = { pair, filter, overview, format, focusId, direction: direction.value, activate, panel };
    open.set(key, entry);
    const header = element('div', 'pair-head');
    const occurrence = element('select');
    occurrence.setAttribute('aria-label', 'Written reference');
    for (const link of pair.links) occurrence.add(new Option(link.label + ' · line ' + link.source.line));
    const fragments = element('div', 'fragments');
    const origin = element('span', 'resolution');
    const destination = element('span');
    header.append(occurrence, origin, destination);
    const search = element('div');
    panel.append(header, search, fragments);
    occurrence.onchange = () => {
      entry.request?.abort();
      entry.request = new AbortController();
      const link = pair.links[occurrence.selectedIndex];
      origin.textContent = resolution(link);
      search.replaceChildren();
      const target = link.target ?? view.map.nodes[pair.to].source;
      destination.textContent = '→ ' + target.path + ' · line ' + target.line;
      let preview;
      entry.request.signal.addEventListener('abort', () => preview?.abort(), {once:true});
      function showPair(leftName, left, rightName, right) {
        preview?.abort();
        preview = new AbortController();
        fragments.replaceChildren(
          excerpt(leftName, left, preview.signal),
          excerpt(rightName, right, preview.signal));
      }
      const declarations = () => showPair(qualifiedName(pair.from), link.source, qualifiedName(pair.to), target);
      declarations();
      if (link.lookup) codeSearch(search, {
        link, view, transport, showPair, declarations, signal: entry.request.signal,
      });
    };
    occurrence.onchange();
  }
  selection = open.get(key);
  highlight();
  const tab = selection.activate.parentElement;
  if (tab.offsetLeft < trail.scrollLeft || tab.offsetLeft + tab.offsetWidth > trail.scrollLeft + trail.clientWidth) {
    trail.scrollLeft = tab.offsetLeft;
  }
}

function unpin() {
  pinRequest?.abort();
  pinRequest = null;
  get('pinned').hidden = true;
  get('pinned').replaceChildren();
}

function sourceLink(label, line, {file, version}) {
  const { snapshot } = view;
  const link = element('a', '', label);
  link.href = '/browse#' + new URLSearchParams({ 'editor-file': file, snapshot, version, line });
  link.dataset.currentSource = snapshot;
  link.hidden = snapshot !== latest;
  if (window.parent === window) {
    link.target = '_blank';
    link.rel = 'noopener';
  }
  return link;
}

function excerpt(name, descriptor, signal, pinnedWindow) {
  const { snapshot } = view;
  const { file, version, path, line } = descriptor;
  const pinned = Boolean(pinnedWindow);
  let verified = pinnedWindow;
  const card = element('article');
  const header = element('div', 'fragment-head');
  const heading = (pinned ? 'Pinned ' : '') + name;
  card.setAttribute('aria-label', heading);
  const verb = pinned ? 'Unpin' : 'Pin';
  const pin = action(verb + ' ' + name, verb, () => {
    unpin();
    if (pinned) {
      (selection?.activate ?? get('center')).focus();
      return;
    }
    pinRequest = new AbortController();
    get('pinned').hidden = false;
    get('pinned').append(excerpt(name, descriptor, pinRequest.signal, verified));
  });
  pin.disabled = !pinned;
  header.append(element('strong', '', heading));
  header.append(element('small', '', path));
  header.append(sourceLink('Open in Browse', line, descriptor), pin);
  const preview = createSourceExcerpt();
  excerpts.add(preview);
  signal.addEventListener('abort', () => {
    excerpts.delete(preview);
    preview.dispose();
  }, {once:true});
  preview.setReflow(reflow);
  card.append(header, preview.code);
  if (pinned) {
    preview.show(verified, line);
    return card;
  }
  preview.code.textContent = 'Loading source…';
  const params = new URLSearchParams({ snapshot, file, version, line_start: line, line_count: 6, outline_count: 1, reflow: true });
  transport('/api/window?' + params, {signal}).then(source => {
    if (signal.aborted) return;
    if (source.snapshot !== snapshot || source.file !== file || source.version !== version) {
      throw new Error('Source changed. Refresh the service map.');
    }
    verified = source;
    preview.show(verified, line);
    pin.disabled = false;
  }).catch(error => {
    if (!signal.aborted) preview.code.textContent = error.message;
  });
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
get('refresh').onclick = () => latest ? load(latest, view?.selected?.id, view?.overlay?.id, bindings) : startup.activate();
provider.onchange = () => load(view.snapshot, undefined, undefined, undefined, provider.value);
files.onchange = () => load(view.snapshot, files.value);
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
get('search').oninput = inventory;
get('overview').onclick = () => { overview = true; render(); };
for (const name of ['diagram', 'table']) {
  get(name).onclick = () => { format = name; render(); };
}
get('center').onclick = () => focusService(focusId);
direction.onchange = () => render();
get('coverage').onclick = () => get('coverage-info').showModal();
get('out').onclick = () => changeZoom(Math.max(0.3, scale / 1.2));
get('in').onclick = () => changeZoom(Math.min(2, scale * 1.2));
get('fit').onclick = () => changeZoom(fit);
new ResizeObserver(resize).observe(graph);
