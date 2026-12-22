// Boundary evidence is local to a component selection. A peer index is meaningful
// only against the ordered address occurrences supplied with this request.
export const kinds = {
  command:'Command', public_function:'Public function', handler:'Handler registration',
  subscriber:'Subscription', callback:'Callback registration', hook_contract:'Hook contract',
  hook_implementation:'Hook implementation', registered_target:'Possible registered target',
  call:'Call', network:'Network request',
  publication:'Possible publication', data_access:'Possible data access',
};

export function boundaryLabel(boundary) {
  if (boundary.kind === 'call' && !boundary.targets.length) return 'Unresolved call';
  return kinds[boundary.kind];
}

const targets = {
  candidate:'Possible target', bound:'Bound target', inline:'Inline callback',
  contract:'Hook contract', implementation:'Implementation', registration:'Registration',
};

export function categoryFilter(heading, kind, reload) {
  const picker = element('select');
  const interactions=kind==='exits';
  picker.setAttribute('aria-label',interactions ? 'Filter interactions' : 'Filter entry points');
  picker.onchange = () => reload(picker.value || undefined);
  heading.append(picker);
  return categories => {
    const value=interactions?'interactions':'';
    const count=(categories.network??0)+(categories.publication??0)+(categories.data_access??0);
    picker.replaceChildren(interactions
      ? new Option('Requests, messages & data · '+count,'interactions')
      : new Option('All kinds',''));
    for (const [key,total] of Object.entries(categories)) {
      const name=key==='call'?'Other calls':kinds[key];
      picker.add(new Option(name+' · '+total,key));
    }
    picker.value = value;
  };
}

export function renderBoundary(reader, entry, {addresses,qualifiedName,openPeer,showSource,displayName,follow,relationships,startOn,nextAction}) {
  const {kind,explanation,targets:choices,additional,peers} = entry.boundary;
  const note = kind === 'call' && !choices.length
    ? 'This call may be local. Vizzi couldn’t match it to one declaration in the selected code.'
    : explanation;
  reader.append(element('small','boundary-note',note));
  const controls = element('div','boundary-actions');
  const preview = element('div');
  let choice;
  if (startOn==='exits') {
    const trace=action('Trace callers','Trace callers',()=>follow(choice));
    trace.className='trace-callers';
    controls.append(trace);
  } else if (nextAction) {
    nextAction.replaceChildren(action('Follow calls','Follow calls',()=>follow(choice)));
  } else controls.append(action('Follow operation','Follow operation',()=>follow(choice)));
  if(relationships && kind==='handler')controls.append(action('Find callers','Find callers',
    ()=>relationships(entry.boundary.operation??entry.source,'callers')));
  if(relationships && ['publication','subscriber'].includes(kind))controls.append(action('Follow channel','Follow channel',
    ()=>relationships(entry.boundary.operation??entry.source,'messages')));
  if (choices.length) {
    if (choices.length > 1) {
      const noun = choices[0].kind === 'implementation' ? 'marked implementations'
        : choices[0].kind === 'contract' ? 'matching contracts' : 'possible targets';
      controls.append(element('strong','', (choices.length + additional) + ' ' + noun));
    }
    const picker = element('select');
    picker.setAttribute('aria-label','Related source');
    picker.add(new Option(kinds[kind] + ' · ' + entry.source.path,'0'));
    for (const [i,choice] of choices.entries()) {
      const item = choice.source;
      const label = [targets[choice.kind],item.entity && displayName(item),item.path,'line ' + item.line].filter(Boolean);
      picker.add(new Option(label.join(' · '),String(i+1)));
    }
    picker.onchange = () => {
      choice=picker.selectedIndex ? picker.selectedIndex-1 : undefined;
      showSource(preview,choices[choice]?.source ?? entry.source);
    };
    controls.append(picker);
    if (additional) controls.append(element('small','',additional + ' more matches. Narrow the selection to inspect them.'));
  } else if (['handler','subscriber','callback'].includes(kind)) {
    controls.append(element('strong','','Unresolved callback in this selection'));
  } else if (kind === 'hook_contract') {
    controls.append(element('strong','','No marked implementation in this selection'));
  }
  for (const index of peers) {
    const link = addresses[index];
    if (!link) continue;
    const name = qualifiedName(link.to) + ' · ' + link.lookup.setting;
    const button = action('Open peer ' + name,'Open peer · ',() => openPeer(link));
    button.append(element('code','',qualifiedName(link.to)),' · ',element('code','',link.lookup.setting));
    button.title = link.source.path + ' · line ' + link.source.line;
    controls.append(button);
  }
  if (controls.childElementCount) reader.append(controls);
  reader.append(preview);
  showSource(preview,entry.source);
}
