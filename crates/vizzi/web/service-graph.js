// Classic script so the offline experiment and the hosted view share one renderer.
// Layout belongs to the view. Source and deployment evidence never moves with it.
const symbols = {
  cart: "M2 4h3l3 12h11l2-9H6 M10 20h.1 M18 20h.1",
  card: "M3 5h18v14H3z M3 10h18 M7 15h4",
  mail: "M2 5h20v14H2z M2 6l10 8L22 6",
  truck: "M2 16V5h12v11H9 M14 9h4l4 5v2h-2 M15 16h-1 M5 16H2 M9 17a2 2 0 1 1-4 0a2 2 0 1 1 4 0 M20 17a2 2 0 1 1-4 0a2 2 0 1 1 4 0",
  receipt: "M5 3h14v18l-4-2-3 2-3-2-4 2z M9 8h6 M9 13h4",
  stream: "M3 12h1 M8 6v12 M13 3v18 M18 8v8 M22 12h.1",
  book: "M4 4h16v16H4z M9 4v16 M12 9h4 M12 13h4",
  shield: "M12 2l8 3v6q0 6-8 11-8-5-8-11V5z M8 11l3 3 5-5",
  store: "M3 6a9 3 0 1 0 18 0a9 3 0 1 0-18 0v12a9 3 0 0 0 18 0V6 M3 12a9 3 0 0 0 18 0",
  service: "M3 4h18v6H3z M3 14h18v6H3z M7 7h.1 M7 17h.1",
};

function element(tag, className = "", text = "") {
  const item = document.createElement(tag);
  item.className = className;
  item.textContent = text;
  return item;
}

function action(name, text, onClick) {
  const control = element("button", "", text);
  control.setAttribute("aria-label", name);
  control.addEventListener("click", onClick);
  return control;
}

function svg(tag, attributes) {
  const node = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value);
  return node;
}

function icon(type = "service") {
  const shape = svg("svg", { viewBox: "0 0 24 24", "aria-hidden": true, class: "icon" });
  shape.append(svg("path", { d: symbols[type] }));
  return shape;
}

function serviceButton(id, navigate, roles) {
  const { name, detail, type, qualified = name } = roles[id];
  const node = action("Explore " + qualified, "", () => navigate(id));
  node.className = "node";
  node.dataset.service = id;
  node.title = name + " · " + detail;
  node.append(icon(type), element("strong", "", name), element("small", "", detail));
  return node;
}

const boxWidth = 176;
const gap = 158;
const step = boxWidth + gap;
// Never split provider IDs or assume a reserved prefix for one direction.
const pivot = Symbol("focused node");

function layout(edges, focus, customLayout) {
  const points = new Map();
  function place(key, column, y, id = key) {
    points.set(key, { id, x: 16 + column * step, y });
  }
  if (!focus) return customLayout(edges, place, points, step, boxWidth);
  const incoming = edges.filter(edge => edge.to === focus && edge.from !== focus);
  const outgoing = edges.filter(edge => edge.from === focus);
  const rows = Math.max(incoming.length, outgoing.length, 1);
  const dense = rows > 5;
  const pitch = dense ? 54 : 78;
  const height = rows * pitch + 16;
  const center = incoming.length ? 1 : 0;
  place(pivot, center, height / 2, focus);
  for (const [index, list] of [incoming, outgoing].entries()) {
    list.forEach((edge, i) => place(index ? "to/" + edge.to : "from/" + edge.from, index ? center + 1 : 0,
      height / 2 + (i - (list.length - 1) / 2) * pitch, index ? edge.to : edge.from));
  }
  return { points, width: 32 + step * (center + Number(!!outgoing.length)) + boxWidth, height, dense };
}

function focusedRoute(edge, focus, points) {
  const incoming = edge.to === focus && edge.from !== focus;
  const a = points.get(!focus ? edge.from : incoming ? "from/" + edge.from : pivot);
  const b = points.get(!focus ? edge.to : incoming ? pivot : "to/" + edge.to);
  const start = a.x + boxWidth, end = b.x;
  const turn = incoming ? end - 33 : start + 33;
  const cy = incoming ? a.y : b.y;
  const d = `M${start} ${a.y} H${incoming ? end - 69 : start} ` +
    `C${turn} ${a.y} ${turn} ${b.y} ${incoming ? end : start + 69} ${b.y} H${end}`;
  return { d, x: start + (incoming ? 54 : gap - 62), y: cy, tip: { x: end, y: b.y, angle: 0 } };
}

function drawGraph(container, edges, focus, navigate, inspect, roles, customLayout) {
  const { points, routes, width, height, dense, origin, bounds } = layout(edges, focus, customLayout);
  const frame = element("div", "frame");
  const scene = element("div", "scene");
  if (dense) scene.classList.add("dense");
  if (routes) scene.classList.add("overview");
  scene.style.width = width + "px";
  scene.style.height = height + "px";
  const wires = svg("svg", { width, height, class: "wires", "aria-hidden": true });
  scene.append(wires);
  const portHits = document.createDocumentFragment();
  for (const edge of edges) {
    const { d, x, y, tip, ports = [] } = routes ? routes.get(edge.id) : focusedRoute(edge, focus, points);
    const line = svg("g", { "data-key": edge.id, "data-kind": edge.kind });
    const hit = svg("path", { d, class: "hit" });
    // Keep the wide pointer target along the curve. At a shared endpoint,
    // give each straight segment its own strip above all overlapping curves.
    const targets = [hit];
    for (const port of ports) {
      if (!port.spacing) continue;
      const strip = svg("path", { class: "hit", "data-key": edge.id,
        d: `M${port.x} ${port.y} h${port.length}` });
      strip.style.strokeWidth = port.spacing;
      portHits.append(strip);
      targets.push(strip);
    }
    const stroke = svg("path", { d, class: edge.diagram ? "documented" : "" });
    const half = tip.spacing ? Math.min(5, tip.spacing * 0.4) : 5;
    const head = svg("path", { d: `M0 0L-9 ${-half}V${half}Z`, class: "head",
      transform: `translate(${tip.x} ${tip.y}) rotate(${tip.angle})` });
    line.append(stroke, head, hit);
    wires.append(line);

    const label = action(edge.name, edge.label, () => inspect(edge));
    label.className = "edge";
    label.dataset.key = edge.id;
    label.dataset.kind = edge.kind;
    label.setAttribute("aria-description", edge.label);
    if (routes) label.dataset.direction = tip.angle === 0 ? 'right' : tip.angle === 180 ? 'left' : 'loop';
    label.title = edge.name + " · " + edge.kind + " · " + (edge.diagram ? "Diagram only" : edge.label);
    label.style.left = x + "px";
    label.style.top = y + "px";
    label.addEventListener("focus", () => line.classList.add("hot"));
    label.addEventListener("blur", () => line.classList.remove("hot"));
    for (const target of targets) target.addEventListener("click", () => inspect(edge));
    for (const target of [label, ...targets]) {
      target.addEventListener("pointerenter", () => line.classList.add("hot"));
      target.addEventListener("pointerleave", () => line.classList.remove("hot"));
    }
    scene.append(label);
  }
  wires.append(portHits);
  for (const [key, { id, x, y }] of points) {
    const node = serviceButton(id, navigate, roles);
    node.classList.toggle("origin", key === (origin ?? (focus ? pivot : points.keys().next().value)));
    node.style.left = x + "px";
    node.style.top = y + "px";
    scene.append(node);
  }
  frame.append(scene);
  container.append(frame);
  if (!edges.length && !routes) container.append(element("p", "empty", "No matching connections in this view. Coverage is limited to this snapshot."));

  return function scaleGraph(zoom) {
    const ratio = Math.min(container.clientWidth / (bounds?.width ?? width),
      container.clientHeight / (bounds?.height ?? height), 1.3);
    const scale = zoom ?? Math.max(0.78, ratio);
    frame.style.width = Math.ceil(width * scale) + "px";
    frame.style.height = Math.ceil(height * scale) + "px";
    scene.style.transform = "scale(" + scale + ")";
    return { scale, ratio, bounds };
  };
}
