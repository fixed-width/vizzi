// Each search belongs to a specific written address in an open evidence pair.
export function codeSearch(root, { link, view, transport, excerpt, fragments, compose, signal }) {
  root.append(document.getElementById('operations-controls').content.cloneNode(true));
  const form = root.querySelector('form');
  const { client, server, back } = form.elements;
  const status = form.querySelector('small');
  const results = root.querySelector('.code-results');
  const picker = results.querySelector('select');
  const tabs = results.querySelectorAll('button');
  const initial = status.textContent;
  const folders = view.map.source_roots;
  client.value = Object.hasOwn(folders, link.from) ? folders[link.from] : '';
  server.value = Object.hasOwn(folders, link.to) ? folders[link.to] : '';

  let request, preview, matches;
  function cancel() {
    request?.abort();
    preview?.abort();
  }
  signal.addEventListener('abort', cancel, { once: true });

  function restore() {
    cancel();
    if (!results.hidden) compose();
    back.hidden = results.hidden = true;
    status.textContent = initial;
  }
  back.onclick = restore;
  form.oninput = restore;

  function show(which) {
    preview?.abort();
    preview = new AbortController();
    const match = matches[picker.selectedIndex];
    for (const button of tabs) {
      const site = button.dataset.site;
      button.hidden = !match[site];
      button.setAttribute('aria-pressed', site === which);
    }
    const labels = { client: link.from, binding: 'Setting mention', contract: 'RPC contract' };
    const left = match[which];
    fragments.replaceChildren(
      excerpt(labels[which], left.line, left, preview.signal),
      excerpt(link.to, match.server.line, match.server, preview.signal),
    );
    results.querySelector('small').textContent = match.contract
      ? 'Candidate from RPC, service and method names. The setting appears in the caller file. The receiver is unverified.'
      : 'Candidate from HTTP method, literal path and ' +
        (match.binding ? 'setting or field spelling.' : 'literal hostname.') + ' Routing is unverified.';
  }
  picker.onchange = () => show('client');
  for (const button of tabs) button.onclick = () => show(button.dataset.site);

  form.onsubmit = async event => {
    event.preventDefault();
    restore();
    request = new AbortController();
    const { signal: pending } = request;
    const params = new URLSearchParams({
      snapshot: view.snapshot, host: link.to, setting: link.setting,
      from_root: client.value, to_root: server.value,
    });
    status.textContent = 'Checking calls, registrations and protobuf contracts…';
    back.hidden = false;
    try {
      const response = await transport('/api/service-map/code?' + params, { signal: pending });
      if (pending.aborted) return;
      if (response.snapshot !== view.snapshot) throw new Error('The code search belongs to another capture.');
      matches = response.matches;
      const { client: callers, server: handlers, schemas, limited } = response;
      const skipped = callers.skipped + handlers.skipped + schemas.skipped;
      const generated = callers.generated + handlers.generated;
      const partial = callers.partial + handlers.partial + schemas.partial;
      status.textContent = [
        matches.length ? '' : 'No candidates in the scanned source.',
        'Files scanned · client ' + callers.scanned + ' / server ' + handlers.scanned + ' / protobuf ' + schemas.scanned,
        skipped ? skipped + ' skipped' + (generated ? ' (' + generated + ' generated)' : '') : '',
        partial ? partial + ' with syntax errors' : '',
        limited ? 'Result limits reached' : '',
      ].filter(Boolean).join(' · ');
      if (!matches.length) return;
      picker.replaceChildren(...matches.map((match, index) =>
        new Option('Candidate ' + (index + 1) + ' of ' + matches.length + ' · ' + match.operation)));
      results.hidden = false;
      show('client');
    } catch (error) {
      if (!pending.aborted) status.textContent = error.message;
    }
  };
}
