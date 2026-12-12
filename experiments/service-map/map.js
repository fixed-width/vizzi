const byId = id => document.getElementById(id);
const graph = byId("graph");
const graphRoles = Object.fromEntries(Object.entries(roles).map(
  ([id, [name, detail, type]]) => [id, { name, detail, type }]
));
const inventory = byId("services");
const main = document.querySelector("main");
const workspace = workingSet(restore);
let full = true;
let startup = false;
let view = "order";
let focusId = "checkout";
let scaleGraph;
let zoom;
let scale;
let fitRatio;

function scopeEdges() {
  return (startup ? prerequisites : interactions).filter(edge => full || !edge.fullOnly);
}

function showInventory(visible) {
  byId("inventory").classList.toggle("visible", visible);
  byId("browse").setAttribute("aria-expanded", visible);
  if (visible) byId("search").focus();
}

function focusService(id) {
  focusId = id;
  view = "focus";
  byId("direction").value = "both";
  showInventory(false);
  render();
  graph.focus({ preventScroll: true });
}

function listServices() {
  const search = byId("search").value.toLowerCase().trim();
  byId("total").textContent = Object.keys(roles).filter(id => full || inCore(id)).length;
  inventory.replaceChildren();
  for (const [group, members] of Object.entries(groups)) {
    const matching = members.filter(id => (full || inCore(id)) &&
      [id, group, ...roles[id].slice(0, 2)].join(" ").toLowerCase().includes(search));
    if (!matching.length) continue;
    const section = element("details");
    section.open = true;
    const summary = element("summary", "", group);
    summary.append(element("small", "", matching.length));
    section.append(summary);
    for (const id of matching) {
      const [name, language, type] = roles[id];
      const control = action("Focus " + name, "", () => focusService(id));
      control.dataset.id = id;
      control.title = id + " · " + language;
      control.append(icon(type), element("span", "", name), element("small", "", language));
      section.append(control);
    }
    inventory.append(section);
  }
  if (!inventory.childElementCount) inventory.append(element("p", "empty", "No matching services."));
  highlightService();
}

function highlightService() {
  for (const button of inventory.querySelectorAll("button")) {
    button.setAttribute("aria-pressed", view !== "overview" && button.dataset.id === focusId);
  }
}

function resize() {
  if (!scaleGraph) return;
  const result = scaleGraph(zoom);
  scale = result.scale;
  fitRatio = result.ratio;
  byId("smaller").disabled = scale <= 0.3;
  byId("larger").disabled = scale >= 2;
}

function changeZoom(next) {
  const x = (graph.scrollLeft + graph.clientWidth / 2) / scale;
  const y = (graph.scrollTop + graph.clientHeight / 2) / scale;
  zoom = next;
  resize();
  graph.scrollTo(x * scale - graph.clientWidth / 2, y * scale - graph.clientHeight / 2);
}

function render(active = workspace.current) {
  const edges = scopeEdges();
  const overview = view === "overview";
  const direction = byId("direction").value;
  let visible = edges;
  if (view === "order") visible = edges.filter(edge => edge.checked);
  if (view === "focus") visible = edges.filter(edge =>
    (edge.from === focusId && direction !== "in") || (edge.to === focusId && direction !== "out"));

  for (const [id, pressed] of Object.entries({
    core: !full, full, overview, order: view === "order", interactions: !startup, startup,
  })) byId(id).setAttribute("aria-pressed", pressed);
  highlightService();
  byId("focus-name").textContent = view === "focus" ? roles[focusId][0] : "";
  byId("direction").hidden = view !== "focus";
  byId("zoom").hidden = overview;
  byId("status").textContent = visible.length + " of " + edges.length +
    (startup ? " prerequisites" : " interactions") + (full ? "" : " · Core excludes Kafka and both consumers");

  graph.replaceChildren();
  graph.classList.toggle("overview", overview);
  graph.scrollTo(0, 0);
  zoom = null;
  scaleGraph = null;
  if (overview) {
    drawOverview(graph, edges, inspect, active);
    byId("legend").textContent = "Rows point to columns. Each count represents distinct service pairs in this configuration.";
  } else {
    scaleGraph = drawGraph(graph, visible, view === "focus" ? focusId : null, focusService, inspect, graphRoles, orderLayout);
    resize();
    if (view === "focus") {
      const center = graph.querySelector(".origin");
      graph.scrollTo((center.offsetLeft + center.offsetWidth / 2) * scale - graph.clientWidth / 2,
        center.offsetTop * scale - graph.clientHeight / 2);
    }
    const legend = byId("legend");
    legend.replaceChildren();
    for (const kind of new Set(visible.map(edge => edge.kind))) {
      const key = element("span", "key", kind === "Startup" ? "Waits for" : kind);
      key.dataset.kind = kind;
      legend.append(key);
    }
    if (visible.some(edge => edge.diagram)) legend.append(element("span", "key dashed", "Diagram only"));
    legend.append(element("span", "hint", "Select a service to focus · Select an arrow for evidence"));
  }
  workspace.select(active, full);
}

function inspect(edge) {
  workspace.select(edge, full, {
    view, focusId, direction: byId("direction").value, zoom,
    left: graph.scrollLeft, top: graph.scrollTop,
  });
}

function restore(edge, saved) {
  if (edge && saved && (full || (!edge.fullOnly && inCore(saved.focusId)))) {
    view = saved.view;
    focusId = saved.focusId;
    startup = edge.startup;
    byId("direction").value = saved.direction;
    render(edge);
    zoom = saved.zoom;
    resize();
    graph.scrollTo(saved.left, saved.top);
    return;
  }
  workspace.select(edge, full);
}

function configuration(next) {
  if (next === full) return;
  full = next;
  if (!full && !inCore(focusId)) focusId = "checkout";
  listServices();
  render();
}

byId("revision").href = demoRepo + "/tree/" + snapshot.revision;
byId("core").onclick = () => configuration(false);
byId("full").onclick = () => configuration(true);
byId("order").onclick = () => {
  view = "order";
  focusId = "checkout";
  startup = false;
  render();
};
byId("overview").onclick = () => { view = "overview"; render(); };
byId("startup").onclick = () => {
  if (view === "order") view = "focus";
  startup = true;
  render();
};
byId("interactions").onclick = () => { startup = false; render(); };
byId("direction").onchange = () => render();
byId("search").oninput = listServices;
byId("browse").onclick = () => showInventory(true);
byId("dismiss").onclick = () => { showInventory(false); byId("browse").focus(); };
document.addEventListener("keydown", event => {
  if (event.key === "Escape" && byId("inventory").classList.contains("visible")) byId("dismiss").click();
});
byId("about").onclick = () => byId("guide").showModal();
byId("size").onclick = () => {
  const expanded = main.classList.toggle("expanded");
  const label = (expanded ? "Shrink" : "Expand") + " working set";
  byId("size").setAttribute("aria-label", label);
  byId("size").title = label;
};
byId("larger").onclick = () => changeZoom(Math.min(2, scale * 1.2));
byId("smaller").onclick = () => changeZoom(Math.max(0.3, scale / 1.2));
byId("fit").onclick = () => changeZoom(fitRatio);
new ResizeObserver(resize).observe(graph);
listServices();
render();
inspect(interactions.find(edge => edge.from === "checkout" && edge.to === "shipping"));
