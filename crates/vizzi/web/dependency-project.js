const fields = { scanned: 'scanned', partial: 'partial', skipped: 'skipped',
    unsupported: 'unsupported', browse_only: 'browse only' };

// The same counters feed the visible page and the disjoint root pages.
export function pageCoverage(data) {
  const totals = { checked: data.lookup_counts?.checked ?? 0, unplaced: 0 };
  let largest = 0, capped = false;
  for (const coverage of Object.values(data.coverage)) {
    for (const key of Object.keys(fields)) totals[key] = (totals[key] ?? 0) + (coverage[key] ?? 0);
    totals.unplaced += coverage.external_column_limited ?? 0;
    largest = Math.max(largest, coverage.largest_skipped_code_kib ?? 0);
    capped ||= coverage.semantic_position_limited > 0;
  }
  return { totals, largest, capped };
}

// Each root page covers a disjoint set of documents, even when the reader
// opens Dependencies inside a directory. Keep only totals for offscreen pages.
export function projectScan(panel, transport, onSummary) {
  const action = panel.querySelector('button');
  const status = panel.querySelector('[role=status]');
  const advice = panel.querySelector('#scan-advice');
  let limits;
  const format = new Intl.NumberFormat().format;
  const completed = new Map();
  let capture, count, size, current, pause, failed = false;

  function interrupt(reset = false) {
    current?.abort();
    current = undefined;
    panel.hidden = true;
    if (reset) {
      completed.clear();
      count = size = capture = undefined;
      failed = false;
    }
  }

  function record(data) {
    size = data.page_size;
    count = Math.ceil(data.total / size);
    completed.set(data.offset, pageCoverage(data));
  }

  function render() {
    const done = count !== undefined && completed.size === count;
    panel.hidden = count === 0;
    action.hidden = done;
    action.textContent = failed ? 'Retry project scan' : pause ? 'Resume project scan' : 'Pause project scan';
    const parts = [done ? 'Project scan' : failed ? 'Project scan interrupted'
      : pause ? 'Project scan paused' : 'Scanning project'];
    if (count) {
      parts.push(count === 1 ? '1 root page processed'
        : format(completed.size) + ' of ' + format(count) + ' root pages processed');
    }
    const totals = {};
    let largest = 0, capped = false;
    for (const page of completed.values()) {
      for (const [key, value] of Object.entries(page.totals)) totals[key] = (totals[key] ?? 0) + value;
      largest = Math.max(largest, page.largest);
      capped ||= page.capped;
    }
    for (const [key, label] of Object.entries(fields)) {
      if (totals[key] || (completed.size && key === 'scanned')) parts.push(format(totals[key]) + ' ' + label);
    }
    status.textContent = parts.join(' · ');
    advice.hidden = !done || (!largest && !capped);
    if (done) onSummary({ largest, capped, totals });
  }

  async function run() {
    render();
    if (pause || failed || completed.size === count) return;
    const controller = new AbortController();
    current = controller;
    try {
      for (let page = 0; count === undefined || page < count; page++) {
        const offset = page * (size ?? 0);
        if (completed.has(offset)) continue;
        const params = new URLSearchParams({ snapshot: capture, offset });
        if (limits) params.set('limits', limits);
        const data = await transport('/api/dependency-matrix/project?' + params, { signal: controller.signal });
        if (current !== controller) return;
        if (data.snapshot !== capture || data.offset !== offset || !(data.page_size > 0)) {
          throw new Error('Unexpected project page');
        }
        record(data);
        render();
      }
    } catch {
      if (current !== controller) return;
      failed = true;
      render();
    } finally {
      if (current === controller) current = undefined;
    }
  }

  action.addEventListener('click', () => {
    interrupt();
    pause = failed || pause ? undefined : 'project';
    failed = false;
    void run();
  });

  return {
    interrupt,
    get pauseReason() { return pause; },
    restorePause(reason) {
      if (reason === 'project' || reason === 'page') pause = reason;
    },
    foregroundStopped(stopped) {
      if (pause !== 'project') pause = stopped ? 'page' : undefined;
    },
    ready({ scope, data }, settings) {
      limits = settings;
      interrupt(capture !== data.snapshot);
      capture = data.snapshot;
      if (scope === '.' && data.total) record(data);
      if (scope !== '.' || data.total) void run();
    },
  };
}
