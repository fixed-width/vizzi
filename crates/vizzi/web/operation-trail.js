import { endpointAnchor } from '/service-trace.js';

const maximum = 24;
const matchOf = hop => hop.message ? {
  client:hop.message.publisher.site, server:hop.message.subscriber.site, operation:hop.message.channel.topic,
} : hop.matches[hop.index];
// Message endpoints are used only for continuing a trail, never as a call edge.
const ends = hop => hop.message ? {from:hop.message.publisher.role,to:hop.message.subscriber.role} :
  {from:hop.link.from,to:matchOf(hop).receiver??hop.link.to};
function serverFolder(hop){
  return matchOf(hop).receiver_root??hop.server;
}
const sameSite = (a,b) => a && b && a.file===b.file && a.version===b.version &&
  a.line===b.line && a.column===b.column;
const folderChoice = path => [{type:'folder',path,reason:'Temporary search folder'}];
const root = item => item.file ? {file:item.file,version:item.version,entity:item.entity} : {folder:item.path};

// A trail records the reader's choices independently of the evidence tabs.
// The native trace must reach the precise next client expression for a join.
export function operationTrail(panel,{current,qualifiedName,openLink,openMessage,implementation,selected,transport,getPin,setPin}) {
  let hops=[],active,pending,request;
  const controls=new Set();
  function reset(){
    request?.abort();
    request=null;
    hops=[];
    active=pending=null;
    panel.hidden=true;
    panel.replaceChildren();
    for(const update of controls)update();
  }

  // Link ordinals are local to the same immutable configuration. Do not
  // retain a whole graph, a pending request or a picker in the workspace.
  function bookmark() {
    if(!active)return;
    const links=current().map.links;
    const coordinates=({link,via,parent,forward})=>({
      link:links.indexOf(link),via:links.indexOf(via),parent:parent?.number,forward,
    });
    const records=hops.map(hop=>{
      const {number,client,server,matches,index,which,status,unmatchedExit,pin,note,join,checking}=hop;
      return {number,client,server,matches,index,which,status,unmatchedExit,pin,note,join,checking,message:hop.message,...coordinates(hop)};
    });
    return {records,active:active.number,pending:pending && coordinates(pending)};
  }

  function resume(saved) {
    const view=current();
    const links=view.map.links;
    const resolve=record=>({...record,view,link:links[record.link],via:links[record.via],
      parent:record.parent && hops[record.parent-1]});
    request=new AbortController();
    for(const record of saved.records){
      const hop=resolve(record);
      hops.push(hop);
      if(hop.parent && hop.checking) {
        if(hop.forward)void check(hop,hop.parent,hop);
        else void check(hop,hop,hop.parent);
      }
    }
    active=hops[saved.active-1];
    pending=saved.pending && resolve(saved.pending);
    render();
  }

  // A declaration may own a call or an attribute outside its name line.
  // Ask the projection to locate the exact endpoint before reusing a narrow root.
  async function covers(view,choices,side,site,signal) {
    if (!choices) return false;
    const matches=choices.filter(item=>item.file ? item.file===site.file && item.version===site.version :
      item.path==='.' || site.path.startsWith(item.path+'/'));
    if (!matches.length) return false;
    if (matches.some(item=>!item.entity)) return true;
    const detail={kind:'operation',start:endpointAnchor(side,site),limit:1,
      direction:side==='client'?'incoming':'outgoing'};
    try {
      const data=await transport('/api/architecture/components',{
        method:'POST',signal,headers:{'Content-Type':'application/json'},
        body:JSON.stringify({snapshot:view.snapshot,roots:choices.map(root),detail}),
      });
      if(data.snapshot!==view.snapshot) throw new Error('The operation belongs to another capture.');
      return Boolean(data.steps.length);
    } catch(error) {
      if(error.status===400) return false;
      throw error;
    }
  }

  function trace(record,side) {
    if(record.view!==current())return;
    const site=matchOf(record)[side];
    const role=side==='client'?ends(record).from:ends(record).to;
    implementation(role,{
      route: record.message ? record.message.channel.topic : matchOf(record).operation,
      async resolve(id,signal) {
        if(side==='server' && matchOf(record).receiver_root)return folderChoice(serverFolder(record));
        const choices=selected(id);
        return await covers(record.view,choices,side,site,signal) ? choices : folderChoice(side==='server'?serverFolder(record):record.client);
      },
      start:endpointAnchor(side,site),
      direction:side==='client'?'incoming':'outgoing'});
  }

  // A Kubernetes Service can lead to several workloads. Never join by label.
  function implementations(view,role,forward) {
    const types=new Set(view.providers.find(p=>p.id===view.provider).relations.filter(r=>r.implementation).map(r=>r.id));
    const via=new Map([[role,null]]);
    for(const edge of view.map.links){
      if(types.has(edge.kind) && (forward?edge.from:edge.to)===role)via.set(forward?edge.to:edge.from,edge);
    }
    return via;
  }

  function neighbours(view,link,forward) {
    const via=implementations(view,forward?link.to:link.from,forward);
    return view.map.links.filter(edge=>edge.lookup && via.has(forward?edge.from:edge.to))
      .map(edge=>({edge,via:via.get(forward?edge.from:edge.to)}));
  }

  function render() {
    panel.replaceChildren();
    panel.hidden=!hops.length;
    if(!active)return;
    const bar=element('div','hop-list');
    bar.append(element('strong','','Operation trail'));
    for(const hop of hops){
      const via = hop.parent ? (hop.forward ? hop.parent.number+' → ' : hop.parent.number+' ← ') : '';
      const title=via+hop.number+' · '+qualifiedName(ends(hop).from)+' → '+
        (hop.message ? hop.message.channel.topic+' on '+qualifiedName(hop.message.channel.broker)+' → '+qualifiedName(ends(hop).to)
          : qualifiedName(hop.link.to)+(matchOf(hop).receiver?' → '+qualifiedName(ends(hop).to):'')+' · '+matchOf(hop).operation);
      const button=action('Revisit hop '+title,title,()=>revisit(hop));
      button.setAttribute('aria-pressed',hop===active);
      button.title=title;
      bar.append(button);
    }
    bar.append(action('Clear operation trail','Clear trail',reset));
    const actions=element('div','hop-actions');
    const summary=element('div','hop-note');
    if(pending) {
      summary.append(element('span','','Branch from hop '+active.number+' · Choose a possible call to add.'),
        action('Cancel branch','Cancel branch',()=>revisit(active)));
    } else {
      const view=current();
      const hop=active;
      const link=hop.link;
      if(hop.message){
        summary.append(element('span','',hop.note || 'Possible delivery · Publication and subscription on the same broker'),
          action('Other subscribers','Other subscribers',()=>openMessage(hop.message)),
          action('Trace publisher','Trace publisher',()=>trace(hop,'client')),
          action('Trace subscriber','Trace subscriber',()=>trace(hop,'server')));
      }else summary.append(element('span','',hop.note || 'Possible match · '+link.label+' · '+link.source.path+' · line '+link.source.line));
      if(hop.via) {
        const via=hop.via;
        summary.append(action('Inspect workload selection','Selector · '+via.source.path+' · line '+via.source.line,()=>openLink(view,via)));
      }
      if(hop.join) summary.append(action('Trace middle service','Trace middle service',()=>{
        const {middle,selection,start,end}=hop.join;
        implementation(middle,{selection,start:endpointAnchor('server',start),direction:'outgoing',focus:end});
      }));
      for(const forward of [false,true]) {
        const options=neighbours(view,ends(hop),forward);
        const counts=new Map();
        for(const {edge} of options)counts.set(edge.from+'/'+edge.to,(counts.get(edge.from+'/'+edge.to)??0)+1);
        for(const {edge,via} of options){
          const suffix=counts.get(edge.from+'/'+edge.to)>1?' · '+edge.label+' · line '+edge.source.line:'';
          const title=(forward?'Next':'Previous')+' hop · '+qualifiedName(edge.from)+' to '+qualifiedName(edge.to)+suffix;
          actions.append(action(title,title,()=>{
            pending={parent:hop,link:edge,via,forward};
            openLink(view,edge);
            render();
          }));
        }
      }
    }
    panel.append(bar,summary,actions);
    bar.querySelector('[aria-pressed=true]')?.scrollIntoView({block:'nearest',inline:'nearest'});
    for(const update of controls)update();
  }

  function revisit(hop) {
    if(hop.view!==current())return;
    pending=null;
    active=hop;
    const code=hop.message ? null : openLink(hop.view,hop.link);
    if(getPin()!==hop.pin)setPin(hop.pin);
    code?.resume(hop);
    render();
    if(hop.message)openMessage(hop.message);
  }

  async function check(hop,first,second) {
    const middle=ends(second).from;
    const label=qualifiedName(middle);
    const start=matchOf(first).server, end=matchOf(second).client;
    const choices=selected(middle);
    const {signal}=request;
    try {
      const covered=await covers(hop.view,choices,'server',start,signal) &&
        await covers(hop.view,choices,'client',end,signal);
      if (signal.aborted) return;
      const selection=covered ? choices : serverFolder(first)===second.client ? folderChoice(second.client) : null;
      if(!selection)throw new Error('The two searches use different folders. Choose an implementation that includes both sites.');
      hop.join={middle,selection,start,end};
      const roots=selection.map(root);
      const data=await transport('/api/architecture/components',{
        method:'POST',signal,headers:{'Content-Type':'application/json'},
        body:JSON.stringify({snapshot:hop.view.snapshot,roots,detail:{kind:'operation',start:endpointAnchor('server',start),direction:'outgoing'}}),
      });
      if(data.snapshot!==hop.view.snapshot) throw new Error('The operation belongs to another capture.');
      const connected=data.steps.some(step=>sameSite(step.source,end));
      hop.note=connected ? 'Possible path through '+label+' · '+matchOf(first).operation+' → '+matchOf(second).operation
        : 'Gap in '+label+' · '+(data.limited?'Search limit reached.':'No supporting path to this client call was found.');
      if(data.incomplete)hop.note+=' Some source evidence is missing.';
    } catch(error) {
      hop.note='Gap in '+label+' · '+error.message;
    }
    hop.checking=false;
    if(!signal.aborted && current()===hop.view && active===hop)render();
  }

  function save(record){
    if(record.view!==current()||hops.length>=maximum)return;
    request??=new AbortController();
    let branch=pending && pending.link===record.link ? pending : null;
    if(record.message && active) {
      const sibling=active.message && sameSite(active.message.publisher.site,record.message.publisher.site)
        && active.message.channel.broker===record.message.channel.broker;
      const parent=sibling?active.parent:active;
      if(parent){
        const via=implementations(record.view,ends(parent).to,true).get(ends(record).from);
        if(via!==undefined)branch={parent,forward:true,via};
      }
    }
    const hop={...record,...branch,number:hops.length+1,pin:getPin()};
    hops.push(hop);
    active=hop;
    pending=null;
    if(branch) {
      hop.checking=true;
      hop.note='Checking the middle service…';
      if(hop.forward)void check(hop,hop.parent,hop);
      else void check(hop,hop,hop.parent);
    }
    render();
    return true;
  }

  function register(button,link,signal){
    const update=()=>{
      button.textContent=hops.length>=maximum?'Trail full':pending?.link===link?'Add hop':'Start trail';
      button.disabled=hops.length>=maximum;
    };
    controls.add(update);
    signal.addEventListener('abort',()=>controls.delete(update),{once:true});
    update();
  }
  function fromSite(link) {
    if(!active || active.view!==current())return;
    const match=neighbours(active.view,ends(active),true).find(option=>option.edge===link);
    if(!match)return;
    pending={parent:active,link,via:match.via,forward:true};
    render();
  }
  return {reset,save,register,trace,sameSite,fromSite,bookmark,resume};
}
