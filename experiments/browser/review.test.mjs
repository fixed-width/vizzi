import assert from "node:assert/strict";
import {spawnSync} from "node:child_process";
import {writeFile,rm,mkdir} from "node:fs/promises";
import {join} from "node:path";
import {buildHost,browser,startHost,workspace,paint} from "./support.mjs";

if(!process.argv.includes("--no-build"))buildHost();
const screenshots=process.argv.includes("--screenshots")?process.argv[process.argv.indexOf("--screenshots")+1]:null;
if(process.argv.includes("--screenshots"))assert.ok(screenshots && !screenshots.startsWith("--"),"--screenshots needs a fresh directory");
if(screenshots)await mkdir(screenshots);
const argumentsList="first_argument, second_argument, third_argument, fourth_argument, fifth_argument";
const rustLine=name=>`fn ${name}() { combine(${argumentsList}); }`;
const rustFile=name=>`${rustLine(name)}\r\nfn context() {}\r\n`;
const spacedLine=`left${" \t".repeat(55)}right`;
const declarationSource=[...Array.from({length:3},(_,index)=>`value_${index} = combine(${Array(16).fill("input_argument").join(", ")})`),
  "def wrapped_target():", "    pass", ...Array(35).fill("# context after the declaration"), ""].join("\n");
const manyChanges=marker=>Array.from({length:201},(_,index)=>[
  index===149?`value_${index} = combine("${marker}_${index}", ${argumentsList})`:`value_${index} = "${marker}_${index}"`,
  ...Array.from({length:8},(_,line)=>index===200?`context_${line} = combine(${argumentsList})`:`# context ${index} ${line}`),
].join("\n")).join("\n")+"\n";
const input=await workspace({files:{"a.rs":rustFile("before"),"a.py":"def before():\n    pass\n","many.py":manyChanges("before"),"reader.rs":"pub trait Reader { fn read(&self); }\n","removed.txt":"before\n"}});
const git=(...args)=>{const r=spawnSync("git",["-C",input.root,"-c","core.hooksPath=/dev/null","-c","user.name=Fixture","-c","user.email=fixture@example.invalid",...args],{encoding:"utf8",env:{...process.env,GIT_CONFIG_GLOBAL:"/dev/null",GIT_CONFIG_NOSYSTEM:"1"}});assert.equal(r.status,0,r.stderr);return r.stdout.trim();};
let chromium,host,context;
try {
  git("init","--quiet","--initial-branch=main","--template=");git("add",".");git("commit","--quiet","-m","base");
  git("switch","--quiet","-c","topic");
  await writeFile(join(input.root,"a.py"),"def after():\n    pass\n");
  git("add","a.py");git("commit","--quiet","-m","topic");
  await writeFile(join(input.root,"a.rs"),rustFile("after"));
  await writeFile(join(input.root,"many.py"),manyChanges("after"));
  await writeFile(join(input.root,"declarations.py"),declarationSource);
  await writeFile(join(input.root,"spaced.txt"),`${spacedLine}\nnext line\n`);
  await writeFile(join(input.root,"notes.md"),"# Notes\n\n<!-- note --> visible text\n\n<img src=x onerror=window.injected=true>\n");
  await writeFile(join(input.root,"binary.bin"),Buffer.from([0,255]));await rm(join(input.root,"removed.txt"));
  host=await startHost(input,1);chromium=await browser({desktopBus:false});context=await chromium.newContext({viewport:{width:1440,height:1000}});const page=await context.newPage(),errors=[];
  page.on("pageerror",error=>errors.push(error.message));
  let windowResponses=0;
  await page.route(/\/api\/comparisons\/[^/]+\/window\?/,async route=>{
    const response=await route.fetch();
    if(response.status()===200){
      const {window,side}=await response.json();
      assert.ok(window.lines.length<=96);
      assert.ok(window.outline.length<=200);
      assert.ok(["base","working"].includes(side));
      windowResponses++;
    }
    await route.fulfill({response});
  });
  const dormant=async()=>{const response=await fetch(`${host.url}/api/status`);assert.equal(response.status,200);const status=await response.json();assert.equal(status.readiness,"not_started");assert.equal(status.snapshot,null);assert.equal(status.measurements,null);};
  await dormant();
  const eventsPath="**/api/comparisons/events";
  let connectionAttempts=0,releaseReconnect;
  const reconnect=new Promise(resolve=>{releaseReconnect=resolve;});
  const interruptUpdates=async route=>{
    connectionAttempts++;
    if(connectionAttempts===1)return route.abort();
    await reconnect;
    return route.continue();
  };
  await page.route(eventsPath,interruptUpdates);
  await page.goto(`${host.url}/compare`);
  await page.waitForFunction(()=>document.querySelector("#review-status").textContent.includes("Reconnecting"));
  assert.equal(await page.getByRole("button",{name:"Reconnect",exact:true}).count(),0);
  releaseReconnect();
  await page.waitForFunction(()=>!document.querySelector("#review-status").textContent.includes("Reconnecting"));
  assert.ok(connectionAttempts>=2);
  await page.unroute(eventsPath,interruptUpdates);
  await page.waitForFunction(()=>document.getElementById("baseline").value==="refs/heads/main");
  assert.match(await page.locator("#base-suggestion-hint").textContent(),/Suggested from a common default branch name/);
  const settings=page.locator("#workspace-settings > summary"),codeLayout=page.getByLabel("Code layout",{exact:true});
  const setCodeLayout=async value=>{
    await settings.click();
    await codeLayout.selectOption(value,{timeout:3000});
    await page.keyboard.press("Escape");
  };
  await page.getByRole("button",{name:"Compare with working tree",exact:true}).click();
  await page.waitForFunction(()=>document.querySelector("#review-workspace").dataset.token);
  const token=await page.locator("#review-workspace").getAttribute("data-token");
  const editComparison=page.getByRole("button",{name:"Edit comparison",exact:true});
  assert.equal(await page.locator("#comparison-form").isVisible(),false,"captured comparison frees the setup space");
  assert.equal(await editComparison.isVisible(),true);
  const choose=async path=>{await page.locator("#review-file-list button").filter({hasText:path}).click();await page.waitForFunction(path=>document.querySelector("#review-file-title").textContent===path && document.querySelector("#review-navigation").getAttribute("aria-busy")==="false",path);await paint(page);};
  const diffPath=/\/api\/comparisons\/[^/]+\/diff\?/;
  const busy=route=>route.fulfill({status:429,json:{message:"Comparison inspection is busy"}});
  let transientRefusals=0;
  const transient=route=>++transientRefusals===1?busy(route):route.continue();
  await page.route(diffPath,transient);
  await choose("a.py");
  assert.ok(transientRefusals>=2);
  await page.unroute(diffPath,transient);
  assert.match(await page.locator("#base-source").textContent(),/def before/);
  assert.match(await page.locator("#working-source").textContent(),/def after/);
  const fileFilter=page.getByLabel("Filter files",{exact:true});
  await fileFilter.fill("é".repeat(129));
  const filterError=page.getByText("The file filter is too long. Shorten it to 256 bytes or fewer.",{exact:true});
  await filterError.waitFor();
  assert.equal(await page.locator("#review-file-title").textContent(),"a.py");
  await fileFilter.fill("a.py");
  await page.waitForFunction(()=>document.querySelectorAll("#review-file-list button").length===1);
  assert.equal(await filterError.isVisible(),false);
  await fileFilter.clear();
  await page.locator("#review-file-list button").filter({hasText:"a.rs"}).waitFor();
  await editComparison.click();
  const scope=page.getByLabel("Repository path",{exact:true});
  await scope.fill("../src");
  const invalidScopeResponse=page.waitForResponse(response=>response.url().endsWith("/api/comparisons") && response.status()===400);
  await page.getByRole("button",{name:"Compare with working tree",exact:true}).click();
  await invalidScopeResponse;
  const captureError=page.locator("#comparison-error");
  await captureError.waitFor();
  const scopeError=await captureError.textContent();
  assert.match(scopeError,/path|scope/i);
  await page.route(diffPath,busy);
  await page.locator("#review-file-list button").filter({hasText:"a.rs"}).click();
  const retry=page.getByRole("button",{name:"Try again",exact:true});
  await retry.waitFor();
  assert.equal(await page.locator("#review-file-title").textContent(),"a.py");
  assert.equal(await page.getByRole("button",{name:"Open current comparison",exact:true}).count(),0);
  const storage=await page.evaluateHandle(()=>Storage.prototype.setItem);
  await page.evaluate(save=>{
    Storage.prototype.setItem=function(key,value){
      if(key==="vizzi.visual.code-layout")throw new DOMException("Storage full","QuotaExceededError");
      return save.call(this,key,value);
    };
  },storage);
  await setCodeLayout("original");
  await page.getByText("This browser could not save the code layout preference.").waitFor();
  assert.equal(await retry.isVisible(),true,"the settings warning preserves inspection recovery");
  await page.evaluate(save=>{Storage.prototype.setItem=save;},storage);
  await storage.dispose();
  await setCodeLayout("smart");
  await page.unroute(diffPath,busy);
  await retry.click();
  await page.waitForFunction(()=>document.querySelector("#review-file-title").textContent==="a.rs");
  await paint(page);
  assert.equal(await scope.inputValue(),"../src");
  assert.equal(await captureError.isVisible(),true);
  assert.equal(await captureError.textContent(),scopeError);
  await page.setViewportSize({width:568,height:260});await paint(page);
  const shortPane=page.locator("#working-source");
  assert.ok((await shortPane.boundingBox()).height>=80,"retained source has a readable viewport below the setup error");
  await shortPane.scrollIntoViewIfNeeded();
  assert.ok(await page.evaluate(()=>scrollY>0),"short viewports scroll to retained source");
  await page.setViewportSize({width:1440,height:1000});await paint(page);
  await scope.fill(".");
  await page.getByRole("button",{name:"Hide setup",exact:true}).click();
  await page.getByRole("button",{name:"Dismiss comparison error",exact:true}).click();
  assert.match(await page.locator("#base-source").textContent(),/before/);assert.match(await page.locator("#working-source").textContent(),/after/);
  assert.equal(await page.locator("#base-source .review-removed").count(),1);assert.equal(await page.locator("#working-source .review-added").count(),1);
  await page.setViewportSize({width:1280,height:720});await paint(page);
  const baseBox=await page.locator("#base-source").boundingBox();
  assert.ok(baseBox.width>=470 && baseBox.height>=440,JSON.stringify(baseBox));
  const baseChange=page.locator("#base-source .review-removed");
  const workingChange=page.locator("#working-source .review-added");
  for(const row of [baseChange,workingChange]) {
    await row.locator(".reflow-segment").nth(1).waitFor({timeout:3000});
    assert.equal(await row.evaluate(line=>line.offsetTop+line.offsetHeight===line.nextElementSibling.offsetTop),true);
    assert.equal(await row.evaluate(line=>{const pane=line.closest(".review-source");return pane.scrollWidth===pane.clientWidth;}),true);
  }
  assert.equal(await workingChange.locator(".syntax-keyword").first().textContent(),"fn");
  const copyLine=row=>row.evaluate(row=>{
    const range=document.createRange(),selection=getSelection();
    range.setStart(row.querySelector(".source-text"),0);
    range.setEnd(row.nextElementSibling.querySelector(".source-text"),0);
    selection.removeAllRanges();selection.addRange(range);
    const clipboardData=new DataTransfer();
    document.dispatchEvent(new ClipboardEvent("copy",{bubbles:true,cancelable:true,clipboardData}));
    selection.removeAllRanges();
    return clipboardData.getData("text/plain");
  });
  assert.equal(await copyLine(workingChange),`${rustLine("after")}\r\n`);
  await setCodeLayout("original");
  for(const row of [baseChange,workingChange]) {
    assert.equal(await row.locator(".reflow-segment").count(),1);
    assert.equal(await row.evaluate(line=>{const pane=line.closest(".review-source");return pane.scrollWidth>pane.clientWidth;}),true);
  }
  await setCodeLayout("smart");
  for(const row of [baseChange,workingChange])await row.locator(".reflow-segment").nth(1).waitFor({timeout:3000});
  const filesToggle=page.getByRole("button",{name:"Files",exact:true});
  await filesToggle.click();await paint(page);
  assert.equal(await page.locator("#review-file-list").isVisible(),false);
  assert.ok((await page.locator("#base-source").boundingBox()).width>baseBox.width);
  await filesToggle.click();
  await page.getByText("Comparison details",{exact:true}).click();
  assert.match(await page.locator("#comparison-labels").innerText(),/Files read from disk/);
  await page.keyboard.press("Escape");
  await page.getByText("File details",{exact:true}).click();
  assert.match(await page.locator("#edit-ranges").innerText(),/Base · line 1, bytes \[.*\nWorking · line 1, bytes \[/);
  await page.keyboard.press("Escape");
  for(const [path,language] of [["a.rs","Rust"],["a.py","Python"]]){
    await choose(path);
    await page.locator("#working-pane").getByText("Source details",{exact:true}).click();
    assert.match(await page.locator("#working-contexts").innerText(),new RegExp(`${language} · Syntax parsed`));
    await page.keyboard.press("Escape");
  }
  await choose("a.rs");
  if(screenshots)await page.screenshot({path:join(screenshots,"desktop.png"),fullPage:true});
  await page.setViewportSize({width:1440,height:1000});
  assert.equal(await page.locator("#working-outline").isVisible(),false);
  await page.locator("#toggle-working-outline").click();
  await page.locator("#working-outline button").filter({hasText:"after"}).click();
  await page.waitForFunction(()=>document.querySelector('#working-outline [aria-current="true"]'));
  assert.equal(await page.locator("#select-working").getAttribute("aria-pressed"),"true");
  await page.getByLabel("Show unchanged files").check();await page.getByLabel("Filter files",{exact:true}).fill("reader.rs");
  await page.waitForFunction(()=>document.querySelector("#review-file-list").textContent.includes("reader.rs"));await choose("reader.rs");
  assert.match(await page.locator("#working-source").textContent(),/Reader/);
  await page.getByRole("button",{name:"Back",exact:true}).click();
  await page.waitForFunction(()=>document.querySelector("#review-file-title").textContent==="a.rs");
  assert.ok(await page.locator('#working-outline [aria-current="true"]').count());
  await page.goForward();await page.waitForFunction(()=>document.querySelector("#review-file-title").textContent==="reader.rs");
  await page.getByLabel("Filter files",{exact:true}).fill("");await page.waitForFunction(()=>document.querySelector("#review-file-list").textContent.includes("removed.txt"));
  await choose("declarations.py");
  await page.setViewportSize({width:580,height:360});await paint(page);
  const workingOutline=page.locator("#toggle-working-outline");
  if(await workingOutline.getAttribute("aria-expanded")==="false")await workingOutline.click();
  await page.locator("#working-outline").getByRole("button",{name:/wrapped_target/}).click();
  await page.waitForFunction(()=>document.querySelector('#working-outline [aria-current="true"]')?.textContent.includes("wrapped_target"));
  const declaration=page.locator('#working-source [data-line="4"]');
  assert.equal(await declaration.evaluate(row=>{
    const pane=row.closest(".review-source"),top=row.offsetTop-pane.scrollTop;
    return top>=0 && top+22<=pane.clientHeight;
  }),true,"selecting a declaration reveals it below wrapped context");
  await page.setViewportSize({width:1440,height:1000});await paint(page);
  await choose("spaced.txt");
  const spacedRow=page.locator('#working-source [data-line="1"]');
  await spacedRow.locator(".reflow-segment").nth(1).waitFor();
  assert.equal(await spacedRow.evaluate(row=>{
    const pane=row.closest(".review-source");return pane.scrollWidth===pane.clientWidth;
  }),true,"whitespace at a wrap point fits the pane");
  assert.equal(await copyLine(spacedRow),`${spacedLine}\n`);
  await choose("removed.txt");assert.match(await page.locator("#base-source").textContent(),/before/);assert.match(await page.locator("#working-evidence").textContent(),/absent from the working version/);
  await choose("notes.md");assert.equal(await page.locator("#base-source .code-line").count(),0);assert.match(await page.locator("#working-source").textContent(),/<img/);assert.equal(await page.locator("#working-source img").count(),0);assert.equal(await page.evaluate(()=>window.injected),undefined);
  assert.equal(await page.locator("#working-source .syntax-keyword").textContent(),"# Notes");
  assert.equal(await page.locator("#working-source .syntax-comment").textContent(),"<!-- note -->");
  assert.match(await page.locator("#working-source").textContent(),/<!-- note --> visible text/);
  await choose("binary.bin");assert.match(await page.locator("#diff-note").textContent(),/unavailable/i);assert.match(await page.locator("#working-evidence").textContent(),/binary|unsupported/);
  await page.getByRole("button",{name:"Refresh from disk",exact:true}).click();await page.waitForFunction(token=>document.querySelector("#review-workspace").dataset.token!==token,token);
  const replacement=await page.locator("#review-workspace").getAttribute("data-token");
  await page.getByRole("button",{name:"Back",exact:true}).click();await page.waitForFunction(()=>document.querySelector("#review-notice").textContent.includes("The comparison for that location is no longer available."));assert.equal(await page.locator("#review-workspace").getAttribute("data-token"),replacement);
  assert.equal(await page.locator("#review-file-title").textContent(),"binary.bin");
  assert.equal(await page.getByRole("button",{name:"Open current comparison",exact:true}).count(),0);
  await page.getByRole("button",{name:"Dismiss review notice",exact:true}).click();
  await choose("many.py");
  const eofPane=page.locator("#working-source");
  const lastRow=eofPane.locator('[data-line="1809"]');
  for(const jumpToEnd of [()=>eofPane.press("End"),()=>eofPane.evaluate(pane=>{pane.scrollTop=pane.scrollHeight;})]) {
    assert.equal(await lastRow.count(),0,"the final source window starts unloaded");
    await jumpToEnd();
    await lastRow.locator(".reflow-segment").nth(1).waitFor({state:"attached"});
    await page.waitForFunction(()=>{
      const pane=document.getElementById("working-source");
      return Math.abs(pane.scrollTop+pane.clientHeight-pane.scrollHeight)<=1;
    });
    await eofPane.evaluate(pane=>{pane.scrollTop=0;});
    await eofPane.locator('[data-line="1"]').waitFor({state:"attached"});
  }
  const picker=page.getByLabel("Jump to change",{exact:true});
  const jumpTo=async number=>{
    const option=picker.locator("option").filter({hasText:`Change ${number} of 201`});
    await picker.selectOption(await option.getAttribute("value"));
  };
  const atChange=number=>page.waitForFunction(number=>document.querySelector("#review-hunks").selectedOptions[0]?.textContent.startsWith(`Change ${number} of 201`),number);
  await jumpTo(200);await atChange(200);
  await page.getByRole("button",{name:"Next change",exact:true}).click();await atChange(201);
  assert.match(await page.locator("#working-source .review-added").textContent(),/after_200/);
  await page.getByRole("button",{name:"Previous change",exact:true}).click();await atChange(200);
  assert.equal(await page.locator("#base-source .review-removed").filter({hasText:"before_199"}).count(),1);
  await page.setViewportSize({width:801,height:768});
  await page.getByRole("separator",{name:"Review files and source widths"}).press("End");await paint(page);
  const overflowingControls=selector=>page.evaluate(selector=>{
    const overflow=[];
    for(const row of document.querySelectorAll(selector)) {
      const bounds=row.getBoundingClientRect();
      for(const control of row.children) {
        if(control.hidden)continue;
        const rect=control.getBoundingClientRect();
        if(rect.left<bounds.left-1 || rect.right>bounds.right+1)overflow.push(control.id || control.textContent);
      }
    }
    return overflow;
  },selector);
  assert.deepEqual(await overflowingControls(".review-file-toolbar"),[],"change controls fit the resized source column");
  await choose("a.rs");
  assert.deepEqual(await overflowingControls(".side-heading"),[],"pane controls fit the resized source columns");
  await page.setViewportSize({width:600,height:900});await paint(page);
  assert.equal(await page.locator("#review-file-list").isVisible(),false);
  await filesToggle.click();
  await page.locator("#review-file-list button").last().focus();
  await page.keyboard.press("Tab");
  assert.equal(await page.locator("#review-files").isVisible(),false,"tabbing out closes the Files drawer");
  assert.equal(await filesToggle.evaluate(button=>button===document.activeElement),true);
  await filesToggle.click();
  await choose("a.py");
  assert.equal(await page.locator("#review-file-list").isVisible(),false);
  assert.equal(await page.locator("#base-source").isVisible(),false);
  assert.equal(await page.locator("#working-source").isVisible(),true);
  await page.locator("#show-base").click();
  await page.locator("#base-source").waitFor();
  assert.equal(await page.locator("#working-source").isVisible(),false);
  assert.match(await page.locator("#base-source").textContent(),/def before/);
  assert.equal(await page.locator("#review-hunks").evaluate(select=>select.selectedOptions[0].textContent.startsWith("Change 1 of 1")),true);
  assert.ok((await page.locator("#base-source").boundingBox()).y<400);
  await filesToggle.click();
  await choose("many.py");await jumpTo(150);await atChange(150);
  const working=page.locator("#working-source");
  for(const [side,marker] of [["base","before"],["working","after"]]){
    const change=page.locator(`#${side}-source .code-line`).filter({hasText:`"${marker}_149"`});
    assert.ok(await change.locator(".reflow-segment").count()>1);
    assert.equal(await change.evaluate(row=>{
      const pane=row.closest(".review-source"),top=row.offsetTop-pane.scrollTop;
      return top>=0 && top+row.offsetHeight<=pane.clientHeight;
    }),true,"jump to change reveals the wrapped line and its context");
  }
  const continuation=working.locator(".review-added").filter({hasText:'"after_149"'}).locator(".reflow-segment").nth(1);
  const readingTop=await continuation.evaluate(segment=>{
    const pane=segment.closest(".review-source");
    pane.scrollTop+=segment.getBoundingClientRect().top-pane.getBoundingClientRect().top;
    return pane.scrollTop;
  });
  const blockedReads=/\/api\/comparisons\/[^/]+\/(files|diff|window)\?/;
  let sideReads=0;
  const unavailable=route=>{sideReads++;return route.abort();};
  await paint(page);
  await page.route(blockedReads,unavailable);
  await page.locator("#show-base").click();
  assert.equal(await page.locator("#base-source").isVisible(),true,"Base opens from retained source");
  assert.match(await page.locator("#base-source").textContent(),/before_149/);
  await page.locator("#show-working").click();
  assert.equal(await working.isVisible(),true,"Working opens from retained source");
  await paint(page);
  assert.equal(sideReads,0,"switching visible source issues no reads");
  await page.unroute(blockedReads,unavailable);
  await atChange(150);
  assert.equal(await working.evaluate(source=>source.scrollTop),readingTop);
  await filesToggle.click();await choose("a.py");
  await page.getByRole("button",{name:"Back",exact:true}).click();await atChange(150);
  assert.equal(await working.evaluate(source=>source.scrollTop),readingTop,"history restores the wrapped reading position");
  assert.equal(await page.evaluate(()=>document.documentElement.scrollWidth<=innerWidth),true,"narrow layout stays within the viewport");
  if(screenshots)await page.screenshot({path:join(screenshots,"narrow.png"),fullPage:true});
  await setCodeLayout("original");
  await page.getByRole("button",{name:"Close comparison",exact:true}).click();await page.waitForFunction(()=>document.querySelector("#review-workspace").dataset.token==="");
  for (const remote of ["origin", "upstream"]) {
    git("remote","add",remote,`https://example.invalid/${remote}`);
    git("update-ref",`refs/remotes/${remote}/main`,"main");
    git("remote","set-head",remote,"main");
  }
  let releaseSuggestion;
  const delayed = new Promise(resolve => { releaseSuggestion = resolve; });
  await page.route("**/api/comparisons/base-suggestion", async route => {
    await delayed;
    await route.continue();
  });
  await page.reload();
  assert.equal(await codeLayout.inputValue(),"original");
  const baseRevision = page.getByLabel("Base revision", {exact:true});
  await baseRevision.fill("topic");
  releaseSuggestion();
  const remoteDefaults = page.getByLabel("Remote default branches");
  await remoteDefaults.waitFor();
  assert.equal(await baseRevision.inputValue(),"topic");
  await remoteDefaults.selectOption("refs/remotes/upstream/main");
  assert.equal(await baseRevision.inputValue(),"refs/remotes/upstream/main");
  assert.match(await page.locator("#base-suggestion-hint").textContent(),/default branch as recorded/);
  await baseRevision.fill("HEAD");
  await page.getByLabel("Comparison mode").selectOption("commits");
  await page.getByRole("button",{name:"Compare commits",exact:true}).click();
  await page.waitForFunction(()=>document.querySelector("#comparison-labels").textContent.includes("Base HEAD"));
  assert.match(await page.locator("#review-file-list").textContent(),/No changed files/);

  await dormant();
  await host.close();
  const config = join(input.root, "..", "compare.toml");
  await writeFile(config, '[compare]\nbase = "missing"\n');
  host = await startHost({...input, sourceArguments:["--config",config]},1);
  await page.goto(`${host.url}/compare`);
  await page.waitForFunction(() => document.getElementById("baseline").value === "missing");
  assert.equal(await baseRevision.getAttribute("aria-invalid"),"true");
  assert.match(await page.locator("#base-suggestion-hint").textContent(),/base revision in your Vizzi configuration is unavailable/);
  await baseRevision.fill("main");
  assert.equal(await baseRevision.getAttribute("aria-invalid"),"false");
  assert.ok(windowResponses>0,"captured comparison window responses");
  assert.deepEqual(errors,[]);console.log("review browser: automatic reconnect, inspection retries, linked source, history, refresh expiry and narrow layout passed");
  await dormant();
} finally {await context?.close();await chromium?.close();await host?.close();await input.close();}
