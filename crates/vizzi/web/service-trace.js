import { kinds } from '/service-boundaries.js';

const descriptions = {...kinds, declaration:'Declaration', bound:'Source-local call', candidate:'Call candidate',
  hidden_candidate:'Candidate hidden', unresolved_call:'Unresolved call'};

export const declarationAnchor = ({file,version,entity}) => ({kind:'declaration',file,version,entity});
export const endpointAnchor = (kind,{file,version,line,column}) => ({kind,file,version,line,column});

// The evidence page remains mounted so backing out restores its filter, row,
// preview and scroll position, including a preview whose capture has since expired.
export function operationViewer({panel,evidence,diagram,list,read,preview,displayName,groups,
    candidates,addresses,qualifiedName,openPeer,explore,centreStep,restoreCamera,startOn}) {
  const history = [];
  let pending, source, current, origin;
  const name = item => item.entity ? displayName(item) : (item.spelling || item.path);
  const label = step => [
    step.client ? 'Selected client call' : descriptions[step.kind] ?? step.kind,
    name(step.source) !== descriptions[step.kind] && name(step.source),
    step.target && !name(step.source).split(' · ').includes(name(step.target)) && name(step.target),
    step.cycle && 'Cycle',step.joined && 'Rejoins',step.gap && !step.client && 'Gap',
  ].filter(Boolean).join(' · ');

  function highlight(steps = [], focus = -1) {
    const ids = new Set(), pairs = new Set(), branch = new Set();
    for (let i=focus; i!=null && i>=0; i=steps[i].parent) branch.add(i);
    for (const step of steps) {
      ids.add(String(step.from));
      if (step.to != null) {
        ids.add(String(step.to));
        if (step.kind==='bound'||step.kind==='candidate') pairs.add(step.from + '/' + step.to);
      }
    }
    diagram.classList.toggle('tracing',steps.length>0);
    for (const node of diagram.querySelectorAll('.node,[data-key]')) {
      const {service,key} = node.dataset;
      node.classList.toggle('on-path',service != null ? ids.has(service) : pairs.has(key));
      node.classList.toggle('at-step',focus>=0 && (service === String(steps[focus].from) ||
        (key && key === steps[focus].from + '/' + steps[focus].to)));
    }
    for (const row of list.children) row.classList.toggle('on-path',ids.has(row.dataset.id));
    for (const [i,button] of [...panel.querySelectorAll('.trace-steps button')].entries()) {
      button.setAttribute('aria-pressed',i===focus);
      button.classList.toggle('ancestor',branch.has(i));
    }
  }

  function close(focus=true) {
    if (panel.hidden) return;
    pending?.abort();
    source?.abort();
    highlight();
    panel.replaceChildren();
    panel.hidden=true;
    evidence.hidden=false;
    history.length=0;
    current=null;
    restoreCamera();
    if (focus && origin?.isConnected) origin.focus({preventScroll:true});
  }

  function heading() {
    const bar=element('div','evidence-heading');
    const back=startOn==='entries'?'entry points':startOn==='exits'?'interactions':'evidence';
    bar.append(action('Back to '+back,'← '+back[0].toUpperCase()+back.slice(1),()=>close()));
    if (history.length) bar.append(action('Previous branch','Previous branch',()=>{
      pending?.abort();
      current=history.pop();
      render();
      panel.querySelector('.trace-steps [aria-pressed=true]').focus({preventScroll:true});
    }));
    const first=current.data?.steps[0];
    if (startOn && first) {
      const incoming=current.direction==='incoming';
      const start=incoming ? first.source : first.target ?? first.source;
      const from=incoming?'Possible callers of ':'Possible calls from ';
      const title=element('strong','',from);
      title.append(element('code','',name(start)));
      bar.append(title);
    } else if (!startOn) bar.append(element('strong','','Possible path'));
    if (!startOn) for (const dir of ['outgoing','incoming']) {
      const button=action('Trace ' + dir,dir==='outgoing'?'Outgoing':'Incoming',()=>start(current.start,dir));
      button.setAttribute('aria-pressed',current.direction===dir);
      bar.append(button);
    }
    panel.replaceChildren(bar);
    return bar;
  }

  function render() {
    source?.abort();
    const {data,start:anchor,direction}=current;
    const bar=heading();
    const note=element('small');
    note.textContent=[data.limited && 'Search limit reached. Narrow the implementation.',
      data.incomplete && 'Some calls or source evidence are missing.',
      startOn ? 'Select a step to read its code. The order may vary.'
        : 'Branches show possible connections. Execution order is unknown.'].filter(Boolean).join(' ');
    bar.append(note);
    if(data.missing)bar.append(element('strong','trace-gap','Gap · The next client call was not reached.'));
    const body=element('div','component-page');
    const items=element('div','component-items trace-steps');
    const reader=element('div','component-preview');
    body.append(items,reader);
    panel.append(body);

    function select(index,showTarget=false) {
      current.index=index;
      current.target=showTarget;
      const step=data.steps[index];
      highlight(data.steps,index);
      const group=groups()[step.from];
      const info=element('div','trace-controls');
      const selected=showTarget ? step.target : step.source;
      if (!startOn) info.append(element('strong','',group.qualified));
      else if (step.kind==='candidate') info.append(element('small','','Possible match by name'));
      const sameEntry = startOn && !index && step.source.file===step.target?.file && step.source.line===step.target?.line;
      if (step.target && step.target.entity!==step.source.entity && !sameEntry) {
        const switchTo=showTarget?(startOn?'Show call site':'Show site'):'Show declaration';
        info.append(action(switchTo,switchTo,()=>select(index,!showTarget)));
      }
      const fn=step.target?.kind==='function' ? step.target : step.source.kind==='function' ? step.source : null;
      if (fn) info.append(explore(fn));
      if (!startOn && !diagram.querySelector('[data-service="'+step.from+'"]')) {
        info.append(action('Centre step','Centre step',()=>{centreStep(String(step.from));highlight(data.steps,index);}));
      }
      for (const peer of step.peers) {
        const link=addresses[peer];
        if (link) info.append(action('Open peer '+qualifiedName(link.to)+' · '+link.lookup.setting,
          'Open peer · '+qualifiedName(link.to),()=>openPeer(link,step.source)));
      }
      if (step.client) info.append(element('small','','The path reaches the selected invocation. Use Find matching calls to check the destination.'));
      else if (step.gap) info.append(element('small','trace-gap',step.alternatives.length ?
        'Gap · Choose a possible branch to inspect separately.' : 'Gap · No supported continuation in this selection.'));
      for (const [i,item] of step.alternatives.entries()) {
        if (!item.entity) continue;
        const title='Follow '+name(item)+' · '+item.path+' · line '+item.line+' · byte '+(item.column+1);
        info.append(action(title,title,()=>start(index===0 && anchor.kind==='entries'
          ? {...anchor,choice:i} : declarationAnchor(item),direction)));
      }
      if (step.additional) info.append(element('small','',step.additional+' other candidates. Narrow the selection.'));
      source?.abort();
      source=new AbortController();
      reader.replaceChildren(info, selected.encoding==='unsupported' ? element('p','','Text preview is unavailable.')
        : preview(name(selected),selected,source.signal,current.cache));
      reader.scrollTop=0;
    }

    for(const [i,step] of data.steps.entries()) {
      const text=label(step);
      const call=step.kind==='bound'||step.kind==='candidate';
      const declaration=!!(startOn && call && step.target?.entity && step.target.entity!==step.source.entity);
      const button=action('Step '+(i+1)+' · '+text,'',()=>select(i,declaration));
      const parent=step.parent==null?'Start': 'From '+(step.parent+1);
      const caption=declaration ? [name(step.target),step.cycle && 'Cycle',step.joined && 'Rejoins'].filter(Boolean).join(' · ') : text;
      const kind=declaration && step.kind==='candidate'?' · Possible call':'';
      button.append(element('strong','',(i+1)+' · '+caption),
        element('small','',parent+kind+' · '+step.source.path+' · line '+(step.source.line??'—')));
      button.classList.toggle('trace-gap',step.gap && !step.client);
      items.append(button);
    }
    select(current.index,current.target);
    items.scrollTop=current.scroll;
    items.onscroll=()=>{if(current?.data===data)current.scroll=items.scrollTop;};
  }

  async function start(anchor,direction,focus) {
    if(panel.hidden) origin=document.activeElement;
    pending?.abort();
    source?.abort();
    if(current?.data)history.push(current);
    if(history.length>16)history.shift();
    current={start:anchor,direction,index:0,target:false,scroll:0,cache:{}};
    panel.hidden=false;
    evidence.hidden=true;
    const status=element('small','','Following written calls…');
    heading().append(status);
    highlight();
    pending=new AbortController();
    const {signal}=pending;
    try {
      const data=await read(signal,{detail:{kind:'operation',start:anchor,direction,candidates:candidates.checked}});
      if(signal.aborted)return;
      if(data.direction!==direction || !data.steps?.length)throw new Error('No trace for this selection.');
      current.data=data;
      if (focus) {
        const i=data.steps.findIndex(({source})=>source.file===focus.file && source.version===focus.version &&
          source.line===focus.line && source.column===focus.column);
        if(i>=0) {
          current.index=i;
          data.steps[i].client=true;
        }
        else data.missing=true;
      }
      render();
      panel.querySelector('.trace-steps [aria-pressed=true]').focus();
    } catch(error) {
      if(!signal.aborted) status.textContent='Gap · '+error.message;
    }
  }
  return {start,close};
}
