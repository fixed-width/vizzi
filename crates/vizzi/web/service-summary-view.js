import {summarise} from '/service-summary.js';
import {connectionLayer, connectionOrigins} from '/service-map-controls.js';

// Like the diagram, use the shared service and evidence actions. Only the
// open group needs member controls, even for a hub with hundreds of peers.
export function drawSummary(container, {ids, pairs, focus, roles, relations, state, navigate, inspect, highlight, markSource}) {
  const {rows, isolated} = summarise(ids, pairs, focus);
  const name = id => roles[id].qualified;
  const labels = new Map(relations.map(r => [r.id, r]));
  let active;
  function markLayer(button, groupPairs, kind) {
    if (!groupPairs[0]?.layer) return;
    const layers=new Set(groupPairs.map(pair=>connectionLayer(pair.links.filter(link=>link.kind===kind))));
    if(layers.size>1) {
      button.dataset.layer='mixed';
      button.setAttribute('aria-description','Mixed connection origins');
      return 'Mixed';
    }
    const [layer]=layers;
    const origin=connectionOrigins[layer];
    button.dataset.layer=layer;
    button.setAttribute('aria-description',origin.label);
    return origin.badge;
  }
  if (rows.length > 1 || pairs.some(p => p.kind === 'both')) {
    container.append(element('p', 'summary-note',
      'Counts show neighbours. The same connection may appear in several counts.'));
  }

  function participant(id, member = false) {
    const button = action('Explore ' + name(id), '', () => navigate(id, button));
    button.className = 'participant';
    button.dataset.service = id;
    if (roles[id].layer) button.dataset.layer = roles[id].layer;
    if (member) button.dataset.member = '';
    button.append(icon(), element('strong', '', roles[id].name), element('small', '', roles[id].detail));
    button.title = name(id);
    markSource(button);
    return button;
  }

  function members(panel, id, group) {
    const toolbar = element('div', 'member-tools');
    const search = element('input');
    search.type = 'search';
    search.placeholder = 'Find a neighbour';
    search.setAttribute('aria-label', search.placeholder);
    search.value = state.query;
    const count = element('span');
    count.setAttribute('role', 'status');
    const list = element('div', 'members');
    toolbar.append(search, count);
    panel.replaceChildren(toolbar, list);
    function results() {
      state.query = search.value;
      const query = state.query.toLowerCase().trim();
      list.replaceChildren();
      for (const pair of group.pairs) {
        const peer = pair.from === id ? pair.to : pair.from;
        if (!name(peer).toLowerCase().includes(query)) continue;
        const row = element('div', 'member');
        const link = action(pair.name, labels.get(group.kind).label, () => inspect(pair, group.kind));
        link.dataset.key = pair.id;
        link.dataset.kind = group.kind;
        const badge=markLayer(link,[pair],group.kind);
        if(badge)link.prepend(element('span','connection-origin',badge));
        link.dataset.direction = group.direction;
        link.title = [pair.name,labels.get(group.kind).label,link.getAttribute('aria-description')].filter(Boolean).join(' · ');
        const endpoint = element('span', 'endpoint', name(id));
        const neighbour = participant(peer, true);
        if (group.direction === 'outgoing') row.append(endpoint, link, neighbour);
        else row.append(neighbour, link, endpoint);
        list.append(row);
      }
      count.textContent = list.childElementCount + ' of ' + group.pairs.length;
      if (!list.childElementCount) list.append(element('p', 'empty', 'No matching neighbours.'));
      highlight();
    }
    search.oninput = results;
    results();
    return search;
  }

  for (const {id, groups} of rows) {
    const band = element('section', 'summary-band');
    band.setAttribute('aria-label', name(id));
    const hub = participant(id);
    hub.classList.add('hub');
    if (id === focus) {
      hub.classList.add('origin');
      hub.setAttribute('aria-current', 'true');
      if (!groups.length) hub.setAttribute('aria-description', 'No connections match the current filters.');
    }
    const incoming = element('div', 'incoming');
    const outgoing = element('div', 'outgoing');
    if (!groups.length) outgoing.append(element('small', '', 'No connections match the current filters.'));
    const panel = element('div', 'member-panel');
    panel.hidden = true;
    band.append(incoming, hub, outgoing, panel);
    container.append(band);
    for (const group of groups) {
      const {direction, kind, pairs} = group;
      const type = labels.get(kind).filter;
      const button = action(pairs.length + ' ' + direction + ' ' + type + ' for ' + name(id), '', () => {
        const closing = state.key === group.key;
        if (active) {
          active.button.setAttribute('aria-expanded', 'false');
          active.panel.hidden = true;
          active.panel.replaceChildren();
          active = null;
        }
        state.key = closing ? null : group.key;
        state.query = '';
        if (!closing) reveal().focus();
      });
      button.className = 'neighbour-group';
      button.dataset.kind = kind;
      const badge=markLayer(button,pairs,kind);
      button.dataset.direction = direction;
      button.setAttribute('aria-expanded', 'false');
      const label = direction === 'incoming' ? 'Incoming' : direction === 'outgoing' ? 'Outgoing' : 'Self-reference';
      button.append(element('small', '', badge?label+' · '+badge:label), element('strong', '', String(pairs.length)), element('span', '', type));
      (direction === 'incoming' ? incoming : outgoing).append(button);
      function reveal() {
        active = {button, panel};
        button.setAttribute('aria-expanded', 'true');
        panel.hidden = false;
        const search = members(panel, id, group);
        search.onkeydown = event => {
          if (event.key !== 'Escape') return;
          event.stopPropagation();
          if (!search.value) {
            event.preventDefault();
            button.click();
            button.focus();
          }
        };
        return search;
      }
      if (state.key === group.key) reveal();
    }
  }
  if (isolated.length) {
    const rest = element('section', 'unconnected');
    rest.append(element('h2', '', 'Nodes without matching connections · ' + isolated.length));
    for (const id of isolated) rest.append(participant(id));
    container.append(rest);
  }
}
