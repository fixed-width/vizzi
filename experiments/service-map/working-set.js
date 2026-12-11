function sourceLink(text, href) {
  const link = element("a", "", text + " ↗");
  link.href = href;
  link.target = "_blank";
  link.rel = "noopener";
  return link;
}

function showSource(host, fragment) {
  const [, path, start, highlight, lines] = fragment;
  const end = start + lines.length - 1;
  const url = demoRepo + "/blob/" + snapshot.revision + "/" + path + "#L" + start + "-L" + end;
  const range = end === start ? start : start + "–" + end;
  const link = sourceLink(path + " · " + range, url);
  link.title = "Open pinned source on GitHub";
  const code = element("pre");
  code.tabIndex = 0;
  code.setAttribute("aria-label", path);
  const indent = Math.min(...lines.filter(line => line.trim()).map(line => line.search(/\S/)));
  lines.forEach((raw, i) => {
    const row = element("span", i + start === highlight ? "marked" : "");
    const number = element("span", "line-number", start + i);
    number.setAttribute("aria-hidden", "true");
    row.append(number, document.createTextNode(raw.slice(indent) + "\n"));
    code.append(row);
  });
  host.replaceChildren(link, code);
  // Only scroll this excerpt. scrollIntoView would also move the graph on mobile.
  const mark = code.querySelector(".marked");
  code.scrollTop = Math.max(0, mark.offsetTop - Math.floor(code.clientHeight / mark.offsetHeight / 3) * mark.offsetHeight);
}

// Keep open pairs mounted, including their individual selectors and scroll offsets.
function workingSet(restore) {
  const panes = document.querySelector("#panes");
  const description = document.querySelector("#description");
  const trail = document.querySelector("#trail");
  const open = new Map();
  let current;
  let pinned;

  function pin(source, name, edge) {
    pinned?.remove();
    pinned = element("article", "fragment pinned");
    const header = element("div", "fragment-head");
    header.append(element("strong", "", name + " · " + source[0]));
    const unpin = action("Unpin fragment", "Unpin", () => {
      pinned.remove();
      pinned = null;
      panes.querySelector("article:not([hidden]) select")?.focus();
    });
    header.append(unpin);
    const body = element("div", "excerpt");
    pinned.append(header, body);
    pinned.dataset.scope = edge.fullOnly ? "Full only" : "Core and Full";
    panes.prepend(pinned);
    showSource(body, source);
    unpin.focus();
  }

  function fragmentCard(edge, first) {
    const name = roles[first ? edge.from : edge.to][0];
    const choices = first ? edge.left : edge.right;
    const card = element("article", "fragment");
    const header = element("div", "fragment-head");
    const body = element("div", "excerpt");
    const choicesMenu = element("select");
    choicesMenu.setAttribute("aria-label", first ? "First fragment" : "Second fragment");
    choices.forEach(([label]) => choicesMenu.add(new Option(label)));
    choicesMenu.disabled = choices.length === 1;
    const fragment = () => choices[choicesMenu.selectedIndex];
    const keep = action("Pin " + name + " fragment", "Pin", () => pin(fragment(), name, edge));
    const update = () => showSource(body, fragment());
    choicesMenu.onchange = update;
    header.append(element("strong", "", name), choicesMenu, keep);
    card.append(header, body);
    panes.append(card);
    update();
    return card;
  }

  function add(edge) {
    const title = (edge.startup ? "Startup · " : "") + edge.name;
    const tab = element("div", "tab");
    const activate = action("Revisit " + title, title.replace(" to ", " → "), () => restore(edge, open.get(edge.id).view));
    const close = action("Close " + title, "×", () => {
      const { cards } = open.get(edge.id);
      cards.forEach(card => card.remove());
      tab.remove();
      open.delete(edge.id);
      if (current === edge) {
        const last = [...open.values()].at(-1);
        restore(last?.edge, last?.view);
      }
      (open.get(current?.id)?.activate ?? document.querySelector("#order")).focus();
    });
    tab.append(activate, close);
    trail.append(tab);
    const cards = [fragmentCard(edge, true), fragmentCard(edge, false)];
    open.set(edge.id, { edge, cards, activate });
  }

  function select(edge, full, view) {
    current = edge;
    for (const entry of open.values()) {
      entry.cards.forEach(card => { card.hidden = entry.edge !== edge; });
      entry.activate.setAttribute("aria-pressed", entry.edge === edge);
    }
    if (edge && !open.has(edge.id)) {
      add(edge);
      open.get(edge.id).activate.setAttribute("aria-pressed", true);
    }
    if (edge && view) open.get(edge.id).view = view;
    if (pinned) pinned.classList.toggle("outside", !full && pinned.dataset.scope === "Full only");
    for (const node of document.querySelectorAll("#graph [data-key]")) {
      const active = node.dataset.key === edge?.id;
      node.classList.toggle("selected", active);
      if (node.matches("button")) node.setAttribute("aria-pressed", active);
    }
    description.replaceChildren();
    if (!edge) {
      description.textContent = "Select a connection to open its evidence here.";
      return;
    }
    const tab = open.get(edge.id).activate.parentElement;
    if (tab.offsetLeft < trail.scrollLeft || tab.offsetLeft + tab.offsetWidth > trail.scrollLeft + trail.clientWidth) {
      trail.scrollLeft = tab.offsetLeft;
    }
    if (edge.fullOnly && !full) description.append(element("strong", "warning", "Full only"));
    const source = edge.diagram ? sourceLink("Diagram only", edge.diagram)
      : element("b", "", edge.startup ? "Compose" : edge.kind + " · Source");
    description.append(source, document.createTextNode(edge.note));
  }
  return { select, get current() { return current; } };
}
