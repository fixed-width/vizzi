const ROOT = ".", ROW_HEIGHT = 28, OVERSCAN = 4, MAX_MOUNTED = 64;
const parent = path => path.includes("/") ? path.slice(0, path.lastIndexOf("/")) : ROOT;
const name = path => path.slice(path.lastIndexOf("/") + 1);
const directoryOf = key => key.includes("\0") ? key.slice(0, key.indexOf("\0")) : parent(key);

export function createRepositoryTree({
  section, tree, readPage, onOpen, onShowOnMap, canShowOnMap, onMoveOnMap, describeFile,
}) {
  const document = tree.ownerDocument;
  const summary = section.querySelector("summary");
  const space = document.createElement("div");
  space.className = "repository-space";
  space.setAttribute("role", "presentation");
  tree.style.setProperty("--repository-row-height", `${ROW_HEIGHT}px`);
  tree.append(space);

  const expanded = new Set();
  const folders = new Map();
  const mounted = new Map();
  let workspace, snapshot, selected, mapAvailable, mapFiles, capture;
  let active, restoring, pendingReveal, scrollTarget, renderFrame;
  let rows = [], indices = new Map();

  function folder(path) {
    if (!folders.has(path)) folders.set(path, { offset: 0 });
    return folders.get(path);
  }

  function cancelReveal() {
    pendingReveal?.controller.abort();
    pendingReveal = undefined;
  }

  function collectRows() {
    const rows = [];
    const control = (directory, depth, kind, label, offset) => {
      rows.push({key:`${directory}\0${kind}`, depth, kind, label, offset});
    };
    function contents(path, depth) {
      const {page, error} = folder(path);
      if (!page) {
        if (error) control(path, depth, "retry", "Retry loading folder");
        else control(path, depth, "status", "Loading folder…");
        return;
      }
      if (page.previous !== null) control(path, depth, "page-before", "Previous entries", page.previous);
      for (const {path:child} of page.directories) {
        rows.push({key:child, depth, kind:"folder", label:name(child)});
        if (expanded.has(child)) contents(child, depth + 1);
      }
      for (const file of page.files) {
        rows.push({key:file.path, depth, kind:"file", label:name(file.path), file});
      }
      if (page.next !== null) control(path, depth, "page-after", "Next entries", page.next);
      if (error) control(path, depth, "retry", "Retry loading folder");
      if (path === ROOT && !page.directories.length && !page.files.length) {
        control(path, depth, "status", "No captured files");
      }
    }
    if (snapshot) contents(ROOT, 1);
    else control(ROOT, 1, "status", "Waiting for captured files…");
    return rows;
  }

  function createItem(row) {
    const {key, kind, label, depth} = row;
    const item = document.createElement(kind === "status" ? "p" : "div");
    item.style.setProperty("--depth", Math.min(depth - 1, 20));
    if (kind === "status") {
      item.className = "repository-status";
      item.setAttribute("role", "status");
      item.textContent = label;
      return item;
    }

    item.className = "repository-row";
    item.dataset.key = key;
    item.setAttribute("role", "treeitem");
    item.setAttribute("aria-label", label);
    item.setAttribute("aria-level", depth);
    const disclosure = document.createElement("span");
    disclosure.className = "repository-disclosure";
    disclosure.setAttribute("aria-hidden", "true");
    const text = document.createElement("span");
    text.className = "repository-name";
    text.textContent = label;
    item.append(disclosure, text);
    item.onclick = () => {
      focus(key);
      cancelReveal();
      if (kind === "folder") toggle(key);
      else if (kind === "file") onOpen(row.file);
      else if (kind === "retry") retry(directoryOf(key));
      else void load(directoryOf(key), row.offset);
    };
    if (kind === "folder") {
      item.title = key;
      item.setAttribute("aria-expanded", String(expanded.has(key)));
      disclosure.textContent = expanded.has(key) ? "▾" : "▸";
      if (mapAvailable && (canShowOnMap?.(key) ?? true)) {
        const map = document.createElement("button");
        map.type = "button";
        map.className = "repository-map";
        map.tabIndex = -1;
        map.textContent = "↗";
        map.title = "Show on map (Shift+Enter)";
        map.setAttribute("aria-label", `Show ${key} on map`);
        item.setAttribute("aria-keyshortcuts", "Shift+Enter");
        map.onclick = event => {
          event.stopPropagation();
          focus(key);
          onShowOnMap(key);
        };
        item.append(map);
      }
    } else if (kind === "file") {
      item.title = key;
      if (key === selected) item.setAttribute("aria-current", "location");
      const description = describeFile?.(row.file);
      if (description) item.setAttribute("aria-description", description);
    }
    return item;
  }

  function scrollTo(key) {
    const index = indices.get(key);
    if (index === undefined) return;
    const top = index * ROW_HEIGHT;
    if (top < tree.scrollTop) tree.scrollTop = top;
    else if (top + ROW_HEIGHT > tree.scrollTop + tree.clientHeight) {
      tree.scrollTop = top + ROW_HEIGHT - tree.clientHeight;
    }
  }

  function mount(forceFocus = false) {
    if (!section.open) return;
    const focused = tree.contains(document.activeElement);
    const first = Math.max(0, Math.floor(tree.scrollTop / ROW_HEIGHT) - OVERSCAN);
    const end = Math.min(rows.length, first + MAX_MOUNTED - 1,
      Math.ceil((tree.scrollTop + tree.clientHeight) / ROW_HEIGHT) + OVERSCAN);
    const visible = new Map();
    for (let index = first; index < end; index++) visible.set(rows[index].key, index);
    if (indices.has(active)) visible.set(active, indices.get(active));

    for (const [key, entry] of mounted) {
      const index = visible.get(key);
      if (rows[index] !== entry.row) {
        entry.item.remove();
        mounted.delete(key);
      }
    }
    let next = null;
    for (const [key, index] of [...visible].sort((a, b) => b[1] - a[1])) {
      const row = rows[index];
      let entry = mounted.get(key);
      if (!entry) {
        entry = {row, item:createItem(row)};
        mounted.set(key, entry);
      }
      const {item} = entry;
      if (row.kind !== "status") item.tabIndex = key === active ? 0 : -1;
      item.style.top = `${index * ROW_HEIGHT}px`;
      if (item.parentNode !== space || item.nextSibling !== next) space.insertBefore(item, next);
      next = item;
    }
    const target = mounted.get(active)?.item;
    tree.tabIndex = target ? -1 : 0;
    if (forceFocus || focused && !tree.contains(document.activeElement)) {
      (target ?? tree).focus({preventScroll:true});
    }
  }

  function showRows() {
    renderFrame = undefined;
    if (!section.open) return;
    const focused = tree.contains(document.activeElement);
    rows = collectRows();
    indices = new Map(rows.map((row,index) => [row.key,index]));

    if (restoring && indices.has(restoring)) {
      if (focused) scrollTarget ??= restoring;
      restoring = undefined;
    }
    if (active && !indices.has(active)) {
      let ancestor = directoryOf(active);
      while (ancestor !== ROOT && !indices.has(ancestor)) ancestor = parent(ancestor);
      const {page, error} = folder(ancestor);
      const loading = (ancestor === ROOT || expanded.has(ancestor)) && !page && !error;
      if (!restoring || !loading) {
        restoring = undefined;
        active = ancestor === ROOT ? undefined : ancestor;
      }
    }
    if (!active) {
      active = indices.has(selected) ? selected : rows.find(row => row.kind !== "status")?.key;
    }
    space.style.height = `${rows.length * ROW_HEIGHT}px`;
    if (scrollTarget) scrollTo(scrollTarget);
    scrollTarget = undefined;
    if (pendingReveal?.ready) {
      scrollTo(pendingReveal.path);
      pendingReveal = undefined;
    }
    mount(focused && document.activeElement === tree);
  }

  function scheduleRender(key) {
    scrollTarget = key ?? scrollTarget;
    renderFrame ??= requestAnimationFrame(showRows);
  }

  function focus(key) {
    if (!indices.has(key)) return;
    active = key;
    restoring = undefined;
    scrollTo(key);
    mount(true);
  }

  function load(path, offset = folder(path).offset, reveal, signal = capture.signal) {
    const state = folder(path);
    if (state.loading?.offset === offset && state.loading.reveal === reveal && state.loading.signal === signal) {
      return state.loading.promise;
    }
    const loading = {offset, reveal, signal};
    state.loading = loading;
    state.error = undefined;
    let newFocus;
    loading.promise = readPage({snapshot, directory:path, offset, reveal, signal}).then(page => {
      if (signal.aborted || state.loading !== loading) return;
      state.page = page;
      state.offset = page.offset;
      if (!reveal && tree.contains(document.activeElement) && active?.startsWith(`${path}\0`)) {
        newFocus = page.directories[0]?.path ?? page.files[0]?.path;
      }
      return page;
    }).catch(() => {
      if (!signal.aborted && state.loading === loading) state.error = {offset, reveal};
    }).finally(() => {
      if (folders.get(path) !== state || state.loading !== loading) return;
      state.loading = undefined;
      if (newFocus) active = newFocus;
      scheduleRender(newFocus);
      if (!signal.aborted) loadExpanded(path);
    });
    return loading.promise;
  }

  function loadExpanded(path) {
    if (!section.open || !snapshot || path !== ROOT && !expanded.has(path)) return;
    const state = folder(path);
    if (!state.page && (!state.loading || state.loading.signal.aborted) && !state.error) {
      const focusPath = restoring && !restoring.includes("\0") &&
        (path === ROOT || restoring.startsWith(path + "/")) ? restoring : undefined;
      void load(path, state.offset, focusPath);
      return;
    }
    if (state.page) for (const directory of state.page.directories) loadExpanded(directory.path);
  }

  function toggle(path) {
    if (!expanded.delete(path)) {
      expanded.add(path);
      loadExpanded(path);
    }
    scheduleRender();
  }

  function retry(path) {
    const {error} = folder(path);
    if (!error) return;
    if (error.reveal && error.reveal === selected) void reveal(error.reveal);
    else void load(path, error.offset);
  }

  async function reveal(path) {
    cancelReveal();
    const controller = new AbortController();
    const signal = controller.signal;
    const operation = {path, controller, ready:false};
    pendingReveal = operation;
    section.open = true;
    let directory = ROOT;
    try {
      for (const part of path.split("/")) {
        const child = directory === ROOT ? part : `${directory}/${part}`;
        if (directory !== ROOT) expanded.add(directory);
        const state = folder(directory);
        const contains = page => page?.directories.some(entry => entry.path === child)
          || page?.files.some(entry => entry.path === child);
        const page = contains(state.page) ? state.page : await load(directory, state.offset, path, signal);
        if (signal.aborted || !contains(page)) return;
        directory = child;
      }
      operation.ready = true;
      scheduleRender();
    } finally {
      if (pendingReveal === operation && !operation.ready) pendingReveal = undefined;
    }
  }

  function nextRow(index, direction) {
    for (let next = index + direction; next >= 0 && next < rows.length; next += direction) {
      if (rows[next].kind !== "status") return rows[next].key;
    }
  }

  tree.addEventListener("focusin", event => {
    const key = event.target.closest(".repository-row")?.dataset.key;
    if (key && key !== active) {
      active = key;
      restoring = undefined;
      mount();
    }
  });
  tree.addEventListener("keydown", event => {
    const item = event.target.closest(".repository-row");
    const key = item?.dataset.key;
    const index = indices.get(key);
    const isFolder = rows[index]?.kind === "folder";
    const isOpen = isFolder && expanded.has(key);
    if (event.key === "Enter" || event.key === " ") {
      if (event.target === tree) event.preventDefault();
      if (!item || event.target !== item) return;
      event.preventDefault();
      if (event.shiftKey && event.key === "Enter") item.querySelector(".repository-map")?.click();
      else item.click();
      return;
    }
    if (event.altKey && isFolder && mapAvailable && onMoveOnMap && ["ArrowUp", "ArrowDown"].includes(event.key)) {
      event.preventDefault();
      onMoveOnMap(key, event.key === "ArrowUp" ? -1 : 1);
      return;
    }
    const next = nextRow(index ?? -1, 1);
    const target = {
      Home: nextRow(-1, 1),
      End: nextRow(rows.length, -1),
      ArrowUp: nextRow(index ?? rows.length, -1),
      ArrowDown: next,
      ArrowLeft: key && directoryOf(key),
      ArrowRight: isOpen && next && directoryOf(next) === key ? next : undefined,
    };
    if (!Object.hasOwn(target, event.key)) return;
    event.preventDefault();
    if (isFolder && (event.key === "ArrowLeft" && isOpen || event.key === "ArrowRight" && !isOpen)) {
      item.click();
    } else {
      focus(target[event.key]);
    }
  });
  tree.addEventListener("scroll", () => mount(), {passive:true});
  new ResizeObserver(() => mount()).observe(tree);
  section.addEventListener("toggle", () => {
    if (!section.open) {
      cancelReveal();
      if (tree.contains(document.activeElement)) summary.focus();
      return;
    }
    scheduleRender();
    loadExpanded(ROOT);
  });

  return {
    reveal,
    update(next, showOnMap) {
      const sameWorkspace = workspace === next.workspace;
      const changed = !sameWorkspace || snapshot !== next.snapshot;
      const selectionChanged = selected !== next.source?.path;
      const resume = changed && sameWorkspace && !selectionChanged && pendingReveal?.path === selected
        ? selected : undefined;
      if (changed || selectionChanged) cancelReveal();
      if (changed) {
        capture?.abort();
        capture = new AbortController();
        if (!sameWorkspace) {
          expanded.clear();
          folders.clear();
          active = restoring = undefined;
        } else {
          restoring = tree.contains(document.activeElement) ? active : undefined;
          for (const [path, state] of folders) folders.set(path, {offset:state.offset});
        }
        ({workspace, snapshot} = next);
      }
      if (changed || selectionChanged || mapAvailable !== showOnMap || mapFiles !== next.files) {
        selected = next.source?.path;
        mapAvailable = showOnMap;
        mapFiles = next.files;
        if (resume) void reveal(resume);
        scheduleRender();
        loadExpanded(ROOT);
      }
    },
  };
}
