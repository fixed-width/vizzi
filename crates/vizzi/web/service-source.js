// Service navigation uses Browse's existing file/outline inspector. The
// service query limits just the list of eligible source locations.
import {serviceMode,sourceRequest} from './architecture-links.js';
import {fetchRead} from './read-retry.js';

const element=(tag,text='')=>{
  const node=document.createElement(tag);
  node.textContent=text;
  return node;
};
function action(name,run,label=name) {
  const button=element('button',label);
  button.type='button';
  button.setAttribute('aria-label',name);
  button.onclick=run;
  return button;
}
function root(item) {
  return item.file ? {file:item.file,version:item.version,entity:item.entity} : {folder:item.path};
}
export {root as sourceRoot};
const id=item=>item.entity??item.file??'folder:'+item.path;
const label=item=>item.entity ? item.name+' · '+item.path+' · line '+item.line+' · byte '+(item.column+1)
  : item.path==='.'?'Workspace root':item.path;

async function sources(snapshot,query,signal) {
  const response=await fetchRead('/api/architecture/sources',{
    method:'POST',headers:{'Content-Type':'application/json'},body:JSON.stringify({snapshot,...query}),signal,
  });
  if (!response.ok) throw new Error('This location is unavailable for the current source selection.');
  const data=await response.json();
  if (data.snapshot!==snapshot) throw new Error('The source changed. Reopen this service.');
  return data;
}

export async function eligibleLocation(snapshot,site) {
  const page=await sources(snapshot,{kind:site.entity?'declarations':'files',roots:[root(site)]});
  const item=page.items.find(item=>id(item)===id(site));
  if (!item) throw new Error('Choose a source file or declaration for this service.');
  return item;
}

export const sourceTypes={folders:'Folders',files:'Files',targets:'Entry files',declarations:'Declarations'};

export function startServiceSource({read,open,leave,position}) {
  const panel=document.querySelector('.map-panel');
  const scope=element('section');
  scope.id='service-scope';
  scope.setAttribute('aria-label','Service source');
  const title=element('h2','Opening service source…');
  const context=element('small'), choice=element('div'), list=element('div');
  const show=element('label','Show ');
  const types=element('select');
  types.setAttribute('aria-label','Source type');
  types.onchange=()=>switchTo(types.value);
  show.append(types);
  show.className='scope-type';
  const tools=element('div'), message=element('div'), pages=element('div');
  message.setAttribute('role','status');
  const filter=element('input');
  filter.type='search';
  filter.placeholder='Filter by path or name';
  filter.setAttribute('aria-label','Filter service source');
  const support=element('input');
  support.type='checkbox';
  const include=element('label',' Include tests, examples and tools');
  include.prepend(support);
  const whole=action('Show whole repository',toggleRepository);
  const picking=serviceMode==='pick';
  const save=action('Save',commit);
  save.className='save-service';
  const cancel=action('Cancel',leave);
  const addCurrent=action('Add current location',async()=>{
    const current=read();
    if (!current.source || current.snapshot!==subject.snapshot) return;
    try {
      const item=await eligibleLocation(subject.snapshot,{file:current.source.id,version:current.source.version,entity:current.selection.entity??undefined});
      if (read()===current && !draft.some(v=>id(v)===id(item))) change([...draft,item]);
    } catch {message.textContent='Choose an eligible source file or declaration. Deployment metadata cannot be linked as code.';}
  });
  let subject,kind,within,draft=[],baseline,request,committing=false,expanded=false,reader;
  function dirty(){return picking && subject && baseline!==JSON.stringify(draft.map(root));}
  function canLeave(){
    if(committing)return false;
    if(!dirty())return true;
    const dialog=element('dialog');
    dialog.setAttribute('aria-label','Unsaved source changes');
    dialog.append(element('h2','Save source for '+subject.name+'?'),
      action('Keep editing',()=>dialog.close()),action('Discard changes',()=>{
        dialog.close();baseline=JSON.stringify(draft.map(root));leave();
      }),action('Save source',()=>{dialog.close();void commit();}));
    dialog.onclose=()=>dialog.remove();
    document.body.append(dialog);
    dialog.showModal();
    return false;
  }
  const filters=element('div');
  const all=action('All folders',()=>switchTo('folders'));
  filters.append(all,filter,include);
  for (const node of [tools,choice,pages])node.className='scope-controls';
  list.className='scope-results';
  scope.append(title,context,choice,tools,message,show,filters,list,pages);
  panel.prepend(scope);
  panel.classList.add('service-scope');
  function toggleRepository(){
    if(!expanded) {
      const {source,selection}=read();
      reader=source && {file:source.id,version:source.version,entity:selection.entity,position:position()};
    }
    expanded=!expanded;
    panel.classList.toggle('service-scope',!expanded);
    scope.classList.toggle('expanded',expanded);
    const text=expanded ? picking?'Choose from list':'Return to '+subject.name+' source' : 'Show whole repository';
    whole.textContent=text;
    whole.setAttribute('aria-label',text);
    addCurrent.hidden=!expanded;
    for(const node of [show,filters,list,pages]) node.hidden=expanded;
    window.dispatchEvent(new Event('resize'));
    if(!expanded && reader)open(reader,subject.snapshot);
  }
  function switchTo(next,folder){
    within=folder;
    kind=next;
    all.hidden=!folder;
    include.hidden=kind!=='targets';
    filter.value='';
    types.value=kind;
    void load(0);
  }
  async function commit(){
    if(!draft.length || committing)return;
    if(read().snapshot!==subject.snapshot){message.textContent='The capture changed. Keep these choices and review the new source.';return;}
    committing=true;
    save.disabled=true;
    message.textContent='Saving…';
    try {
      await sourceRequest(draft);
      baseline=JSON.stringify(draft.map(root));
      committing=false;
      if(window.parent===window) window.close();
    } catch(error){
      committing=false;save.disabled=false;message.textContent=error.message;
    }
  }
  function change(items){
    if (committing) return;
    if (items.length>16) {message.textContent='Select up to 16 items.';return;}
    draft=items;
    choice.replaceChildren();
    for(const item of draft){
      const chip=element('span');
      chip.append(element('code',label(item)));
      chip.append(action('Remove '+label(item),()=>change(draft.filter(v=>id(v)!==id(item))),'×'));
      choice.append(chip);
    }
    save.disabled=!draft.length;
    for(const row of list.querySelectorAll('[data-id]')) {
      const added=draft.some(v=>id(v)===row.dataset.id);
      row.querySelector('.scope-add').disabled=added;
      row.querySelector('.scope-add').textContent=added?'✓':'+';
    }
    message.textContent=dirty()?'Unsaved changes':'';
  }
  async function load(offset,initial=false){
    request?.abort();
    request=new AbortController();
    const {signal}=request;
    const roots=picking ? (within?[root(within)]:[]) : subject.items.map(root);
    list.replaceChildren();
    pages.replaceChildren();
    try {
      const page=await sources(subject.snapshot,{kind,filter:filter.value.trim(),roots,offset,include_support:support.checked},signal);
      if(signal.aborted)return;
      for(const item of page.items){
        const name=label(item);
        const row=element('div');
        row.dataset.id=id(item);
        const view=action('Open '+name,()=>item.file?open(item,subject.snapshot):switchTo('files',item),name);
        view.className='scope-item';
        view.replaceChildren(element('code',name));
        if(picking) {
          const plus=action('Add '+name,()=>change([...draft,item]),'+');
          plus.className='scope-add';
          row.append(plus);
        }
        row.append(view);
        if(picking)row.append(action('Use only '+name,()=>change([item]),'Use only'));
        list.append(row);
      }
      if(!page.items.length)list.append(element('p','No matching '+sourceTypes[kind].toLowerCase()+'.'));
      else if(picking)change(draft);
      pages.append(element('small',page.matching+(page.matching===1?' match':' matches')+(page.partial || page.unavailable?' · Partial analysis':'')));
      if(offset)pages.append(action('Previous',()=>load(page.previous)));
      if(page.next!=null)pages.append(action('Next',()=>load(page.next)));
      if(initial && page.items.length && !picking)open(page.items[0],subject.snapshot);
      list.scrollTop=0;
    } catch(error){
      if (!signal.aborted) message.textContent=error.message;
    }
  }
  async function start(){
    try{
      subject=await sourceRequest();
      if(subject.snapshot!==read().snapshot || subject.mode!==serviceMode)throw new Error('The service belongs to another capture. Return to the map.');
      const heading=(picking?'Choose source for ':'Source for ')+subject.name;
      title.textContent=heading;
      scope.setAttribute('aria-label',heading);
      context.textContent=subject.config;
      if(picking){
        const initial=subject.preview??subject.declaration;
        if(initial)open(initial,subject.snapshot);
        baseline=JSON.stringify(subject.items.map(root));
        change(subject.items);
        save.textContent='Save for '+subject.name;
        save.setAttribute('aria-label',save.textContent);
        tools.append(save,cancel,addCurrent);
        addCurrent.hidden=true;
        window.addEventListener('beforeunload',event=>{if(dirty()){event.preventDefault();event.returnValue=true;}});
      }
      tools.append(whole);
      for(const [key,text] of Object.entries(sourceTypes)){
        if(!picking && key==='folders')continue;
        types.add(new Option(text,key));
      }
      filter.oninput=support.onchange=()=>load(0);
      kind=picking?'folders':subject.items.every(item=>item.entity)?'declarations':'files';
      all.hidden=include.hidden=true;
      types.value=kind;
      if(picking && subject.editor)toggleRepository();
      await load(0,true);
    } catch(error){scope.replaceChildren(element('p',error.message),action('Back to map',leave));}
  }
  void start();
  return canLeave;
}
