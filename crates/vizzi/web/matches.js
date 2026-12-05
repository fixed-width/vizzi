const DEFAULT_ROW = 40, PADDING = 3, OVERSCAN = 4, SCROLL_MARGIN = 96, MAX_PAGES = 6;

export function nearScrollEnd(list) {
  return list.scrollHeight - list.scrollTop - list.clientHeight <= SCROLL_MARGIN;
}

function rankAt(scrollTop, height = DEFAULT_ROW) {
  return Math.max(0, Math.floor((scrollTop - PADDING) / height));
}

function rowTop(rank, height = DEFAULT_ROW) {
  return PADDING + rank * height;
}

function savedAnchor(saved, total) {
  if (saved?.total !== total) return;
  const anchor = saved.anchor;
  if (Number.isSafeInteger(anchor?.rank) && anchor.rank >= 0 && anchor.rank < total &&
      Number.isFinite(anchor.inset)) return anchor;
  if (Number.isFinite(saved.scrollTop) && saved.scrollTop >= 0) {
    const local = rankAt(saved.scrollTop);
    const rank = local + (Number.isSafeInteger(saved.start) && saved.start >= 0 ? saved.start : 0);
    if (rank < total) return {rank, inset:saved.scrollTop - rowTop(local)};
  }
}

function matchButton(document, result) {
  const button = document.createElement("button");
  const kind = document.createElement("span");
  const name = document.createElement("code");
  const path = document.createElement("small");
  button.type = "button";
  button.className = "match-row";
  kind.className = "kind-badge";
  if (["function", "module", "type", "constant"].includes(result.kind)) kind.classList.add(`kind-${result.kind}`);
  kind.textContent = result.kind;
  name.textContent = result.name;
  path.textContent = result.entity ? `${result.path}:${result.line}` : result.path;
  button.title = `${result.name}\n${path.textContent}`;
  button.append(kind, name, path);
  return button;
}

export function createMatches({list, panel, count, retry, focusSearch, isCurrent, readPage, open}) {
  const document = list.ownerDocument;
  let rowHeight = DEFAULT_ROW, measure = true;
  list.style.setProperty("--match-row-height", `${rowHeight}px`);
  list.style.setProperty("--match-padding", `${PADDING}px`);
  const spacer = document.createElement("li");
  spacer.className = "match-spacer";
  spacer.setAttribute("aria-hidden", "true");
  const sample = matchButton(document, {kind:"function", name:"Ag", path:"Ag"});
  sample.classList.add("match-measure");
  sample.tabIndex = -1;
  spacer.append(sample);
  const rows = new Map();
  let state, scheduled;

  function item(rank) {
    return state.pages.get(pageOffset(rank))?.[rank % state.size];
  }

  function pageOffset(rank) {
    return Math.floor(rank / state.size) * state.size;
  }

  function focusedRank() {
    const row = document.activeElement?.closest(".match-slot");
    return row?.parentElement === list ? Number(row.dataset.rank) : undefined;
  }

  function select(row, result) {
    const selected = result && result.file === state.selection.file && result.entity === state.selection.entity;
    row.firstElementChild.setAttribute("aria-current", selected ? "location" : "false");
  }

  function createRow(rank, result) {
    const row = document.createElement("li");
    const button = matchButton(document, result);
    row.className = "match-slot";
    row.dataset.rank = rank;
    row.style.top = `${rowTop(rank, rowHeight)}px`;
    row.setAttribute("aria-posinset", rank + 1);
    row.setAttribute("aria-setsize", state.total);
    row.append(button);
    select(row, result);
    const snapshot = state.snapshot;
    button.onclick = () => { if (isCurrent()) open(result, snapshot); };
    return row;
  }

  function render(first, last) {
    const keep = new Set();
    for (let rank = Math.max(0, first - OVERSCAN); rank < Math.min(state.extent, last + OVERSCAN); rank++) {
      if (item(rank)) keep.add(rank);
    }
    const focus = focusedRank();
    if (focus !== undefined) keep.add(focus);
    const target = state.focus;
    if (target && item(target.rank)) keep.add(target.rank);

    for (const [rank, row] of rows) {
      if (!keep.has(rank)) {
        row.remove();
        rows.delete(rank);
      }
    }
    let next = null;
    for (const rank of [...keep].sort((a, b) => b - a)) {
      let row = rows.get(rank);
      if (!row) {
        row = createRow(rank, item(rank));
        rows.set(rank, row);
        list.insertBefore(row, next);
      }
      next = row;
    }
    if (target && rows.has(target.rank)) {
      state.focus = undefined;
      if (target.from === document.activeElement) rows.get(target.rank).firstElementChild.focus({preventScroll:true});
    }
  }

  function progress() {
    const busy = Boolean(state?.request);
    const failed = Boolean(state?.failed.size);
    list.setAttribute("aria-busy", String(busy));
    retry.setAttribute("aria-disabled", String(busy));
    if (!failed && document.activeElement === retry) {
      (state?.extent ? list : focusSearch).focus({preventScroll:true});
    }
    retry.hidden = !failed;
    const total = state?.total;
    const status = busy ? " · Loading more…" : failed ? " · Could not load more matches." : "";
    const text = total === undefined ? "" : (total === 0 ? "No matches" :
      state.extent < total ? `${state.extent.toLocaleString()} of ${total.toLocaleString()}` :
      total.toLocaleString()) + status;
    if (count.textContent !== text) count.textContent = text;
  }

  function retain(offset, items) {
    state.pages.set(offset, items);
    if (state.pages.size <= MAX_PAGES) return;
    const focus = focusedRank();
    const position = rankAt(list.scrollTop, rowHeight);
    let distance = -1, evicted;
    for (const page of state.pages.keys()) {
      if (page === offset || (focus !== undefined && page === pageOffset(focus))) continue;
      const next = Math.abs(page - position);
      if (next > distance) {
        distance = next;
        evicted = page;
      }
    }
    state.pages.delete(evicted);
  }

  function grow(extent) {
    state.extent = extent;
    spacer.style.height = `${extent * rowHeight}px`;
  }

  function readingAnchor() {
    const rank = Math.min(state.extent - 1, rankAt(list.scrollTop, rowHeight));
    return {rank, inset:list.scrollTop - rowTop(rank, rowHeight)};
  }

  function updateRowHeight() {
    measure = false;
    const height = Math.ceil(sample.getBoundingClientRect().height);
    if (!height || height === rowHeight) return;
    state.anchor ??= readingAnchor();
    rowHeight = height;
    list.style.setProperty("--match-row-height", `${height}px`);
    grow(state.extent);
    for (const [rank, row] of rows) row.style.top = `${rowTop(rank, height)}px`;
  }

  async function load(offset) {
    const requesting = state;
    const request = requesting.request = new AbortController();
    progress();
    try {
      const items = await readPage(requesting, offset, request.signal);
      if (state !== requesting || !isCurrent()) return;
      retain(offset, items);
      if (offset === state.extent) grow(offset + items.length);
      state.failed.delete(offset);
    } catch {
      if (state === requesting && isCurrent()) {
        state.failed.add(offset);
        if (state.failed.size > MAX_PAGES) state.failed.delete(state.failed.values().next().value);
        if (state.focus && pageOffset(state.focus.rank) === offset) state.focus = undefined;
      }
    } finally {
      if (state === requesting) {
        state.request = undefined;
        progress();
        schedule();
      }
    }
  }

  function frame() {
    scheduled = undefined;
    if (!state?.extent || !panel.open || !list.clientHeight) return;
    if (measure) updateRowHeight();
    if (state.anchor) {
      const {rank, inset} = state.anchor;
      const top = rowTop(rank, rowHeight) + Math.min(inset, rowHeight - 1);
      list.scrollTop = top;
      if (state.extent === state.total || top <= list.scrollHeight - list.clientHeight + 1) state.anchor = undefined;
    }
    state.lastReading = readingAnchor();
    const first = rankAt(list.scrollTop, rowHeight);
    const last = Math.min(state.extent, Math.ceil((list.scrollTop + list.clientHeight - PADDING) / rowHeight));
    render(first, last);
    if (state.request || !isCurrent()) return;
    if (state.focus && !item(state.focus.rank)) {
      void load(pageOffset(state.focus.rank));
      return;
    }
    for (let offset = pageOffset(first); offset < last; offset += state.size) {
      if (!state.pages.has(offset) && !state.failed.has(offset)) {
        void load(offset);
        return;
      }
    }
    if (state.extent < state.total && !state.failed.has(state.extent) && nearScrollEnd(list)) {
      void load(state.extent);
    }
  }

  function schedule() {
    if (scheduled === undefined) scheduled = requestAnimationFrame(frame);
  }

  list.addEventListener("scroll", schedule, {passive:true});
  list.addEventListener("focusout", schedule);
  panel.addEventListener("toggle", () => {
    if (!panel.open && state?.lastReading) state.anchor ??= state.lastReading;
    schedule();
  });
  const resize = new ResizeObserver(() => {
    measure = true;
    schedule();
  });
  resize.observe(list);
  resize.observe(sample);
  retry.addEventListener("click", () => {
    if (!state?.failed.size || state.request || !isCurrent()) return;
    const rank = rankAt(list.scrollTop, rowHeight);
    const offset = [...state.failed].reduce((a, b) => Math.abs(a - rank) <= Math.abs(b - rank) ? a : b);
    void load(offset);
  });
  list.addEventListener("keydown", event => {
    const focus = focusedRank();
    if (event.key !== "Tab" || !state || focus === undefined || state.focus || !isCurrent()) return;
    const rank = focus + (event.shiftKey ? -1 : 1);
    if (rank < 0 || rank >= state.extent || rows.has(rank) ||
        (!item(rank) && state.failed.has(pageOffset(rank)))) return;
    event.preventDefault();
    state.focus = {rank, from:document.activeElement};
    const top = rowTop(rank, rowHeight);
    list.scrollTop = Math.max(top + rowHeight - list.clientHeight, Math.min(top, list.scrollTop));
    schedule();
  });

  return {
    update(next, saved) {
      if (state?.key !== next?.key) {
        state?.request?.abort();
        rows.clear();
        list.replaceChildren();
        state = undefined;
        if (next) {
          const {key, snapshot, page, selection} = next;
          const {total, size, items} = page;
          const anchor = savedAnchor(saved, total);
          state = {key, snapshot, total, size, selection, pages:new Map([[0, items]]), failed:new Set(), anchor};
          let extent = items.length;
          if (anchor) {
            const end = saved.extent;
            const visited = Number.isSafeInteger(end) && end <= total && end > anchor.rank &&
              (end === total || end % size === 0) ? end : 0;
            extent = Math.max(extent, visited || Math.min(total, pageOffset(anchor.rank) + 2 * size));
          }
          if (extent) list.append(spacer);
          grow(extent);
          list.scrollTop = 0;
          measure = true;
        }
        progress();
      } else if (next) {
        state.selection = next.selection;
        for (const [rank, row] of rows) select(row, item(rank));
      }
      if (scheduled !== undefined) cancelAnimationFrame(scheduled);
      frame();
    },
    resume: schedule,
    reading() {
      if (!state?.extent) return;
      return {total:state.total, extent:state.extent,
        anchor:state.anchor ?? (list.clientHeight ? readingAnchor() : state.lastReading)};
    },
  };
}
