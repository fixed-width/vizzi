// A group partitions the visible IDs for counting only. It never replaces a
// participant in a pair, a neighbourhood or an operation.
export function partition(nodes,ids,custom,basis) {
  const groups=new Map();
  const byId=Object.create(null);
  for(const id of ids) {
    const own=custom.get(id);
    const context=basis && nodes[id].context;
    const source=own?'Reader group':context?basis:'';
    const name=own || context || 'Ungrouped';
    const key=JSON.stringify([source,name]);
    if(!groups.has(key))groups.set(key,{key,source,name,members:[]});
    groups.get(key).members.push(id);
  }
  const list=[...groups.values()];
  for(const [i,g] of list.entries()){
    g.label=g.source===basis ? basis+' · '+g.name : g.name;
    for(const id of g.members)byId[id]=i;
  }
  return {list,byId};
}

// Group names belong to this root and configuration. A capture change may
// remove participants, so only restore assignments present in this projection.
export function readerGroups(view, temporary) {
  const key='vizzi.architecture.groups.v1.'+JSON.stringify([
    view.workspace,view.provider,view.selected.id,view.overlay?.id,
  ]);
  const limit=512*1024;
  return {
    load() {
      if(temporary)return;
      try {
        const text=localStorage.getItem(key);
        if(!text || text.length>limit)return;
        const entries=JSON.parse(text);
        if(!Array.isArray(entries) || entries.length>4096)return;
        return new Map(entries.filter(item=>Array.isArray(item) && item.length===2 &&
          Object.hasOwn(view.map.nodes,item[0]) && typeof item[1]==='string' && item[1].length<=80));
      } catch { return; }
    },
    save(groups) {
      if(temporary)return false;
      try {
        const text=JSON.stringify([...groups]);
        if(text.length>limit)return false;
        if(groups.size)localStorage.setItem(key,text);
        else localStorage.removeItem(key);
        return true;
      } catch { return false; }
    },
  };
}

function pager(parent,count,offset,step,go) {
  if(count<=step)return;
  const bar=element('div','catalog-actions');
  bar.append(element('small','',(offset+1)+'–'+Math.min(count,offset+step)+' of '+count));
  if(offset)bar.append(pageAction('Previous page','previous',()=>go(offset-step)));
  if(offset+step<count)bar.append(pageAction('Next page','next',()=>go(offset+step)));
  parent.append(bar);
}

function editor(custom,name,roles,save,signal) {
  if(signal.aborted)return;
  const dialog=document.getElementById('group-editor');
  const title=element('h2','',name?'Edit group':'New group');
  const label=element('label','','Group name');
  const input=element('input');
  input.maxLength=80;
  input.value=name??'';
  label.append(input);
  const search=element('input');
  search.type='search';
  search.placeholder='Find members';
  search.setAttribute('aria-label','Find members');
  const list=element('div','catalog-body');
  const selected=new Set([...custom].filter(([,group])=>group===name).map(([id])=>id));
  const status=element('small');
  const bar=element('div','catalog-actions');
  function commit(value) {
    const next=new Map([...custom].filter(([,group])=>group!==name));
    if(value)for(const id of selected)next.set(id,value);
    dialog.close();
    save(next);
  }
  const apply=action('Save group','Save group',()=>commit(input.value.trim()));
  function validate(){
    const value=input.value.trim();
    const reserved=value==='Ungrouped' || (value!==name && [...custom.values()].includes(value));
    apply.disabled=reserved || !value || !selected.size;
    status.textContent=reserved?'Choose another group name.':selected.size+' selected · A member can belong to one reader group.';
  }
  function render(offset=0){
    const matches=Object.keys(roles).filter(id=>roles[id].qualified.toLowerCase().includes(search.value.toLowerCase()));
    list.replaceChildren();
    for(const id of matches.slice(offset,offset+64)) {
      const row=element('label','member-option');
      const checkbox=element('input');
      checkbox.type='checkbox';
      checkbox.checked=selected.has(id);
      checkbox.setAttribute('aria-label',roles[id].qualified);
      checkbox.onchange=()=>{if(checkbox.checked)selected.add(id);else selected.delete(id);validate();};
      row.append(checkbox,element('span','',roles[id].qualified));
      if(custom.has(id))row.append(element('small','',custom.get(id)));
      list.append(row);
    }
    pager(list,matches.length,offset,64,render);
    list.scrollTop=0;
  }
  search.oninput=()=>render();
  input.oninput=validate;
  bar.append(action('Cancel','Cancel',()=>dialog.close()));
  if(name)bar.append(action('Remove group','Remove group',()=>commit(null)));
  bar.append(apply);
  dialog.replaceChildren(title,label,search,list,status,bar);
  const dismiss=()=>dialog.close();
  signal.addEventListener('abort',dismiss,{once:true});
  dialog.onclose=()=>{
    signal.removeEventListener('abort',dismiss);
    dialog.replaceChildren();
  };
  render();
  validate();
  dialog.showModal();
  input.focus();
}

function pairRows(container,items,roles,inspect,navigate) {
  for(const pair of items) {
    const from=roles[pair.from].qualified, to=roles[pair.to].qualified;
    const row=element('div','system-pair');
    const button=action(from+' to '+to,'',()=>inspect(pair));
    button.append(element('strong','',pair.from===pair.to ? 'Within '+from : from+' → '+to),element('small','',pair.count+' reference'+(pair.count===1?'':'s')));
    button.dataset.key=JSON.stringify([pair.from,pair.to]);
    row.append(button);
    if(navigate) {
      const other=pair.from===navigate.id?pair.to:pair.from;
      row.append(action('Explore '+roles[other].qualified,'Explore',()=>navigate.focus(other)));
    }
    container.append(row);
  }
}

export async function drawGroups(graph,{nodes,ids,custom,basis,roles,state,save,focus,inspect,highlight,markSource,read,signal}) {
  const {list,byId}=partition(nodes,ids,custom,basis);
  const bar=element('div','catalog-heading');
  bar.append(element('h2','',list.length===1 && !list[0].source ? 'Group this map' : list.length+' group'+(list.length===1?'':'s')),action('New group','New group',()=>editor(custom,null,roles,save,signal)));
  const grid=element('div','group-grid');
  const members=element('section','group-members');
  const links=element('section','group-links');
  grid.append(members,links);
  graph.append(bar,element('p','catalog-note','Expand a group to see its members. Select a connection to see which members are linked.'),grid);
  function showMembers(offset) {
    state.groupOffset=offset;
    members.replaceChildren();
    for(const group of list.slice(offset,offset+32)) {
      const item=element('details','group-block');
      const header=element('summary');
      const count=group.members.length;
      const source=group.source==='Reader group'?'Reader group · ':'';
      header.append(element('strong','',group.label),element('small','',source+count+' member'+(count===1?'':'s')));
      const children=element('div');
      function expand(start=state.memberOffsets?.[group.key]??0) {
        if(start>=count)start=0;
        state.memberOffsets={...state.memberOffsets,[group.key]:start};
        children.replaceChildren();
        for(const id of group.members.slice(start,start+32)){
          const label=roles[id].qualified;
          const button=action('Explore '+label,label,()=>focus(id));
          button.dataset.service=id;
          markSource(button);
          children.append(button);
        }
        pager(children,group.members.length,start,32,expand);
      }
      item.append(header);
      if(group.source==='Reader group'){
        const edit=action('Edit '+group.name,'Edit',()=>editor(custom,group.name,roles,save,signal));
        item.append(edit);
      }
      item.append(children);
      item.open=state.openGroups?.includes(group.key)??false;
      if(item.open)expand();
      item.ontoggle=()=>{
        if(signal.aborted || !item.isConnected)return;
        const open=new Set(state.openGroups);
        if(item.open){
          open.add(group.key);
          if(!children.childElementCount)expand();
        }else open.delete(group.key);
        state.openGroups=[...open];
      };
      members.append(item);
    }
    pager(members,list.length,offset,32,showMembers);
  }
  showMembers((state.groupOffset??0)<list.length?state.groupOffset??0:0);
  let page;
  async function connections(between,offset=0) {
    const id=page=Symbol();
    state.between=between?.map(i=>list[i].key);
    state.connections=offset;
    links.replaceChildren();
    if(between){
      links.append(action('Group connections','← Group connections',()=>connections()),
        element('h3','',between.map(i=>list[i].label).join(' → ')));
    } else links.append(element('h3','','Group connections'));
    const status=element('p','catalog-note','Reading connections…');
    links.append(status);
    try{
      const data=await read({kind:between?'pairs':'groups',groups:byId,between,offset},signal);
      if(signal.aborted || page!==id)return;
      if(offset && !data.items.length)return connections(between);
      if(!data.total){status.textContent='No matching connections.';return;}
      status.remove();
      if(between){
        pairRows(links,data.items,roles,inspect);
        highlight();
      }
      else for(const pair of data.items){
        const from=list[pair.from].label,to=list[pair.to].label;
        const button=action(from+' to '+to,'',()=>connections([pair.from,pair.to]));
        button.append(element('strong','',pair.from===pair.to ? 'Within '+from : from+' → '+to),
          element('small','',pair.pairs+' connection'+(pair.pairs===1?'':'s')+' · '+pair.count+' reference'+(pair.count===1?'':'s')));
        links.append(button);
      }
      pager(links,data.total,offset,64,next=>connections(between,next));
    }catch(error){if(!signal.aborted && page===id)status.textContent=error.message;}
  }
  const between=state.between?.map(key=>list.findIndex(g=>g.key===key));
  await connections(between?.includes(-1)?undefined:between,state.connections);
}

export async function drawIndex(graph,{view,ids,roles,overview,focus,focusId,inspect,highlight,markSource,read,signal,state,details,direction,filter}) {
  const heading=element('h2');
  const body=element('section','index-list');
  graph.append(heading,body);
  if(overview && filter==='all'){
    const count=id=>view.index.nodes[id].connections;
    ids=ids.toSorted((a,b)=>count(b)-count(a));
    heading.textContent='Most connected first';
    function render(offset){
      state.offset=offset;
      body.replaceChildren();
      for (const id of ids.slice(offset,offset+64)) {
        const node=view.index.nodes[id];
        const button=action('Explore '+roles[id].qualified,'',()=>focus(id));
        button.dataset.service=id;
        markSource(button);
        button.append(element('strong','',roles[id].qualified),element('small','',(node.layer ? roles[id].detail+' · ' : '')+node.incoming+' incoming · '+node.outgoing+' outgoing references'));
        body.append(button);
      }
      pager(body,ids.length,offset,64,render);
      graph.scrollTop=0;
    }
    render((state.offset??0)<ids.length?state.offset??0:0);
    return;
  }
  let request;
  async function neighbours(offset) {
    state.offset=offset;
    const current=request=Symbol();
    heading.textContent=overview?'Connections':roles[focusId].qualified;
    body.textContent='Reading neighbours…';
    try{
      const data=await read({kind:'pairs',focus:overview?undefined:focusId,direction:overview?'both':direction,offset},signal);
      if(signal.aborted || request!==current)return;
      if(offset && !data.items.length)return neighbours(0);
      if(data.node)details(data.node);
      heading.textContent+=' · '+data.total+' connection'+(data.total===1?'':'s');
      body.textContent=data.total?'':'No matching connections.';
      pairRows(body,data.items,roles,inspect,overview?null:{id:focusId,focus});
      highlight();
      pager(body,data.total,offset,64,neighbours);
      graph.scrollTop=0;
    }catch(error){if(!signal.aborted && request===current)body.textContent=error.message;}
  }
  await neighbours(state.offset??0);
}
