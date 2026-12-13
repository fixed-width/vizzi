// Associations live in the Architecture tab that owns the selection. Only
// captured coordinates and presentation labels cross a same-origin channel.
import { deliveryId } from '/workspace-delivery.mjs';

const channel = typeof BroadcastChannel === 'function' ? new BroadcastChannel('vizzi-architecture-v1') : null;
const tab = deliveryId();
const initial = new URLSearchParams(location.hash.slice(1));
const origin = initial.get('architecture');

export function architectureHost({lookup,open}) {
  if (channel) {
    const offered = new Map();
    channel.onmessage = async ({data}) => {
      if (!data || (data.to && data.to !== tab)) return;
      const reply = payload => channel.postMessage({to:data.from,from:tab,request:data.request,...payload});
      if (data.type === 'return') {
        window.focus();
        reply({type:'opened'});
      } else if (data.type === 'find') {
        try {
          const {results,incomplete} = await lookup(data.source);
          if (offered.size >= 16) offered.delete(offered.keys().next().value);
          offered.set(data.request,results);
          reply({type:'found',matches:results.map(item=>item.label),incomplete});
        } catch(error) {reply({type:'failed',message:error.message});}
      } else if (data.type === 'open') {
        const result = offered.get(data.request)?.[data.index];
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
  dialog.append(heading,status,results,button('Close',()=>dialog.close()));
  document.body.append(dialog);
  dialog.showModal();
  return {dialog,status,results};
}

export function findArchitecture(source) {
  const {dialog,status,results}=locations();
  status.textContent='Checking open Architecture tabs…';
  const id=deliveryId();
  let incomplete=false;
  const timer=setTimeout(()=>{
    if(!results.childElementCount)status.textContent='No matching role found. Open an implementation in Architecture at this capture.';
  },3000);
  const receive=({data})=>{
    if (data?.to!==tab || data.request!==id) return;
    clearTimeout(timer);
    if (data.type==='opened') {
      status.textContent='Opened in the Architecture tab.';
      if (origin===data.from) window.close();
    } else if(data.type==='found') {
      for(const [index,label] of data.matches.entries()){
        results.append(button('Open '+label,()=>{
          channel.postMessage({type:'open',from:tab,to:data.from,request:id,index});
        }));
      }
      incomplete ||= data.incomplete;
      const message=results.childElementCount ? 'Choose a component and role.' : 'No matching selection in that capture.';
      status.textContent=message+(incomplete ? ' Coverage is incomplete. Some selections could not be checked.' : '');
    } else if(!results.childElementCount || data.type==='failed')status.textContent=data.message;
  };
  channel?.addEventListener('message',receive);
  dialog.onclose=()=>{clearTimeout(timer);channel?.removeEventListener('message',receive);dialog.remove();};
  channel?.postMessage({type:'find',from:tab,request:id,source});
}

// Leave the original map, previews and in-memory configuration in place.
export function installArchitectureReturn() {
  // An embedded host navigates its one frame. Only a new tab can return
  // to a still-mounted map through the channel.
  if (!origin || !channel || window.parent!==window) return;
  const controls=document.querySelector('.mode-toolbar');
  const back=button('Return to Architecture',()=>{
    const request=deliveryId();
    const timeout=setTimeout(()=>{
      channel.removeEventListener('message',receive);
      back.textContent='Open Architecture';
      back.onclick=()=>location.assign('/architecture');
    },1800);
    function receive({data}) {
      if(data?.request===request && data.to===tab && data.from===origin && data.type==='opened'){
        clearTimeout(timeout);
        channel.removeEventListener('message',receive);
        window.close();
      }
    }
    channel.addEventListener('message',receive);
    channel.postMessage({type:'return',from:tab,to:origin,request});
  });
  controls.prepend(back);
}
