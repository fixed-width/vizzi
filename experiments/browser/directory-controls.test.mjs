import {test, before, after} from "node:test";
import assert from "node:assert/strict";
import {readFile} from "node:fs/promises";
import {browser, paint} from "./support.mjs";
import {INSTRUMENTER_CONSTANTS as stryker} from "@stryker-mutator/api/core";

let chromium;
before(async () => { chromium = await browser({desktopBus:false}); });
after(async () => { await chromium?.close(); });

async function fixture() {
  const page = await chromium.newPage();
  page.setDefaultTimeout(2000);
  const errors = [];
  page.on("pageerror", error => errors.push(error.message));
  await page.addInitScript(({namespace, field, active, hitCount, hitLimit}) => {
    globalThis[namespace] = {[field]:active,[hitCount]:0,[hitLimit]:1000000};
  }, {namespace:stryker.NAMESPACE, field:stryker.ACTIVE_MUTANT,
    active:process.env[stryker.ACTIVE_MUTANT_ENV_VARIABLE], hitCount:stryker.HIT_COUNT, hitLimit:stryker.HIT_LIMIT});
  await page.route("http://fixture/**", async route => {
    const path = new URL(route.request().url()).pathname;
    if (path === "/") return route.fulfill({contentType:"text/html", body:`
      <meta charset="utf-8"><link rel="stylesheet" href="/theme.css"><link rel="stylesheet" href="/app.css">
      <details id="repository" open><summary>Repository</summary>
      <div id="repository-tree" role="tree" aria-label="Repository"></div></details>`});
    return route.fulfill({
      contentType:path.endsWith(".css") ? "text/css; charset=utf-8" : "text/javascript; charset=utf-8",
      body:await readFile("crates/vizzi/web" + path,"utf8"),
    });
  });
  await page.goto("http://fixture/");
  await page.evaluate(async () => {
    const {createRepositoryTree} = await import("/directory-controls.js");
    window.requests = [];
    window.actions = [];
    window.send = (snapshot = "one", path) => controls.update({workspace:"fixture",snapshot,source:{path}},true);
    window.files = {
      ".":{directories:[{path:"src"},{path:"tests"}],files:[{path:"README.md",id:"readme"}]},
      src:{directories:[],files:[{path:"src/main.rs",id:"main"}]},
      tests:{directories:[],files:[{path:"tests/test.py",id:"test"}]},
    };
    window.controls = createRepositoryTree({
      section:document.getElementById("repository"),
      tree:document.getElementById("repository-tree"),
      readPage: query => {
        requests.push(query);
        if (query.directory === window.fail) return Promise.reject(new Error("fixture failure"));
        if (query.directory === window.hold) return new Promise(resolve => { window.complete = resolve; });
        const page = query.reveal && window.revealPages?.[query.directory] || files[query.directory];
        return Promise.resolve({offset:0,previous:null,next:null,...page});
      },
      onOpen: file => actions.push(file.id),
      onShowOnMap: path => actions.push(path),
    });
    send();
  });
  const tree = page.getByRole("tree", {name:"Repository"});
  const item = name => tree.getByRole("treeitem",{name,exact:true});
  await item("src").waitFor();
  return {page,item,errors};
}

test("folders load once per capture, with file and folder actions available by keyboard",async () => {
  const {page,item,errors} = await fixture();
  try {
    const src = item("src");
    await src.press("ArrowRight");
    await item("main.rs").waitFor();
    await src.press("ArrowRight");
    assert.equal(await page.evaluate(() => document.activeElement.title), "src/main.rs");
    await page.keyboard.press("Enter");
    await page.keyboard.press("ArrowLeft");
    await src.press("Shift+Enter");
    await src.press("ArrowLeft");
    await item("main.rs").waitFor({state:"detached"});
    assert.equal(await src.getAttribute("aria-expanded"), "false");
    await src.press("ArrowRight");
    await item("main.rs").waitFor();
    assert.deepEqual(await page.evaluate(() => requests.map(request => request.directory)), [".","src"]);
    assert.deepEqual(await page.evaluate(() => actions), ["main","src"]);
    assert.deepEqual(errors, []);
  } finally { await page.close(); }
});

test("a failed folder can retry and refreshes open branches with a new capture",async () => {
  const {page,item,errors} = await fixture();
  try {
    await page.evaluate(() => { window.fail = "src"; });
    await item("src").click();
    const retry = item("Retry loading folder");
    await retry.waitFor();
    await page.evaluate(() => { window.fail = undefined; });
    await retry.press("Enter");
    await item("main.rs").waitFor();
    assert.equal(await page.evaluate(() => document.activeElement.title), "src/main.rs");
    await page.evaluate(() => {
      files.src.files = [{path:"src/updated.rs",id:"updated"}];
      send("two","src/updated.rs");
    });
    const updated = item("updated.rs");
    await updated.waitFor();
    assert.equal(await updated.getAttribute("aria-current"),"location");
    assert.equal(await item("main.rs").count(),0);
    assert.deepEqual(errors,[]);
  } finally { await page.close(); }
});

test("a superseded capture cannot restore stale folder contents",async () => {
  const {page,item,errors} = await fixture();
  try {
    await page.evaluate(() => { window.hold = "src"; });
    await item("src").click();
    await page.waitForFunction(() => typeof window.complete === "function");
    await page.evaluate(() => {
      window.hold = undefined;
      files.src.files = [{path:"src/updated.rs",id:"updated"}];
      send("two");
    });
    await item("updated.rs").waitFor();
    await page.evaluate(() => window.complete({offset:0,previous:null,next:null,directories:[],
      files:[{path:"src/stale.rs",id:"stale"}]}));
    assert.equal(await item("stale.rs").count(),0);
    assert.equal(await item("updated.rs").count(),1);
    assert.equal(await page.evaluate(() => requests.find(request => request.snapshot==="one").signal.aborted),true);
    assert.deepEqual(errors,[]);
  } finally { await page.close(); }
});

test("a delayed reveal cannot replace a page that already includes a newer match", async () => {
  const {page,item} = await fixture();
  try {
    await page.evaluate(() => {
      window.hold = ".";
      send("one", "late/target.rs");
      void controls.reveal("late/target.rs");
    });
    await page.waitForFunction(() => typeof window.complete === "function");
    await page.evaluate(async () => {
      send("one", "README.md");
      await controls.reveal("README.md");
      window.complete({offset:100,previous:0,next:null,directories:[{path:"late"}],files:[]});
    });
    await paint(page);
    assert.equal(await item("README.md").getAttribute("aria-current", {timeout:500}), "location");
    assert.equal(await item("late").count(), 0);
  } finally { await page.close(); }
});

test("a pending match reveal resumes against a new capture of the same selection", async () => {
  const {page,item} = await fixture();
  try {
    await page.evaluate(() => {
      window.hold = ".";
      send("one", "late/target.rs");
      void controls.reveal("late/target.rs");
    });
    await page.waitForFunction(() => typeof window.complete === "function");
    await page.evaluate(() => {
      window.hold = undefined;
      window.revealPages = {
        ".":{offset:100,previous:0,directories:[{path:"late"}],files:[]},
        late:{directories:[],files:[{path:"late/target.rs",id:"target"}]},
      };
      send("two", "late/target.rs");
      window.complete({offset:100,previous:0,next:null,directories:[{path:"late"}],files:[]});
    });
    const target = item("target.rs");
    await target.waitFor();
    assert.equal(await target.getAttribute("aria-current"), "location");
    assert.deepEqual(await page.evaluate(() => requests.filter(query => query.snapshot === "two" && query.reveal)
      .map(query => query.directory)), [".","late"]);
  } finally { await page.close(); }
});

test("keyboard focus waits for its branch during a capture refresh", async () => {
  const {page,item} = await fixture();
  try {
    await item("src").click();
    const file = item("main.rs");
    await file.focus();
    await page.evaluate(() => {
      window.hold = "src";
      send("two", "src/main.rs");
    });
    await page.waitForFunction(() => typeof window.complete === "function");
    await paint(page);
    assert.equal(await page.evaluate(() => document.activeElement.id), "repository-tree");
    await page.keyboard.press("Enter");
    assert.deepEqual(await page.evaluate(() => actions), []);
    await page.evaluate(() => window.complete({offset:0,previous:null,next:null,...files.src}));
    await page.waitForFunction(() => document.activeElement.title === "src/main.rs");
    await page.keyboard.press("Enter");
    assert.deepEqual(await page.evaluate(() => actions), ["main"]);
  } finally { await page.close(); }
});

test("the tree bounds mounted rows while the keyboard crosses expanded pages", async () => {
  const {page,item} = await fixture();
  try {
    await page.evaluate(() => {
      for (const path of ["src","tests"]) {
        files[path].files = Array.from({length:100}, (_, index) =>
          ({path:`${path}/${path}-${index}.rs`,id:`${path}-${index}`}));
      }
      send("two");
    });
    await item("tests").click();
    await item("tests-0.rs").waitFor();
    await item("src").click();
    await item("src-0.rs").waitFor();
    const tree = page.getByRole("tree", {name:"Repository"});
    assert.ok(await tree.getByRole("treeitem").count() <= 64);
    await page.keyboard.press("End");
    assert.equal(await page.evaluate(() => document.activeElement.title), "README.md");
    await page.keyboard.press("ArrowUp");
    assert.equal(await page.evaluate(() => document.activeElement.title), "tests/tests-99.rs");
    assert.ok(await tree.getByRole("treeitem").count() <= 64);
    await page.keyboard.press("Home");
    assert.equal(await page.evaluate(() => document.activeElement.title), "src");
    assert.ok(await tree.getByRole("treeitem").count() <= 64);
  } finally { await page.close(); }
});
