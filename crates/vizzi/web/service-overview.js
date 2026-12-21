// Preserve the provider's opaque ids. A back edge can point left without
// changing the direction of the reference or creating a second service.
function columns(ids, pairs) {
  const nodes = new Map(ids.map(id => [id, {id, incoming: [], outgoing: [], left: [], right: []}]));
  for (const {from, to} of pairs) {
    const a = nodes.get(from), b = nodes.get(to);
    a.outgoing.push(b);
    b.incoming.push(a);
  }
  const isolated = [], layers = [], pending = new Set();
  for (const node of nodes.values()) {
    if (!node.incoming.length && !node.outgoing.length) isolated.push(node);
    else pending.add(node);
    node.remaining = node.incoming.filter(other => other !== node).length;
  }
  // Prefer sources. In a cycle, break the tie at the node with the
  // fewest outstanding predecessors and the most outgoing links.
  while (pending.size) {
    const node = [...pending].reduce((a, b) => a.remaining === b.remaining
      ? (a.outgoing.length >= b.outgoing.length ? a : b)
      : (a.remaining < b.remaining ? a : b));
    pending.delete(node);
    // Reuse columns across independent branches. A cycle can also have
    // a successor that has already been placed.
    const neighbours = [...node.incoming, ...node.outgoing];
    node.rank = 1 + Math.max(-1, ...neighbours.map(other => other.rank ?? -1));
    (layers[node.rank] ??= []).push(node);
    for (const next of node.outgoing) next.remaining--;
  }
  return {nodes, layers, isolated};
}

const margin = 20;
const labelPitch = 36;
const nodePitch = 88;

export function touchesBranch(pair, expanded, direction) {
  return (direction !== 'in' && expanded.has(pair.from)) ||
    (direction !== 'out' && expanded.has(pair.to));
}

// A pair is visible if any open branch admits it. Its endpoints can only
// offer expansion when opening them would reveal another matching pair.
export function branchConnections(pairs, expanded, direction) {
  const visible = [], more = new Set();
  const neighbours = new Set();
  for (const pair of pairs) {
    if (touchesBranch(pair, expanded, direction)) {
      visible.push(pair);
      neighbours.add(pair.from);
      neighbours.add(pair.to);
    } else {
      if (direction !== 'in') more.add(pair.from);
      if (direction !== 'out') more.add(pair.to);
    }
  }
  for (const id of more) if (!neighbours.has(id)) more.delete(id);
  return {visible, more};
}

// Keep the original coordinates and routes as the reader opens branches.
// Fit only needs to cover the visible nodes and any loops or shortcuts above them.
export function neighbourhood(diagram, edges, expanded, width) {
  const visible = new Set(expanded);
  let top = Infinity, bottom = -Infinity, left = Infinity, right = -Infinity;
  for (const {from, to, id} of edges) {
    visible.add(from);
    visible.add(to);
    const {y} = diagram.routes.get(id);
    top = Math.min(top, y - labelPitch / 2);
    bottom = Math.max(bottom, y + labelPitch / 2);
  }
  const points = new Map();
  for (const id of visible) {
    const point = diagram.points.get(id);
    points.set(id, point);
    top = Math.min(top, point.y - 30);
    bottom = Math.max(bottom, point.y + 30);
    left = Math.min(left, point.x);
    right = Math.max(right, point.x + width);
  }
  const bounds = {x: (left + right) / 2, y: (top + bottom) / 2,
    width: right - left + 2 * margin, height: bottom - top + 2 * margin};
  return {...diagram, points, bounds};
}

// Spread incoming and outgoing arrow ends together on each side of a node.
function ports(node, side) {
  side.sort((a, b) => a.y - b.y);
  const pitch = Math.min(16, 40 / Math.max(1, side.length - 1));
  side.forEach((link, i) => {
    link[link.a === node ? 'source' : 'target'] = {
      y: node.y + (i - (side.length - 1) / 2) * pitch,
      spacing: side.length > 1 ? pitch : undefined,
    };
  });
}

function route({a, b, y, source, target}, width, step) {
  if (a === b) {
    const x = a.x + width / 2;
    const top = a.y - 30;
    return {x, y, tip: {x: x + 24, y: top, angle: 90},
      d: `M${x-24} ${top} V${y} H${x+24} V${top}`};
  }
  const right = b.x > a.x;
  const startY = source.y, endY = target.y;
  const start = right ? a.x + width : a.x;
  const end = right ? b.x : b.x + width;
  const gap = (step - width) * (right ? 1 : -1);
  const exit = start + gap / 2, entry = end - gap / 2;
  const distance = Math.abs(a.rank - b.rank);
  // Keep the label over a skipped column, clear of the adjacent-link buttons.
  const x = distance === 1 ? exit : Math.min(a.x, b.x) + Math.floor(distance / 2) * step + width / 2;
  const bend = gap * 0.17;
  const lead = right ? 10 : -10;
  const d = `M${start} ${startY} h${lead} C${start+bend} ${startY} ${start+bend} ${y} ${exit} ${y} ` +
    `H${entry} C${end-bend} ${y} ${end-bend} ${endY} ${end-lead} ${endY} H${end}`;
  const tip = {...target, x: end, length: -lead, angle: right ? 0 : 180};
  return {x, y, d, tip, ports: [{...source, x: start, length: lead}, tip]};
}

// Place each declaration once. Long connections and loops get clear horizontal
// lanes between rows, so a shortcut never runs through an intervening service.
export function overviewLayout(ids, edges, step, width) {
  const {nodes, layers, isolated} = columns(ids, edges);
  const points = new Map(), routes = new Map();
  const rows = Math.max(0, ...layers.map(layer => layer.length));
  const bands = Array.from({length: rows}, () => ({lanes: [], loops: [], gaps: new Map()}));
  const links = [];
  for (const layer of layers) {
    layer.forEach((node, i) => {
      node.row = i + Math.floor((rows - layer.length) / 2);
      node.x = margin + node.rank * step;
    });
  }
  for (const {id, from, to} of edges) {
    const a = nodes.get(from), b = nodes.get(to);
    const link = {id, a, b};
    links.push(link);
    if (a === b) {
      bands[a.row].loops.push(link);
      continue;
    }
    const [left, right] = a.rank < b.rank ? [a, b] : [b, a];
    left.right.push(link);
    right.left.push(link);
    if (Math.abs(a.rank - b.rank) === 1) {
      // Align labels with the busier column to spread a fan of links.
      const row = layers[a.rank].length >= layers[b.rank].length ? a.row : b.row;
      const gaps = bands[row].gaps;
      const column = Math.min(a.rank, b.rank);
      if (!gaps.has(column)) gaps.set(column, []);
      gaps.get(column).push(link);
    } else {
      bands[Math.floor((a.row + b.row) / 2)].lanes.push(link);
    }
  }

  let height = margin;
  for (const band of bands) {
    // A through lane can cross several gaps. Keep its wire outside every
    // row of buttons, including the ones it has no connection to.
    for (const link of band.lanes) {
      link.y = height + labelPitch / 2;
      height += labelPitch;
    }
    // Loops in distinct columns can share the lane closest to their nodes.
    if (band.loops.length) {
      for (const loop of band.loops) loop.y = height + labelPitch / 2;
      height += labelPitch;
    }
    const groups = [...band.gaps.values()];
    const pitch = Math.max(nodePitch, ...groups.map(group => group.length * labelPitch));
    band.y = height + pitch / 2;
    for (const group of groups) {
      group.sort((first, second) =>
        (first.a.row + first.b.row) - (second.a.row + second.b.row));
      group.forEach((link, i) => {
        link.y = band.y + (i - (group.length - 1) / 2) * labelPitch;
      });
    }
    height += pitch;
  }
  height += margin;
  for (const layer of layers) {
    for (const node of layer) {
      node.y = bands[node.row].y;
      points.set(node.id, {id: node.id, x: node.x, y: node.y});
    }
  }
  for (const node of nodes.values()) {
    ports(node, node.left);
    ports(node, node.right);
  }
  for (const link of links) routes.set(link.id, route(link, width, step));

  // Disconnected participants still belong to the selection, even if a
  // filter removes every link.
  const stride = width + margin;
  const graphWidth = layers.length ? (layers.length - 1) * step + width : 0;
  const across = Math.max(1, Math.min(isolated.length, Math.floor((graphWidth + margin) / stride) || 4));
  const span = Math.max(graphWidth, isolated.length ? across * stride - margin : 0);
  isolated.forEach(({id}, i) => {
    const x = margin + (i % across) * stride;
    const y = height + (Math.floor(i / across) + 0.5) * nodePitch;
    points.set(id, {id, x, y});
  });
  height += Math.ceil(isolated.length / across) * nodePitch;
  return {points, routes, width: span + 2 * margin, height};
}
