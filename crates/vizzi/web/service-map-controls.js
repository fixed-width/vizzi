const inventoryNames = {
  compose: ['service', 'services'],
  kubernetes: ['resource', 'resources'],
  backstage: ['catalogue entry', 'catalogue entries'],
  source: ['service folder', 'service folders'],
};

export function itemNames(provider) {
  return inventoryNames[provider] ?? ['item', 'items'];
}

export function mapCounts(provider, count, connections) {
  const names = itemNames(provider);
  return count + ' ' + names[count === 1 ? 0 : 1] + ' · ' + connections +
    (connections === 1 ? ' connection' : ' connections');
}

export function connectionLabel(pair, relations) {
  const [first] = pair.links;
  const size = pair.links.length;
  if (pair.kind === 'both') {
    const kinds = new Set(pair.links.map(link => link.kind));
    return size === 2 && kinds.has('startup') && kinds.has('address')
      ? 'Startup + address' : size + ' reasons';
  }
  if (size === 1 && (first.operation || (pair.kind === 'address' && first.label.length <= 16))) {
    return first.label;
  }
  const name = pair.kind === 'startup' ? 'Depends on'
    : relations.find(item => item.id === pair.kind)?.label ?? first.label;
  return size > 1 ? name + ' × ' + size : name;
}

export function connectionTitle(pair, roles, nodes) {
  const {from, to} = pair;
  const same = roles[from].name === roles[to].name;
  function name(id) {
    if (!same) return roles[id].name;
    if (nodes[from].kind !== nodes[to].kind) return nodes[id].kind + ' ' + nodes[id].label;
    return roles[id].qualified;
  }
  return name(from) + ' → ' + name(to) + ' · ' + pair.label;
}

// A row and its visibility action share the active tab position in the list.
export function inventoryKeys(inventoryList, search) {
  inventoryList.addEventListener('focusin', event => {
    const row = event.target.closest('.inventory-row');
    if (!row) return;
    for (const button of inventoryList.querySelectorAll('.inventory-row button[tabindex="0"]')) button.tabIndex = -1;
    for (const button of row.children) button.tabIndex = 0;
  });
  function navigateRows(event) {
    const row = event.target.closest('.inventory-row');
    const rows = inventoryList.querySelectorAll('.inventory-row');
    const next = {
      Home: rows[0], End: rows[rows.length-1],
      ArrowDown: row ? row.nextElementSibling : rows[0],
      ArrowUp: row ? row.previousElementSibling : rows[rows.length-1],
    }[event.key];
    if (!(next instanceof HTMLElement) || (!row && !event.key.startsWith('Arrow'))) return;
    const target = next.querySelector(event.target.hasAttribute('data-visibility') ? '[data-visibility]' : 'button:enabled');
    if (target) {
      event.preventDefault();
      target.focus();
    }
  }
  search.addEventListener('keydown',navigateRows);
  inventoryList.addEventListener('keydown',navigateRows);
}

// Small sets show the reasons side by side. Paged and long lists keep a picker.
export function referencePicker(pair, evidence) {
  const root = element('div', 'reasons');
  root.setAttribute('role','group');
  root.setAttribute('aria-label','Connection reasons');
  const label = link => link.label + ' · line ' + link.source.line;
  // Prefer the actionable address on the initial visit. Explicit choices
  // from a summary, a trace or a saved selection still win.
  const selected = pair.links.findIndex(link=>link.lookup);
  const picker = {
    root, selectedIndex: Math.max(0, selected),
    focus() { (root.querySelector('select, [aria-pressed=true]') ?? evidence).focus(); },
    render() {
      root.replaceChildren();
      if (pair.page || pair.links.length > 4) {
        const list = element('select');
        list.setAttribute('aria-label','Written reference');
        for (const link of pair.links) list.add(new Option(label(link)));
        list.onchange = () => picker.choose(list.selectedIndex);
        root.append(list);
      } else if (pair.links.length === 1) {
        root.append(element('strong','',label(pair.links[0])));
      } else {
        for (const [index, link] of pair.links.entries()) {
          const reason = link.kind === 'startup' ? 'Startup' : link.kind === 'address' ? 'Address' : '';
          const title = (reason ? reason + ' · ' : '') + label(link);
          root.append(action(title,title,()=>picker.choose(index)));
        }
      }
    },
    choose(index) {
      if (picker.selectedIndex === index) return;
      picker.selectedIndex = index;
      picker.onchange();
    },
    sync() {
      const select = root.querySelector('select');
      if (select) select.selectedIndex = picker.selectedIndex;
      for (const [i,button] of root.querySelectorAll('button').entries()) {
        button.setAttribute('aria-pressed',i === picker.selectedIndex);
      }
    },
  };
  picker.render();
  return picker;
}
