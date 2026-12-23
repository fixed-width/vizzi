import {participantNames} from './service-map-controls.js';

// Reader decisions are local to the tab and capture. Neither graph facts nor
// saved implementation selections are changed by linking two participants.
export function associations(dialog, button, {systems, current, focus, selected, transport}) {
  const groups = new Map();
  let snapshot, retired = false;
  const active = () => JSON.stringify([systems.active(),systems.selection(),current().id]);

  function update() {
    const {view,id} = current();
    if (snapshot !== view.snapshot) {
      retired = groups.size > 0;
      groups.clear();
      snapshot = view.snapshot;
    }
    button.hidden=!groups.size && id == null;
    const linked=id != null && [...groups.values()].some(g=>g.has(active()));
    button.classList.toggle('linked',linked);
    button.setAttribute('aria-description',linked?'View the links for this service':'Connect entries that represent the same service.');
  }

  function participant() {
    const {view,id,title,method} = current();
    if (id == null) return;
    const node = view.map.nodes[id];
    if (!node.source) return;
    const system = systems.active();
    const selection = systems.selection();
    const config = [method,view.selected.label,view.overlay?.label,selection && 'Variables file selection '+selection].filter(Boolean).join(' · ');
    return {system, selection, id, key:active(), title, config};
  }

  button.onclick = () => {
    const item = participant();
    const heading = element('div','catalog-heading');
    heading.append(element('h2','','Same service on other maps'),action('Close associations','×',()=>dialog.close()));
    const body=element('div','catalog-body');
    const context=element('div','association-context');
    if(item)context.append(element('strong','',item.title),element('small','',item.config));
    else context.textContent='Linked services';
    if(retired)context.append(element('small','','Links from the previous capture expired.'));
    const capture=current().view.snapshot;
    let request;
    dialog.replaceChildren(heading,context,body);
    dialog.onclose=()=>{request?.abort();dialog.replaceChildren();};
    const defaultName=item?.title.split(' · ')[0].slice(0,100);

    function memberRow(member, group, name) {
      const row=element('div','association-member');
      const title=member.title+' · '+member.config;
      const meta=element('div');
      if(member.key===item?.key) {
        const label=member.title===name?'Current':member.title+' · Current';
        meta.append(element('strong','',label),element('small','',member.config));
        const choices=selected(member.id);
        if(choices)meta.append(element('small','','Selected source · '+choices.map(s=>s.entity?s.name+' · '+s.path:s.path).join(', ')));
      } else {
        const open=action('Open '+title,'',()=>{
          dialog.close();
          systems.revisit(member.system,member.selection,()=>focus(member.id),member.destination);
        });
        open.append(element('strong','','Open '+member.title),element('small','',member.config));
        meta.append(open);
      }
      const unlink=action('Unlink '+title,'',()=>{
        group.delete(member.key);
        if(!group.size)groups.delete(name);
        render();
      });
      iconButton(unlink,'unlink','Unlink '+title);
      row.append(meta,unlink);
      return row;
    }

    function link(name,other) {
      const group=groups.get(name)??new Map();
      group.set(item.key,item);
      if(other)group.set(other.key,other);
      groups.set(name,group);
      retired=false;
      render();
      (body.querySelector('.association-member div button')??body.querySelector('button'))?.focus();
    }

    // Read map inventories without activating the destination or changing
    // either map's camera, source choices, or neighbourhood.
    function picker(name,parent) {
      const panel=element('section','association-picker');
      const label=element('h3','','Choose another map');
      const search=element('input');
      search.type='search';
      const list=element('div','association-options');
      const back=action('Choose another map','← Maps',()=>maps());
      const header=element('div','catalog-heading');
      header.append(label,back);
      panel.append(header,search,list);
      parent.append(panel);
      function start(){
        request?.abort();
        request=new AbortController();
        list.textContent='Loading…';
        return request.signal;
      }
      function searchFor(text,fn) {
        search.placeholder=text;
        search.setAttribute('aria-label',text);
        search.value='';
        search.oninput=()=>fn(0);
      }
      function page(offset,total,next,go){
        if(!total)list.append(element('p','catalog-note','No matches'));
        if(!offset && next==null)return;
        const nav=element('div','catalog-actions');
        if(offset)nav.append(pageAction('Previous page','previous',()=>go(offset-64)));
        if(next!=null)nav.append(pageAction('Next page','next',()=>go(next)));
        list.append(nav);
      }
      function maps(){
        label.textContent='Choose another map';
        back.hidden=true;
        searchFor('Find a map',read);
        async function read(offset) {
          const signal=start();
          try {
            const query=new URLSearchParams({snapshot:capture,filter:search.value,offset});
            const result=await transport('/api/architecture/systems?'+query,{signal});
            if(signal.aborted || result.snapshot!==capture)return;
            list.replaceChildren();
            for(const scope of result.items) {
              const variants=[scope,...systems.positions().filter(v=>v.overlay && v.provider===scope.provider && v.scope===scope.scope)];
              for(const {provider,scope:id,label,overlay,overlayLabel} of variants) {
                const destination={provider,scope:id,label,overlay,overlayLabel};
                const system=systems.key(destination);
                if(system===item.system)continue;
                const text=[label,overlayLabel].filter(Boolean).join(' + ');
                const choose=action('Choose map '+text,'',()=>participants(destination,scope.method,system));
                choose.append(element('strong','',text),element('small','',scope.method));
                list.append(choose);
              }
            }
            page(offset,list.childElementCount,result.next,read);
          } catch(error){if(!signal.aborted)list.textContent=error.message;}
        }
        read(0);
      }
      async function participants(destination,method,system){
        const signal=start();
        const {provider,scope,overlay}=destination;
        label.textContent=destination.label;
        back.hidden=false;
        searchFor('Find a service',()=>{});
        search.focus();
        try {
          const query=new URLSearchParams({snapshot:capture,provider,scope,projection:'compact'});
          if(overlay)query.set('overlay',overlay);
          const result=await transport('/api/service-map?'+query,{signal});
          if(signal.aborted)return;
          if(result.snapshot!==capture || result.provider!==provider || result.selected?.id!==scope ||
              (result.overlay?.id??null)!==(overlay??null))throw Error('Map changed. Choose it again.');
          if(result.error)throw Error(result.error);
          const config=[method,destination.label,destination.overlayLabel].filter(Boolean).join(' · ');
          const nodes=result.index?.nodes??{};
          const describe=participantNames(nodes);
          const entries=Object.entries(nodes).map(([id,node])=>{
            const {qualified:title}=describe(node);
            const key=JSON.stringify([system,null,id]);
            return {system,id,key,title,config,destination};
          });
          function show(offset){
            list.replaceChildren();
            const matches=entries.filter(e=>e.title.toLowerCase().includes(search.value.toLowerCase()));
            for(const entry of matches.slice(offset,offset+64)){
              const linked=groups.get(name)?.has(entry.key);
              const choose=action('Link '+entry.title,'',()=>link(name,entry));
              choose.append(element('strong','',entry.title),element('span','',linked?'Linked':'Link'));
              choose.disabled=!!linked;
              list.append(choose);
            }
            page(offset,matches.length,matches.length>offset+64?offset+64:null,show);
          }
          search.oninput=()=>show(0);
          show(0);
        } catch(error){if(!signal.aborted)list.textContent=error.message;}
      }
      maps();
    }

    function render(){
      request?.abort();
      update();
      body.replaceChildren();
      context.hidden=false;
      const existing=[];
      for(const [name,group] of groups){
        if(item && !group.has(item.key)){
          existing.push(action('Link with '+name,'Link with '+name,()=>link(name)));
          continue;
        }
        if(item)context.hidden=true;
        const block=element('section','association');
        const title=element('div','catalog-heading');
        title.append(element('h3','',name),action('Delete link '+name,'Delete link',()=>{
          groups.delete(name);
          render();
        }));
        block.append(title);
        for(const member of group.values())block.append(memberRow(member,group,name));
        if(item)block.append(action('Link another service to '+name,'Link another service',()=>{
          context.hidden=false;
          body.replaceChildren(action('Back to links','← Links',render));
          picker(name,body);
        }));
        body.append(block);
      }
      if(!item){
        if(!groups.size)body.textContent='No links';
        return;
      }
      if(existing.length)body.append(...existing);
      if(!context.hidden) {
        let name=defaultName;
        for(let suffix=2;groups.has(name);suffix++)name=defaultName+' '+suffix;
        picker(name,body);
      }
      // Named sets also support linking entries from temporary configurations.
      const more=element('details','association-more');
      const form=element('form','association-start');
      const input=element('input');
      input.setAttribute('aria-label','Link name');
      input.maxLength=100;
      input.required=true;
      input.value=defaultName;
      form.append(input,element('button','','Create link'));
      form.onsubmit=event=>{
        event.preventDefault();
        const name=input.value.trim();
        if(!name || groups.has(name)){
          input.setCustomValidity(name?'Choose a different name.':'Enter a name.');
          input.reportValidity();
        }else link(name);
      };
      input.oninput=()=>input.setCustomValidity('');
      more.append(element('summary','','Create a named link'),form);
      body.append(more);
    }
    render();
    dialog.showModal();
  };
  function positions() {
    const links = new Map();
    for (const [name,group] of groups) {
      const entries = [...group].filter(([,member])=>member.selection == null);
      if (entries.length) links.set(name,new Map(entries));
    }
    return links;
  }
  function restore(capture,links) {
    snapshot=capture;
    for (const [name,group] of links) groups.set(name,group);
  }
  return {update,positions,restore};
}
