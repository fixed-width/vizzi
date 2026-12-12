function orderLayout(edges, place, points, step, boxWidth) {
  // Leave the lower branch empty in Core so the same landmarks stay put.
  place("checkout", 0, 146);
  place("payment", 1, 38);
  place("email", 1, 110);
  place("shipping", 1, 182);
  place("quote", 2, 182);
  if (edges.some(edge => edge.to === "kafka")) {
    place("kafka", 1, 290);
    place("accounting", 2, 254);
    place("fraud-detection", 2, 326);
    place("astronomy-db", 3, 254);
  }
  return { points, width: 32 + step * 3 + boxWidth, height: 364 };
}

function drawOverview(container, edges, inspect, active) {
  const names = Object.keys(groups);
  const group = id => names.find(name => groups[name].includes(id));
  const table = element("table");
  const list = element("div", "pair-list");
  const title = element("h3", "", "Select a count to inspect the connections.");
  const header = table.createTHead().insertRow();
  for (const name of ["From ↓  To →", ...names]) header.append(element("th", "", name));
  const body = table.createTBody();
  for (const from of names) {
    const row = body.insertRow();
    row.append(element("th", "", from));
    for (const to of names) {
      const matches = edges.filter(edge => group(edge.from) === from && group(edge.to) === to);
      const cell = row.insertCell();
      if (!matches.length) {
        cell.textContent = "·";
        continue;
      }
      const name = from + " to " + to;
      const control = action(name + ", " + matches.length, matches.length, () => {
        for (const button of table.querySelectorAll("button")) {
          button.setAttribute("aria-pressed", button === control);
        }
        title.textContent = from + " → " + to;
        list.replaceChildren();
        for (const edge of matches) {
          const entry = action(edge.name, roles[edge.from][0] + " → " + roles[edge.to][0], () => inspect(edge));
          entry.dataset.key = edge.id;
          entry.dataset.kind = edge.kind;
          entry.append(element("span", "", edge.startup ? edge.label : edge.kind));
          list.append(entry);
        }
      });
      cell.append(control);
      if (matches.includes(active)) control.click();
    }
  }
  const matrix = element("div", "matrix");
  matrix.append(table);
  const detail = element("div", "detail");
  detail.append(title, list);
  container.append(matrix, detail);
}
