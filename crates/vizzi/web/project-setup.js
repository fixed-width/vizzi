import { installAppHeader } from '/app-header.js';
import { installAppearance, mapFileTypes } from '/appearance.js';
import { installWorkspaceDelivery } from '/editor-delivery.js';
import { followChanges } from '/updates.js';

const header = installAppHeader(document.querySelector('header'));
installWorkspaceDelivery({
  mode: 'setup',
  ready: () => true,
  prepare: async () => ({ commit() {} }),
});
const get = id => document.getElementById(id);
installAppearance(get('theme'));
const format = new Intl.NumberFormat().format;
const names = { pyright:'Pyright', 'rust-analyzer':'rust-analyzer', gopls:'gopls', clangd:'clangd',
  'ruby-lsp':'Ruby LSP', jdtls:'JDT LS', 'csharp-ls':'csharp-ls', typescript:'TypeScript' };
const labels = { available:'Found on PATH', missing:'Not on PATH', 'missing-configured':'Configured launcher missing',
  configured:'Configured', editor:'Editor sharing', local:'Review PATH', saved:'Saved for next launch' };
const language = id => ({ ...mapFileTypes, tsx:'TSX', unassigned:'Unassigned C/C++' })[id] ?? id;
const fileCount = n => format(n) + (n === 1 ? ' source file' : ' source files');
const mib = value => value ? format(value) + ' MiB' : 'Off';

function bytes(n) {
  if (n < 1024) return format(n) + ' B';
  const power = Math.min(4, Math.floor(Math.log(n) / Math.log(1024)));
  return new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 }).format(n / 1024 ** power) +
    ' ' + ['B', 'KiB', 'MiB', 'GiB', 'TiB'][power];
}

function node(tag, content, className) {
  const item = document.createElement(tag);
  if (content !== undefined) item.textContent = content;
  if (className) item.className = className;
  return item;
}

async function request(path, body, signal) {
  const response = await fetch('/api/setup' + path, body
    ? { method: 'POST', signal, headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(body) }
    : { signal, cache: 'no-store' });
  if (!response.ok) throw new Error(await response.text());
  return response.json();
}

function row(name, detail, side, choice) {
  const label = node(choice ? 'label' : 'div', undefined, 'item');
  if (choice) {
    const input = node('input');
    input.type = 'checkbox';
    input.value = choice.value;
    input.name = choice.kind;
    input.setAttribute('aria-label', choice.label);
    label.append(input);
  }
  const text = node('div');
  text.append(node('strong', name));
  if (detail) text.append(node('div', detail, 'hint'));
  label.append(text, node('span', side, 'measure'));
  return label;
}

function inventory(data, launch, saved) {
  get('counts').replaceChildren(node('strong', fileCount(data.files)), node('span', bytes(data.bytes)));
  const languages = Object.entries(data.languages).sort(([, a], [, b]) => b.bytes - a.bytes);
  get('languages').replaceChildren(...languages.map(([name, size]) => {
    const tr = node('tr');
    const th = node('th', language(name));
    th.scope = 'row';
    const bar = node('span', undefined, 'bar');
    bar.style.width = (100 * size.bytes / (data.bytes || 1)) + '%';
    th.append(bar);
    tr.append(th, node('td', format(size.files)), node('td', bytes(size.bytes)));
    return tr;
  }));
  const message = [languages.length ? 'Candidate files before parsing.' : 'No source files matched the current rules.'];
  if (data.browse_only.files) message.push(format(data.browse_only.files) + ' documentation, metadata and other browsing inputs counted separately.');
  if (data.languages.unassigned) message.push('Use source.syntax-language to assign ambiguous C/C++ headers.');
  if (saved.length) message.push('Already excluded from these counts for the next launch — ' + saved.join(', ') + '.');
  if (data.oversized) message.push(fileCount(data.oversized) + ' above the ' +
    format(launch.matrix['max-file-kib']) + ' KiB matrix setting. Review Scan settings in Dependencies.');
  get('coverage').textContent = message.join(' ');
  get('largest').parentElement.hidden = !data.largest.length;
  get('largest').replaceChildren(...data.largest.map(dir => row(dir.path + '/', '', fileCount(dir.files) + ' · ' + bytes(dir.bytes))));
  get('folders').replaceChildren(...data.suggestions.map(dir =>
    row(dir.path + '/', dir.reason, fileCount(dir.files) + ' · ' + bytes(dir.bytes),
      { kind: 'exclude', label: 'Exclude ' + dir.path, value: dir.path })));
  get('omitted').textContent = data.omitted ? format(data.omitted) + ' smaller suggestions omitted.'
    : data.suggestions.length ? '' : 'No likely build, environment or vendor folders found.';
  if (data.denied.count) get('problem').textContent = 'Partial inventory. Access denied on ' +
    format(data.denied.count) + ' paths including ' + data.denied.paths.join(', ') + '.';
}

function providers(items) {
  get('providers').replaceChildren(...items.map(item => {
    const label = names[item.id];
    const detail = [item.command, item.note].filter(Boolean).join(' · ');
    const title = [label, item.languages.map(language).join(', ')].filter(Boolean).join(' · ');
    const entry = row(title, detail, labels[item.status], item.status === 'available'
      ? { kind: 'enable', label: 'Enable ' + label, value: item.id } : undefined);
    if (item.status === 'missing-configured') entry.classList.add('warning');
    return entry;
  }));
  if (!items.length) get('providers').textContent = 'No matching providers for this selection.';
}

function resources({ resources: info, resource_note }, launch) {
  const origin = {automatic:'automatic', config:'configuration file', 'command-line':'command line'};
  const amount = n => n == null ? 'Unknown' : bytes(n);
  const workers = n => format(n) + (n === 1 ? ' worker' : ' workers');
  const details = [
    ['Available CPUs', info.cpus ?? 'Unknown'],
    ['Parser workers', workers(launch.workers) + ' (' + origin[launch.workers_origin] + ')'],
  ];
  if (info.recommended_workers && info.recommended_workers !== launch.workers) {
    details.push(['Suggested for selection', workers(info.recommended_workers)]);
  }
  if (info.constraint) {
    const { kind, limit_bytes, remaining_bytes } = info.constraint;
    details.push([kind === 'high' ? 'Memory throttle' : 'Memory limit',
      amount(limit_bytes) + ' (' + amount(remaining_bytes) + ' remaining)']);
  }
  details.push(['Available memory', amount(info.available_bytes)],
    ['Free cache disk space', amount(info.disk_bytes)],
    ['Source including metadata', amount(info.source_bytes)]);
  if (info.spool === 'configured') {
    details.push(['Source spool', mib(launch.source_spool_mib) + ' (' + origin[launch.spool_origin] + ')']);
  }
  get('resources').replaceChildren(...details.flatMap(([name, value]) => [node('dt', name), node('dd', value)]));
  const n = info.over_input_limit;
  get('input-warning').textContent = n ? format(n) + (n === 1 ? ' file exceeds' : ' files exceed') +
    ' the per-file analysis input allowance. Vizzi can defer analysis even when the source is available.' : '';
  const selectable = ['optional', 'recommended'].includes(info.spool);
  get('spool-option').hidden = !selectable;
  if (!selectable) get('use-spool').checked = false;
  get('spool-capacity').textContent = selectable ? mib(info.spool_mib) : '';
  get('spool-note').textContent = resource_note;
  get('spool-note').classList.toggle('recommendation', info.spool === 'recommended');
  get('spool-cost').textContent = selectable || info.spool === 'insufficient-disk'
    ? 'Allow up to ' + mib(info.storage_mib) + ' including staging. The suggested capacity leaves room for a replacement capture. Memory use can still grow.'
    : '';
}

function diagnostics(launch) {
  get('root').textContent = launch.root;
  get('selection').textContent = launch.selected ? 'Loaded ' + launch.selected :
    launch.skipped ? 'Skipped ' + launch.skipped[0] + ' (' + launch.skipped[1] + ').' : 'No configuration file selected.';
  const matrix = launch.matrix;
  const options = [
    ['Workers', launch.workers],
    ['Scan scope', matrix.scan === 'project' ? 'Whole project' : 'Current page'],
    ['Code file limit', format(matrix['max-file-kib']) + ' KiB'],
    ['Positions per file', matrix['semantic-positions-per-file'] ?? (matrix.scan === 'page' ? 256 : 'All available')],
    ['External columns', matrix['external-columns']],
    ['Source spool', mib(launch.source_spool_mib)],
    ['Analysis input', mib(launch.analysis_input_mib)],
    ['Syntax cache', mib(launch.syntax_cache_mib)],
    ['Editor sharing', launch.editor_sharing ? 'Selected' : 'Off'],
    ['Exclusions', launch.policy.exclusions.join(', ') || 'No custom rules'],
    ['C/C++ roots', launch.policy.c_family_roots.join(', ') || 'Whole project'],
    ['Syntax assignments', launch.policy.assignments.map(rule => rule.scope + '=' + rule.language).join(', ') || 'Automatic'],
  ];
  get('effective').replaceChildren(...options.flatMap(([key,value]) => [node('dt',key),node('dd',value)]));
}

let current, active, ready, saved;
const choices = () => {
  const selected = name => [...document.querySelectorAll('input[name="' + name + '"]:checked')].map(input => input.value);
  return { exclude: selected('exclude'), enable: selected('enable'), use_source_spool: get('use-spool').checked };
};

function showPreview(preview) {
  const { report } = current;
  resources(preview, current.launch);
  const removed = report.inventory.files - preview.files;
  get('remaining').replaceChildren(...(removed ?
    [node('strong', fileCount(preview.files)), ' · ' + bytes(preview.bytes) + ' after exclusions']
    : ['All current source files retained']));
  get('proposed').textContent = preview.toml || 'Select a suggestion to preview changes.';
  get('destination').textContent = report.blocked ?? ((report.create ? 'Create ' : 'Update ') + report.destination);
  ready = preview.toml.length > 0 && !report.blocked;
  get('save').disabled = !ready;
}

function busy(value) {
  get('rescan').disabled = value;
  get('reset').disabled = value || saved;
  for (const input of document.querySelectorAll('input')) input.disabled = value || saved;
}

async function load() {
  active?.abort();
  const controller = active = new AbortController();
  saved = ready = false;
  get('use-spool').checked = false;
  busy(true);
  get('problem').textContent = get('notice').textContent = '';
  get('layout').hidden = true;
  get('activity').textContent = 'Inspecting source sizes…';
  try {
    const data = await request('', null, controller.signal);
    if (active !== controller) return;
    current = data;
    diagnostics(data.launch);
    inventory(data.report.inventory, data.launch, data.report.saved_exclusions);
    providers(data.report.providers);
    showPreview(data.preview);
    get('layout').hidden = false;
    get('activity').textContent = 'Inventory ready';
  } catch (error) {
    if (!controller.signal.aborted) {
      get('problem').textContent = error.message;
      get('activity').textContent = 'Inventory unavailable';
    }
  } finally { if (active === controller) busy(false); }
}

async function preview(exclusionsChanged = false) {
  active?.abort();
  const controller = active = new AbortController();
  ready = false;
  get('save').disabled = true;
  get('notice').textContent = '';
  if (exclusionsChanged && get('use-spool').checked) {
    get('use-spool').checked = false;
    get('notice').textContent = 'Exclusions changed. Review the new size and reselect disk backing if needed.';
  }
  get('use-spool').disabled = true;
  get('proposed').textContent = 'Preparing changes…';
  try {
    const next = await request('/preview', {id:current.id, choices:choices()}, controller.signal);
    if (active === controller) showPreview(next);
  } catch (error) {
    if (!controller.signal.aborted) {
      get('proposed').textContent = 'Preview unavailable';
      get('notice').textContent = error.message;
    }
  } finally {
    if (active === controller) get('use-spool').disabled = false;
  }
}

get('layout').addEventListener('change', event => {
  if (event.target.type === 'checkbox') void preview(event.target.name === 'exclude');
});
get('rescan').addEventListener('click', load);
get('reset').addEventListener('click', () => {
  for (const input of document.querySelectorAll('input')) input.checked = false;
  void preview();
});
get('save').addEventListener('click', async () => {
  if (!ready) return;
  ready = false;
  busy(true);
  get('save').disabled = true;
  get('notice').textContent = 'Saving configuration…';
  try {
    await request('/save', {id:current.id, choices:choices()});
    saved = true;
    get('notice').textContent = 'Saved configuration. Relaunch Vizzi to apply these changes.';
  } catch (error) {
    get('notice').textContent = error.message;
  } finally { busy(false); }
});
window.addEventListener('pagehide', () => active?.abort());
followChanges({
  session: () => ({
    receive(change) {
      header.observe(change.status.snapshot);
      return true;
    },
    close() { header.observe(null); },
  }),
});
void load();
