// Reader decisions are local to the tab and capture. Neither graph facts nor
// saved implementation selections are changed by linking two participants.
export function associations(dialog, button, {systems, current, focus, selected, openSource, inspectSource, browse}) {
  const groups = new Map();
  let snapshot, retired = false;
  const active = () => JSON.stringify([systems.active(),systems.selection(),current().id]);

  function update() {
    const {view,id} = current();
    if (snapshot !== view.snapshot) {
      retired = groups.size > 0;
      groups.clear();
      snapshot = view.snapshot;
    }
    button.textContent = groups.size ? 'Associations · ' + groups.size : 'Associations';
    button.classList.toggle('linked', id != null && [...groups.values()].some(g=>g.has(active())));
  }

  function participant() {
    const {view,id,title,method} = current();
    if (id == null) return;
    const node = view.map.nodes[id];
    if (!node.source) return;
    const system = systems.active();
    const selection = systems.selection();
    const config = [method,view.selected.label,view.overlay?.label,selection && 'Variables file selection '+selection].filter(Boolean).join(' · ');
    return {system, selection, id, key:active(), title, config, site:node.source, basis:node.root_reason || node.kind};
  }

  button.onclick = () => {
    const item = participant();
    const source = selected(undefined);
    const application = source && {
      key:JSON.stringify(['source',source.map(s=>[s.entity,s.file,s.version,s.path])]),
      source,
      title:source.map(s=>s.entity?s.name+' · '+s.path+' · line '+s.line+' · byte '+(s.column+1):s.path).join(', '),
      config:'Application source',
      basis:'Explicit selection',
    };
    const heading = element('div','catalog-heading');
    heading.append(element('h2','','Service associations'),action('Close associations','Close',()=>dialog.close()));
    const note = element('p','catalog-note','Link participants across systems in this capture. These choices stay in this tab and leave each map unchanged.');
    const body = element('div','catalog-body');
    const start = element('form','association-start');
    const label = element('input');
    label.placeholder = 'Logical service name';
    label.setAttribute('aria-label',label.placeholder);
    label.maxLength = 100;
    label.required = true;
    if (item) {
      label.value = item.title.split(' · ')[0].slice(0,100);
      const submit = element('button','','Start association');
      start.append(element('strong','',item.title+' · '+item.config),label,submit);
      start.onsubmit = event => {
        event.preventDefault();
        const name = label.value.trim();
        if (!name || groups.has(name)) {
          label.setCustomValidity(name ? 'Use a different name or add to the existing association.' : 'Enter a name.');
          label.reportValidity();
          return;
        }
        groups.set(name,new Map([[item.key,item]]));
        retired=false;
        render();
      };
      label.oninput = ()=>label.setCustomValidity('');
    } else {
      start.append(element('strong','','Focus a participant to start or extend an association.'));
    }
    if (retired) note.append(' Choices from the previous capture have been cleared. Check the new declarations before linking them.');
    dialog.replaceChildren(heading,note,start,body);
    dialog.onclose=()=>dialog.replaceChildren();

    function memberRow(member, group, name) {
      const row = element('div','association-member');
      const title = member.title+' · '+member.config;
      const open = action((member.source?'Inspect source ':'Open ')+title,member.title,()=>{
        dialog.close();
        if(member.source)inspectSource(member.source);
        else systems.revisit(member.system,member.selection,()=>focus(member.id));
      });
      const site = member.site;
      const meta = element('div');
      meta.append(open,element('small','',member.config),
        element('small','','Reader choice · '+member.basis));
      if(site)meta.append(browse(site.path+' · line '+site.line,site.line,site));
      if (member.key === item?.key) {
        open.setAttribute('aria-current','true');
        const choices=selected(member.id);
        if(choices)meta.append(element('small','','Selected source · '+choices.map(s=>s.path).join(', ')));
      }
      const unlink = action('Unlink '+title,'Unlink',()=>{
        group.delete(member.key);
        if(!group.size) groups.delete(name);
        render();
      });
      row.append(meta,unlink);
      return row;
    }

    function render() {
      update();
      body.replaceChildren();
      if (!groups.size) body.append(element('p','catalog-note','Start with a component, deployment or program. Then focus another participant and return here to add it.'));
      for (const [name,group] of groups) {
        const block = element('section','association');
        const title = element('div','catalog-heading');
        title.append(element('h3','',name));
        if (item && !group.has(item.key)) title.append(action('Add to '+name,'Add to '+name,()=>{
          group.set(item.key,item);
          render();
        }));
        block.append(title);
        if(application && !group.has(application.key)){
          const add=action('Add application to '+name,'Add application source',()=>{
            group.set(application.key,application);
            render();
          });
          const choice=element('div','association-member');
          choice.append(element('small','',application.title),add);
          block.append(choice);
        }
        for (const member of group.values()) block.append(memberRow(member,group,name));
        if (item && group.has(item.key)) {
          block.append(action('Inspect implementation of '+item.title,'Implementation',()=>{
            dialog.close();
            openSource(item.id);
          }));
        }
        block.append(action('Remove association '+name,'Remove association',()=>{
          groups.delete(name);
          render();
        }));
        body.append(block);
      }
    }
    render();
    dialog.showModal();
  };
  return {update};
}
