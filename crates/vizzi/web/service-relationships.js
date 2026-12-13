// An investigation belongs to one immutable deployment selection. A folder
// override affects this dialog alone. It does not change role ownership.
export const labels={
  prefix:'Route prefix', rewrite:'Prefix rewrite', template:'Route template',
  configured_port:'Configured port', request_port:'Request port', listener_port:'Listener port',
  base_path:'Base path', construction:'Client construction', registration:'Server registration',
  literal_target:'Literal target', channel:'Client channel',
  forwarding_address:'Forwarding address',
};
export const gapName=key=>({
  unverified_target:'Target not traced to the setting', unverified_receiver:'Receiver uncertain',
  field_receiver:'Receiver linked by field name', conditional_receiver:'Conditional receiver override',
  dynamic_prefix:'Dynamic route prefix', ambiguous_rewrite:'Competing prefix rewrites',
  unmapped_gateway:'No configured source folder for the proxy target',
  registration_missing:'Service registration not located', registration_target_unverified:'Implementation binding uncertain',
  dynamic_path:'Dynamic or unsupported path', dynamic_base_path:'Dynamic or unsupported base path',
  dynamic_route:'Dynamic or unsupported route',
  invalid_port:'Unsupported port', port_mismatch:'Different ports', ambiguous_port:'Multiple listener ports',
  unknown_broker:'Unknown broker', ambiguous_broker:'Multiple possible brokers', dynamic_topic:'Unresolved topic',
})[key]??key.replaceAll('_',' ');

export function explain(match) {
  const basis=match.contract?'RPC operation and service markers':
    'HTTP method and complete route · '+(match.binding?'setting or field spelling':'literal hostname');
  return [match.ambiguous && 'Ambiguous destination',basis,...(match.gaps??[]).map(gapName),'Possible match. Execution is unverified.'].filter(Boolean).join(' · ');
}

function button(label,fn,text=label) {
  return action(label,text,fn);
}
function selector(name,ids,qualifiedName){
  const select=element('select');
  select.setAttribute('aria-label',name);
  for(const id of ids)select.add(new Option(qualifiedName(id),id));
  return select;
}

export function supportsRelationships(view) {
  return view.index ? view.index.searchable : view.map.links.some(link=>link.lookup);
}

export function relationships(dialog,{current,read,qualifiedName,selected,preview,operations,openLink}) {
  function show(options={}) {
    const view=current();
    const nodes=view.map.nodes;
    const ids=Object.keys(nodes);
    const folders=new Map();
    for(const id of ids){
      const choice=selected(id);
      if(choice?.length===1){
        const root=choice[0];
        folders.set(id,root.file?root.path.split('/').slice(0,-1).join('/')||'.':root.path);
      }
    }
    for(const [id,folder] of Object.entries(options.roots??{}))folders.set(id,folder);
    for(const [id,folder] of options.message?.folders??[])folders.set(id,folder);
    const folder=id=>folders.get(id)??nodes[id].root??'';
    let mode=options.mode??(options.target?'callers':'messages'),site=options.site,request,fragment;
    const head=element('div','catalog-heading');
    head.append(element('h2','','System relationships'),
      button('Close relationships',()=>dialog.close(),'Close'));
    const note=element('small','',[view.selected.label,view.overlay?.label,'Capture '+view.snapshot.slice(0,8)].filter(Boolean).join(' · '));
    const tools=element('div','relationship-tools');
    const target=selector('Destination',ids,qualifiedName);
    target.value=options.target??options.focus??ids[0];
    target.onchange=()=>{site=null;search();};
    const messages=button('Messages',()=>{mode='messages';site=null;search();});
    const callers=button('Callers',()=>{mode='callers';site=null;search();});
    const searchAgain=button('Search again',()=>search());
    const reset=button('All handlers',()=>{site=null;search();});
    tools.append(messages,callers,target,reset,searchAgain);
    const details=element('details','relationship-roots');
    const role=selector('Role folder',ids,qualifiedName);
    role.value=target.value;
    const path=element('input');
    path.setAttribute('aria-label','Source folder');
    path.placeholder='Folder or .';
    path.maxLength=4096;
    role.onchange=()=>{path.value=folder(role.value);};
    role.onchange();
    const controls=element('div','relationship-tools');
    controls.append(role,path,button('Use folder',()=>{
      if(path.value)folders.set(role.value,path.value);
      else folders.delete(role.value);
      role.onchange();
      search();
    }));
    details.append(element('summary','','Source folders'),element('small','',
      'The search uses saved single roots and build suggestions. Set a workspace-relative folder per role for this search. Shared folders can give ambiguous results.'),controls);
    const status=element('p','relationship-status');
    status.setAttribute('role','status');
    const coverage=element('details','relationship-coverage');
    const grid=element('div','relationship-grid');
    const list=element('section','relationship-list');
    const reader=element('section','relationship-reader');
    list.setAttribute('aria-label','Relationship results');
    reader.setAttribute('aria-label','Relationship evidence');
    grid.append(list,reader);
    dialog.replaceChildren(head,note,tools,details,status,coverage,grid);
    dialog.onclose=()=>{request?.abort();fragment?.abort();dialog.replaceChildren();};
    dialog.showModal();

    function source(name,location) {
      fragment?.abort();
      fragment=new AbortController();
      reader.querySelector('article')?.remove();
      reader.append(preview(name,location,fragment.signal));
    }
    function showSource(name,location){
      return button(name,()=>source(name,location));
    }
    function select(item) {
      for(const row of list.querySelectorAll('button[aria-pressed]'))row.setAttribute('aria-pressed',row===item);
    }
    function showChannel(channel,choice){
      const broker=qualifiedName(channel.broker);
      const flow=element('section','channel-flow');
      const roleName=item=>qualifiedName(item.role);
      const publish=choice?.publisher??channel.publishers[0];
      const figure=element('figure','channel-diagram');
      figure.setAttribute('aria-label','Possible message delivery');
      figure.append(element('figcaption','','Possible delivery · execution unverified'));
      if(publish)figure.append(button('Inspect publishing role '+roleName(publish),
        ()=>source('Publication · '+roleName(publish),publish.site),roleName(publish)),element('span','','↓ publishes'));
      figure.append(button('Inspect broker '+broker,()=>source('Broker declaration',channel.declaration),channel.topic+' on '+broker));
      if(channel.subscribers.length){
        const receivers=element('div','channel-receivers');
        for(const sub of channel.subscribers.slice(0,6)){
          const name=roleName(sub);
          const item=button('Inspect subscriber '+name,()=>source('Subscription · '+name,sub.site),name);
          if(sub.group)item.append(element('small','',sub.group));
          receivers.append(item);
        }
        figure.append(element('span','','↓ subscriptions'),receivers);
        if(channel.subscribers.length>6)figure.append(element('small','',channel.subscribers.length-6+' more in the subscription list'));
      }
      reader.replaceChildren(figure);
      flow.append(element('h3','','Publications'));
      if(!publish)flow.append(element('small','','No publisher in the searched source.'));
      for(const p of channel.publishers) {
        const name='Publication · '+roleName(p);
        const row=element('div','relationship-tools');
        const choose=button(name,()=>showChannel(channel,{publisher:p}));
        choose.setAttribute('aria-pressed',publish===p);
        row.append(choose,showSource('Publisher address · '+roleName(p),p.address),
          showSource('Publisher binding · '+roleName(p),p.binding));
        if(p.contract)row.append(showSource('Message contract',p.contract));
        flow.append(row);
      }
      const topic=element('div','channel-topic');
      topic.append(element('strong','',channel.topic+' on '+broker),
        showSource('Broker declaration',channel.declaration));
      if(publish)topic.append(showSource('Published topic',publish.topic_site));
      flow.append(topic,element('h3','','Subscriptions'));
      if(!channel.subscribers.length)flow.append(element('small','','No subscriber in the searched source.'));
      for(const subscriber of channel.subscribers){
        const name=roleName(subscriber);
        const row=element('div','relationship-tools');
        row.append(showSource('Subscription · '+name,subscriber.site),
          showSource('Subscribed topic · '+name,subscriber.topic_site),
          showSource('Subscriber address · '+name,subscriber.address),
          showSource('Subscriber binding · '+name,subscriber.binding));
        if(subscriber.group)row.append(showSource('Consumer group '+subscriber.group,subscriber.group_site));
        if(publish && !view.index)row.append(button('Follow to '+name,()=>{
          const message={channel,publisher:publish,subscriber,folders:[...folders]};
          if(operations.save({view,message,client:folder(publish.role),server:folder(subscriber.role)})){
            dialog.close();
            document.getElementById('implementation').close();
          }
          else status.textContent='Trail full. Clear it to start another branch.';
        }));
        flow.append(row);
      }
      list.querySelector('.channel-flow')?.remove();
      list.append(flow);
      if(choice?.subscriber)source('Subscription · '+roleName(choice.subscriber),choice.subscriber.site);
      else if(publish)source('Publication · '+roleName(publish),publish.site);
      else source('Broker declaration',channel.declaration);
    }
    function channels(data){
      const choices=element('div','channel-choices');
      list.append(choices);
      let matched;
      for(const channel of data.channels) {
        const label=channel.topic+' on '+qualifiedName(channel.broker);
        const item=button(label,()=>{
          for(const b of choices.children)b.setAttribute('aria-pressed',b===item);
          showChannel(channel);
        });
        item.append(element('small','',channel.publishers.length+' publishing · '+channel.subscribers.length+' subscribing'));
        choices.append(item);
        if(site){
          const same=record=>record.role===options.target && operations.sameSite(record.site,site);
          const publisher=channel.publishers.find(same);
          const subscriber=channel.subscribers.find(same);
          if(publisher || subscriber)matched={item,channel,publisher,subscriber};
        }
      }
      if(matched){
        matched.item.setAttribute('aria-pressed','true');
        showChannel(matched.channel,matched);
      }else if(site){
        list.append(element('p','','Gap · No channel binding for the selected occurrence. Check its broker and topic.'));
        source('Selected occurrence',site);
      }else if(data.channels.length)choices.firstChild.click();
      for(const gap of data.gaps)list.append(showSource(gapName(gap.reason)+' · '+gap.site.path+' · '+gap.site.line,gap.site));
    }

    function candidates(data){
      for(const row of data.matches){
        const match=row.candidate;
        const name=qualifiedName(row.from);
        const inspect=button('Inspect caller '+name+' · '+match.operation,()=>{
          select(inspect);
          const actions=element('div','relationship-tools');
          for(const [label,location] of [['Address setting',row.address],['Workload selection',row.via],
              ['Client call',match.client],['Setting mention',match.binding],['RPC contract',match.contract],
              ['Handler',match.server],...match.evidence.map(e=>[labels[e.kind]??e.kind,e.site])]){
            if(location)actions.append(showSource(label,location));
          }
          const link=view.map.links.find(l=>l.from===row.from && l.to===row.to && l.lookup?.setting===row.setting &&
            l.source.file===row.address.file && l.source.line===row.address.line);
          if(link)actions.append(button('Open address evidence',()=>{
            dialog.close();
            document.getElementById('implementation').close();
            const code=openLink(view,link);
            code?.resume({client:row.client,server:row.server,matches:[match],index:0,which:'client',
              status:'Selected in the caller search. Find code to compare alternatives.'});
          }));
          list.querySelector('.caller-detail')?.remove();
          const detail=element('div','caller-detail');
          detail.append(element('p','',explain(match)),actions);
          inspect.after(detail);
          source('Client call',match.client);
        },name+' → '+match.operation);
        inspect.setAttribute('aria-pressed','false');
        inspect.append(element('small','',match.client.path+' · line '+match.client.line+' → '+match.server.path+' · line '+match.server.line));
        list.append(inspect);
      }
      if(data.matches.length)list.firstChild.click();
    }

    async function search(){
      request?.abort();
      fragment?.abort();
      request=new AbortController();
      const {signal}=request;
      const reverse=mode==='callers';
      target.hidden=!reverse;
      reset.hidden=!reverse || !site;
      callers.setAttribute('aria-pressed',reverse);
      messages.setAttribute('aria-pressed',!reverse);
      list.replaceChildren();
      reader.replaceChildren();
      coverage.hidden=true;
      status.textContent='Checking captured evidence…';
      try{
        const detail=reverse?{kind:mode,target:target.value,site}:{kind:mode};
        const data=await read(view,detail,signal,Object.fromEntries(folders));
        if(signal.aborted)return;
        const count=reverse?data.matches.length:data.channels.length;
        const partial=data.partial || data.limited || data.unmapped || data.omissions ||
          data.coverage?.skipped || data.coverage?.partial || data.schemas?.skipped || data.gaps?.length;
        const noun=reverse?'possible caller':'channel';
        const summary=count+' '+noun+(count===1?'':'s');
        status.textContent=[summary,site && site.path+' · line '+site.line,
          reverse?(data.searched.length+data.probes.length)+' address searches · '+data.reused+' reused':data.roles+' roles checked',
          data.unmapped && data.unmapped+' missing folder choices',data.limited && 'Search limit reached',
          partial && 'Partial results. Other evidence may be missing.',!count && !partial && 'No matches in the searched source.'].filter(Boolean).join(' · ');
        coverage.replaceChildren(element('summary','','Search coverage'));
        coverage.hidden=false;
        if(reverse) {
          for(const scope of [...data.searched,...data.probes])coverage.append(element('p','',
            (data.probes.includes(scope)?'Gateway check · ':'')+qualifiedName(scope.role)+' · '+scope.setting+' · '+scope.folder+' → '+scope.destination+
            ' · '+scope.client.scanned+' client files · '+scope.server.scanned+' server files · '+scope.schemas.scanned+
            ' contracts checked · '+(scope.client.skipped+scope.server.skipped+scope.schemas.skipped)+' skipped · '+scope.gaps+' gaps'));
          candidates(data);
        }else{
          coverage.append(element('p','',data.coverage.scanned+' source files · '+data.schemas.scanned+' schema files · '+
            (data.coverage.skipped+data.schemas.skipped)+' skipped · '+data.gaps.length+' gaps'));
          channels(data);
        }
      }catch(error){if(!signal.aborted)status.textContent=error.message;}
    }
    if(options.message){
      target.hidden=reset.hidden=coverage.hidden=true;
      status.textContent='Saved message branch · Delivery is unverified.';
      messages.setAttribute('aria-pressed','true');
      showChannel(options.message.channel,options.message);
    }else void search();
  }
  return {show};
}
