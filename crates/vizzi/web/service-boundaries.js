// Boundary evidence is local to a component selection. A peer index is meaningful
// only against the ordered address occurrences supplied with this request.
export const kinds = {
  command:'Command', public_function:'Public function', handler:'Handler registration',
  subscriber:'Subscription', callback:'Callback registration', hook_contract:'Hook contract',
  hook_implementation:'Hook implementation', registered_target:'Possible registered target',
  call:'Call', network:'Network request',
  publication:'Possible publication', data_access:'Possible data access',
};

const targets = {
  candidate:'Possible target', bound:'Bound target', inline:'Inline callback',
  contract:'Hook contract', implementation:'Implementation', registration:'Registration',
};

const outgoing=['interactions','network','publication','data_access'];
const incoming=['handler','subscriber','callback','hook_contract','hook_implementation','registered_target'];

export function interactionList(evidence,coverage,{read,preview,displayName,addresses,...options},start) {
  let request, fragment;
  const heading=element('div','evidence-heading');
  const picker=element('select');
  picker.setAttribute('aria-label','Filter interactions');
  const body=element('div','component-page');
  const name=item=>item.entity ? displayName(item) : item.spelling || item.path;
  const query=(signal,category,offset=0)=>read(signal,{
    detail:{kind:outgoing.includes(category)?'exits':'entries',category},offset,
  });
  const firstPages=new Map();

  async function load(category,offset=0) {
    request?.abort();
    fragment?.abort();
    request=new AbortController();
    const {signal}=request;
    body.textContent='Reading interactions…';
    try {
      const page=(!offset && firstPages.get(category)) || await query(signal,category,offset);
      if (signal.aborted) return;
      const members=element('div','component-members');
      const items=element('div','component-items');
      const reader=element('div','component-preview');
      const paging=element('div','component-paging');
      paging.append(element('small','',(offset+1)+'–'+(offset+page.items.length)+' of '+page.matching));
      if (offset) paging.append(pageAction('Previous interactions','previous',()=>load(category,page.previous)));
      if (page.next!=null) paging.append(pageAction('Next interactions','next',()=>load(category,page.next)));
      members.append(items,paging);
      body.replaceChildren(members,reader);
      const showSource=(container,item)=>{
        fragment?.abort();
        fragment=new AbortController();
        container.replaceChildren(preview(name(item),item,fragment.signal));
      };
      const exit=outgoing.includes(category);
      function show(entry,i) {
        for (const [n,row] of [...items.children].entries()) row.setAttribute('aria-pressed',n===i);
        reader.replaceChildren();
        reader.scrollTop=0;
        const {group,index}=entry.boundary;
        renderBoundary(reader,entry,{...options,addresses,displayName,showSource,exit,
          follow:choice=>start({kind:exit?'exits':'entries',group,index,choice},exit?'incoming':'outgoing')});
      }
      for (const [i,entry] of page.items.entries()) {
        const item=entry.source;
        const kind=kinds[entry.boundary.kind];
        const label=kind!==name(item) ? kind+' · '+name(item) : kind;
        const owner=exit && entry.boundary.owner;
        const site=item.path+' · line '+item.line+' · byte '+(item.column+1);
        const button=action('Inspect '+label+(owner?' in '+owner:'')+' · '+site,'',()=>show(entry,i));
        const title=element('strong');
        if (owner) title.append(element('code','',owner),' → ');
        else if (kind!==name(item)) title.append(kind+' · ');
        title.append(element('code','',name(item)));
        const location=element('small');
        if (owner) location.append(kind+' · ');
        location.append(element('code','',item.path),' · line '+item.line);
        if (page.items.some(other=>other!==entry && other.source.file===item.file && other.source.line===item.line)) {
          location.append(' · byte '+(item.column+1));
        }
        button.append(title,location);
        items.append(button);
      }
      show(page.items[0],0);
      if (offset) items.firstChild.focus({preventScroll:true});
    } catch (error) {
      if (!signal.aborted) body.textContent=error.message;
    }
  }

  async function open() {
    request=new AbortController();
    const {signal}=request;
    evidence.textContent='Finding service interactions…';
    try {
      // Each filtered page includes counts for all categories on its side.
      const exits=await query(signal,'interactions');
      const entries=await query(signal,'handler');
      if (signal.aborted) return;
      const counts={...exits.categories,...entries.categories};
      const sent=outgoing.filter(key=>counts[key]);
      if (sent.length>1) counts.interactions=exits.matching;
      if (sent.length) firstPages.set(sent.length===1 ? sent[0] : 'interactions',exits);
      firstPages.set('handler',entries);
      const {partial,unavailable,calls_limited,boundaries_limited}=entries.coverage??{};
      coverage.textContent=[partial && 'Some syntax is incomplete.',unavailable && 'Some files lack syntax.',
        calls_limited && 'Some call evidence is missing.',boundaries_limited && 'Some interaction evidence is missing.',
        addresses.length>128 && 'Only the first 128 configured addresses were checked.'].filter(Boolean).join(' ');
      for (const [label,categories] of [['Sends or accesses',outgoing],['Receives or handles',incoming]]) {
        const group=element('optgroup');
        group.label=label;
        for (const category of categories) {
          if (!counts[category]) continue;
          const title=category==='interactions'?'All outgoing':kinds[category];
          group.append(new Option(title+' · '+counts[category],category));
        }
        if (group.children.length) picker.append(group);
      }
      if (!picker.options.length) {
        evidence.textContent='No requests, messages or data access identified. No handlers or subscriptions found in this source.';
        return;
      }
      picker.onchange=()=>load(picker.value);
      if (picker.options.length===1) heading.append(element('strong','',picker.options[0].text));
      else heading.append('Show',picker);
      evidence.replaceChildren(heading,body);
      load(picker.value);
    } catch (error) {
      if (!signal.aborted) evidence.textContent=error.message;
    }
  }
  open();
  return ()=>{request?.abort();fragment?.abort();};
}

function renderBoundary(reader, entry, {addresses,qualifiedName,openPeer,showSource,displayName,follow,relationships,exit}) {
  const {kind,explanation,targets:choices,additional,peers} = entry.boundary;
  reader.append(element('small','boundary-note',explanation));
  const controls = element('div','boundary-actions');
  const preview = element('div');
  let choice;
  const label=exit?'Trace callers':'Trace interactions';
  const trace=action(label,label,()=>follow(choice));
  trace.className='trace-callers';
  controls.append(trace);
  if(relationships && kind==='handler')controls.append(action('Find callers','Find callers',
    ()=>relationships(entry.boundary.operation??entry.source,'callers')));
  if(relationships && ['publication','subscriber'].includes(kind))controls.append(action('Follow channel','Follow channel',
    ()=>relationships(entry.boundary.operation??entry.source,'messages')));
  if (choices.length) {
    if (choices.length > 1) {
      const noun = choices[0].kind === 'implementation' ? 'marked implementations'
        : choices[0].kind === 'contract' ? 'matching contracts' : 'possible targets';
      controls.append(element('strong','', (choices.length + additional) + ' ' + noun));
    }
    const picker = element('select');
    picker.setAttribute('aria-label','Related source');
    picker.add(new Option(kinds[kind] + ' · ' + entry.source.path,'0'));
    for (const [i,choice] of choices.entries()) {
      const item = choice.source;
      const label = [targets[choice.kind],item.entity && displayName(item),item.path,'line ' + item.line].filter(Boolean);
      picker.add(new Option(label.join(' · '),String(i+1)));
    }
    picker.onchange = () => {
      choice=picker.selectedIndex ? picker.selectedIndex-1 : undefined;
      showSource(preview,choices[choice]?.source ?? entry.source);
    };
    controls.append(picker);
    if (additional) controls.append(element('small','',additional + ' more matches. Narrow the selection to inspect them.'));
  } else if (['handler','subscriber','callback'].includes(kind)) {
    controls.append(element('strong','','Unresolved callback in this selection'));
  } else if (kind === 'hook_contract') {
    controls.append(element('strong','','No marked implementation in this selection'));
  }
  for (const index of peers) {
    const link = addresses[index];
    if (!link) continue;
    const name = qualifiedName(link.to) + ' · ' + link.lookup.setting;
    const button = action('Open peer ' + name,'Open peer · ',() => openPeer(link,entry.source));
    button.append(element('code','',qualifiedName(link.to)),' · ',element('code','',link.lookup.setting));
    button.title = link.source.path + ' · line ' + link.source.line;
    controls.append(button);
  }
  if (controls.childElementCount) reader.append(controls);
  reader.append(preview);
  showSource(preview,entry.source);
}
