// Associations live in the Architecture tab that owns the selection. Only
// captured coordinates and presentation labels cross a same-origin channel.
import { deliveryId } from '/workspace-delivery.mjs';

const channel = typeof BroadcastChannel === 'function' ? new BroadcastChannel('vizzi-architecture-v1') : null;
const tab = deliveryId();
const initial = new URLSearchParams(location.hash.slice(1));
const origin = initial.get('architecture');
const visit = initial.get('visit');
const departures = new Map();
const sourceLinks = new WeakMap();
const inlineKey='vizzi.architecture.picker.v1';
export const serviceMode = initial.get('service-source');
const embedded=window.parent!==window;
// Keep the return address independent of the view currently showing the source.
const pickerReturn=embedded && (serviceMode==='pick' ? visit : initial.get('picker-return'));

// One map may send several tabs to different positions. Only the live
// owner retains the checkpoints. A temporary configuration has a local ID.
function remember(id,record) {
  if (departures.size>=24) departures.delete(departures.keys().next().value);
  departures.set(id,record);
}

function address(link,name) {
  const id=deliveryId();
  const url=new URL(link.href);
  const params=new URLSearchParams(url.hash.slice(1));
  params.set('visit',id);
  if(name) params.set('return-to',name);
  url.hash=params.toString();
  link.href=url.href;
  return id;
}

export function departure(link,position,name,subject) {
  const id=address(link,name);
  if (embedded) {
    if(subject) sessionStorage.setItem(inlineKey,JSON.stringify({id,subject}));
  } else remember(id,{position,subject});
}

// Native new tabs can request an href without dispatching a click. Give
// each live link an address without evicting a saved position on every render.
export function sourceAddress(link,name,capture) {
  if (embedded) return;
  link.dataset.sourceVisit=address(link,name);
  sourceLinks.set(link,capture);
}

function sourceDeparture(id) {
  if (!departures.has(id)) {
    const link=[...document.querySelectorAll('a[data-source-visit]')].find(link=>link.dataset.sourceVisit===id);
    const record=sourceLinks.get(link)?.();
    if (record) remember(id,record);
  }
  return departures.get(id);
}

export function carryArchitecture(params) {
  if(pickerReturn)params.set('picker-return',pickerReturn);
  for(const key of ['architecture','visit','return-to']) if(initial.has(key))params.set(key,initial.get(key));
}

// A single editor panel replaces the map. Only non-temporary choices can
// cross that navigation, with the same version checks used by a live owner.
export function takeInlineChoice() {
  if(!embedded) return;
  try {
    const draft=JSON.parse(sessionStorage.getItem(inlineKey));
    sessionStorage.removeItem(inlineKey);
    if(draft?.id===initial.get('apply-source') && draft.items) return draft;
    if(draft?.id===initial.get('resume-source') && draft.subject?.editor) return draft;
  } catch { /* Navigation without a saved choice. */ }
}

export function sourceRequest(items) {
  if (embedded) {
    const draft=JSON.parse(sessionStorage.getItem(inlineKey));
    if (!draft || draft.id!==visit) throw new Error('The source selection expired. Return to the map.');
    if (items) {
      sessionStorage.setItem(inlineKey,JSON.stringify({...draft,items}));
      location.assign('/architecture#apply-source='+visit);
    }
    return draft.subject;
  }
  return new Promise((resolve,reject)=>{
    const request=deliveryId();
    function finish(){
      clearTimeout(timer);
      channel?.removeEventListener('message',receive);
    }
    function receive({data}) {
      if(data?.request!==request || data.from!==origin || data.to!==tab)return;
      finish();
      if(data.type==='failed')reject(new Error(data.message));
      else resolve(data.subject);
    }
    const timer=setTimeout(()=>{
      finish();
      reject(new Error('The original map is unavailable. Keep this selection open and retry.'));
    },5000);
    channel?.addEventListener('message',receive);
    channel?.postMessage({type:'source',from:tab,to:origin,request,visit,items});
  });
}

export function architectureHost({lookup,open,returnTo,saveSource,propose}) {
  if (channel) {
    const offered = new Map();
    channel.onmessage = async ({data}) => {
      if (!data || (data.to && data.to !== tab)) return;
      const reply = payload => channel.postMessage({to:data.from,from:tab,request:data.request,...payload});
      if (data.type === 'return') {
        window.focus();
        if(data.visit) returnTo(departures.get(data.visit)?.position);
        reply({type:'opened'});
      } else if (data.type==='source' && data.to===tab) {
        const departure=sourceDeparture(data.visit);
        const subject=departure?.subject;
        if (!subject) return reply({type:'failed',message:'The original selection expired. Reopen it from the map.'});
        try {
          if (data.items) {
            await saveSource(subject,data.items);
            window.focus();
          }
          reply({type:'source',subject});
        } catch(error) {reply({type:'failed',message:error.message});}
      } else if (data.type === 'find') {
        try {
          const {results,incomplete,system} = await lookup(data.source);
          if (offered.size >= 16) offered.delete(offered.keys().next().value);
          offered.set(data.request,{results,source:data.source});
          reply({type:'found',matches:results.map(item=>item.label),incomplete,system});
        } catch(error) {reply({type:'failed',message:error.message});}
      } else if (data.type==='propose' && data.to===tab) {
        const source=offered.get(data.request)?.source;
        if(!source)return reply({type:'failed',message:'Search for the location again.'});
        try {
          await propose(source);
          window.focus();
          reply({type:'proposed'});
        } catch(error) {reply({type:'failed',message:error.message});}
      } else if (data.type === 'open') {
        const result = offered.get(data.request)?.results[data.index];
        try {
          if (!result) throw new Error('Search again to refresh the available roles.');
          await open(result);
          window.focus();
          reply({type:'opened'});
        } catch(error) {reply({type:'failed',message:error.message});}
      }
    };
  }
  return tab;
}

function button(text,click) {
  const node=document.createElement('button');
  node.type='button';
  node.textContent=text;
  node.onclick=click;
  return node;
}

function locations() {
  const dialog=document.createElement('dialog');
  dialog.className='architecture-locations';
  dialog.setAttribute('aria-label','Architecture locations');
  const heading=document.createElement('h2');
  heading.textContent='Architecture locations';
  const status=document.createElement('p');
  status.setAttribute('role','status');
  const results=document.createElement('div');
  const close=button('×',()=>dialog.close());
  close.setAttribute('aria-label','Close');
  close.title='Close';
  heading.append(close);
  dialog.append(heading,status,results);
  document.body.append(dialog);
  dialog.showModal();
  return {dialog,status,results};
}

export function findArchitecture(source) {
  const {dialog,status,results}=locations();
  status.textContent='Checking open Architecture tabs…';
  const id=deliveryId();
  let incomplete=false, matched=false;
  const owners=new Map();
  async function suggest() {
    if(matched || !dialog.open)return;
    const {eligibleLocation}=await import('./service-source.js');
    try {await eligibleLocation(source.snapshot,source);}
    catch {
      if (!matched) status.textContent='This location cannot be linked as implementation code. Choose source from a service instead.';
      return;
    }
    if(matched || !dialog.open)return;
    results.replaceChildren();
    if(!owners.size) {
      status.textContent='No matching map is open.';
      const {snapshot,file,version,entity}=source;
      const params=new URLSearchParams({'link-source':file,snapshot,version});
      if(entity)params.set('entity',entity);
      results.append(button('Choose a service',()=>location.assign('/architecture#'+params)));
    }
    for(const [to,label] of owners){
      results.append(button(owners.size===1?'Choose a service':'Choose a service · '+label,()=>{
        channel.postMessage({type:'propose',from:tab,to,request:id});
      }));
    }
  }
  const timer=setTimeout(()=>{
    if(!results.childElementCount)void suggest();
  },700);
  const receive=({data})=>{
    if (data?.to!==tab || data.request!==id) return;
    clearTimeout(timer);
    if (data.type==='proposed') {
      dialog.close();
    } else if (data.type==='opened') {
      status.textContent='Opened in the Architecture tab.';
      if (origin===data.from) window.close();
    } else if(data.type==='found') {
      if(data.matches.length && !matched)results.replaceChildren();
      matched ||= data.matches.length>0;
      owners.set(data.from,data.system);
      for(const [index,label] of data.matches.entries()){
        results.append(button('Open '+label+' · '+data.system,()=>{
          channel.postMessage({type:'open',from:tab,to:data.from,request:id,index});
        }));
      }
      incomplete ||= data.incomplete;
      const message=matched ? 'Choose a service and map.' : 'No matching selection in that capture.';
      status.textContent=message+(incomplete ? ' Coverage is incomplete. Some selections could not be checked.' : '');
      if(!matched)void suggest();
    } else if(!results.childElementCount || data.type==='failed')status.textContent=data.message;
  };
  channel?.addEventListener('message',receive);
  dialog.onclose=()=>{clearTimeout(timer);channel?.removeEventListener('message',receive);dialog.remove();};
  channel?.postMessage({type:'find',from:tab,request:id,source});
}

// Leave the original map, previews and in-memory configuration in place.
export function installArchitectureReturn(beforeReturn=()=>true) {
  // An embedded host navigates its one frame. Only a new tab can return
  // to a still-mounted map through the channel.
  if (!origin || (!channel && !embedded)) return;
  const controls=document.querySelector('.mode-toolbar');
  const label=initial.get('return-to');
  const back=button('Return to '+(label||'Architecture'),()=>returnToOwner(false));
  let pending=false;
  function returnToOwner(header) {
    if (pending || !beforeReturn()) return;
    if (embedded) return location.assign(pickerReturn ? '/architecture#resume-source='+encodeURIComponent(pickerReturn) : '/architecture');
    pending=true;
    const request=deliveryId();
    const timeout=setTimeout(()=>{
      channel.removeEventListener('message',receive);
      pending=false;
      if(header) return location.assign('/architecture');
      const {dialog,status,results}=locations();
      status.textContent='The original map is unavailable.';
      results.append(button('Open fresh map',()=>location.assign('/architecture')),button('Stay here',()=>dialog.close()));
    },1800);
    function receive({data}) {
      if(data?.request===request && data.to===tab && data.from===origin && data.type==='opened'){
        clearTimeout(timeout);
        channel.removeEventListener('message',receive);
        pending=false;
        window.close();
      }
    }
    channel.addEventListener('message',receive);
    channel.postMessage({type:'return',from:tab,to:origin,request,visit});
  }
  // The header link can appear after the availability check. Only intercept
  // ordinary navigation in a source tab opened by a specific map.
  document.querySelector('.view-navigation').addEventListener('click',event=>{
    if (event.defaultPrevented || event.button!==0 || event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    const next=event.target.closest('a[href="/explore"],a[href="/browse"]');
    if(next) {
      if (!beforeReturn()) {event.preventDefault();return;}
      const hash=new URLSearchParams();
      carryArchitecture(hash);
      event.preventDefault();
      location.assign(next.pathname+'#'+hash);
      return;
    }
    if (!event.target.closest('a[href="/architecture"]')) return;
    event.preventDefault();
    returnToOwner(true);
  });
  if(!embedded || label)controls.prepend(back);
  return ()=>returnToOwner(false);
}
