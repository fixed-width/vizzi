import { installAppHeader } from '/app-header.js';
import { installAppearance, installCodeLayout, mapFileTypes } from '/appearance.js';
import { copySourceSelection, renderReflowText } from '/reflow-text.js';
import { SourceLayout } from '/source-layout.js';
import { followChanges } from '/updates.js';
import { createStartup } from '/startup.js';
import { fetchRead } from '/read-retry.js';
import { installWorkspaceDelivery } from '/editor-delivery.js';
import { nearScrollEnd } from '/matches.js';

installAppHeader(document.querySelector('header'));
const editorDelivery = installWorkspaceDelivery({
  mode: 'matrix',
  ready: () => true,
  prepare: async () => ({ commit() {} }),
});
const element = id => document.getElementById(id);
installAppearance(element('theme'));

const status = element('matrix-status');
const failure = element('matrix-error');
const refresh = element('matrix-refresh');
const resolve = element('matrix-resolve');
const analysis = element('matrix-analysis');
const analysisStatus = element('matrix-analysis-status');
const analysisTime = element('matrix-analysis-time');
const analysisCounts = element('matrix-analysis-counts');
const directory = element('directory');
const order = element('matrix-order');
const up = element('matrix-up');
const previous = element('matrix-previous');
const next = element('matrix-next');
const region = element('matrix-scroll');
const coverageDetails = element('matrix-coverage');
const coverageAction = element('show-coverage');
const coveragePanel = element('coverage-inspector');
const coverageReason = element('coverage-reason');
const coverageStatus = element('coverage-status');
const coverageList = element('coverage-list');
const coveragePages = element('coverage-pages');
const coveragePrevious = element('coverage-previous');
const coverageNext = element('coverage-next');
const retryCoverage = element('retry-coverage');
let coverageRead, coveragePreview, coveragePage, coverageOffset, coveredEvidenceScroll;
const resultStatus = element('matrix-result-status');
const noMatches = element('matrix-no-matches');
const noFiles = 'This capture contains no files.';
const evidencePanel = element('matrix-evidence');
const evidenceHeading = element('evidence-heading');
const evidenceStatus = element('evidence-status');
const evidenceList = element('evidence-list');
const evidenceFilter = element('evidence-filter');
const evidenceRegex = element('evidence-regex');
const evidenceFilterStatus = element('evidence-filter-status');
const retryEvidence = element('retry-evidence');
const evidencePageSize = 8;
const evidenceEntries = new Map();
const evidenceItems = new Map();
let evidenceResult, filterTimer, filterRequest, retryEvidenceRead;
const query = new URLSearchParams(location.search);
const initialScope = query.get('scope') || '.';
const offsetParam = Number(query.get('offset'));
const initialOffset = Number.isSafeInteger(offsetParam) && offsetParam > 0 ? offsetParam : 0;
const sessionKey = 'vizzi.dependency-matrix.v1';
const matrixSettings = document.querySelector('main').dataset;
const sessionPageLimit = Number(matrixSettings.cachePages);
const sessionLimit = Number(matrixSettings.cacheCodeUnits);
directory.value = initialScope;
let shown, latest, stream, request, retry, selection, expandedEvidence, previewRequest, startupState;
let saved = readMatrixSession();
const pages = new Map();
let cachedSize = 0;
let phaseTimer, enriching = false, requestKey;
const lookupNumber = new Intl.NumberFormat();
const lookupPercent = new Intl.NumberFormat(undefined, { style: 'percent', maximumFractionDigits: 2 });

function readMatrixSession() {
  try {
    const value = JSON.parse(sessionStorage.getItem(sessionKey));
    if (typeof value?.scope === 'string' && Number.isSafeInteger(value.offset)) return value;
  } catch {}
}

function pageKey(capture, scope, offset, workspace = stream) {
  return JSON.stringify([workspace, capture, scope, offset]);
}

function remember(matrix, view, blocked = false) {
  const key = pageKey(matrix.data.snapshot, matrix.scope, matrix.data.offset, matrix.stream);
  const size = JSON.stringify(matrix.data).length;
  forget(key);
  if (sessionPageLimit === 0 || size > sessionLimit) return;
  pages.set(key, { ...matrix, view, blocked, size });
  cachedSize += size;
  while (pages.size > sessionPageLimit || cachedSize > sessionLimit) forget(pages.keys().next().value);
}

function forget(key) {
  cachedSize -= pages.get(key)?.size ?? 0;
  pages.delete(key);
}

function rememberShown(blocked) {
  if (!shown) return;
  const view = {
    cell: shown.data.cells.indexOf(selection),
    preview: expandedEvidence?.index,
    evidence: evidenceReading(),
    coverage: coverageReading(),
    scroll: [region.scrollLeft, region.scrollTop],
  };
  remember(shown, view, blocked ?? shown.blocked);
  return view;
}

window.addEventListener('pagehide', () => {
  request?.abort();
  cancelEvidenceFilter();
  if (!shown) return;
  const view = rememberShown();
  cancelCoverageRead();
  const { scope, data, stream } = shown;
  const position = { stream, scope, offset: data.offset, order: order.value, coverageOpen: coverageDetails.open,
    coverage: view.coverage };
  const stored = { ...position, snapshot: data.snapshot, pages: [] };
  let size = JSON.stringify(stored).length;
  for (const page of [...pages.values()].reverse()) {
    if (page.stream !== stream) continue;
    const { size: _, ...entry } = page;
    const bytes = JSON.stringify(entry).length + 1;
    if (size + bytes <= sessionLimit) {
      stored.pages.push(entry);
      size += bytes;
    }
  }
  try {
    sessionStorage.setItem(sessionKey, JSON.stringify(stored));
  } catch {
    try { sessionStorage.setItem(sessionKey, JSON.stringify(position)); } catch {}
  }
});

let smartReflow = true;
const evidenceExcerpt = sourceExcerpt();
const coverageExcerpt = sourceExcerpt();
installCodeLayout(element('code-layout'), enabled => {
  smartReflow = enabled;
  evidenceExcerpt.reflow();
  coverageExcerpt.reflow();
}, message => report(new Error(message)));

const kindLabel = kind => shown.data.kind_labels?.[kind] ?? kind;
const coverageLabels = {
  scanned: 'Scanned',
  partial: 'Partial',
  skipped: 'Skipped',
  unsupported: 'Unsupported source',
  browse_only: 'Browse only',
  unmatched: 'Unmatched written references',
  semantic_unmatched: 'Unresolved by provider',
  ambiguous: 'Ambiguous references',
  external: 'Unplaced external references',
  unavailable: 'Provider unavailable',
  deferred: 'Deferred lookups',
  outside: 'Matches outside view',
};
const coverageOmissions = [
  ['partial', 'partially scanned file'],
  ['skipped', 'skipped file'],
  ['unsupported', 'unsupported source file'],
  ['deferred', 'deferred lookup'],
  ['unavailable', 'unavailable provider lookup'],
  ['unmatched', 'unmatched written reference'],
  ['semantic_unmatched', 'unresolved provider lookup'],
  ['ambiguous', 'ambiguous reference'],
  ['external', 'unplaced external reference'],
];
const coverageLimits = [
  ['file_size_limited', 'file size cap'],
  ['syntax_scan_limited', 'page syntax scan budget'],
  ['semantic_scan_limited', 'page language-server scan budget'],
  ['syntax_reference_limited', 'syntax reference cap per file'],
  ['semantic_position_limited', 'language-server position cap per file'],
  ['semantic_span_limited', 'language-server position size cap', 'position'],
  ['language_lookup_limited', 'lookup cap per language', 'lookup'],
  ['page_lookup_limited', 'lookup cap per page', 'lookup'],
  ['lookup_time_limited', 'lookup time allowance', 'lookup'],
  ['external_column_limited', 'external column cap', 'reference'],
];

function node(tag, text) {
  const result = document.createElement(tag);
  if (text !== undefined) result.textContent = text;
  return result;
}

async function transport(path, options) {
  const result = await fetchRead(path, options);
  if (!result.ok) {
    const error = new Error(await result.text());
    error.status = result.status;
    throw error;
  }
  return result.json();
}

function report(error) {
  failure.textContent = error.message;
  failure.hidden = false;
}

function controls() {
  const data = shown?.data;
  if (latest?.snapshot) {
    refresh.disabled = Boolean(request);
    refresh.textContent = shown && latest.snapshot !== data.snapshot ? 'Refresh to latest' : 'Refresh';
  } else {
    refresh.disabled = !startupState?.action || startupState.busy;
    refresh.textContent = startupState?.action ?? 'Start indexing';
  }
  analysis.hidden = !data?.semantic_available;
  resolve.hidden = !enriching && Boolean(data?.lookup_counts) && !Object.keys(data.semantic_errors ?? {}).length;
  resolve.disabled = !enriching && (Boolean(request) || latest?.snapshot !== data?.snapshot);
  resolve.textContent = enriching ? 'Stop language-server analysis' : 'Resolve with language servers';
  up.disabled = !shown || shown.scope === '.';
  previous.disabled = !data || !data.offset;
  next.disabled = !data || data.offset + data.page_size >= data.total;
}

function showCaptureStatus() {
  const { snapshot } = shown.data;
  status.textContent = latest?.snapshot !== snapshot ? 'New source is available'
    : 'Captured source ' + snapshot.slice(0, 8);
}

const startup = createStartup({
  transport,
  onError: report,
  onState(state) {
    startupState = state;
    if (state.initial) status.textContent = state.label;
    controls();
  },
});
followChanges({
  session: () => ({
    receive(change) {
      latest = change.status;
      stream = change.stream;
      startup.receive(latest, stream);
      if (!shown && !request && !retry && latest.snapshot) {
        const stored = saved?.stream === stream ? saved : undefined;
        saved = undefined;
        if (Array.isArray(stored?.pages)) {
          for (const page of [...stored.pages].reverse()) {
            if (page?.stream === stream && page.data?.snapshot) remember(page, page.view, page.blocked);
          }
        }
        const hasLocation = history.state?.matrixLocation || query.has('scope') || query.has('offset');
        const resume = stored && (!hasLocation ||
          (stored.scope === initialScope && stored.offset === initialOffset)) ? stored : undefined;
        if (resume) {
          order.value = resume.order;
          coverageDetails.open = resume.coverageOpen;
          if (resume.data) remember({ scope: resume.scope, data: resume.data, stream }, resume);
        }
        const capture = resume?.snapshot ?? resume?.data?.snapshot;
        const offset = resume?.offset ?? initialOffset;
        const scope = resume?.scope ?? initialScope;
        const cached = pages.get(pageKey(capture, scope, offset));
        const reading = resume?.coverage ? { coverage: resume.coverage } : undefined;
        void load(cached?.data.snapshot ?? latest.snapshot, scope, offset, { reading });
      } else if (!request && !retry && shown && latest.snapshot) {
        showCaptureStatus();
      }
      updateSourceLinks();
      controls();
      return true;
    },
    close(error) {
      if (error) status.textContent = 'Reconnecting to workspace…';
    },
  }),
});

async function streamedMatrix(params, controller) {
  const response = await fetchRead('/api/dependency-matrix?' + params, { signal: controller.signal });
  if (!response.ok) {
    const error = new Error(await response.text());
    error.status = response.status;
    throw error;
  }
  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader();
  let pending = '', matrix;
  try {
    for (;;) {
      const { value, done } = await reader.read();
      if (done) {
        if (matrix) return matrix;
        throw new Error('The language-server scan ended before returning a matrix.');
      }
      pending += value;
      let end;
      while ((end = pending.indexOf('\n')) >= 0) {
        const update = JSON.parse(pending.slice(0, end));
        pending = pending.slice(end + 1);
        if (update.matrix) {
          matrix = update.matrix;
          continue;
        }
        if (update.error) {
          const error = new Error(update.error);
          error.status = update.status;
          throw error;
        }
        if (request === controller) showAnalysisProgress(update);
      }
    }
  } finally {
    reader.releaseLock();
  }
}

function stopPhaseTimer() {
  clearInterval(phaseTimer);
  phaseTimer = undefined;
  analysisTime.textContent = '';
}

function lookupSummary({ checked, selected }) {
  const fraction = Math.floor(checked * 10000 / selected) / 10000;
  return lookupNumber.format(checked) + ' of ' + lookupNumber.format(selected) +
    ' selected positions checked (' + lookupPercent.format(fraction) + ')';
}

function showAnalysisProgress(update) {
  const language = mapFileTypes[update.language] ?? update.language;
  const provider = update.language === 'rust' ? 'rust-analyzer'
    : ['javascript', 'typescript', 'tsx'].includes(update.language) ? 'TypeScript language server'
    : language + ' language server';
  const label = {
    queued: 'Waiting for a language-server scan slot',
    scanning: 'Scanning source for lookup positions',
    starting: 'Starting ' + provider,
    waiting: update.first ? 'Waiting for the first definition from ' + provider : 'Resolving definitions with ' + provider,
    resolving: 'Resolving definitions',
  }[update.stage];
  analysisCounts.textContent = update.selected ? lookupSummary(update) : '';
  if (!label || (phaseTimer && analysisStatus.textContent === label)) return;
  stopPhaseTimer();
  analysisStatus.textContent = label;
  const started = performance.now();
  phaseTimer = setInterval(() => {
    analysisTime.textContent = Math.floor((performance.now() - started) / 1000) + ' s';
  }, 1000);
}

function showAnalysisSummary(data) {
  stopPhaseTimer();
  analysisCounts.textContent = '';
  const counts = data.lookup_counts;
  if (!counts) {
    analysisStatus.textContent = 'Source evidence ready';
    return;
  }
  const prefix = data.saved_scan ? 'Saved scan · ' : '';
  if (counts.selected === 0) {
    const limited = Object.values(data.coverage).some(counts => counts.semantic_position_limited > 0);
    analysisStatus.textContent = prefix + (limited
      ? 'No positions selected because of the per-file language-server limit'
      : 'No language-server positions found on this page');
    return;
  }
  analysisStatus.textContent = prefix + lookupSummary(counts) +
    (counts.reused ? ' · ' + lookupNumber.format(counts.reused) + ' reused' : '');
}

function selectionFor(data) {
  const previous = shown.data;
  const external = previous.external_columns[selection?.column - previous.axes.length];
  const column = external ? data.axes.length + data.external_columns.findIndex(item => item.id === external.id)
    : selection?.column;
  const cell = external && column < data.axes.length ? -1
    : data.cells.findIndex(cell => cell.row === selection?.row && cell.column === column);
  const preview = data.evidence_key === previous.evidence_key && cell === previous.cells.indexOf(selection)
    ? expandedEvidence?.index : data.cells[cell]?.evidence.findIndex(item =>
    item.file === expandedEvidence?.file && item.line === expandedEvidence?.line &&
    item.target === expandedEvidence?.target && item.written === expandedEvidence?.written);
  return { cell, preview, evidence: evidenceReading(), coverage: coverageReading(),
    scroll: [region.scrollLeft, region.scrollTop] };
}

function maybeEnrich(refresh = false) {
  const { data, scope, blocked } = shown;
  if (!blocked && !data.lookup_counts && data.semantic_available && latest?.snapshot === data.snapshot) {
    void load(data.snapshot, scope, data.offset, { enrich: true, refresh });
  }
}

async function load(snapshot, scope, offset = 0, { enrich = false, refresh = false, reading } = {}) {
  const key = pageKey(snapshot, scope, offset);
  if (!refresh && (requestKey === key || (!enrich && !request && !retry && shown &&
      key === pageKey(shown.data.snapshot, shown.scope, shown.data.offset, shown.stream)))) return;
  if (!enrich) rememberShown();
  request?.abort();
  stopPhaseTimer();
  request = undefined;
  requestKey = undefined;
  enriching = false;
  retry = undefined;
  failure.hidden = true;
  if (refresh && !enrich) {
    for (const [id, page] of pages) {
      if (page.data.snapshot === snapshot) forget(id);
    }
  }
  const cached = !refresh && !enrich ? pages.get(key) : undefined;
  if (cached) {
    region.setAttribute('aria-busy', 'false');
    showMatrix(cached, cached.view);
    controls();
    maybeEnrich();
    return;
  }

  const controller = new AbortController();
  const requestedStream = stream;
  request = controller;
  requestKey = key;
  enriching = enrich;
  region.setAttribute('aria-busy', String(!enrich));
  if (enrich) showAnalysisProgress({ stage: 'queued' });
  else status.textContent = 'Scanning source…';
  controls();
  let loaded = false;
  try {
    const params = new URLSearchParams({ snapshot, scope, offset });
    if (enrich) params.set('stream', 'true');
    else {
      params.set('source_only', 'true');
      if (!refresh) params.set('resume', 'true');
    }
    if (refresh) params.set('refresh', 'true');
    const data = enrich ? await streamedMatrix(params, controller)
      : await transport('/api/dependency-matrix?' + params, { signal: controller.signal });
    if (request !== controller || stream !== requestedStream) return;
    const view = enrich ? selectionFor(data) : reading;
    const matrix = { scope, data, stream: requestedStream };
    remember(matrix, view);
    showMatrix(matrix, view);
    loaded = true;
  } catch (error) {
    if (request !== controller) return;
    if (controller.signal.aborted) {
      if (shown) showAnalysisSummary(shown.data);
      return;
    }
    if (enrich && shown) {
      shown.blocked = true;
      rememberShown();
    }
    retry = { scope, offset, error: error.status };
    report(error.status === 400
      ? new Error(error.message + '. Enter a captured directory or use . for the workspace root.')
      : error);
    if (shown) showAnalysisSummary(shown.data);
    status.textContent = shown ? 'Showing the previous matrix' : 'Matrix unavailable';
  } finally {
    if (request === controller) {
      stopPhaseTimer();
      request = undefined;
      requestKey = undefined;
      enriching = false;
      region.setAttribute('aria-busy', 'false');
      controls();
      if (loaded && !enrich) maybeEnrich(refresh);
    }
  }
}

function showMatrix(matrix, resume) {
  const restoreCoverageFocus = coveragePanel.contains(document.activeElement);
  dismissCoverage();
  shown = matrix;
  const { scope, data } = matrix;
  selection = data.cells[resume?.cell];
  directory.value = scope;
  const url = new URL(location.href);
  if (scope === '.') url.searchParams.delete('scope');
  else url.searchParams.set('scope', scope);
  if (data.offset) url.searchParams.set('offset', data.offset);
  else url.searchParams.delete('offset');
  history.replaceState({ ...history.state, matrixLocation: true }, '', url);
  const restoreFocus = region.contains(document.activeElement);
  renderMatrix();
  renderCoverage(data.coverage, data.semantic_errors);
  showAnalysisSummary(data);
  element('matrix-view').hidden = false;
  renderEvidence(resume?.preview, resume?.evidence);
  if (resume?.coverage) openCoverage(resume.coverage, restoreCoverageFocus, resume.evidence?.scroll);
  else if (restoreCoverageFocus) coverageAction.focus({ preventScroll: true });
  region.scrollTo(...(resume?.scroll ?? [0, 0]));
  if (restoreFocus) region.focus({ preventScroll: true });
  showCaptureStatus();
}

function browse(scope, offset) {
  const snapshot = shown?.data.snapshot ?? latest?.snapshot;
  if (snapshot) {
    editorDelivery.manual();
    void load(snapshot, scope, offset);
  }
}

function sourceLink(label, snapshot, { file, version, line = 1 }) {
  const link = node('a', label);
  link.dataset.currentSource = snapshot;
  link.hidden = snapshot !== latest?.snapshot;
  link.href = '/#' + new URLSearchParams({ 'editor-file': file, snapshot, version, line });
  if (window.parent === window) {
    link.target = '_blank';
    link.rel = 'noopener';
  }
  return link;
}

function axisHeader(axis, direction, external = false) {
  const th = node('th');
  th.scope = direction;
  const title = axis.label + (axis.directory ? '/' : '');
  const label = node(axis.directory ? 'button' : 'span', title);
  label.title = title + (axis.directory ? ' · ' + axis.files + ' captured files' : '');
  if (external) {
    th.className = 'external-column';
    th.setAttribute('aria-label', title + ', external dependency');
    label.title = title + ' · External dependency';
  }
  label.className = 'axis';
  if (axis.directory) {
    label.type = 'button';
    label.setAttribute('aria-label', 'Open directory ' + axis.label);
    label.addEventListener('click', () => browse(
      shown.scope === '.' ? axis.label : shown.scope + '/' + axis.label,
    ));
  }
  if (direction === 'row' && axis.source) {
    const name = 'Open ' + axis.label + ' in Source browser';
    const link = sourceLink(name, shown.data.snapshot, axis.source);
    link.className = 'axis-source';
    link.title = name;
    link.setAttribute('aria-label', name);
    link.innerHTML = `<svg viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="1.7"
      stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
      <path d="M9 3H4v14h12v-5M12 3h5v5m0-5-7 7"/>
    </svg>`;
    const fileAxis = node('div');
    fileAxis.className = 'file-axis';
    fileAxis.append(label, link);
    th.append(fileAxis);
  } else {
    th.append(label);
  }
  return th;
}

function renderMatrix() {
  const { axes, external_columns: external = [], cells, total, offset } = shown.data;
  noMatches.hidden = !axes.length || Boolean(cells.length);
  element('matrix-external').hidden = !external.length;
  const range = total ? (offset + 1) + '–' + (offset + axes.length) + ' of ' + total + ' items' : '0 items';
  element('matrix-range').textContent = shown.scope + ' · ' + range;
  if (!axes.length) {
    region.replaceChildren(node('p', noFiles));
    return;
  }
  const rows = order.value === 'dependencies' ? shown.data.order : axes.map((_, index) => index);
  const columns = [...rows, ...external.map((_, index) => axes.length + index)];
  const table = node('table');
  table.className = 'matrix-grid';
  table.setAttribute('aria-label', 'References from row to column');
  const headings = table.createTHead().insertRow();
  headings.append(node('th', 'From ↓  To →'));
  for (const index of columns) {
    const external = index >= axes.length;
    const header = axisHeader(external ? { label: columnLabel(index) } : axes[index], 'col', external);
    if (index === axes.length) header.classList.add('external-first');
    headings.append(header);
  }
  const body = table.createTBody();
  const byPosition = new Map(cells.map(cell => [cell.row + ':' + cell.column, cell]));
  const buttons = new Map();
  const readingOrder = [];
  let first;
  for (const row of rows) {
    const tr = body.insertRow();
    tr.append(axisHeader(axes[row], 'row'));
    for (const column of columns) {
      const td = tr.insertCell();
      td.classList.toggle('external-first', column === axes.length);
      td.classList.toggle('diagonal', row === column);
      const cell = byPosition.get(row + ':' + column);
      if (!cell) continue;
      const button = node('button', String(cell.count));
      const selected = selection === cell;
      button.type = 'button';
      button.tabIndex = selected ? 0 : -1;
      button.toggleAttribute('data-cycle', cell.cycle);
      button.setAttribute('aria-pressed', String(selected));
      button.setAttribute('aria-label', cellLabel(cell));
      button.title = cellLabel(cell);
      td.append(button);
      first ??= button;
      buttons.set(row + ':' + column, button);
      readingOrder.push(button);
      button.addEventListener('focus', () => {
        const previous = table.querySelector('td button[tabindex="0"]');
        if (previous) previous.tabIndex = -1;
        button.tabIndex = 0;
      });
      button.addEventListener('click', () => {
        dismissCoverage();
        table.querySelector('td button[aria-pressed="true"]')?.setAttribute('aria-pressed', 'false');
        button.setAttribute('aria-pressed', 'true');
        selection = cell;
        renderEvidence();
        const rightEdge = region.getBoundingClientRect().left + region.clientLeft + region.clientWidth;
        const clipped = td.getBoundingClientRect().right - rightEdge;
        if (clipped > 0) region.scrollLeft += Math.ceil(clipped);
      });
      button.addEventListener('keydown', event => {
        const move = {
          ArrowUp: [-1, 0], ArrowDown: [1, 0], ArrowLeft: [0, -1], ArrowRight: [0, 1],
        }[event.key];
        if (!move) return;
        event.preventDefault();
        if (move[1]) {
          const position = readingOrder.indexOf(button);
          readingOrder[position + move[1]]?.focus();
          return;
        }
        let y = rows.indexOf(row) + move[0], x = columns.indexOf(column) + move[1];
        while (y >= 0 && y < rows.length && x >= 0 && x < columns.length) {
          const target = buttons.get(rows[y] + ':' + columns[x]);
          if (target) {
            target.focus();
            break;
          }
          y += move[0];
          x += move[1];
        }
      });
    }
  }
  if (first && !selection) first.tabIndex = 0;
  region.replaceChildren(table);
}

function columnLabel(index) {
  const { axes, external_columns: external = [] } = shown.data;
  if (index < axes.length) return axes[index].label;
  const item = external[index - axes.length];
  const title = item.version ? item.label + ' ' + item.version : item.label;
  const duplicate = external.some(other => other.id !== item.id &&
    other.label === item.label && other.version === item.version);
  return duplicate ? title + ' [' + item.id.slice(0, 6) + ']' : title;
}

function cellLabel(cell) {
  const { axes } = shown.data;
  return axes[cell.row].label + ' → ' + columnLabel(cell.column) + ', ' + cell.count +
    (cell.count === 1 ? ' reference' : ' references') + (cell.cycle ? ', observed cycle' : '');
}

function announceResult(message) {
  if (resultStatus.textContent !== message) resultStatus.textContent = message;
}

function evidenceReading() {
  if (selection) return {
    filter: evidenceFilter.value, regex: evidenceRegex.checked,
    extent: evidenceList.childElementCount, scroll: coveredEvidenceScroll ?? evidenceList.scrollTop,
  };
}

function renderEvidence(preview, reading) {
  cancelEvidenceFilter();
  clearPreview();
  evidenceEntries.clear();
  evidenceItems.clear();
  evidenceResult = undefined;
  evidenceList.replaceChildren();
  evidenceFilter.value = reading?.filter ?? '';
  evidenceRegex.checked = reading?.regex === true;
  evidenceFilter.removeAttribute('aria-invalid');
  evidenceFilterStatus.textContent = '';
  evidencePanel.hidden = !selection;
  if (!selection) {
    if (!shown.data.axes.length) announceResult(noFiles);
    else announceResult(noMatches.hidden ? '' : noMatches.textContent);
    return;
  }
  evidenceHeading.textContent = shown.data.axes[selection.row].label + ' → ' +
    columnLabel(selection.column);
  updateEvidenceStatus(Math.min(selection.evidence.length, evidencePageSize));
  announceResult(evidenceHeading.textContent + '. ' + evidenceStatus.textContent);
  void filterEvidence({ ...reading, preview });
}

function updateEvidenceStatus(extent) {
  const kindCounts = Object.entries(selection.kinds).map(([kind, count]) => kindLabel(kind) + ' (' + count + ')');
  evidenceStatus.textContent = 'Showing ' + extent + ' of ' + selection.count +
    (selection.count === 1 ? ' reference. ' : ' references. ') + kindCounts.join(' · ') +
    (selection.cycle ? '. Part of an observed cycle.' : '.');
}

function createEvidenceEntry(item) {
  const entry = node('li');
  const open = node('button', item.source + ':' + item.line);
  open.type = 'button';
  open.className = 'evidence-location';
  open.setAttribute('aria-expanded', 'false');
  open.addEventListener('click', () => void showPreview(entry, open, item));
  entry.append(open, node('span', kindLabel(item.kind)), node('code', item.written), node('span', 'Target file: ' + item.target));
  return entry;
}

function evidenceEntry(item) {
  const entry = evidenceEntries.get(item) ?? createEvidenceEntry(item);
  evidenceEntries.set(item, entry);
  return entry;
}

function retainEvidence(item) {
  if (!evidenceItems.has(item.index)) evidenceItems.set(item.index, item);
  return evidenceItems.get(item.index);
}

function fillEvidenceViewport() {
  if (!evidenceResult || filterRequest || filterTimer !== undefined || retryEvidenceRead) return;
  if (evidenceResult.items.length >= evidenceResult.total || !evidenceList.clientHeight || !nearScrollEnd(evidenceList)) return;
  void appendEvidencePage();
}

function showEvidenceRows(items, { preview = expandedEvidence?.index, scroll = 0 } = {}) {
  const expand = evidenceItems.get(preview);
  if (!items.includes(expandedEvidence)) clearPreview();
  const active = document.activeElement;
  const focused = items.some(item => evidenceEntries.get(item)?.contains(active));
  const entries = new Set(items.map(evidenceEntry));
  for (const [item, row] of evidenceEntries) {
    if (entries.has(row)) continue;
    row.remove();
    evidenceEntries.delete(item);
    evidenceItems.delete(item.index);
  }
  let next = evidenceList.firstElementChild;
  for (const row of entries) {
    if (row === next) next = next.nextElementSibling;
    else evidenceList.insertBefore(row, next);
  }
  if (!focused) evidenceList.scrollTop = scroll;
  if (items.includes(expand) && expand !== expandedEvidence) {
    const row = evidenceEntries.get(expand);
    void showPreview(row, row.firstElementChild, expand, scroll);
  }
}

function cancelEvidenceFilter() {
  clearTimeout(filterTimer);
  filterTimer = undefined;
  filterRequest?.abort();
  filterRequest = undefined;
  evidenceList.removeAttribute('aria-busy');
  retryEvidenceRead = undefined;
  retryEvidence.hidden = true;
}

function evidencePage(result, offset, signal, anchor) {
  const params = new URLSearchParams({
    snapshot: result.snapshot, key: result.key, cell: result.cell, filter: result.filter,
    regex: result.regex, offset,
  });
  if (anchor !== undefined) params.set('anchor', anchor);
  return transport('/api/dependency-matrix/evidence?' + params, { signal });
}

function evidenceRead() {
  const controller = new AbortController();
  filterRequest = controller;
  evidenceList.setAttribute('aria-busy', 'true');
  return controller;
}

function finishEvidenceRead(controller) {
  if (filterRequest !== controller) return;
  filterRequest = undefined;
  evidenceList.removeAttribute('aria-busy');
  requestAnimationFrame(fillEvidenceViewport);
}

function reportEvidence(error, retry) {
  evidenceFilterStatus.textContent = error.status === 400 || error.status === 409
    ? error.message : 'Could not load source evidence.';
  if (error.status === 400) evidenceFilter.setAttribute('aria-invalid', 'true');
  else if (error.status !== 409) {
    retryEvidenceRead = retry;
    retryEvidence.hidden = false;
  }
}

async function appendEvidencePage() {
  const result = evidenceResult;
  const controller = evidenceRead();
  try {
    const page = await evidencePage(result, result.items.length, controller.signal);
    if (filterRequest !== controller) return;
    const items = page.items.map(retainEvidence);
    result.items.push(...items);
    evidenceList.append(...items.map(evidenceEntry));
    updateEvidenceStatus(result.items.length);
    evidenceFilterStatus.textContent = result.filter ? quantity(result.total, 'matching result') : '';
  } catch (error) {
    if (filterRequest === controller) {
      if (error.status === 409) evidenceResult = undefined;
      reportEvidence(error, appendEvidencePage);
    }
  } finally {
    finishEvidenceRead(controller);
  }
}

async function filterEvidence(reading) {
  filterTimer = undefined;
  const regex = evidenceRegex.checked;
  const filter = regex ? evidenceFilter.value : evidenceFilter.value.trim();
  const { snapshot, evidence_key: key, cells } = shown.data;
  const result = { snapshot, key, cell: cells.indexOf(selection), filter, regex,
    items: filter ? [] : selection.evidence.slice(0, evidencePageSize).map((item, index) => retainEvidence({ ...item, index })),
    total: selection.count };
  const extent = Math.max(evidencePageSize, reading?.extent ?? 0);
  const preview = reading ? (reading.preview >= 0 ? reading.preview : undefined) : expandedEvidence?.index;
  evidenceFilter.removeAttribute('aria-invalid');
  evidenceFilterStatus.textContent = '';
  if (!filter && result.items.length >= Math.min(extent, result.total) &&
      (preview === undefined || preview < result.items.length)) {
    evidenceResult = result;
    showEvidenceRows(result.items, reading);
    updateEvidenceStatus(result.items.length);
    requestAnimationFrame(fillEvidenceViewport);
    return;
  }

  const controller = evidenceRead();
  try {
    const first = await evidencePage(result, result.items.length, controller.signal, preview);
    if (filterRequest !== controller) return;
    result.items.push(...first.items.map(retainEvidence));
    result.total = first.total;
    const active = document.activeElement;
    const focus = [...evidenceEntries].find(([, row]) => row.contains(active))?.[0];
    let until = Math.max(extent, (first.anchor ?? -1) + 1);
    if (focus && !result.items.includes(focus)) {
      const anchored = await evidencePage(result, 0, controller.signal, focus.index);
      if (filterRequest !== controller) return;
      until = Math.max(until, (anchored.anchor ?? -1) + 1);
    }
    while (result.items.length < Math.min(result.total, until)) {
      const page = await evidencePage(result, result.items.length, controller.signal);
      if (filterRequest !== controller) return;
      result.items.push(...page.items.map(retainEvidence));
    }
    evidenceResult = result;
    showEvidenceRows(result.items, reading);
    updateEvidenceStatus(result.items.length);
    if (filter) evidenceFilterStatus.textContent = result.total ? quantity(result.total, 'matching result') : 'No matching results';
  } catch (error) {
    if (filterRequest !== controller) return;
    evidenceResult = undefined;
    if (error.status === 400) showEvidenceRows([]);
    reportEvidence(error, () => filterEvidence(reading));
  } finally {
    finishEvidenceRead(controller);
  }
}

evidenceList.addEventListener('scroll', fillEvidenceViewport, { passive: true });
new ResizeObserver(fillEvidenceViewport).observe(evidenceList);
retryEvidence.addEventListener('click', () => {
  const read = retryEvidenceRead;
  retryEvidenceRead = undefined;
  retryEvidence.hidden = true;
  void read?.();
});
evidenceFilter.addEventListener('input', () => {
  cancelEvidenceFilter();
  filterTimer = setTimeout(() => void filterEvidence(), 160);
});
evidenceRegex.addEventListener('change', () => {
  cancelEvidenceFilter();
  void filterEvidence();
});

function clearPreview() {
  previewRequest?.abort();
  previewRequest = undefined;
  evidenceList.querySelector('.evidence-preview')?.remove();
  evidenceList.querySelector('[aria-expanded="true"]')?.setAttribute('aria-expanded', 'false');
  expandedEvidence = undefined;
}

async function showPreview(entry, button, item, savedScroll) {
  const same = button.getAttribute('aria-expanded') === 'true';
  clearPreview();
  if (same) return;

  expandedEvidence = item;
  const controller = new AbortController();
  previewRequest = controller;
  const { snapshot } = shown.data;
  const preview = node('div');
  preview.className = 'evidence-preview';
  const message = node('p', 'Loading captured source…');
  message.setAttribute('role', 'status');
  preview.append(message);
  entry.append(preview);
  button.setAttribute('aria-expanded', 'true');
  const waitingScroll = evidenceList.scrollTop;
  const waitingResult = evidenceResult;
  try {
    const source = await readSourcePreview(item, snapshot, controller.signal);
    if (controller.signal.aborted) return;
    const restoreScroll = savedScroll !== undefined && waitingResult === evidenceResult &&
      waitingScroll === evidenceList.scrollTop;
    evidenceExcerpt.show(preview, source, snapshot, item);
    if (restoreScroll) evidenceList.scrollTop = savedScroll;
  } catch (error) {
    if (!controller.signal.aborted) {
      message.textContent = error.status === 409
        ? 'This capture expired. Refresh the matrix for current source.'
        : error.message;
      button.setAttribute('aria-expanded', 'false');
      expandedEvidence = undefined;
    }
  }
}

async function readSourcePreview(item, snapshot, signal) {
  const params = new URLSearchParams({
    snapshot, file: item.file, version: item.version,
    line_start: Math.max(1, (item.line ?? 1) - 2), line_count: 5, outline_count: 1, reflow: true,
  });
  const source = await transport('/api/window?' + params, { signal });
  if (source.snapshot !== snapshot || source.file !== item.file || source.version !== item.version) {
    throw new Error('The source window differs from this capture.');
  }
  return source;
}

function sourceExcerpt() {
  const code = node('pre');
  code.setAttribute('aria-label', 'Captured source excerpt');
  code.tabIndex = 0;
  const layout = new SourceLayout(code, reflow);
  let rows = [];
  new ResizeObserver(reflow).observe(code);
  code.addEventListener('copy', event => copySourceSelection(code, rows, event));

  function reflow() {
    if (!rows.length || !code.clientWidth || layout.defer()) return;
    const style = getComputedStyle(rows[0].row);
    const width = code.clientWidth - parseFloat(style.paddingLeft) - parseFloat(style.paddingRight);
    const planFor = layout.planRows(width, smartReflow, { style, endInsetFor: () => 0 });
    for (const row of rows) {
      const plan = planFor(row, row.line);
      if (plan === row.plan) continue;
      renderReflowText(row.text, row.line, plan, { collapseWrapSpace: true });
      row.plan = plan;
    }
  }

  return {
    reflow,
    show(preview, source, snapshot, item) {
      code.style.setProperty('--evidence-line-digits', String(source.lines.at(-1)?.number ?? 1).length);
      rows = source.lines.map(line => {
        const row = node('span');
        row.className = 'evidence-line';
        row.classList.toggle('reference-line', line.number === item.line);
        const number = node('span', line.number);
        number.className = 'evidence-line-number';
        const text = node('span');
        row.append(number, text);
        return { row, text, line };
      });
      code.replaceChildren(...rows.map(({ row }) => row));
      preview.replaceChildren(code, sourceLink('Open in Source browser', snapshot, item));
      reflow();
    },
  };
}

function updateSourceLinks() {
  for (const link of document.querySelectorAll('[data-current-source]')) {
    link.hidden = link.dataset.currentSource !== latest?.snapshot;
  }
}

function quantity(count, singular) {
  return `${count} ${singular}${count === 1 ? '' : 's'}`;
}

function coverageReading() {
  if (!coveragePanel.hidden) return { reason: coverageReason.value, offset: coverageOffset };
}

function openCoverage(reading, focus = true, evidenceScroll = evidenceList.scrollTop) {
  coveredEvidenceScroll = evidenceScroll;
  evidencePanel.hidden = true;
  coveragePanel.hidden = false;
  coverageAction.setAttribute('aria-expanded', 'true');
  const groups = shown.data.coverage_groups ?? [];
  coverageReason.replaceChildren(...groups.map(({ label, count, reason }) => {
    const option = node('option', `${label} (${lookupNumber.format(count)})`);
    option.value = reason;
    return option;
  }));
  element('coverage-reason-label').hidden = !groups.length;
  const restored = groups.find(group => group.reason === reading?.reason);
  if (restored) coverageReason.value = restored.reason;
  void loadCoverage(restored && reading.offset < restored.count ? reading.offset : 0);
  if (focus) element('coverage-heading').focus();
}

function cancelCoverageRead() {
  coverageRead?.abort();
  coverageRead = undefined;
  clearCoveragePreview();
}

function dismissCoverage() {
  if (coveragePanel.hidden) return;
  cancelCoverageRead();
  coveragePanel.hidden = true;
  coverageAction.setAttribute('aria-expanded', 'false');
  coverageList.replaceChildren();
  evidencePanel.hidden = !selection;
  if (selection) evidenceList.scrollTop = coveredEvidenceScroll;
  coveredEvidenceScroll = undefined;
}

async function loadCoverage(offset, paging = false) {
  cancelCoverageRead();
  coverageOffset = offset;
  coverageList.replaceChildren();
  coverageList.removeAttribute('aria-busy');
  coveragePage = undefined;
  coveragePages.hidden = true;
  retryCoverage.hidden = true;
  const reason = coverageReason.value;
  if (!reason) {
    coverageStatus.textContent = 'No coverage gaps reported for this page.';
    return;
  }
  const { snapshot, coverage_key: key } = shown.data;
  const controller = new AbortController();
  coverageRead = controller;
  coverageStatus.textContent = 'Loading affected locations…';
  coverageList.setAttribute('aria-busy', 'true');
  try {
    const params = new URLSearchParams({ snapshot, key, reason, offset });
    const page = await transport('/api/dependency-matrix/coverage?' + params, { signal: controller.signal });
    if (controller.signal.aborted) return;
    coveragePage = page;
    coverageOffset = page.offset;
    coverageList.replaceChildren(...page.items.map(coverageEntry));
    coverageList.scrollTop = 0;
    const end = page.offset + page.items.length;
    if (!page.items.length) {
      coverageStatus.textContent = 'No affected locations for this reason.';
    } else if (page.items.length === page.total) {
      coverageStatus.textContent = quantity(page.total, 'location');
    } else {
      coverageStatus.textContent = `${lookupNumber.format(page.offset + 1)}–${lookupNumber.format(end)} of ${lookupNumber.format(page.total)} locations`;
    }
    coveragePrevious.disabled = page.previous === null;
    coverageNext.disabled = page.next === null;
    coveragePages.hidden = coveragePrevious.disabled && coverageNext.disabled;
    if (paging && document.activeElement === document.body) coverageList.focus();
  } catch (error) {
    if (controller.signal.aborted) return;
    coverageStatus.textContent = error.status === 409 ? error.message : 'Could not load coverage details.';
    retryCoverage.hidden = error.status === 409;
  } finally {
    if (coverageRead === controller) {
      coverageRead = undefined;
      coverageList.removeAttribute('aria-busy');
    }
  }
}

function coverageEntry(item) {
  const entry = node('li');
  const path = item.line ? `${item.source}:${item.line}` : item.source;
  const open = node('button', path);
  open.type = 'button';
  open.className = 'evidence-location';
  open.setAttribute('aria-expanded', 'false');
  open.addEventListener('click', () => void showCoveragePreview(entry, open, item));
  entry.append(open);
  if (item.written) entry.append(node('code', item.written));
  if (item.target) entry.append(node('span', `Destination ${item.target}`));
  if (item.syntax_counted) entry.append(node('span', 'Syntax match counted in the grid.'));
  return entry;
}

function clearCoveragePreview() {
  if (!coveragePreview) return;
  const { controller, preview, button } = coveragePreview;
  controller.abort();
  preview.remove();
  button.setAttribute('aria-expanded', 'false');
  coveragePreview = undefined;
}

async function showCoveragePreview(entry, button, item) {
  const same = coveragePreview?.button === button;
  clearCoveragePreview();
  if (same) return;
  const controller = new AbortController();
  const preview = node('div');
  preview.className = 'evidence-preview';
  const message = node('p', 'Loading captured source…');
  message.setAttribute('role', 'status');
  preview.append(message);
  entry.append(preview);
  button.setAttribute('aria-expanded', 'true');
  coveragePreview = { controller, preview, button };
  const { snapshot } = shown.data;
  try {
    const source = await readSourcePreview(item, snapshot, controller.signal);
    if (!controller.signal.aborted) coverageExcerpt.show(preview, source, snapshot, item);
  } catch (error) {
    if (!controller.signal.aborted) message.textContent = error.status === 409
      ? 'This capture expired. Refresh the matrix for current source.' : error.message;
  }
}

function closeCoverage() {
  dismissCoverage();
  coverageAction.focus();
  rememberDismissalDuringLoad();
}

coverageAction.addEventListener('click', () => {
  if (coveragePanel.hidden) openCoverage();
  else closeCoverage();
});
element('close-coverage').addEventListener('click', closeCoverage);
coverageReason.addEventListener('change', () => void loadCoverage(0));
coveragePrevious.addEventListener('click', () => void loadCoverage(coveragePage.previous, true));
coverageNext.addEventListener('click', () => void loadCoverage(coveragePage.next, true));
retryCoverage.addEventListener('click', () => void loadCoverage(coverageOffset));

function renderCoverage(coverage, errors = {}) {
  const table = node('table');
  table.setAttribute('aria-label', 'Evidence coverage by language');
  const headings = table.createTHead().insertRow();
  for (const label of ['Language', ...Object.values(coverageLabels)]) {
    const th = node('th', label);
    th.scope = 'col';
    headings.append(th);
  }
  const body = table.createTBody();
  const totals = {};
  for (const [language, counts] of Object.entries(coverage)) {
    const row = body.insertRow();
    const label = node('th', mapFileTypes[language] ?? language);
    label.scope = 'row';
    row.append(label);
    for (const key of Object.keys(coverageLabels)) row.insertCell().textContent = counts[key] ?? 0;
    for (const [key, count] of Object.entries(counts)) totals[key] = (totals[key] ?? 0) + count;
  }
  const omissions = coverageOmissions.filter(([key]) => totals[key])
    .map(([key, label]) => quantity(totals[key], label));
  const limits = coverageLimits.filter(([key]) => totals[key])
    .map(([key, label, unit = 'file']) => `${label} (${quantity(totals[key], unit)})`);
  element('coverage-omissions').textContent = omissions.length ? omissions.join(', ') + '.' : '';
  const limitNote = element('coverage-limits');
  limitNote.textContent = limits.length ? `Limits hit on this page include the ${limits.join(', ')}.` : '';
  limitNote.hidden = limits.length === 0;
  element('coverage-warning').hidden = omissions.length === 0 && limits.length === 0;
  const outside = element('coverage-outside');
  outside.textContent = totals.outside ? `${quantity(totals.outside, 'match')} outside this view` : '';
  outside.hidden = !totals.outside;
  const details = Object.entries(errors).map(([language, error]) => node('p',
    (mapFileTypes[language] ?? language) + ': ' + error));
  element('coverage-table').replaceChildren(table, ...details);
}

element('matrix-scope').addEventListener('submit', event => {
  event.preventDefault();
  browse(directory.value);
});
up.addEventListener('click', () => browse(shown.scope.split('/').slice(0, -1).join('/') || '.'));
previous.addEventListener('click', () => browse(shown.scope, shown.data.offset - shown.data.page_size));
next.addEventListener('click', () => browse(shown.scope, shown.data.offset + shown.data.page_size));
function rememberDismissalDuringLoad() {
  if (request && !enriching) {
    const { data, scope, stream } = shown;
    if (pages.has(pageKey(data.snapshot, scope, data.offset, stream))) rememberShown();
  }
}

element('close-evidence').addEventListener('click', () => {
  const button = region.querySelector('td button[aria-pressed="true"]');
  selection = undefined;
  button?.setAttribute('aria-pressed', 'false');
  renderEvidence();
  (button ?? region).focus();
  rememberDismissalDuringLoad();
});
order.addEventListener('change', () => {
  if (shown) renderMatrix();
});
resolve.addEventListener('click', () => {
  if (enriching) {
    shown.blocked = true;
    rememberShown();
    request.abort();
  } else if (shown) {
    shown.blocked = false;
    void load(shown.data.snapshot, shown.scope, shown.data.offset, { enrich: true });
  }
});
refresh.addEventListener('click', () => {
  if (!latest?.snapshot) {
    failure.hidden = true;
    void startup.activate();
    return;
  }
  const scope = retry?.error === 400 ? shown?.scope === retry.scope ? '.' : shown?.scope ?? '.' :
    retry?.scope ?? shown?.scope ?? '.';
  void load(latest.snapshot, scope, scope === shown?.scope ? shown.data.offset : retry?.offset ?? 0, { refresh: true });
});
