import assert from "node:assert/strict";
import { after, before, test } from "node:test";
import { browser } from "../browser/support.mjs";

let chromium;
before(async () => { chromium = await browser({ desktopBus: false }); });
after(async () => { await chromium?.close(); });

async function open(t, width = 1440, colorScheme = "light") {
  const page = await chromium.newPage({ viewport: { width, height: 900 }, colorScheme });
  const errors = [];
  page.setDefaultTimeout(2500);
  page.on("pageerror", error => errors.push(error.message));
  page.on("request", request => {
    if (!request.url().startsWith("file:")) errors.push(request.url());
  });
  t.after(async () => {
    await page.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(new URL("index.html", import.meta.url).href);
  return page;
}

const button = (page, name) => page.getByRole("button", { name, exact: true });
const edge = (page, name) => button(page.getByRole("region", { name: "Connections" }), name);
const set = page => page.getByRole("region", { name: "Working set" });

test("the two HTTP hops open distinct source pairs and retain the earlier selection", async t => {
  const page = await open(t);
  assert.equal(await edge(page, "Checkout to Shipping").count(), 1);
  await edge(page, "Checkout to Shipping").click();
  const work = set(page);
  assert.match(await work.innerText(), /\/get-quote/);
  assert.match(await work.innerText(), /shipping_service.rs/);
  const caller = work.getByRole("combobox", { name: "First fragment" });
  await caller.selectOption({ label: "Shipping address" });
  assert.match(await work.innerText(), /SHIPPING_ADDR=http/);
  await edge(page, "Shipping to Quote").click();
  assert.match(await work.innerText(), /\/getquote/);
  assert.match(await work.innerText(), /routes.php/);
  await button(work, "Revisit Checkout to Shipping").click();
  assert.match(await work.innerText(), /SHIPPING_ADDR=http/);
  await edge(page, "Checkout to Shipping").click();
  assert.equal(await button(work, "Revisit Checkout to Shipping").count(), 1);
  await button(work, "Close Checkout to Shipping").click();
  assert.equal(await button(work, "Revisit Checkout to Shipping").count(), 0);
});

test("full configuration exposes both consumers, core keeps earlier evidence labelled", async t => {
  const page = await open(t, 1280, "dark");
  await edge(page, "Kafka to Accounting").click();
  assert.match(await set(page).innerText(), /Subscribe/);
  await edge(page, "Kafka to Fraud detection").click();
  assert.match(await set(page).innerText(), /subscribe\(listOf\(topic\)\)/);
  await button(page, "Core").click();
  assert.equal(await edge(page, "Kafka to Accounting").count(), 0);
  assert.match(await set(page).innerText(), /Full only/);
  assert.match(await page.locator("main").innerText(), /4 of 31/);
  await button(page, "Full").click();
  assert.equal(await edge(page, "Kafka to Accounting").count(), 1);
  assert.doesNotMatch(await set(page).innerText(), /Full only/);
});

test("inspect email failure behaviour separately from startup prerequisites", async t => {
  const page = await open(t);
  await edge(page, "Checkout to Email").click();
  assert.match(await set(page).innerText(), /send_order_confirmation/);
  await set(page).getByRole("combobox", { name: "First fragment" }).selectOption({ label: "Error handling" });
  assert.match(await set(page).innerText(), /WarnContext/);
  await button(page, "Startup order").click();
  await edge(page, "Checkout to Email").click();
  assert.match(await set(page).innerText(), /service_healthy/);
  await button(set(page), "Revisit Checkout to Email").click();
  assert.match(await set(page).innerText(), /WarnContext/);
});

test("narrow screen keyboard navigation finds a prerequisite in the opposite direction", async t => {
  const page = await open(t, 390);
  await button(page, "Startup order").click();
  await button(page, "Services").click();
  await page.getByRole("searchbox").fill("kafka");
  await button(page, "Focus Kafka").press("Enter");
  await edge(page, "Accounting to Kafka").press("Enter");
  assert.match(await set(page).innerText(), /compose.full.yaml/);
  assert.equal(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), true);
});

test("the order flow fits a laptop and revisiting restores the graph with pinned context", async t => {
  const page = await open(t, 1280, "dark");
  await page.setViewportSize({ width: 1280, height: 720 });
  await page.waitForFunction(() => {
    const map = document.querySelector("#graph");
    return map.scrollWidth <= map.clientWidth + 1 && map.scrollHeight <= map.clientHeight + 1;
  });
  const work = set(page);
  await button(work, "Pin Checkout fragment").click();
  await button(page, "Explore Shipping").click();
  await edge(page, "Shipping to Quote").click();
  assert.equal(await work.getByRole("article").count(), 3);
  assert.match(await work.innerText(), /get-quote/);
  await button(work, "Revisit Checkout to Shipping").click();
  assert.equal(await button(page, "Order flow").getAttribute("aria-pressed"), "true");
  await button(work, "Unpin fragment").click();
  assert.equal(await work.getByRole("article").count(), 2);
});

test("overview counts all pairs, distinguishes published evidence and drops full-only rows", async t => {
  const page = await open(t);
  await button(page, "Overview").click();
  const graph = page.getByRole("region", { name: "Connections" });
  async function countPairs() {
    const buttons = graph.getByRole("table").getByRole("button");
    return (await buttons.allTextContents()).reduce((count, n) => count + Number(n), 0);
  }
  assert.equal(await countPairs(), 36);
  await button(graph, "Storefront to Storefront, 3").click();
  await edge(page, "Frontend proxy to Frontend").click();
  const doc = set(page).getByRole("link", { name: /Diagram only/ });
  assert.match(await doc.getAttribute("href"), /opentelemetry.io\/blob\/[0-9a-f]{40}\/content\/en\/docs\/demo\/architecture.md#L78$/);
  await button(page, "Core").click();
  assert.equal(await countPairs(), 31);
  await button(page, "Startup order").click();
  assert.equal(await countPairs(), 46);
  await button(page, "Full").click();
  assert.equal(await countPairs(), 51);
});

test("incoming filters preserve direction and report empty coverage", async t => {
  const page = await open(t);
  await button(page, "Explore Kafka").click();
  const direction = page.getByRole("combobox", { name: "Direction" });
  await direction.selectOption("in");
  assert.equal(await edge(page, "Checkout to Kafka").count(), 1);
  assert.equal(await edge(page, "Kafka to Accounting").count(), 0);
  await button(page, "Startup order").click();
  assert.equal(await edge(page, "Accounting to Kafka").count(), 1);
  await direction.selectOption("out");
  assert.match(await page.getByRole("region", { name: "Connections" }).innerText(), /No matching connections/);
});

test("every overview pair opens offline evidence at a pinned revision", async t => {
  const page = await open(t);
  await button(page, "Overview").click();
  for (const [view, expected] of [["Interactions", 36], ["Startup order", 51]]) {
    await button(page, view).click();
    const pairs = await page.getByRole("region", { name: "Connections" }).evaluate(graph => {
      const result = [];
      for (const count of graph.querySelectorAll("td button")) {
        count.click();
        for (const entry of graph.querySelectorAll("button[data-key]")) {
          entry.click();
          const cards = document.querySelectorAll("article:not([hidden])");
          result.push({
            name: entry.getAttribute("aria-label"),
            links: [...cards].map(card => card.querySelector("a").href),
            excerpts: [...cards].map(card => card.querySelector("pre").innerText.trim()),
          });
        }
      }
      return result;
    });
    assert.equal(pairs.length, expected);
    assert.equal(new Set(pairs.map(pair => pair.name)).size, expected);
    for (const pair of pairs) {
      assert.equal(pair.links.length, 2, pair.name);
      for (const link of pair.links) {
        assert.match(link, /opentelemetry-demo\/blob\/[a-f0-9]{40}\/.+#L\d+-L\d+$/);
      }
      assert.ok(pair.excerpts.every(Boolean), pair.name);
    }
  }
});
