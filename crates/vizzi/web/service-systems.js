// Keep only navigation and source coordinates in this tab. A File is owned
// by the active map alone, and never by a saved configuration.
export function systemPicker(dialog,{current,transport,activate}) {
  const choices=dialog.querySelector('#map-choices');
  const visits=new Map();
  // A visit can restore navigation with a replacement file. Reader
  // associations require the exact file selection that created them.
  const configurations=new WeakMap();
  const selections=new WeakMap();
  let selection, selectionSerial=0;
  let active, request, serial=0;
  const key=({provider,scope,overlay,token})=>JSON.stringify([provider,scope,overlay??null,token??null]);
  function identity(view,bindings) {
    if(bindings && !configurations.has(bindings))configurations.set(bindings,++serial);
    return {provider:view.provider,scope:view.selected.id,overlay:view.overlay?.id,token:configurations.get(bindings)};
  }
  function remember(view,bindings,place) {
    if(bindings && !selections.has(bindings))selections.set(bindings,++selectionSerial);
    selection=selections.get(bindings);
    if(!view?.selected){active=null;return;}
    const item={...identity(view,bindings),label:view.selected.label,
      overlayLabel:view.overlay?.label,needs:!!bindings,failed:!!view.error};
    active=key(item);
    visits.set(active,{...item,place});
  }
  function previous(view,bindings) {
    return view.selected && visits.get(key(identity(view,bindings)))?.place;
  }

  // Navigation stores only the visit identifier. Reopening temporary
  // configurations goes through the same file chooser as the systems list.
  function revisit(id,original,after) {
    if (active===id && selection===original) return after();
    const item=visits.get(id);
    if(item)show(item,after);
  }
  function show(destination,after) {
    const view=current();
    const heading=element('div','catalog-heading');
    const title=element('h2','','Switch map');
    heading.append(title,action('Close systems','Close',()=>dialog.close()));
    const search=element('input');
    search.type='search';
    search.placeholder='Find a map by path or method…';
    search.setAttribute('aria-label','Find system');
    const body=element('div','catalog-body');
    const nav=element('div','catalog-actions');
    dialog.replaceChildren(heading,choices,search,body,nav);
    dialog.onclose=()=>{ request?.abort();dialog.replaceChildren(choices); };
    dialog.showModal();
    search.focus();
    let index=0;
    function choose(item) {
      if(key(item)===active && !destination) return dialog.close();
      const go=file=>{
        if(file)configurations.set(file,item.token);
        dialog.close();
        activate(view,item,file).then(()=>{
          if(key(item)===active && item===destination && current().snapshot===view.snapshot) after();
        });
      };
      if(!item.needs)return go();
      choices.hidden=search.hidden=true;
      const label=element('label','','Variables file for '+item.label);
      const file=element('input');
      file.type='file';
      label.append(file);
      body.replaceChildren(element('p','','This configuration used temporary variables. Select the file again to reopen it. Associations require a new choice for each file selection.'),label);
      const apply=action('Reopen configuration','Reopen configuration',()=>go(file.files[0]));
      apply.disabled=true;
      file.onchange=()=>{apply.disabled=!file.files.length;};
      nav.replaceChildren(action('All systems','All systems',()=>load(index)),apply);
      file.focus();
    }
    function row(scope) {
      const block=element('section','system-row');
      const configurations=[...visits.values()].filter(v=>v.scope===scope.scope && v.provider===scope.provider);
      const base=visits.get(key(scope));
      const status=configurations.some(v=>key(v)===active)?'Active':!configurations.length?'Unexplored':base?.failed?'Could not load':'Explored';
      const open=action('Open system '+scope.label,scope.label,()=>choose(scope));
      const count=scope.inputs+' input'+(scope.inputs===1?'':'s');
      block.append(element('small','',scope.method+' · '+status),open,
        action('Inputs for '+scope.label,count,()=>load(0,scope)));
      if(key(scope)===active)open.setAttribute('aria-current','true');
      for(const item of configurations.filter(v=>v.overlay || v.needs)){
        const text=[item.overlayLabel,item.needs && 'Variables required · '+item.token,item.failed && 'Could not load'].filter(Boolean).join(' · ');
        const option=action('Reopen '+item.label+' · '+text,text,()=>choose(item));
        if (key(item)===active)option.setAttribute('aria-current','true');
        block.append(option);
      }
      return block;
    }
    async function load(offset,scope) {
      request?.abort();
      request=new AbortController();
      const {signal}=request;
      choices.hidden=search.hidden=!!scope;
      if(!scope)index=offset;
      title.textContent=scope?'Inputs · '+scope.label:'Switch map';
      const query=new URLSearchParams({snapshot:view.snapshot,offset});
      if(scope) {
        query.set('provider',scope.provider);
        query.set('scope',scope.scope);
      } else query.set('filter',search.value);
      body.textContent='Loading inventory…';
      nav.replaceChildren();
      if(scope)nav.append(action('All systems','All systems',()=>load(index)));
      try {
        const result=await transport('/api/architecture/systems?'+query,{signal});
        if(signal.aborted || current()!==view)return;
        if(result.snapshot!==view.snapshot || (scope && (result.provider!==scope.provider || result.scope!==scope.scope)))
          throw new Error('Inventory belongs to another system or capture.');
        body.replaceChildren(...result.items.map(item=>scope?element('p','system-input',item.path):row(item)));
        if(!result.items.length)body.textContent='No matching systems.';
        nav.append(element('small','',result.total?(offset+1)+'–'+(offset+result.items.length)+' of '+result.total:'0 systems'));
        if(offset)nav.append(action('Previous page','Previous',()=>load(Math.max(0,offset-64),scope)));
        if(result.next!=null)nav.append(action('Next page','Next',()=>load(result.next,scope)));
        body.scrollTop=0;
      }catch(error){if(!signal.aborted)body.textContent=error.message;}
    }
    search.oninput=()=>load(0);
    if(destination)choose(destination);
    else load(0);
  }
  return {show:()=>show(),remember,previous,revisit,active:()=>active,selection:()=>selection};
}
