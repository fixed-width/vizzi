import { labels as proofLabels, explain, gapName } from '/service-relationships.js';

// Each search belongs to a specific written address in an open evidence pair.
export function codeSearch(root, { link, view, read, callers, showPair, declarations, signal,operations,selected }) {
  root.append(document.getElementById('operations-controls').content.cloneNode(true));
  const form = root.querySelector('form');
  const { client, server, back } = form.elements;
  const status = form.querySelector('small');
  const folders = form.querySelector('details');
  const submit = form.querySelector('[type=submit]');
  const summary = folders.querySelector('summary');
  const results = root.querySelector('.code-results');
  const picker = results.querySelector('select');
  const warning = results.querySelector('.exit-warning');
  const tabs = results.querySelectorAll('[data-site]');
  const save = results.querySelector('.save-hop');
  const proof = results.querySelector('.match-evidence');
  const gaps=element('div','search-gaps');
  form.after(gaps);
  const initial = status.textContent;
  const nodes = view.map.nodes;
  function suggestion(id) {
    const choice=selected(id);
    if (choice?.length===1) return choice[0].file ? choice[0].path.split('/').slice(0,-1).join('/')||'.' : choice[0].path;
    return nodes[id].root ?? '';
  }
  client.value = suggestion(link.from);
  server.value = suggestion(link.to);
  folders.open = !client.value || !server.value;
  function updateFolders() {
    const ready = client.value && server.value;
    summary.textContent = ready ? 'Search folders · ' + client.value + ' → ' + server.value : 'Choose folders';
    status.textContent = ready ? '' : initial;
  }
  updateFolders();
  folders.ontoggle = () => { submit.hidden = !results.hidden && !folders.open; };
  form.addEventListener('invalid',()=>{folders.open=true;},true);

  let request, matches, site, currentSite, showingGap;
  const record=()=>({link,view,client:client.value,server:server.value,matches,index:picker.selectedIndex,
    which:currentSite,status:status.textContent,unmatchedExit:!warning.hidden});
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
    if (!results.hidden || showingGap) declarations();
    showingGap=false;
    back.hidden = results.hidden = true;
    gaps.replaceChildren();
    submit.hidden = false;
    updateFolders();
  }
  back.onclick = () => {site=null;restore();submit.focus();};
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
    const evidence=match.evidence??[];
    proof.replaceChildren();
    for(const [index,item] of evidence.entries()){
      const label=proofLabels[item.kind]??item.kind;
      const id='proof-'+index;
      const button=action(label,label,()=>show(id));
      button.setAttribute('aria-pressed',id===which);
      proof.append(button);
    }
    const item=evidence.find((_,i)=>which==='proof-'+i);
    showPair(item?proofLabels[item.kind]:labels[which],item?.site??match[which],nodes[match.receiver??link.to].label,match.server);
    const upstream=site=>{
      const roots={[link.from]:client.value,[link.to]:server.value};
      if(match.receiver)roots[match.receiver]=match.receiver_root;
      callers({target:match.receiver??link.to,site,roots});
    };
    results.querySelector('.handler-callers').onclick=()=>upstream(match.server);
    const contract=results.querySelector('.contract-callers');
    contract.hidden=!match.contract;
    contract.onclick=()=>upstream(match.contract);
    results.querySelector('.match-details small').textContent = explain(match);
  }
  function present(index,which,unmatchedExit=false) {
    warning.hidden = !unmatchedExit;
    picker.replaceChildren(...matches.map((match, index) =>
      new Option('Possible match ' + (index + 1) + ' of ' + matches.length + ' · ' + match.operation)));
    picker.selectedIndex=index;
    results.hidden = false;
    folders.open = false;
    if (form.contains(document.activeElement)) picker.focus();
    submit.hidden = true;
    if (matchMedia('(max-width:700px)').matches && root.checkVisibility()) root.scrollIntoView({block:'start'});
    summary.textContent = 'Search folders';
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
    const detail={kind:'code',from:link.from,to:link.to,setting:link.lookup.setting,
      site:link.source,from_root:client.value,to_root:server.value};
    status.textContent = 'Checking calls, registrations and protobuf contracts…';
    back.hidden = false;
    try {
      const roots=saved?.receiver_root?{[saved.receiver]:saved.receiver_root}:{};
      const response = await read(view,detail,pending,roots);
      if (pending.aborted) return;
      if (response.snapshot !== view.snapshot) throw new Error('The code search belongs to another capture.');
      matches = response.matches;
      for(const gap of response.gaps??[]){
        const name=gapName(gap.kind)+' · '+gap.site.path+' · line '+gap.site.line;
        gaps.append(action(name,name,()=>{
          showingGap=true;
          results.hidden=true;
          showPair(gapName(gap.kind),gap.site,'Configured address',link.source);
        }));
      }
      const { client: callers, server: handlers, schemas, limited } = response;
      const skipped = callers.skipped + handlers.skipped + schemas.skipped;
      const generated = callers.generated + handlers.generated;
      const partial = callers.partial + handlers.partial + schemas.partial;
      status.textContent = [
        matches.length ? '' : !callers.scanned ? 'No client files scanned. Check the client folder.'
          : !handlers.scanned ? 'No server files scanned. Check the server folder.'
          : 'No matching calls. Check the folders or try another address.',
        'Files scanned · client ' + callers.scanned + ' / server ' + handlers.scanned + ' / protobuf ' + schemas.scanned,
        skipped ? skipped + ' skipped' + (generated ? ' (' + generated + ' generated)' : '') : '',
        partial ? partial + ' with syntax errors' : '',
        limited ? 'Result limits reached' : '',
      ].filter(Boolean).join(' · ');
      if(saved) {
        const sameContract=match=>saved.contract==null ? match.contract==null :
          operations.sameSite(saved.contract,match.contract);
        const candidates=matches.filter(match=>match.operation===saved.operation && match.receiver===saved.receiver &&
          operations.sameSite(match.client,saved.left) && operations.sameSite(match.server,saved.right) &&
          sameContract(match) && (saved.proof ? match.evidence?.some(item=>item.kind===saved.proof.kind &&
            operations.sameSite(item.site,saved.proof.site)) : match[saved.which]));
        if(saved.proof && candidates.length===1)saved.which='proof-'+candidates[0].evidence.findIndex(item=>
          item.kind===saved.proof.kind && operations.sameSite(item.site,saved.proof.site));
        if(candidates.length===1)present(matches.indexOf(candidates[0]),saved.which,saved.unmatchedExit);
        else if(candidates.length)status.textContent='The previous code candidate is ambiguous. Choose Find matching calls again.';
        else status.textContent='The previous code candidate changed or is missing. Choose Find matching calls again.';
        return;
      }
      if (!matches.length) { folders.open = true; return; }
      const index=site ? matches.findIndex(match=>operations.sameSite(site,match.client)) : 0;
      present(Math.max(0,index),'client',index<0);
    } catch (error) {
      if (!pending.aborted) status.textContent = error.message;
    }
  };
  return {
    bookmark(){
      if(results.hidden)return;
      const match=matches[picker.selectedIndex];
      return {operation:match.operation,receiver:match.receiver,receiver_root:match.receiver_root,
        left:match.client,right:match.server,contract:match.contract,which:currentSite,unmatchedExit:!warning.hidden,
        proof:match.evidence?.find((_,i)=>currentSite==='proof-'+i),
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
      present(hop.index,hop.which,hop.unmatchedExit);
    },
    fromSite(source){
      restore();
      site=source;
      client.value=suggestion(link.from)||client.value;
      updateFolders();
      status.textContent='Search from '+source.path+' · line '+source.line+'. Check both folders.';
    },
  };
}
