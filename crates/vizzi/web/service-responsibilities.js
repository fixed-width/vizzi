// Keep reader choices apart from server projections and from implementation
// picks. File and entity IDs identify the scope. Versions are checked on use.
export function responsibilityLibrary(roles = new Map()) {
  return (role, roots, snapshot) => {
    const key = JSON.stringify(roots.map(r=>JSON.stringify([r.folder,r.file,r.entity])).sort());
    const plans = roles.get(role) ?? new Map();
    return {
      get saved(){ return plans.get(key); },
      get earlier(){ return [...plans.values()].reverse().find(p=>p.snapshot!==snapshot); },
      save(groups){
        plans.delete(key);
        if (groups.length) plans.set(key,{snapshot,groups});
        if (plans.size) roles.set(role,plans);
        else roles.delete(role);
      },
    };
  };
}

const identity = item => item.entity ?? item.file;
const coordinate = ({file,version,entity}) => ({file,version,entity});
export function partition(groups) {
  return groups.map(g=>({name:g.name.trim(),shared:g.shared,members:g.members.map(coordinate)}));
}

export function editResponsibilities({snapshot,roots,book,transport,read,preview,displayName,position,commit}) {
  const dialog=document.getElementById('responsibility-editor');
  const lifetime=new AbortController();
  const {signal}=lifetime;
  let draft=[], selected, pending=new Map(), kind='declarations', timer, lookup, source;
  const label=item=>item.entity?displayName(item)+' · '+position(item):item.path;
  function close() {
    lifetime.abort();
    lookup?.abort();
    source?.abort();
    clearTimeout(timer);
    dialog.close();
  }
  const title=element('div','catalog-heading');
  title.append(element('h2','','Edit code groups'),
    action('Cancel code groups','Cancel',close));
  const help=element('p','responsibility-note','Group files or declarations by what they do. This changes only this diagram in this tab.');
  const columns=element('div','responsibility-columns');
  const sidebar=element('section','responsibility-sidebar');
  const groups=element('div','responsibility-list');
  const create=action('New group','+ New group',()=>activate(blank()));
  sidebar.append(element('strong','','Code groups'),groups,create);
  const editor=element('section','responsibility-edit');
  const form=element('div','responsibility-name');
  const name=element('input');
  name.setAttribute('aria-label','Group name');
  name.placeholder='Group name, e.g. Database access';
  const shared=element('input');
  shared.type='checkbox';
  const checkbox=element('label');
  checkbox.append(shared,' Shared code');
  checkbox.title='Mark this group as shared by several parts of the service.';
  const remove=action('Remove group','Remove group',()=>{
    for (const member of selected.members) pending.delete(identity(member));
    draft.splice(draft.indexOf(selected),1);
    activate(draft[0]);
  });
  form.append(name,checkbox,remove);
  const members=element('div','responsibility-members');
  const search=element('input');
  search.type='search';
  search.setAttribute('aria-label','Filter members');
  search.placeholder='Filter by name or path';
  const filters=element('div','responsibility-filters');
  const tabs=['declarations','files'].map(type=>{
    const text=type==='files'?'Files':'Declarations';
    const button=action(text,text,()=>{
      kind=type;
      search.value='';
      load();
    });
    filters.append(button);
    return button;
  });
  filters.append(search);
  const choices=element('div','responsibility-choices');
  const paging=element('div','component-paging');
  const reader=element('div','responsibility-preview');
  editor.append(form,members,filters,choices,paging,reader);
  columns.append(sidebar,editor);
  const footer=element('div','catalog-actions');
  const message=element('small');
  message.setAttribute('role','status');
  const apply=action('Apply to diagram','Apply to diagram',save);
  footer.append(message,apply);
  dialog.replaceChildren(title,help,columns,footer);
  dialog.oncancel=event=>{event.preventDefault();close();};
  dialog.onclose=()=>{if(!dialog.open)dialog.replaceChildren();};
  dialog.showModal();

  function blank(){
    const group={name:'',shared:false,members:[]};
    draft.push(group);
    return group;
  }
  function validate(){
    const names=new Set();
    let error='';
    for (const group of draft){
      const value=group.name.trim();
      if (!value) error='Name the group to get started.';
      else if (new TextEncoder().encode(value).length>128) error='Group names can use up to 128 bytes.';
      else if (names.has(value)) error='Choose distinct group names.';
      else if (!group.members.length) error='Select members or remove empty groups.';
      names.add(value);
    }
    const count=draft.reduce((n,g)=>n+g.members.length,0);
    if(count>256)error='Choose up to 256 explicit members.';
    if(pending.size)error=pending.size+' need review. Confirm changed members or remove missing ones.';
    message.textContent=error || (draft.length?count+' selected · This tab only':'Apply to return to the original map.');
    message.classList.toggle('review-needed',!!pending.size || names.size!==draft.length || count>256);
    apply.disabled=!!error;
    create.disabled=draft.length>=64;
  }
  function renderGroups(){
    groups.replaceChildren();
    for (const group of draft) {
      const text=group.name.trim() || 'Untitled';
      const button=action('Edit '+text,'',()=>activate(group));
      const review=group.members.filter(m=>pending.has(identity(m))).length;
      button.append(element('strong','',text),element('small','',[
        group.shared && 'Shared',group.members.length+' selected',review && review+' need review',
      ].filter(Boolean).join(' · ')));
      button.setAttribute('aria-pressed',selected===group);
      groups.append(button);
    }
    validate();
  }
  function activate(group){
    selected=group;
    renderGroups();
    editor.hidden=!selected;
    if(!group){
      create.focus();
      return;
    }
    name.value=group.name;
    shared.checked=group.shared;
    source?.abort();
    reader.replaceChildren();
    renderMembers();
    search.value='';
    kind='declarations';
    load();
    name.focus();
  }
  name.oninput=()=>{selected.name=name.value;renderGroups();};
  shared.onchange=()=>{selected.shared=shared.checked;renderGroups();};
  function inspect(item){
    source?.abort();
    source=new AbortController();
    reader.replaceChildren(item.encoding==='unsupported'
      ? element('p','','Unsupported encoding. Preview unavailable.')
      : preview(item.entity?displayName(item):item.language,item,source.signal));
  }
  function changed(){
    renderGroups();
    renderMembers();
    sync();
  }
  function renderMembers(){
    members.replaceChildren();
    for (const member of selected.members){
      const id=identity(member);
      const row=element('div','responsibility-member');
      const text=label(member);
      if (pending.has(id)) {
        const current=pending.get(id);
        row.append(element('span','review-needed',(current?'Changed · ':'Missing or outside this selection · ')+text));
        if(current){
          row.append(action('Review '+text,'Review '+label(current),()=>inspect(current)),
            action('Confirm '+text,'Confirm',()=>{
              selected.members[selected.members.indexOf(member)]=current;
              pending.delete(id);
              changed();
            }));
        }
      } else row.append(action('Preview member '+text,text,()=>inspect(member)));
      row.append(action('Remove member '+text,'×',()=>{
        selected.members.splice(selected.members.indexOf(member),1);
        pending.delete(id);
        changed();
      }));
      members.append(row);
    }
    if(!members.childElementCount)members.append(element('small','','Select files or declarations below. A declaration overrides its file’s group.'));
  }

  function whole(item){
    return item.entity || roots.some(r=>r.folder
      ? r.folder==='.' || item.path.startsWith(r.folder+'/')
      : !r.entity && r.file===item.file);
  }
  function sync(){
    const assigned=new Map();
    for(const g of draft)for(const member of g.members)assigned.set(identity(member),g);
    for(const row of choices.children){
      const {item}=row;
      const owner=assigned.get(identity(item));
      row.firstChild.checked=owner===selected;
      row.firstChild.disabled=!whole(item) || pending.has(identity(item));
      row.lastChild.textContent=!whole(item)?'Partial file':pending.has(identity(item))?'Needs review'
        :owner && owner!==selected?'Move from '+owner.name:'';
    }
  }
  async function load(offset=0,delay=0){
    clearTimeout(timer);
    lookup?.abort();
    lookup=new AbortController();
    const {signal}=lookup;
    tabs.forEach((tab,i)=>tab.setAttribute('aria-pressed',(i===0)===(kind==='declarations')));
    choices.replaceChildren();
    paging.textContent='Reading selection…';
    timer=setTimeout(async()=>{
      try{
        const reply=await transport('/api/architecture/sources',{signal,method:'POST',
          headers:{'Content-Type':'application/json'},
          body:JSON.stringify({snapshot,roots,kind,filter:search.value.trim(),offset})});
        if(signal.aborted)return;
        if(reply.snapshot!==snapshot)throw new Error('Members belong to another capture.');
        for(const item of reply.items){
          const text=label(item);
          const row=element('div','responsibility-choice');
          row.item=item;
          const check=element('input');
          check.type='checkbox';
          check.setAttribute('aria-label','Assign '+text);
          check.onchange=()=>{
            for(const group of draft)group.members=group.members.filter(m=>identity(m)!==identity(item));
            if(check.checked)selected.members.push(item);
            changed();
          };
          const show=action('Preview '+text,'',()=>inspect(item));
          show.append(element('code','',item.entity?displayName(item):item.path),
            element('small','',item.entity?item.kind+' · '+position(item):item.language));
          row.append(check,show,element('small'));
          choices.append(row);
        }
        sync();
        choices.scrollTop=0;
        paging.replaceChildren(element('small','',reply.matching?(offset+1)+'–'+(offset+reply.items.length)+' of '+reply.matching:'No matching members.'));
        if(offset)paging.append(pageAction('Previous choices','previous',()=>load(reply.previous)));
        if(reply.next!=null)paging.append(pageAction('Next choices','next',()=>load(reply.next)));
      }catch(error){if(!signal.aborted)paging.textContent=error.message;}
    },delay);
  }
  search.oninput=()=>load(0,150);

  async function start(plan){
    draft=structuredClone(plan?.groups??[]);
    if(plan && (plan.snapshot!==snapshot || plan!==book.saved)){
      columns.inert=true;
      apply.disabled=true;
      message.textContent='Checking previous members against this selection…';
      const members=draft.flatMap(g=>g.members);
      try{
        const data=await read(signal,{by_declaration:false,responsibilities:[],detail:{kind:'review',members:members.map(coordinate)}});
        if(signal.aborted)return;
        if(data.items.length!==members.length)throw new Error('Could not verify the previous choices.');
        for(const [i,item] of members.entries()){
          const current=data.items[i];
          if(!current || current.version!==item.version)pending.set(identity(item),current);
        }
      }catch(error){if(!signal.aborted)message.textContent=error.message;return;}
      columns.inert=false;
    }
    if(!signal.aborted)activate(draft.find(g=>g.members.some(m=>pending.has(identity(m))))??draft[0]??blank());
  }
  if(!book.saved && book.earlier){
    const earlier=action('Review earlier groups','Review earlier groups',()=>{
      earlier.remove();
      source?.abort();
      lookup?.abort();
      clearTimeout(timer);
      start(book.earlier);
    });
    sidebar.append(earlier);
  }
  async function save(){
    apply.disabled=true;
    columns.inert=true;
    message.textContent='Checking assignments…';
    try{
      const data=await read(signal,{by_declaration:false,responsibilities:partition(draft)});
      if(signal.aborted)return;
      book.save(draft);
      close();
      commit(data);
    }catch(error){
      if(signal.aborted)return;
      columns.inert=false;
      message.textContent=error.message;
      apply.disabled=false;
    }
  }
  start(book.saved);
  return close;
}
