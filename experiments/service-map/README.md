# Service map reading experiment

Open [index.html](index.html) from a local Vizzi checkout in a browser. No server,
build, checkout of the demo or running services are required. Keep the checkout's
directory structure so the page can use [Vizzi's palette](../../crates/vizzi/web/theme.css).
Only following a GitHub link needs network access.

This standalone experiment asks whether a reader can move from a system overview
to two sides of a network call and return with their earlier source context intact.
It uses a fixed example. It does not analyse the repository you launch Vizzi in.
The [research note](../../docs/explanation/service-maps.md) explains the design
and the [evidence record](../../docs/development/service-map-evidence.md) describes
the two repositories inspected during research. The interactive example covers
OpenTelemetry Demo only.

## Try a reading task

1. Start in **Order flow**. The selected connection shows a Go request beside
   the Rust handler. Pin the Checkout fragment, then select the next arrow from
   Shipping to Quote. Compare the spelling of the two routes. Use the earlier
   working set entry to return to the first pair.
2. Select **Charge** and choose **Error handling** in the Checkout pane. Pin
   that fragment, then open **Confirmation** and inspect its error handling.
   Compare those results with **Startup order** for Checkout.
3. In **Order flow**, follow **Publish** and both **Consume** arrows. Look for
   the message contract, topic and consumer code using the fragment menus. Switch
   to **Core**. Which previously open fragments now refer only to Full?
4. Open **Overview** to see service pairs grouped by role. Select a count to
   inspect its members. Focus a service from the inventory to explore incoming
   and outgoing links. Try Kafka in both relationship views.

Each connection opens a pair of fragments. Choosing it again reuses the pair.
One extra fragment can stay pinned alongside other pairs. The working set is
local to this page and resets on reload. Use **Fit** or scroll to see distant
nodes at larger scales. On narrow screens **Services** opens the inventory.

For a reader trial, give participants the questions without the walkthrough.
Compare with access to the same files using search and source navigation. Record
the supporting locations they found, mistakes, elapsed time and whether they
could return to the starting point. Browser tests exercise the controls only.

## Evidence boundaries

| Configuration | Compose roles | Published pairs in scope | Pairs checked in source | Startup pairs |
| --- | ---: | ---: | ---: | ---: |
| Core | 20 | 31 | 4 | 46 |
| Full | 23 | 36 | 8 | 51 |

The checked pairs are a subset of the published pairs. The map labels a selected
operation on each of those eight links, even when a service offers several.
For example, Shipping also handles a shipment request. The order flow omits that
operation. The other interactions have diagram evidence only. Inventory groups
are hand assigned for this trial. A blank cell means no matching pair in the
selected data. The snapshot has no production traces.

[snapshot.js](snapshot.js) contains the selected lines and Compose declarations
from [OpenTelemetry Demo 3.2.0](https://github.com/open-telemetry/opentelemetry-demo/tree/a099e92e31106ccd7466378655365bcafbfd5ccf)
and pairs from the [separately versioned service diagram](https://github.com/open-telemetry/opentelemetry.io/blob/65ec5b460ccbd23520ef93673218059e094dc314/content/en/docs/demo/architecture.md#L12-L98).
The source panes show original line numbers with common indentation removed.
Excerpts are copyright The OpenTelemetry Authors and distributed under the
[Apache License 2.0](../../LICENSE-APACHE).

## Check the experiment

With the repository's [browser test prerequisites](../browser/README.md) installed,
run the following from the repository root.

```sh
node --test experiments/service-map/map.test.mjs
```

The tests open the local file in Chromium, check for unexpected network requests
and exercise source selection, returning to a pair, pinning, the two configurations,
the grouped matrix, direction filters, light and dark appearance and narrow layouts.

## Measure the packaged Architecture view

Build the release host and unpack the OpenTelemetry Demo source archive at
`a099e92e31106ccd7466378655365bcafbfd5ccf` in a separate directory.
With the browser test dependencies installed, run from the Vizzi root.

```sh
cargo build --locked --release -p vizzi
node experiments/service-map/measure-scale.mjs /path/to/opentelemetry-demo 5
```

The script starts independent hosts on copies of the archive and generated
boundary fixtures. It prints one JSON record per trial. See the
[large system measurements](../../docs/development/service-map-evidence.md#large-system-measurements)
for the timing boundaries and limitations.
