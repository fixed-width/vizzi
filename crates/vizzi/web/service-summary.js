// Hiding a participant is a display choice over one capture. Count a removed
// pair once even when both ends are hidden or several settings refer to it.
export function visibleMap(ids, references, hidden) {
  const removed = new Set();
  const links = references.filter(link => {
    if (!hidden.has(link.from) && !hidden.has(link.to)) return true;
    removed.add(JSON.stringify([link.from, link.to]));
    return false;
  });
  return {ids: ids.filter(id => !hidden.has(id)), links, hiddenPairs: removed.size};
}

// Give the focus the first row even if the filter leaves it disconnected.
// Then prefer busy participants whose pairs aren't all represented yet.
export function summarise(ids, pairs, focus) {
  const incident = new Map(ids.map(id => [id, []]));
  for (const pair of pairs) {
    incident.get(pair.from).push(pair);
    if (pair.from !== pair.to) incident.get(pair.to).push(pair);
  }
  const order = ids.filter(id => id !== focus).sort((a,b) => incident.get(b).length - incident.get(a).length);
  if (incident.has(focus)) order.unshift(focus);
  const covered = new Set(), rows = [];
  for (const id of order) {
    const connections = incident.get(id);
    if (id !== focus && connections.every(pair => covered.has(pair))) continue;
    const groups = new Map();
    for (const pair of connections) {
      covered.add(pair);
      const direction = pair.from === pair.to ? 'self' : id === pair.from ? 'outgoing' : 'incoming';
      for (const kind of new Set(pair.links.map(link => link.kind))) {
        const key = JSON.stringify([id, direction, kind]);
        if (!groups.has(key)) groups.set(key, {key, direction, kind, pairs:[]});
        groups.get(key).pairs.push(pair);
      }
    }
    rows.push({id, groups:[...groups.values()]});
  }
  return {rows, isolated: ids.filter(id => id !== focus && !incident.get(id).length)};
}
