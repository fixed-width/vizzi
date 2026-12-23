import {fitContent, installCameraGestures, jumpCamera, zoomCamera} from './camera.js';
import {installZoomControls} from './zoom-controls.js';
import { touchesBranch } from './service-overview.js';

const inventoryNames = {
  compose: ['service', 'services'],
  kubernetes: ['resource', 'resources'],
  backstage: ['catalogue entry', 'catalogue entries'],
  source: ['service folder', 'service folders'],
};

// A compact inventory and a live map use identical participant labels.
export function participantNames(nodes) {
  const labels=new Set(), repeated=new Set();
  for(const {label} of Object.values(nodes)){
    if(labels.has(label))repeated.add(label);
    labels.add(label);
  }
  return node=>{
    const name=!node.context && repeated.has(node.label)?node.label+' · '+node.kind:node.label;
    const qualified=node.context?node.label+' · '+node.context+'/'+node.kind:name;
    return {name,qualified};
  };
}

export function itemNames(provider) {
  return inventoryNames[provider] ?? ['item', 'items'];
}

export function mapCounts(provider, count, connections) {
  const names = itemNames(provider);
  return count + ' ' + names[count === 1 ? 0 : 1] + ' · ' + connections +
    (connections === 1 ? ' connection' : ' connections');
}

export const layerLabels = {base:'Base', overlay:'Overlay', both:'Both files'};

// A service can appear in both files while just one file declares an arrow.
export const connectionOrigins = {
  base: {badge:'Base', label:'Base only'},
  overlay: {badge:'Added', label:'Added by overlay'},
  both: {badge:'Both', label:'Both files'},
};

export function referenceLayer(link) {
  if (link.also_in_base) return 'both';
  return link.overlay ? 'overlay' : 'base';
}

export function connectionLayer(links) {
  const first = referenceLayer(links[0]);
  return links.every(link=>referenceLayer(link)===first) ? first : 'both';
}

export function connectionLabel(pair, relations) {
  const [first] = pair.links;
  const size = pair.links.length;
  if (pair.kind === 'both') {
    const kinds = new Set(pair.links.map(link => link.kind));
    return size === 2 && kinds.has('startup') && kinds.has('address')
      ? 'Dependency + address' : size + ' reasons';
  }
  if (size === 1 && (first.operation || (pair.kind === 'address' && first.label.length <= 16))) {
    return first.label;
  }
  const name = pair.kind === 'startup' ? 'Depends on'
    : relations.find(item => item.id === pair.kind)?.label ?? first.label;
  return size > 1 ? name + ' × ' + size : name;
}

export function connectionTitle(pair, roles, nodes) {
  const {from, to} = pair;
  const same = roles[from].name === roles[to].name;
  function name(id) {
    if (!same) return roles[id].name;
    if (nodes[from].kind !== nodes[to].kind) return nodes[id].kind + ' ' + nodes[id].label;
    return roles[id].qualified;
  }
  return name(from) + ' → ' + name(to) + ' · ' + pair.label;
}

// A row and its visibility action share the active tab position in the list.
export function inventoryKeys(inventoryList, search) {
  inventoryList.addEventListener('focusin', event => {
    const row = event.target.closest('.inventory-row');
    if (!row) return;
    for (const button of inventoryList.querySelectorAll('.inventory-row button[tabindex="0"]')) button.tabIndex = -1;
    for (const button of row.children) button.tabIndex = 0;
  });
  function navigateRows(event) {
    const row = event.target.closest('.inventory-row');
    const rows = inventoryList.querySelectorAll('.inventory-row');
    const next = {
      Home: rows[0], End: rows[rows.length-1],
      ArrowDown: row ? row.nextElementSibling : rows[0],
      ArrowUp: row ? row.previousElementSibling : rows[rows.length-1],
    }[event.key];
    if (!(next instanceof HTMLElement) || (!row && !event.key.startsWith('Arrow'))) return;
    const target = next.querySelector(event.target.hasAttribute('data-visibility') ? '[data-visibility]' : 'button:enabled');
    if (target) {
      event.preventDefault();
      target.focus();
    }
  }
  search.addEventListener('keydown',navigateRows);
  inventoryList.addEventListener('keydown',navigateRows);
}

// Small sets show the reasons side by side. Paged and long lists keep a picker.
export function referencePicker(pair, evidence, layered) {
  const root = element('div', 'reasons');
  root.setAttribute('role','group');
  root.setAttribute('aria-label','Connection reasons');
  const label = link => link.label + ' · line ' + link.source.line;
  // Prefer the actionable address on the initial visit. Explicit choices
  // from a summary, a trace or a saved selection still win.
  const selected = pair.links.findIndex(link=>link.lookup);
  const picker = {
    root, selectedIndex: Math.max(0, selected),
    focus() { (root.querySelector('select, [aria-pressed=true]') ?? evidence).focus(); },
    render() {
      root.replaceChildren();
      if (pair.page || pair.links.length > 4) {
        const list = element('select');
        list.setAttribute('aria-label','Written reference');
        for (const link of pair.links) {
          const prefix = layered ? layerLabels[referenceLayer(link)] + ' · ' : '';
          list.add(new Option(prefix + label(link)));
        }
        list.onchange = () => picker.choose(list.selectedIndex);
        root.append(list);
      } else if (pair.links.length === 1) {
        const item = element('strong');
        item.append(element('code','',pair.links[0].label),' · line '+pair.links[0].source.line);
        if (layered) item.dataset.layer = referenceLayer(pair.links[0]);
        root.append(item);
      } else {
        for (const [index, link] of pair.links.entries()) {
          const reason = link.kind === 'startup' ? 'Dependency' : link.kind === 'address' ? 'Address' : '';
          const title = (reason ? reason + ' · ' : '') + label(link);
          const button = action(title,'',()=>picker.choose(index));
          button.append(reason ? reason+' · ' : '',element('code','',link.label),' · line '+link.source.line);
          if (layered) {
            button.dataset.layer = referenceLayer(link);
            button.setAttribute('aria-description',layerLabels[button.dataset.layer]);
          }
          root.append(button);
        }
      }
    },
    choose(index) {
      if (picker.selectedIndex === index) return;
      picker.selectedIndex = index;
      picker.onchange();
    },
    sync() {
      const select = root.querySelector('select');
      if (select) {
        select.selectedIndex = picker.selectedIndex;
        if (layered) select.dataset.layer = referenceLayer(pair.links[picker.selectedIndex]);
      }
      for (const [i,button] of root.querySelectorAll('button').entries()) {
        button.setAttribute('aria-pressed',i === picker.selectedIndex);
      }
    },
  };
  picker.render();
  return picker;
}

// Format literals in provider guidance as text nodes, never as HTML.
export function configurationText(text) {
  const fragment=document.createDocumentFragment();
  const literals=/\b(?:API_URL=http:\/\/api:8080|depends_on|env_file|envFrom|env|extends|metadata\.name|configMapKeyRef|configMapRef|valueFrom|apps\/v1|v1)\b/g;
  let start=0;
  for(const match of text.matchAll(literals)){
    fragment.append(text.slice(start,match.index),element('code','',match[0]));
    start=match.index+match[0].length;
  }
  fragment.append(text.slice(start));
  return fragment;
}

const filterHelp = {
  startup: 'A → B means Compose starts B before A because A lists B in depends_on. It doesn’t show a network request.',
  address: 'A → B means a setting in A points to B, for example API_URL=http://api:8080. The code may never use it.',
  selector: 'A Service points to workloads whose labels match its selector.',
  system: 'A catalogue entry points to its declared system.',
  owner: 'A catalogue entry points to its declared owner.',
  provides: 'A component points to an API it provides.',
  consumes: 'A component points to an API it uses.',
  http: 'A request in one folder matches a route in a sibling folder.',
};

export function explainFilters(dialog, method) {
  const list = dialog.querySelector('dl');
  list.replaceChildren(element('dt','','All connections'),
    element('dd','','Show every kind of arrow. A single arrow can have several reasons.'));
  for (const relation of method.relations) {
    const help=element('dd');
    help.append(configurationText(filterHelp[relation.id] ?? method.help));
    list.append(element('dt','',relation.filter),help);
  }
  list.append(element('dt','','Direction'),
    element('dd','','Incoming arrows end at the selected item. Outgoing arrows start there. Both directions shows each direct arrow once. A self-reference counts as both incoming and outgoing.'));
  dialog.showModal();
}

// Direction is relative to the focus. The connection-type filter counts
// the whole visible neighbourhood, including expanded branches.
export function updateFilters(filters, direction, {method, all, focus, filter, branches}) {
  const counts = new Map();
  let incoming = 0, outgoing = 0, both = 0;
  for (const pair of all ?? []) {
    const kinds = new Set(pair.links.map(link=>link.kind));
    if (filter === 'all' || kinds.has(filter)) {
      if (pair.from === focus) outgoing++;
      if (pair.to === focus) incoming++;
      if (pair.from === focus || pair.to === focus) both++;
    }
    if (branches && !touchesBranch(pair,branches,direction.value)) continue;
    counts.set('all',(counts.get('all') ?? 0)+1);
    for (const kind of kinds) counts.set(kind,(counts.get(kind) ?? 0)+1);
  }
  const label = (name, count) => all ? name + ' (' + count + ')' : name;
  const names = new Map(method.relations.map(item=>[item.id,item.filter]));
  names.set('all','All connections');
  for (const option of filters.options) option.textContent = label(names.get(option.value), counts.get(option.value) ?? 0);
  direction.options[0].textContent = label('Both directions',both);
  direction.options[1].textContent = label('Incoming only',incoming);
  direction.options[2].textContent = label('Outgoing only',outgoing);
  return {incoming,outgoing,both};
}

// A pin keeps a loaded window in the live page. Only its coordinates can
// cross a page navigation. The new page reads the versioned window again.
export const mapPositionCodec = {
  encode(key,value) {
    if (key==='pin' && value) return {name:value.name, descriptor:value.descriptor, snapshot:value.source?.snapshot ?? value.snapshot};
    if (value instanceof Set) return {mapType:'set',items:[...value]};
    if (value instanceof Map) return {mapType:'map',items:[...value]};
    return value;
  },
  decode(key,value) {
    if (value?.mapType==='set') return new Set(value.items);
    if (value?.mapType==='map') return new Map(value.items);
    return value;
  },
};

// The diagram has a camera. Other representations remain scrollable documents.
export function diagramCamera(surface, bar, {fitOnOpen=false}={}) {
  let frame, draw, bounds, camera, drag, framing, overview;
  const viewport=()=>({width:surface.clientWidth,height:surface.clientHeight});
  const controls=installZoomControls(surface,bar,{
    fit:()=>fit(false),
    zoom:factor=>{
      const {width,height}=viewport();
      zoom({x:width/2,y:height/2},factor);
      paint();
    },
  });
  function paint() {
    if(!frame)return;
    draw(camera.scale);
    frame.style.transform='translate('+camera.x+'px,'+camera.y+'px)';
    controls.update(camera.scale,true,true);
  }
  function center() {
    const node=frame.querySelector('.origin');
    if(!node)return;
    const {width,height}=viewport();
    camera=jumpCamera(camera,{x:node.offsetLeft+node.offsetWidth/2,y:node.offsetTop},width,height);
    paint();
  }
  function fit(readable) {
    if(!frame)return;
    framing=readable?'readable':'fit';
    camera=fitContent(bounds,viewport(),null,1.3);
    if(readable && camera.scale<.78) {
      camera.scale=.78;
      if(!overview)return center();
      camera.x=16;
      camera.y=16;
    }
    paint();
  }
  function zoom(point,factor) {
    framing=null;
    camera=zoomCamera(camera,point,factor);
  }
  function pan(x,y) {
    framing=null;
    camera.x+=x;
    camera.y+=y;
  }
  function cancelDrag() {
    drag=null;
    surface.classList.remove('panning');
  }
  installCameraGestures(surface,{pan,zoom,changed:paint,accepts:()=>!!frame,cancelDrag});
  surface.addEventListener('pointerdown',event=>{
    if (!frame || event.button!==0 || event.target.closest('button,.hit'))return;
    surface.setPointerCapture(event.pointerId);
    drag=event;
    surface.classList.add('panning');
  });
  surface.addEventListener('pointermove',event=>{
    if(drag?.pointerId!==event.pointerId)return;
    pan(event.clientX-drag.clientX,event.clientY-drag.clientY);
    drag=event;
    paint();
  });
  for(const type of ['pointerup','pointercancel','lostpointercapture']) {
    surface.addEventListener(type,event=>{if(drag?.pointerId===event.pointerId)cancelDrag();});
  }
  let tabbing=false;
  surface.ownerDocument.addEventListener('keydown',event=>{tabbing=event.key==='Tab';},true);
  surface.ownerDocument.addEventListener('keyup',()=>{tabbing=false;},true);
  surface.addEventListener('focusin',event=>{
    if(!frame || !tabbing || !event.target.matches('button'))return;
    const box=event.target.getBoundingClientRect(), area=surface.getBoundingClientRect();
    const dx=Math.max(0,area.left+4-box.left)+Math.min(0,area.right-4-box.right);
    const dy=Math.max(0,area.top+4-box.top)+Math.min(0,area.bottom-4-box.bottom);
    if(dx || dy){pan(dx,dy);paint();}
  });
  new ResizeObserver(()=>{
    if(!frame)return;
    if(framing)fit(framing==='readable');
    else if(!overview) {
      const node=frame.querySelector('.origin')?.getBoundingClientRect();
      const box=surface.getBoundingClientRect();
      if(node && (node.left<box.left || node.right>box.right || node.top<box.top || node.bottom>box.bottom))center();
    }
  }).observe(surface);
  return {
    center(){framing=null;center();},
    position:()=>frame?{camera:{...camera}}:{},
    detach(){
      cancelDrag();
      surface.classList.remove('diagram');
      controls.update(1,false,false);
      frame=draw=null;
    },
    attach(renderer,position,whole){
      overview=whole;
      surface.classList.add('diagram');
      frame=surface.querySelector('.frame');
      draw=renderer;
      const size=draw(1);
      const b=size.bounds;
      bounds=b ? {...b,x:b.x-b.width/2,y:b.y-b.height/2} : {x:0,y:0,width:size.width,height:size.height};
      framing=null;
      if(!position?.camera)fit(!fitOnOpen);
      else {camera={...position.camera};paint();}
    },
  };
}
