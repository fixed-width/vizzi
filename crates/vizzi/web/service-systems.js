// Keep only navigation and source coordinates in this tab. A File is owned
// by the active map alone, and never by a saved configuration.
export function systemPicker(dialog,{current,transport,activate,browse,latest,preview}) {
  const choices=dialog.querySelector('#map-choices');
  const provider=choices.querySelector('select');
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
  function revisit(id,original,after,destination) {
    if (active===id && selection===original) return after();
    const item=visits.get(id)??destination;
    if(!item || key(item)!==id)return;
    if(item.needs)return show(item,after);
    const view=current();
    activate(view,item).then(()=>{
      if(active===id && current().snapshot===view.snapshot)after();
    });
  }
  function show(destination,after) {
    const view=current();
    provider.replaceChildren(new Option('All methods',''), ...view.providers.map(item=>new Option(item.label,item.id)));
    provider.disabled=false;
    const heading=element('div','catalog-heading');
    const title=element('h2','','Switch map');
    heading.append(title,action('Close systems','×',()=>dialog.close()));
    const search=element('input');
    search.type='search';
    search.placeholder='Find a map by path…';
    search.setAttribute('aria-label','Find system');
    const body=element('div','catalog-body');
    const nav=element('div','catalog-actions');
    const reader=element('section','system-preview');
    reader.setAttribute('aria-label','File preview');
    let reading;
    dialog.replaceChildren(heading,choices,search,body,reader,nav);
    dialog.onclose=()=>{
      request?.abort();
      reading?.abort();
      provider.onchange=null;
      provider.value=current().provider;
      dialog.replaceChildren(choices);
    };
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
      const count=scope.inputs+' file'+(scope.inputs===1?'':'s');
      block.append(element('small','',scope.method+' · '+status),open,
        action('Inputs for '+scope.label,count,()=>load(0,scope)));
      if(key(scope)===active)open.setAttribute('aria-current','true');
      for(const item of configurations.filter(v=>v.overlay || v.needs)){
        const text=[item.overlayLabel && 'Overlay · '+item.overlayLabel,item.needs && 'Variables required · '+item.token,item.failed && 'Could not load'].filter(Boolean).join(' · ');
        const option=action('Reopen '+item.label+' · '+text,text,()=>choose(item));
        if (key(item)===active)option.setAttribute('aria-current','true');
        block.append(option);
      }
      return block;
    }
    async function load(offset,scope) {
      request?.abort();
      reading?.abort();
      reader.replaceChildren();
      request=new AbortController();
      const {signal}=request;
      choices.hidden=search.hidden=!!scope;
      if(!scope)index=offset;
      title.textContent=scope?'Files · '+scope.label:'Switch map';
      const query=new URLSearchParams({snapshot:view.snapshot,offset});
      if(scope) {
        query.set('provider',scope.provider);
        query.set('scope',scope.scope);
      } else {
        if(provider.value)query.set('provider',provider.value);
        query.set('filter',search.value);
      }
      body.textContent='Loading inventory…';
      nav.replaceChildren();
      if(scope)nav.append(
        action('All systems','← Maps',()=>load(index)),
        action('Open system '+scope.label,'Open map',()=>choose(scope)),
      );
      try {
        const result=await transport('/api/architecture/systems?'+query,{signal});
        if(signal.aborted || current()!==view)return;
        if(result.snapshot!==view.snapshot || (scope && (result.provider!==scope.provider || result.scope!==scope.scope)))
          throw new Error('Inventory belongs to another system or capture.');
        body.replaceChildren(...result.items.map(item=>{
          if (!scope) return row(item);
          const line=element('div','system-input');
          const show = action('Preview '+item.path,'Preview',()=>{
            reading?.abort();
            reading=new AbortController();
            reader.replaceChildren(preview(item.path,{...item,line:1},reading.signal));
            for(const button of body.querySelectorAll('button'))button.setAttribute('aria-pressed',button===show);
          });
          line.append(browse(item.path,1,item),element('span','old-input',item.path),show);
          return line;
        }));
        if (scope && result.total===1) body.querySelector('button')?.click();
        if (scope && latest() !== view.snapshot) body.prepend(element('p','catalog-note','Refresh the map to open these files in Browse.'));
        if(!result.items.length)body.textContent='No matching systems.';
        nav.append(element('small','',result.total?(offset+1)+'–'+(offset+result.items.length)+' of '+result.total:'0 systems'));
        if(offset)nav.append(pageAction('Previous page','previous',()=>load(Math.max(0,offset-64),scope)));
        if(result.next!=null)nav.append(pageAction('Next page','next',()=>load(result.next,scope)));
        body.scrollTop=0;
      }catch(error){if(!signal.aborted)body.textContent=error.message;}
    }
    search.oninput=provider.onchange=()=>load(0);
    if(destination)choose(destination);
    else load(0);
  }
  function positions() {
    return [...visits.values()].filter(item=>!item.needs && item.place && key(item)!==active);
  }
  function restore(items) {
    for (const item of items) visits.set(key(item),item);
  }
  return {show:()=>show(),remember,previous,revisit,positions,restore,key,active:()=>active,selection:()=>selection};
}
