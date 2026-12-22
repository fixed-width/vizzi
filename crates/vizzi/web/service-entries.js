// Commands can be file-level landmarks and registrations may have several
// targets. Keep the exact occurrence, even when two functions share a name.
import {sourceRoot} from '/service-source.js';

function options(page) {
  return page.items.flatMap(({source,boundary,target})=>{
    const targets=boundary.targets.length ? boundary.targets : [{source:target??source}];
    return targets.map(({source:item,kind})=>({
      item,source,boundary,kind,
      identity:JSON.stringify([boundary.group,boundary.index,item.file,item.version,item.entity,item.line,item.column]),
    }));
  });
}

export async function serviceEntries(container,{transport,snapshot,items,explore,browse,signal,name,preference}) {
  async function read(offset) {
    const result=await transport('/api/architecture/components',{
      method:'POST',headers:{'Content-Type':'application/json'},signal,
      body:JSON.stringify({snapshot,roots:items.map(sourceRoot),detail:{kind:'entries'},offset}),
    });
    signal.throwIfAborted();
    if (result.snapshot!==snapshot) throw new Error('Source changed. Refresh the map.');
    return result;
  }

  function destination({item,kind}) {
    const fn=item.kind==='function' && item.entity;
    const link=fn ? explore(item) : browse('Browse '+(item.spelling || item.name || item.path),item.line,item);
    if (fn) {
      link.replaceChildren('Explore ',element('code','',item.name+(item.name_truncated?'…':'')));
    }
    link.dataset.returnTo=name;
    const location=[item.path,'line '+(item.declaration_line??item.line),kind==='candidate' && 'Possible match'].filter(Boolean).join(' · ');
    link.title=link.textContent+' · '+location;
    link.setAttribute('aria-description',location);
    return link;
  }

  function showSelection(choice,page,offset) {
    const link=destination(choice);
    const change=action('Change entry point','',()=>choose(page,offset,choice.identity));
    change.title='Change entry point';
    change.setAttribute('aria-haspopup','dialog');
    const arrow=svg('svg',{viewBox:'0 0 24 24','aria-hidden':true,class:'icon'});
    arrow.append(svg('path',{d:'m6 9 6 6 6-6'}));
    change.append(arrow);
    container.replaceChildren(link,change);
  }

  function choose(page,offset,current) {
    const dialog=element('dialog','service-starts');
    dialog.setAttribute('aria-label','Choose entry point');
    const close=action('Close entry points','×',()=>dialog.close());
    close.title='Close';
    const heading=element('h2','','Choose entry point · '+name);
    const list=element('div');
    dialog.append(close,heading,list);
    document.body.append(dialog);
    const dismiss=()=>dialog.close();
    signal.addEventListener('abort',dismiss,{once:true});
    dialog.onclose=()=>{signal.removeEventListener('abort',dismiss);dialog.remove();};
    function show(data,start) {
      list.replaceChildren();
      for (const choice of options(data)) {
        const {source,boundary,identity}=choice;
        const link=destination(choice);
        link.setAttribute('aria-label',link.textContent);
        if(identity===current)link.setAttribute('aria-current','true');
        const detail=element('small','',[source.spelling,link.getAttribute('aria-description'),
          boundary.additional && 'Additional targets omitted'].filter(Boolean).join(' · '));
        link.addEventListener('click',event=>{
          if (event.defaultPrevented || signal.aborted) return;
          preference.remember(start,identity);
          dialog.close();
          showSelection(choice,data,start);
          container.firstChild.focus({preventScroll:true});
        });
        list.append(link,detail);
      }
      const move=async next=>{
        list.textContent='Loading entry points…';
        try {
          const result=await read(next);
          if(!dialog.open)return;
          show(result,next);
          list.querySelector('a')?.focus();
        } catch(error){if(!signal.aborted)list.textContent=error.message;}
      };
      if (start) list.append(pageAction('Previous entry points','previous',()=>move(data.previous)));
      if (data.next!=null) list.append(pageAction('Next entry points','next',()=>move(data.next)));
    }
    show(page,offset);
    dialog.showModal();
    (list.querySelector('[aria-current]')??list.querySelector('a'))?.focus();
  }

  try {
    const offset=preference.previous?.offset??0;
    const page=await read(offset);
    const {coverage}=page;
    if (coverage.unavailable || coverage.partial || coverage.boundaries_limited) {
      container.append(element('small','','Entry point coverage incomplete'));
      return;
    }
    const choices=options(page);
    const selected=choices.find(option=>option.identity===preference.previous?.identity);
    if(selected) {
      showSelection(selected,page,offset);
      return;
    }
    if (page.matching===1 && choices.length===1) {
      const choice=choices[0];
      if (choice.boundary.kind==='public_function') return;
      if (!choice.boundary.additional && choice.kind!=='candidate' && choice.item.kind==='function' && choice.item.entity) {
        container.append(destination(choice));
        return;
      }
    }
    const first=offset ? await read(0) : page;
    if(first.matching) {
      const button=action('Choose entry point','Choose entry point',()=>choose(first,0));
      button.setAttribute('aria-haspopup','dialog');
      container.append(button);
    }
  } catch(error) {
    if (!signal.aborted) {
      const note=element('small','','Entry points unavailable');
      note.title=error.message;
      container.append(note);
    }
  }
}
