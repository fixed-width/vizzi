import { pageCoverage } from '/dependency-project.js';

// The host owns the launch file. This tab owns the applied and previous limits.
export function scanSettings(launch, transport, rescan) {
  const get = id => document.getElementById(id);
  const toggle = get('show-scan-settings');
  const panel = get('scan-settings');
  const form = get('scan-form');
  const fields = form.elements;
  const size = fields['max-file-kib'];
  const positions = fields['semantic-positions-per-file'];
  const columns = fields['external-columns'];
  const apply = get('scan-apply');
  const revert = get('scan-revert');
  const save = get('scan-save');
  const message = get('scan-message');
  const problem = get('scan-problem');
  const target = get('scan-target');
  const change = get('scan-change');
  const preview = panel.querySelector('.scan-preview');
  const paging = panel.querySelector('.scan-paging');
  const retry = get('scan-retry');
  const previewStatus = get('scan-preview-status');
  const list = get('scan-files');
  const suggestion = panel.querySelector('.scan-suggestion');
  const useSize = get('suggest-size');
  const usePositions = get('suggest-positions');
  const path = '/api/dependency-matrix/config';
  const format = new Intl.NumberFormat().format;
  let current = launch, previous, snapshot, file, saving = false;
  let project, page, comparison, request, offset = 0;

  function fill(limits) {
    for (const key of Object.keys(launch)) fields[key].value = limits[key] ?? '';
  }

  function draft() {
    return {
      scan: fields.scan.value,
      'max-file-kib': size.valueAsNumber,
      'semantic-positions-per-file': positions.value === '' ? null : positions.valueAsNumber,
      'external-columns': columns.valueAsNumber,
    };
  }

  function same(a, b) {
    return Object.keys(launch).every(key => a[key] === b[key]);
  }

  function actions() {
    const unavailable = saving || !snapshot;
    const invalid = unavailable || !form.checkValidity() || Boolean(request) || !retry.hidden;
    apply.disabled = invalid || same(current, draft());
    revert.disabled = unavailable || !previous;
    save.disabled = invalid || !file;
    toggle.disabled = !snapshot && panel.hidden;
    for (const field of [fields.scan, size, positions, columns, useSize, usePositions]) field.disabled = saving;
    positions.placeholder = fields.scan.value === 'project' ? 'All available' : '256';
  }

  function recommendations() {
    const result = project ?? page;
    const largest = result?.largest ?? 0;
    const proposed = Math.min(largest, 32768);
    useSize.hidden = proposed <= current['max-file-kib'];
    useSize.textContent = 'Use ' + format(proposed) + ' KiB';
    usePositions.hidden = !result?.capped || current['semantic-positions-per-file'] === null;
    suggestion.hidden = !largest && usePositions.hidden;
    suggestion.querySelector('span').textContent = largest > 32768
      ? 'Some files exceed the 32 MiB safety limit.'
      : largest ? 'Include larger code files. Parsing them can use more memory.'
      : 'The per-file limit left some positions unchecked.';
  }

  async function review(start = 0) {
    request?.abort();
    request = undefined;
    retry.hidden = true;
    list.replaceChildren();
    paging.hidden = true;
    preview.hidden = true;
    offset = start;
    const from = current['max-file-kib'], to = size.valueAsNumber;
    if (panel.hidden || !snapshot || !size.validity.valid || from === to) {
      actions();
      return;
    }
    const controller = new AbortController();
    request = controller;
    actions();
    preview.hidden = false;
    previewStatus.textContent = 'Checking file sizes…';
    try {
      const params = new URLSearchParams({ snapshot, from, to, offset });
      const data = await transport('/api/dependency-matrix/preview?' + params, { signal: controller.signal });
      if (controller !== request || data.snapshot !== snapshot) return;
      const count = format(data.count);
      previewStatus.textContent = count + (data.count === 1 ? ' file' : ' files') +
        ' would become ' + (to > from ? 'eligible' : 'ineligible') + ' by size in this capture.';
      for (const file of data.files) {
        const row = document.createElement('li');
        const name = document.createElement('code');
        name.textContent = file.path;
        const amount = document.createElement('span');
        amount.textContent = format(file.kib) + ' KiB';
        row.append(name, amount);
        list.append(row);
      }
      paging.hidden = data.count <= data.files.length;
      get('scan-back').disabled = offset === 0;
      get('scan-next').disabled = offset + data.files.length >= data.count;
    } catch (error) {
      if (request === controller) {
        retry.hidden = false;
        previewStatus.textContent = 'Preview unavailable. ' + error.message;
      }
    } finally {
      if (request === controller) {
        request = undefined;
        actions();
      }
    }
  }

  function setLimits(next) {
    if (same(next, current)) return;
    comparison = { page, project };
    page = project = undefined;
    previous = current;
    current = next;
    fill(current);
    recommendations();
    change.textContent = 'Rescanning this page with the new settings…';
    change.hidden = !snapshot;
    void review();
    rescan();
  }

  function compare(label, before, after) {
    if (!before || before.key !== after.key) {
      change.hidden = true;
      return;
    }
    const labels = { scanned: 'scanned', partial: 'partial', skipped: 'skipped',
      checked: 'positions checked', unplaced: 'references beyond the column limit' };
    const deltas = Object.keys(labels).filter(key => before.totals[key] !== after.totals[key])
      .map(key => labels[key] + ' ' +
        format(before.totals[key] ?? 0) + ' → ' + format(after.totals[key] ?? 0));
    change.textContent = label + ' · ' + (deltas.join(' · ') || 'Coverage counts unchanged');
    change.hidden = false;
  }

  function showFile(info) {
    file = info;
    target.textContent = (info.create ? 'Create ' : 'Update ') + info.path +
      '. Saving also applies these settings in this tab.';
    save.textContent = 'Save to ' + info.path.split(/[\\/]/).at(-1);
    actions();
  }

  toggle.addEventListener('click', async () => {
    panel.hidden = !panel.hidden;
    toggle.setAttribute('aria-expanded', String(!panel.hidden));
    void review();
    if (panel.hidden) return;
    recommendations();
    size.focus();
    if (!file) {
      try { showFile(await transport(path)); }
      catch (error) { target.textContent = 'Saving unavailable. ' + error.message; }
    }
  });
  panel.addEventListener('keydown', event => {
    if (event.key === 'Escape') {
      toggle.click();
      toggle.focus();
    }
  });
  form.addEventListener('input', event => {
    problem.textContent = message.textContent = '';
    if (event.target === size) void review();
    else actions();
  });
  useSize.addEventListener('click', () => {
    size.value = Math.min((project ?? page).largest, 32768);
    size.dispatchEvent(new Event('input', { bubbles: true }));
  });
  usePositions.addEventListener('click', () => {
    positions.value = '';
    positions.dispatchEvent(new Event('input', { bubbles: true }));
  });
  retry.addEventListener('click', () => void review(offset));
  get('scan-back').addEventListener('click', () => void review(Math.max(0, offset - 32)));
  get('scan-next').addEventListener('click', () => void review(offset + list.childElementCount));
  form.addEventListener('submit', event => {
    event.preventDefault();
    if (!apply.disabled) {
      message.textContent = 'Applied to this tab. The configuration file is unchanged.';
      setLimits(draft());
    }
  });
  revert.addEventListener('click', () => {
    message.textContent = 'Restored the previous session settings. The configuration file is unchanged.';
    setLimits(previous);
  });
  save.addEventListener('click', async () => {
    if (!form.reportValidity() || !file || saving) return;
    const limits = draft();
    saving = true;
    actions();
    problem.textContent = '';
    message.textContent = 'Saving scan settings…';
    try {
      const info = await transport(path, {
        method: 'POST', headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify({ revision: file.revision, limits }),
      });
      showFile(info);
      message.textContent = 'Saved scan settings. Other launches use them when this file is selected.';
      setLimits(limits);
    } catch (error) {
      message.textContent = '';
      problem.textContent = error.message;
    } finally {
      saving = false;
      actions();
    }
  });

  fill(current);
  return {
    get project() { return current.scan === 'project'; },
    get override() { return same(current, launch) ? undefined : JSON.stringify(current); },
    session() { return { current, previous }; },
    restore(session) {
      if (!session?.current) return;
      current = session.current;
      previous = session.previous;
      fill(current);
      actions();
    },
    available(capture) {
      if (capture === snapshot) return;
      snapshot = capture;
      comparison = page = project = undefined;
      change.hidden = true;
      recommendations();
      get('scan-stale').textContent = capture ? '' : 'Refresh to latest to scan the new source with your session settings.';
      void review();
    },
    pageSummary(scope, data) {
      page = { key: JSON.stringify([data.snapshot, scope, data.offset]), ...pageCoverage(data) };
      if (comparison) compare('This page', comparison.page, page);
      recommendations();
    },
    projectSummary(result) {
      project = { ...result, key: snapshot };
      if (comparison?.project) compare('Project', comparison.project, project);
      recommendations();
    },
  };
}
