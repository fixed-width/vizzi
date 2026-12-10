import {installWorkspaceDelivery} from '/editor-delivery.js';
import {createReviewPreparation} from '/review-delivery.js';
import {installAppHeader} from '/app-header.js';
import {reviewLabel} from "/view-status.js";
import {createMessage,textRow} from "/messages.js";
import {installAppearance,installCodeLayout} from "/appearance.js";
import {pageCount} from "/presentation.js";
import {installSplitter} from "/splitter.js";
import {createReviewController} from "/review-controller.js";
import {createReviewWindowReader} from "/review-windows.js";
import {createInspector} from "/inspector.js";
import {followChanges} from "/updates.js";
import {fetchRead} from "/read-retry.js";

installAppHeader(document.querySelector('body > header'));
const element=id=>document.getElementById(id);
const node=(tag,text)=>{const value=document.createElement(tag);value.textContent=text;return value;};
const sides=["base","working"],inspectors={};
const fileChangeMarks={added:"+",removed:"−",modified:"M",unchanged:"=",unassessed:"?"};
const form=element("comparison-form"),editComparison=element("edit-comparison");
const workspace=element("review-workspace"),reviewPair=document.querySelector(".review-pair");
const filesPanel=element("review-files"),toggleFiles=element("toggle-review-files");
const narrow=matchMedia("(max-width:800px)"),filePanelOpen={wide:true,narrow:false};
const disclosures=[...document.querySelectorAll(".review-disclosure")];
let view,filterTimer,deliveryStatus,editorDelivery,recoveryAction;
let noticeRevision=0;
const deliveryStatusWatchers=new Set();
installAppearance(element("theme"));
const dismissible=new Set(["comparison-error","review-notice"]);
const messages=Object.fromEntries([["review-status","review status"],["comparison-error","comparison error"],["comparison-labels","comparison details"],["review-notice","review notice"],["file-change","file status"],["diff-note","diff note"],["base-evidence","base availability"],["working-evidence","working availability"]].map(([id,label])=>[id,dismissible.has(id)?createMessage(element(id),{label:`Dismiss ${label}`,...(id==="review-notice"?{content:element(id).querySelector("span")}:{})}):textRow(element(id))]));
const recoveryButton=element("review-recovery");
installSplitter(workspace,{key:"review-files",label:"Review files and source widths",initial:width=>Math.min(230,width*.18)/width,minBefore:170,minAfter:400});
installSplitter(reviewPair,{key:"review-pair",label:"Base and target source widths",initial:.5,minBefore:220,minAfter:220});
const outlines=Object.fromEntries(sides.map(side=>{
  const button=element(`toggle-${side}-outline`),layout=element(`${side}-declarations`).parentElement;
  installSplitter(layout,{key:`review-${side}-outline`,label:`${side} declarations and source widths`,initial:width=>Math.min(170,width*.3)/width,minBefore:90,minAfter:130});
  button.addEventListener("click",()=>button.setAttribute("aria-expanded",String(layout.classList.toggle("show-outline"))));
  return [side,{button,layout}];
}));
function updateFilePanel() {
  const open=filePanelOpen[narrow.matches?"narrow":"wide"];
  const returnFocus=!open && filesPanel.contains(document.activeElement);
  filesPanel.hidden=!open;
  toggleFiles.setAttribute("aria-expanded",String(open));
  if(returnFocus)toggleFiles.focus({preventScroll:true});
}
function setFilePanel(open) {
  filePanelOpen[narrow.matches?"narrow":"wide"]=open;
  updateFilePanel();
  if(open)element(narrow.matches?"close-review-files":"review-filter").focus({preventScroll:true});
}
toggleFiles.addEventListener("click",()=>setFilePanel(filesPanel.hidden));
element("close-review-files").addEventListener("click",()=>setFilePanel(false));
narrow.addEventListener("change",updateFilePanel);
updateFilePanel();
function drawerOpen() {return narrow.matches && !filesPanel.hidden;}
document.addEventListener("focusin",event=>{
  if(drawerOpen() && !filesPanel.contains(event.target))setFilePanel(false);
});
function showSetup(open,focus=false) {
  form.hidden=!open;
  editComparison.setAttribute("aria-expanded",String(open));
  editComparison.textContent=open?"Hide setup":"Edit comparison";
  if(focus)(open?element("baseline"):editComparison).focus({preventScroll:true});
}
editComparison.addEventListener("click",()=>showSetup(form.hidden,true));
document.addEventListener("pointerdown",event=>{
  for(const details of disclosures)if(details.open && !details.contains(event.target))details.open=false;
  if(drawerOpen() && !filesPanel.contains(event.target) && !toggleFiles.contains(event.target))setFilePanel(false);
});
document.addEventListener("keydown",event=>{
  if(event.key!=="Escape")return;
  const disclosure=disclosures.find(details=>details.open && details.contains(document.activeElement));
  if(disclosure) {
    disclosure.open=false;
    disclosure.querySelector("summary").focus();
  } else if(drawerOpen())setFilePanel(false);
});
function captureError(message,key){messages["comparison-error"].show(message,key);}
function comparisonMode(){const commits=element("comparison-mode").value==="commits";element("target-field").hidden=!commits;element("target-revision").required=commits;element("compare").textContent=commits?"Compare commits":"Compare with working tree";}
element("comparison-mode").addEventListener("change",comparisonMode);
function cancelFilter(){clearTimeout(filterTimer);filterTimer=undefined;}
const transport=async(uri,options)=>{
  const response=await fetchRead(uri,options);
  if(!response.ok){let message=await response.text();try{message=JSON.parse(message).message ?? message;}catch{}throw Object.assign(new Error(message.slice(0,512)),{status:response.status});}
  return response.status===204?null:response.json();
};
const baseRevision = element("baseline");
const baseHint = element("base-suggestion-hint");
const remoteChoices = element("base-suggestion-choices");
let baseSuggestion, baseEdited = false;

function showBaseReason() {
  if (!baseSuggestion) return;
  const {revision, source, alternatives} = baseSuggestion;
  const reason = baseRevision.value === revision ? source
    : alternatives.includes(baseRevision.value) ? "cached_remote_default" : null;
  const hints = {
    configured: "Configured in Vizzi TOML",
    configured_unavailable: "The configured base revision is unavailable. Enter a local revision.",
    cached_remote_default: "Cached remote default",
    local_convention: "Inferred from the local branch name",
    head_fallback: alternatives.length ? "HEAD fallback. Choose a remote default or enter a revision." : "HEAD fallback. No clear default branch.",
    lookup_failed: "HEAD fallback. Could not look up a suggested base.",
  };
  baseHint.textContent = hints[reason] ?? "";
  baseRevision.setAttribute("aria-invalid", String(reason === "configured_unavailable"));
  element("base-suggestion").hidden = !baseHint.textContent && remoteChoices.hidden;
}

function setBaseRevision(revision) {
  baseEdited = true;
  baseRevision.value = revision;
  showBaseReason();
}

baseRevision.addEventListener("input", () => {
  baseEdited = true;
  showBaseReason();
});
remoteChoices.addEventListener("change", () => {
  if (remoteChoices.value) setBaseRevision(remoteChoices.value);
  remoteChoices.value = "";
});

async function loadBaseSuggestion() {
  try {
    baseSuggestion = await transport("/api/comparisons/base-suggestion", {signal: AbortSignal.timeout(5000)});
  } catch {
    baseSuggestion = {revision: "HEAD", source: "lookup_failed", alternatives: []};
  }
  for (const revision of baseSuggestion.alternatives) {
    const option = node("option", revision.replace(/^refs\/remotes\//, ""));
    option.value = revision;
    remoteChoices.append(option);
  }
  remoteChoices.hidden = baseSuggestion.alternatives.length === 0;
  if (!baseEdited) baseRevision.value = baseSuggestion.revision;
  showBaseReason();
  element("compare").disabled = false;
}

function notice(message,action) {
  const revision=++noticeRevision;
  recoveryAction=action;
  recoveryButton.hidden=!action;
  recoveryButton.textContent=action?.label ?? "";
  messages["review-notice"].show(message,action?.label ? `${message}\n${action.label}` : message);
  return ()=>{if(revision===noticeRevision)notice(null);};
}
for(const side of sides) {
  inspectors[side]=createInspector({source:element(`${side}-source`),space:element(`${side}-space`),outline:element(`${side}-outline`),transport,makeReader:createReviewWindowReader,reflow:true,
    select:entity=>controller.navigate({side,entity:{id:entity.id,index:entity.index,start_line:entity.start_line}}),
    onError:(error,retry,review)=>{
      if(deliveryStatus?.active?.token!==review.token)return;
      const action=error.status===409?undefined:{label:"Retry inspection",run:retry};
      return notice(error.message,action);
    },
    decorateLine:(row,number)=>{
      const changed=Boolean(view?.diff?.edits.some(edit=>number-1>=edit[side].lines.start && number-1<edit[side].lines.end));
      row.classList.toggle("review-removed",changed && side==="base");row.classList.toggle("review-added",changed && side==="working");
    },
  });
  for(const id of [`select-${side}`,`show-${side}`])element(id).addEventListener("click",()=>controller.selectSide(side));
}
const codeLayoutWarning=createMessage(element("code-layout-warning"),{label:"Dismiss code layout warning"});
installCodeLayout(element("code-layout"),enabled=>{
  codeLayoutWarning.show(null);
  for(const side of sides)inspectors[side].setReflow(enabled);
},message=>codeLayoutWarning.show(message));
function renderSide(side) {
  reviewPair.dataset.side=side;
  for(const version of sides)for(const id of [`select-${version}`,`show-${version}`]) {
    element(id).setAttribute("aria-pressed",String(version===side));
  }
}
const capture=()=>Object.fromEntries(sides.map(side=>[side,inspectors[side].position()]));
const controller=createReviewController({transport,capture,onView:render,onNotice:notice,
  onSide:next=>{
    inspectors[view.selection.side].clearDeclaration();
    view=next;
    renderSide(next.selection.side);
  },
  onMutationError:error=>captureError(error.message),
  onDisconnect:()=>messages["review-status"].show("Reconnecting to comparison updates…"),
  onStatus:status=>{
    if(status.ticket!==deliveryStatus?.ticket || status.error?.message!==deliveryStatus?.error?.message)captureError(status.error?.message,status.ticket);
    deliveryStatus=status;for(const watch of [...deliveryStatusWatchers])watch();void editorDelivery?.resume();
    messages["review-status"].show(status.active && !status.error?null:reviewLabel(status));
    workspace.setAttribute("aria-busy",String(status.pending));
    element("refresh-working").disabled=!status.active || status.pending || Boolean(status.active.target);element("refresh-working").hidden=Boolean(status.active?.target);element("close-comparison").disabled=!status.active;
  },
  onHistory:state=>{element("review-back").disabled=!state.canBack;element("review-forward").disabled=!state.canForward;element("review-navigation").setAttribute("aria-busy",String(state.pending));},
  history:{push:state=>history.pushState(state,""),replace:state=>history.replaceState(state,""),go:delta=>history.go(delta)},
});
editorDelivery=installWorkspaceDelivery({mode:'review',
 ready:action=>Boolean(document.querySelector('body > header').clientWidth && (action.kind==='reveal'||deliveryStatus)),
 prepare:createReviewPreparation({current:()=>deliveryStatus,
  subscribe:watch=>{deliveryStatusWatchers.add(watch);return()=>deliveryStatusWatchers.delete(watch);},
  status:signal=>transport('/api/comparisons/status',{signal})})
 });
document.addEventListener('click',event=>{if(event.target.closest?.('#review-file-list button,#change-navigation button,#review-side-switch button,.pane-select,#review-navigation button,#close-comparison,#refresh-working,#review-recovery,[data-declaration]'))editorDelivery.manual();},true);
function rangeLabel(range) {const count=range.end-range.start;return `${count?range.start+1:range.start},${count}`;}
function lineSpan({start,end}) {
  if(start===end)return `at ${start}`;
  return end===start+1?String(end):`${start+1}–${end}`;
}
const changePicker=element("review-hunks");
changePicker.addEventListener("change",()=>{
  const option=changePicker.selectedOptions[0];
  changePicker.value=view?.selection.hunk ?? "";
  if(!option?.value)return;
  editorDelivery.manual();
  void controller.navigate(option.dataset.index===undefined?{hunk:option.value}:{hunkIndex:Number(option.dataset.index)});
});
function renderChangeNavigation(diff,query,selection) {
  const previous=element("hunks-previous"),next=element("hunks-next");
  changePicker.replaceChildren();
  element("change-navigation").hidden=!diff?.hunk_total;
  if(!diff?.hunk_total)return;
  const {hunk_start:start}=query,{hunks,hunk_total:total,next_hunk:following}=diff;
  if(!selection.hunk) {
    const placeholder=node("option","Jump to change");
    placeholder.value="";placeholder.disabled=true;changePicker.append(placeholder);
  }
  function addJump(label,index) {
    const option=node("option",label);
    option.value=`page-${index}`;option.dataset.index=index;changePicker.append(option);
  }
  if(start>0)addJump("Earlier changes…",start-1);
  for(const [index,hunk] of hunks.entries()) {
    const option=node("option",`Change ${start+index+1} of ${total} · −${lineSpan(hunk.base.lines)} / +${lineSpan(hunk.working.lines)}`);
    option.value=hunk.id;changePicker.append(option);
  }
  if(following!=null)addJump("Later changes…",following);
  changePicker.value=selection.hunk ?? "";
  const index=hunks.findIndex(hunk=>hunk.id===selection.hunk);
  const current=start+index;
  previous.disabled=index<0 || current===0;
  next.disabled=current+1>=total;
  previous.onclick=()=>controller.navigate({hunkIndex:current-1});
  next.onclick=()=>controller.navigate({hunkIndex:current+1});
}
element("reveal-change").addEventListener("click",()=>{
  if(!view?.selection.hunk)return;
  const details=element("edit-details");
  details.open=false;
  details.querySelector("summary").focus();
  editorDelivery.manual();
  void controller.navigate({hunk:view.selection.hunk});
});
function pager(previous,next,start,following,action) {
  element(previous).disabled=start===0;element(next).disabled=following==null;
  element(previous).onclick=()=>action(Math.max(0,start-200));element(next).onclick=()=>action(following);
}
function evidence(entry,body,side) {
  if(!entry)return `Absent from ${side}`;
  if(entry.state==="unobserved")return `Not observed: ${entry.unavailable}`;
  const parts=[entry.kind];
  if(entry.bytes!=null)parts.push(entry.bytes===0?"Empty file (0 bytes)":`${entry.bytes.toLocaleString()} bytes`);
  if(entry.executable!=null)parts.push(entry.executable?"executable":"not executable");
  if(entry.literal!=null)parts.push(`literal ${entry.kind==="symlink"?"target":"reference"}: ${entry.literal}${entry.literal_truncated?"… (truncated)":""}`);
  if(entry.unavailable)parts.push(`content unavailable: ${entry.unavailable}`);
  if(body?.error)parts.push(`source unavailable: ${body.error}`);
  if(body?.window && body.window.line_total===0 && entry.bytes>0)parts.push("binary or unsupported text encoding");
  return parts.join(" · ");
}
function shortRevision(revision) {
  return /^[0-9a-f]{40,64}$/.test(revision)?revision.slice(0,8):revision.replace(/^refs\/(heads\/|remotes\/|tags\/)/,"");
}
function render(next) {
  const fileFocus=document.activeElement.closest?.("#review-file-list button")?.dataset.file;
  const changed=next && (!view || next.metadata.origin!==view.metadata.origin);
  view=next;
  const focusSetup=!next && element("close-comparison")===document.activeElement;
  for(const id of ["comparison-identity","comparison-actions","review-navigation"])element(id).hidden=!next;
  workspace.hidden=!next;
  workspace.dataset.token=next?.metadata.token ?? "";
  workspace.dataset.comparison=next?.metadata.comparison ?? "";
  if(!next) {
    messages["review-status"].show("Comparison closed");
    showSetup(true,focusSetup);
    for(const details of disclosures)details.open=false;
    for(const side of sides)inspectors[side].apply({source:null,selection:{}});
    return;
  }
  if(changed) {
    element("comparison-mode").value=next.metadata.target?"commits":"working";
    setBaseRevision(next.metadata.revision);
    element("target-revision").value=next.metadata.target?.revision ?? "HEAD";
    element("scope").value=next.metadata.scope;
    comparisonMode();
    showSetup(false,form.contains(document.activeElement));
  }
  const {metadata,query,file,diff,windows,selection}=next;
  const committed=Boolean(metadata.target),right=committed?"Target":"Working";
  const summary=`${shortRevision(metadata.revision)} → ${committed?shortRevision(metadata.target.revision):"Working tree"}`;
  element("comparison-summary").textContent=summary;
  element("comparison-summary").title=summary;
  messages["comparison-labels"].show(`Base ${metadata.revision} → ${metadata.resolved}\n${committed?`Target ${metadata.target.revision} → ${metadata.target.resolved}`:`Working tree observed ${new Date(metadata.working_started_ms).toISOString()} to ${new Date(metadata.working_finished_ms).toISOString()}. Includes staged, unstaged and non-ignored untracked source on disk.`}\nRepository path ${metadata.scope}`);
  element("select-working").textContent=right;
  element("show-working").textContent=right;
  element("working-pane").setAttribute("aria-label",`${right} source pane`);
  element("working-declarations").setAttribute("aria-label",`${right} declarations`);
  element("working-source").setAttribute("aria-label",`${right} captured source`);
  if(filterTimer===undefined)element("review-filter").value=query.filter;element("include-unchanged").checked=query.unchanged;
  const files=element("review-file-list");files.replaceChildren();
  const totals=next.files.totals;
  const counts=["added","removed","modified","unassessed","unavailable"];
  if(query.unchanged)counts.push("unchanged");
  element("review-counts").textContent=counts.filter(change=>totals[change]>0).map(change=>`${totals[change].toLocaleString()} ${change}`).join(" · ") || "No changes";
  element("file-page-label").textContent=pageCount(next.files.offset,next.files.files.length,next.files.total);
  element("file-pager").hidden=!next.files.offset && next.files.next==null;
  for(const row of next.files.files) {
    const path=`${row.path}${row.path_truncated?"…":""}`,button=node("button","");
    const split=path.lastIndexOf("/")+1;
    const label=node("span",""),directory=node("span",path.slice(0,split)),name=node("span",path.slice(split));
    const change=node("small",fileChangeMarks[row.change] ?? row.change);
    label.className="review-path";
    directory.className="review-directory";
    name.className="review-filename";
    label.append(directory,name);
    change.dataset.change=row.change;
    change.setAttribute("aria-hidden","true");
    button.type="button";button.dataset.file=row.file;button.title=path;button.translate=false;
    button.append(label,change);
    button.setAttribute("aria-label",`${path}, ${row.change}`);
    button.setAttribute("aria-current",String(file?.file===row.file));
    button.addEventListener("click",async()=>{
      if(await controller.navigate({file:row}) && narrow.matches)setFilePanel(false);
    });
    files.append(button);
  }
  if(!next.files.files.length)files.append(node("p",query.filter?"No paths match the filter.":"No files to show. Try including unchanged context."));
  pager("files-previous","files-next",next.files.offset,next.files.next,offset=>controller.navigate({offset}));
  const title=element("review-file-title");
  title.textContent=file?.path ?? "No file selected";
  title.title=file?`${file.path}${file.path_truncated?"…":""}`:"";
  reviewPair.hidden=element("review-side-switch").hidden=!file;
  renderSide(selection.side);
  messages["file-change"].show(file?`${file.change}${file.path_truncated?" · path label truncated":""}`:null);
  renderChangeNavigation(diff,query,selection);
  element("reveal-change").hidden=!selection.hunk;
  messages["diff-note"].show(next.diffError?`Textual changes unavailable. ${next.diffError}`:diff?.hunk_total===0?"No textual changes.":null);
  element("edit-details").hidden=!file;
  element("edit-ranges-section").hidden=!diff?.edit_total;
  element("edit-page-label").textContent=diff?`Change ranges ${diff.edits.length?query.edit_start+1:0}–${query.edit_start+(diff?.edits.length ?? 0)} / ${diff.edit_total}`:"";
  pager("edits-previous","edits-next",query.edit_start,diff?.next_edit,start=>controller.navigate({edit_start:start}));
  element("edit-ranges").textContent=(diff?.edits ?? []).map(edit=>`− lines ${rangeLabel(edit.base.lines)}, bytes [${edit.base.bytes.start}, ${edit.base.bytes.end})\n+ lines ${rangeLabel(edit.working.lines)}, bytes [${edit.working.bytes.start}, ${edit.working.bytes.end})`).join("\n\n");
  for(const side of sides) {
    const body=windows[side],window=body?.window,version=file?.[`${side}_version`];
    element(`${side}-pane`).dataset.version=version ?? "";
    const availability=evidence(file?.[side],body,side==="base"?"Base":right);
    messages[`${side}-evidence`].show(availability);
    const {button,layout}=outlines[side];
    button.hidden=!window?.outline_total;
    if(button.hidden)layout.classList.remove("show-outline");
    button.setAttribute("aria-expanded",String(layout.classList.contains("show-outline")));
    const contexts=body?.contexts ?? [];
    element(`${side}-contexts`).textContent=window?[body.classification.kind==="source_only"?"Source only; no declaration analysis assigned.":"Raw syntax; build configuration unknown.",...contexts.map(c=>`${c.language}: ${c.coverage} · ${c.declarations} declarations\n${c.description}${c.truncated?" (truncated)":""}\n${c.diagnostics.join("\n")}${c.hidden_diagnostics?`\n${c.hidden_diagnostics} more diagnostics`:""}`),body.hidden_contexts?`${body.hidden_contexts} more analysis contexts`:""].filter(Boolean).join("\n"):"No retained textual analysis for this side.";
    const active=selection.side===side && selection.entity?window?.cursor:null;
    inspectors[side].apply({review:{token:metadata.token,comparison:metadata.comparison,side},selection:{file:file?.file,entity:active?.id ?? null},source:window?{id:file.file,path:file.path,version,summary:{lines:window.line_total,declarations:window.outline_total,active}}:null,inspection:window,inspectionPosition:body?.position,emptyText:availability});
  }
  if(fileFocus)[...files.querySelectorAll("button")].find(button=>button.dataset.file===fileFocus)?.focus({preventScroll:true});
}
form.addEventListener("submit",async event=>{event.preventDefault();cancelFilter();element("compare").disabled=true;try{const commits=element("comparison-mode").value==="commits";captureError(null);await controller.create({revision:baseRevision.value,scope:element("scope").value || ".",...(commits?{target_revision:element("target-revision").value}:{})});}finally{element("compare").disabled=false;}});
element("refresh-working").addEventListener("click",()=>controller.refresh());
element("close-comparison").addEventListener("click",()=>{cancelFilter();void controller.close();});
element("review-filter").addEventListener("input",()=>{cancelFilter();filterTimer=setTimeout(()=>{filterTimer=undefined;void controller.navigate({filter:element("review-filter").value,offset:0});},160);});
element("include-unchanged").addEventListener("change",()=>{cancelFilter();void controller.navigate({filter:element("review-filter").value,unchanged:element("include-unchanged").checked,offset:0});});
element("review-back").addEventListener("click",()=>{cancelFilter();controller.move(-1);});
element("review-forward").addEventListener("click",()=>{cancelFilter();controller.move(1);});
window.addEventListener("popstate",event=>{editorDelivery.manual();cancelFilter();void controller.traverse(event.state);});
recoveryButton.addEventListener("click",()=>{cancelFilter();void recoveryAction?.run();});
followChanges({url:"/api/comparisons/events",eventName:"comparison",session:()=>controller.updates()});
void loadBaseSuggestion();
