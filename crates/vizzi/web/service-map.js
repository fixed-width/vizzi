import { installAppHeader } from '/app-header.js';
import { installAppearance, installCodeLayout } from '/appearance.js';
import { createStartup } from '/startup.js';
import { followChanges } from '/updates.js';
import { fetchRead } from '/read-retry.js';
import { installWorkspaceDelivery } from '/editor-delivery.js';

// The hosted view and the local experiment both use service-graph.js.
const get = id => document.getElementById(id);
const graph = get('graph');
const files = get('file');
const main = document.querySelector('main');
const trail = get('trail');
const direction = get('direction');
installAppHeader(document.querySelector('header'));
installAppearance(get('theme'));
installCodeLayout(get('code-layout'), enabled => main.classList.toggle('smart', enabled), report);
installWorkspaceDelivery({ mode: 'matrix', ready: () => true, prepare: async () => ({ commit() {} }) });

let latest, view, loading, initial, selection, focusId, roles;
let filter = 'all', overview = false;
let scaleGraph, zoom, scale, fit;
let pinRequest;
const pairs = new Map();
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
  files.disabled = Boolean(loading) || !view?.files.length;
  get('refresh').disabled = Boolean(loading) || (!latest && (!initial?.action || initial.busy));
  get('refresh').textContent = old ? 'Refresh to latest' : initial?.action ?? 'Refresh';
  get('status').textContent = loading ? 'Reading service declarations…'
    : old ? 'New source is available'
    : initial?.label ?? (view ? 'Captured source ' + view.snapshot.slice(0, 8) : 'Waiting for capture…');
}

async function load(snapshot, file) {
  if (loading) return;
  loading = true;
  updateStatus();
  report(null);
  try {
    const query = new URLSearchParams({ snapshot });
    if (file) query.set('file', file);
    const result = await transport('/api/service-map?' + query);
    if (result.snapshot !== snapshot || (file && result.selected?.file !== file)) {
      throw new Error('The service map differs from the requested capture.');
    }
    const keepFocus = view?.selected?.file === result.selected?.file;
    view = result;
    files.replaceChildren(...view.files.map(item => new Option(item.path, item.file)));
    if (view.selected) files.value = view.selected.file;
    report(view.error);
    resetEvidence();
    main.hidden = !view.map || !Object.keys(view.map.services).length;
    get('empty').hidden = !main.hidden || Boolean(view.error);
    get('empty').textContent = view.selected ? 'No directly declared services in this file.'
      : 'No Compose files in this capture. Look for compose.yaml, docker-compose.yml or a named variant.';
    if (main.hidden) return;
    if (!keepFocus) {
      get('search').value = '';
      filter = 'all';
      focusId = null;
      direction.value = 'both';
      overview = false;
    }
    const { services, links, omissions } = view.map;
    const degree = new Map(Object.keys(services).map(id => [id, 0]));
    for (const { from, to } of links) {
      for (const id of [from, to]) degree.set(id, degree.get(id) + 1);
    }
    roles = Object.fromEntries(Object.entries(services).map(([id, line]) => [id, [id, 'Line ' + line]]));
    if (!degree.has(focusId)) focusId = [...degree].sort((a,b) => b[1] - a[1])[0][0];
    get('total').textContent = degree.size;
    get('stats').textContent = view.selected.path + ' contains ' + degree.size + ' service declarations and ' + links.length + ' matched references.';
    get('omissions').textContent = omissions + ' entries left unmapped, including ordinary environment values, unresolved names and unsupported constructs.';
    render();
  } catch (error) {
    if (view?.selected) files.value = view.selected.file;
    if (error.status === 404 && file && view.snapshot !== snapshot) {
      loading = false;
      return await load(snapshot);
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
    if (!id.toLowerCase().includes(search)) continue;
    const button = action('Focus ' + id, '', () => focusService(id));
    button.title = id;
    button.append(icon(), element('span', '', id), element('small', '', roles[id][1]));
    button.setAttribute('aria-pressed', !overview && id === focusId);
    list.append(button);
  }
  if (!list.childElementCount) list.append(element('p', 'empty', 'No matching services.'));
}

function overviewTable() {
  const table = element('table');
  const head = table.createTHead().insertRow();
  for (const name of ['Service', 'References to other services']) head.append(element('th', '', name));
  const body = table.createTBody();
  const bySource = Map.groupBy(pairs.values(), pair => pair.from);
  for (const [id, line] of Object.entries(view.map.services)) {
    const row = body.insertRow();
    const name = row.insertCell();
    name.className = 'name';
    name.append(action('Explore ' + id, id, () => focusService(id)), element('small', '', 'Line ' + line));
    const targets = row.insertCell();
    for (const pair of bySource.get(id) ?? []) {
      const button = action(pair.name, pair.to + ' · ' + pair.label, () => inspect(pair));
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

function render() {
  pairs.clear();
  for (const link of view.map.links) {
    const kind = link.setting ? 'address' : 'startup';
    if (filter !== 'all' && filter !== kind) continue;
    const { from, to } = link;
    const id = from + '/' + to;
    if (!pairs.has(id)) pairs.set(id, {id, from, to, kind, name: from + ' to ' + to, links: []});
    const pair = pairs.get(id);
    if (pair.kind !== kind) pair.kind = 'both';
    pair.links.push(link);
    pair.label = {startup: 'Startup', address: 'Address', both: 'Both'}[pair.kind];
    if (pair.links.length > 1) pair.label += ' × ' + pair.links.length;
  }
  inventory();
  for (const id of ['all', 'address', 'startup']) get(id).setAttribute('aria-pressed', filter === id);
  get('overview').setAttribute('aria-pressed', overview);
  get('center').setAttribute('aria-pressed', !overview);
  get('center').textContent = focusId;
  get('center').title = focusId;
  get('zoom').hidden = direction.hidden = overview;
  get('declaration').replaceChildren();
  if (!overview) get('declaration').append(sourceLink('Open declaration', view.map.services[focusId]));
  graph.classList.toggle('overview', overview);
  graph.replaceChildren();
  graph.scrollTo(0, 0);
  scaleGraph = zoom = null;
  const visible = [...pairs.values()].filter(pair => overview ||
    (pair.from === focusId && direction.value !== 'in') ||
    (pair.to === focusId && direction.value !== 'out'));
  get('count').textContent = visible.length + ' of ' + pairs.size + ' matching service pairs';
  if (overview) {
    overviewTable();
  } else {
    scaleGraph = drawGraph(graph, visible, focusId, focusService, inspect, roles);
    resize();
    const center = graph.querySelector('.origin');
    graph.scrollTo((center.offsetLeft + center.offsetWidth / 2) * scale - graph.clientWidth / 2,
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

function inspect(pair) {
  const key = filter + '/' + pair.id;
  if (!open.has(key)) {
    const panel = element('div');
    get('inspect').append(panel);
    const title = pair.from + ' → ' + pair.to + ' · ' + pair.label;
    const tab = element('span');
    const activate = action('Revisit ' + title, title, () => {
      selection = open.get(key);
      ({ overview, focusId, filter } = selection);
      direction.value = selection.direction;
      render();
    });
    activate.title = title;
    tab.append(activate, action('Close ' + title, '×', () => {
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
    const entry = { pair, filter, overview, focusId, direction: direction.value, activate, panel };
    open.set(key, entry);
    const header = element('div', 'pair-head');
    const occurrence = element('select');
    occurrence.setAttribute('aria-label', 'Written reference');
    for (const link of pair.links) occurrence.add(new Option((link.setting ?? 'depends_on') + ' · line ' + link.line));
    const fragments = element('div', 'fragments');
    header.append(occurrence, element('span', '', '→ declaration at line ' + view.map.services[pair.to]));
    panel.append(header, fragments);
    occurrence.onchange = () => {
      entry.request?.abort();
      entry.request = new AbortController();
      fragments.replaceChildren(
        excerpt(pair.from, pair.links[occurrence.selectedIndex].line, entry.request.signal),
        excerpt(pair.to, view.map.services[pair.to], entry.request.signal));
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

function sourceLink(label, line) {
  const { snapshot, selected: { file, version } } = view;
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

function excerpt(name, line, signal, pinned = false) {
  const { snapshot, selected: { file, version } } = view;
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
    get('pinned').append(excerpt(name, line, pinRequest.signal, true));
  });
  header.append(element('strong', '', heading), sourceLink('Open in Browse', line), pin);
  const code = element('pre', '', 'Loading source…');
  code.tabIndex = 0;
  card.append(header, code);
  const params = new URLSearchParams({ snapshot, file, version, line_start: line, line_count: 3, outline_count: 1 });
  transport('/api/window?' + params, {signal}).then(source => {
    if (source.snapshot !== snapshot || source.file !== file || source.version !== version) {
      throw new Error('Source changed. Refresh the service map.');
    }
    code.replaceChildren();
    for (const item of source.lines) {
      const row = element('span', item.number === line ? 'marked' : '', item.text + (item.right ? '…' : ''));
      row.dataset.number = item.number;
      code.append(row);
    }
  }).catch(error => {
    if (!signal.aborted) code.textContent = error.message;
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
get('refresh').onclick = () => latest ? load(latest, view?.selected?.file) : startup.activate();
files.onchange = () => load(view.snapshot, files.value);
get('search').oninput = inventory;
get('overview').onclick = () => { overview = true; render(); };
get('center').onclick = () => focusService(focusId);
direction.onchange = () => render();
for (const id of ['all', 'startup', 'address']) get(id).onclick = () => { filter = id; render(); };
get('coverage').onclick = () => document.querySelector('dialog').showModal();
get('out').onclick = () => changeZoom(Math.max(0.3, scale / 1.2));
get('in').onclick = () => changeZoom(Math.min(2, scale * 1.2));
get('fit').onclick = () => changeZoom(fit);
new ResizeObserver(resize).observe(graph);
