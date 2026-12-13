// Each search belongs to a specific written address in an open evidence pair.
export function codeSearch(root, { link, view, transport, showPair, declarations, signal,operations,selected }) {
  root.append(document.getElementById('operations-controls').content.cloneNode(true));
  const form = root.querySelector('form');
  const { client, server, back } = form.elements;
  const status = form.querySelector('small');
  const results = root.querySelector('.code-results');
  const picker = results.querySelector('select');
  const tabs = results.querySelectorAll('[data-site]');
  const save = results.querySelector('.save-hop');
  const initial = status.textContent;
  const nodes = view.map.nodes;
  function suggestion(id) {
    const choice=selected(id);
    if (choice?.length===1) return choice[0].file ? choice[0].path.split('/').slice(0,-1).join('/')||'.' : choice[0].path;
    return nodes[id].root ?? '';
  }
  client.value = suggestion(link.from);
  server.value = suggestion(link.to);

  let request, matches, site, currentSite;
  const record=()=>({link,view,client:client.value,server:server.value,matches,index:picker.selectedIndex,
    which:currentSite,status:status.textContent});
  if(view.index)save.hidden=true;
  else operations.register(save,link,signal);
  save.onclick=()=>operations.save(record());
  results.querySelector('.trace-client').onclick=()=>operations.trace(record(),'client');
  results.querySelector('.trace-handler').onclick=()=>operations.trace(record(),'server');
  function cancel() {
    request?.abort();
  }
  signal.addEventListener('abort', cancel, { once: true });

  function restore() {
    cancel();
    if (!results.hidden) declarations();
    back.hidden = results.hidden = true;
    status.textContent = initial;
  }
  back.onclick = () => {site=null;restore();};
  form.oninput = restore;

  function show(which) {
    currentSite=which;
    const match = matches[picker.selectedIndex];
    for (const button of tabs) {
      const site = button.dataset.site;
      button.hidden = !match[site];
      button.setAttribute('aria-pressed', site === which);
    }
    const labels = { client: nodes[link.from].label, binding: 'Setting mention', contract: 'RPC contract' };
    showPair(labels[which], match[which], nodes[link.to].label, match.server);
    results.querySelector('small').textContent = match.contract
      ? 'Candidate from RPC, service and method names. The setting appears in the caller file. The receiver is unverified.'
      : 'Candidate from HTTP method, literal path and ' +
        (match.binding ? 'setting or field spelling.' : 'literal hostname.') + ' Routing is unverified.';
  }
  function present(index,which) {
    picker.replaceChildren(...matches.map((match, index) =>
      new Option('Candidate ' + (index + 1) + ' of ' + matches.length + ' · ' + match.operation)));
    picker.selectedIndex=index;
    results.hidden = false;
    back.hidden = false;
    show(which);
  }
  picker.onchange = () => show('client');
  for (const button of tabs) button.onclick = () => show(button.dataset.site);

  form.onsubmit = event => {event.preventDefault();void search();};
  async function search(saved) {
    restore();
    request = new AbortController();
    const { signal: pending } = request;
    const params = new URLSearchParams({
      snapshot: view.snapshot, host: link.lookup.host, setting: link.lookup.setting,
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
      if(saved) {
        const sameContract=match=>saved.contract==null ? match.contract==null :
          operations.sameSite(saved.contract,match.contract);
        const candidates=matches.filter(match=>match.operation===saved.operation &&
          operations.sameSite(match.client,saved.left) && operations.sameSite(match.server,saved.right) &&
          sameContract(match) && match[saved.which]);
        if(candidates.length===1)present(matches.indexOf(candidates[0]),saved.which);
        else if(candidates.length)status.textContent='The previous code candidate is ambiguous. Run Find code to choose again.';
        else status.textContent='The previous code candidate changed or is missing. Run Find code to choose again.';
        return;
      }
      if (!matches.length) return;
      const index=site ? matches.findIndex(match=>operations.sameSite(site,match.client)) : 0;
      if(index<0)status.textContent='Gap · No candidate at the selected exit. Other matches in the folders are shown.';
      present(Math.max(0,index),'client');
    } catch (error) {
      if (!pending.aborted) status.textContent = error.message;
    }
  };
  return {
    bookmark(){
      if(results.hidden)return;
      const match=matches[picker.selectedIndex];
      return {operation:match.operation,left:match.client,right:match.server,contract:match.contract,which:currentSite,
        client:client.value,server:server.value};
    },
    recheck(saved){
      client.value=saved.client;
      server.value=saved.server;
      void search(saved);
    },
    resume(hop){
      cancel();
      client.value=hop.client;
      server.value=hop.server;
      matches=hop.matches;
      site=null;
      status.textContent=hop.status;
      present(hop.index,hop.which);
    },
    fromSite(source){
      restore();
      site=source;
      client.value=suggestion(link.from)||client.value;
      status.textContent='Find code for '+source.path+' · line '+source.line+'. Check both folders.';
    },
  };
}
