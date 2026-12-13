# What a service map can recover from public repositories

This record supports the [architecture visualisation research](../explanation/service-maps.md).
On 11 December 2026 we compared checked-in declarations, one published diagram and
selected source paths. We used the repositories as data, without starting services,
running builds or collecting traffic. These examples test assumptions about arrows
and boundaries. They provide no measure of Vizzi's extraction accuracy.

## OpenTelemetry Demo

Consider a reader reviewing an order confirmation change. Which other services
handle an order, and which failures reach Checkout's caller? Here is a reconstruction
of selected paths in [release 3.2.0](https://github.com/open-telemetry/opentelemetry-demo/releases/tag/3.2.0)
with the full Compose layer and the [repository's example addresses][addresses]. Follow the
arrows in the direction of requests, messages and writes. Branches show possible
interactions, with no claim about execution order or delivery.

```mermaid
flowchart LR
    C["Checkout (Go)"] -->|"gRPC · Charge"| P["Payment (JavaScript)"]
    C -->|"HTTP · POST confirmation"| E["Email (Ruby)"]
    C -->|"HTTP · POST /get-quote"| S["Shipping (Rust)"]
    S -->|"HTTP · POST /getquote"| Q["Quote (PHP)"]
    C -->|"Publishes OrderResult"| K["Kafka topic · orders"]
    K -->|"Read by"| A["Accounting (C#)"]
    K -->|"Read by"| F["Fraud detection (Kotlin)"]
    A -->|"Writes if configured"| D[("PostgreSQL")]
```

### What supports each arrow?

- **Payment.** Compose passes [the target addresses][targets] to Checkout.
  [Go constructs a payment client][client] and [invokes Charge][charge].
  [The protobuf operation][rpc] matches [the JavaScript server registration][server].
  Even this match is conditional. A [feature flag][flag] can redirect that same
  call to a bad address.
- **Email.** The same [Go setup][client] constructs an email client, and
  [the schema][email-rpc] declares an RPC. But the confirmation function
  [sends an HTTP POST][post] to [a Ruby route][email]. Counting clients as calls
  would add a spurious gRPC path here.
- **Failure handling.** Compose [waits for both services to be healthy][startup].
  In the body of `PlaceOrder`, [a charge error returns a failure][abort] while
  [a confirmation error logs a warning and processing continues][continue].
  Answering the reader's second question requires looking inside the caller.
- **Shipping.** [Go posts to `/get-quote`][go-quote]. The [Rust handler][rust-handler]
  [calls a helper][helper] that [posts to `/getquote`][rust-post] on the
  [PHP service][php]. The spelling changes at the second hop. Shipping
  [receives `QUOTE_ADDR`][shipping-config] but lists no startup dependency on
  Quote. A route search across the entire repository could easily miss the hop.
- **Orders.** The [full layer][overlay] supplies Kafka settings to Checkout.
  With a broker address, [the Go branch][continue] [serialises and publishes][publish]
  to [a configured topic][topic]. With [the example settings][settings],
  [C#][csharp] and [Kotlin][kotlin] subscribe to `orders` on the same broker.
  The C# consumer [can persist the decoded order][persist] using
  [its configured database][database]. The broker mediates both paths.
  Neither subscription establishes a direct call from Checkout to the consumer.

### How far would a Compose-only map get?

We parsed the YAML as data, counted distinct keys under `services` and collected
distinct ordered pairs of (service, named prerequisite) from `depends_on`.
The second row is the union of declarations in the two files. It counts patches
to existing services once and excludes other overlays. It describes the text
before any environment-specific rendering.

| Inputs | Service keys | Startup pairs | Pairs targeting the telemetry collector |
| --- | ---: | ---: | ---: |
| [Core][core] | 20 | 46 | 13 |
| Core plus [full][full] | 23 | 51 | 15 |

For comparison, the [maintainers' service diagram][diagram] has 44 distinct
directed pairs. We counted solid and dashed arrows in the first diagram only,
ignoring protocol labels, and mapped `cache`, `queue` and `postgresql` to
`valkey-cart`, `kafka` and `astronomy-db`. Eight pairs involve at least one node
outside the selected 23 services, including an external client and optional services.

Of the **36 comparable diagram pairs**, 27 have a startup pair in the same
direction, three only in reverse and six in neither direction. The reverse cases
are Kafka to each consumer and the load generator to the frontend proxy.
Accounting can wait for Kafka at startup while messages flow from Kafka to Accounting.
Shipping to Quote and Accounting to PostgreSQL illustrate the six missing pairs.

These counts compare two independently versioned descriptions with different scopes.
[Compose controls startup and shutdown order](https://docs.docker.com/compose/how-tos/startup-order/).
The diagram describes communication. Treating their overlap as precision or recall
would assume they answer the same question.

## PostHog

Does a build target identify a service? At revision `91bf421c`, the
[base file][base] contains 61 service keys. The [full development file][dev]
has 30 and the [hobby file][hobby] has 54. These are separate inventories with
shared definitions via `extends`. Adding them would double count services.
None is a production census.

[Three development services][extends] use [one Rust build target and image][capture].
They even listen on the same container port. The [proxy matchers][match]
and [upstreams][route] distinguish them. The table shows example paths and
the base file's configured values.

| HTTP path | Upstream | `CAPTURE_MODE` | `KAFKA_TOPIC` |
| --- | --- | --- | --- |
| `/e` | `capture:3000` | `events` | `events_plugin_ingestion` |
| `/s` | `replay-capture:3000` | `recordings` | `session_recording_snapshot_item_events` |
| `/i/v1/ai/events` | `capture-ai:3000` | `ai` | `events_plugin_ingestion_ai` |

A review of the shared binary should surface all three roles. A review of the
replay route can focus on one. The configuration alone cannot establish which
messages the running binary emits. For instance, the [base file names a consumer][consumer]
for the first topic that [the hobby configuration includes][hobby-consumer].
That consumer has no service key in the full development file. Combining every
file would invent a subscriber in that view.

## Live Compose map check

After the inspection above, we opened the same five pinned descriptors together
in a temporary workspace with the native Vizzi host and Chromium. We selected
each file separately through [Service map](../how-to/inspect-services.md) and
counted the returned declarations and individual references before the browser
grouped repeated references to a destination.

| File | Services | Startup references | Literal address references |
| --- | ---: | ---: | ---: |
| OpenTelemetry [core][core] | 20 | 46 | 0 |
| OpenTelemetry [full layer][full] alone | 5 | 5 | 0 |
| PostHog [base][base] | 61 | 8 | 50 |
| PostHog [full development][dev] | 30 | 41 | 5 |
| PostHog [hobby][hobby] | 54 | 129 | 32 |

The full layer includes two patches to existing services. The core file passes
names such as `PAYMENT_ADDR` without their values. Recovering the payment call
in this example needed the additional evidence described above. The PostHog
base file gives literal addresses for
several settings. Multiple settings can identify the same peer.

### Selecting an overlay and explicit bindings

We repeated the OpenTelemetry check with [core][core] as the base file,
[full][full] as the overlay and the demo's [example settings][settings]
as the explicitly selected variables file. The live map counted 23 services,
51 startup references and 41 address references. The combined view contained
60 distinct directed pairs. Coverage reported 19 unresolved settings.

For example, [Checkout's Kafka setting][overlay] now resolves to the broker.
The evidence identifies the overlay reference at line 141 and the port, host
and address assignments on lines 158–160 of the variables file. The service
map can establish that Checkout has a configured address. It still needs the
publisher and subscriber code above to establish the direction of message flow.

The implementation covers a subset of [Compose merge rules](https://docs.docker.com/reference/compose-file/merge/)
and [variable substitution](https://docs.docker.com/reference/compose-file/interpolation/).
It resolves references against a single explicitly supplied set of bindings
and keeps only direct service keys, prerequisites and environment settings.
It leaves unknown values unresolved even where Compose could substitute an
empty string. See the [configuration limits](../how-to/inspect-services.md#when-a-connection-is-missing).

The [live browser test](../../experiments/browser/service-map.test.mjs)
checks a deterministic Go and Python workspace, including capture changes,
source navigation and filtering. The [standalone experiment](../../experiments/service-map/README.md)
continues to demonstrate the eight hand-checked interactions. Neither check
measures discovery accuracy, production traffic or reader performance.

### Following configured addresses into source

We included the release's `src` and `pb` directories alongside the two Compose
files. With the same explicit variables file, we focused Checkout, selected
**Addresses** and ran **Find code** on six connections. We left the suggested
folders unchanged. These are the eight candidates we inspected. The client
column links to Go source and the RPC entries link to their protobuf contracts.

| Destination | Client lines | Operation | Server declaration or registration | Skipped server files |
| --- | --- | --- | --- | ---: |
| Email | [534][post] | HTTP POST `/send_order_confirmation` | [Ruby route][email] | 0 |
| Shipping | [424][go-quote], [561](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L561) | HTTP POST `/get-quote`, `/ship-order` | [Rust quote][rust-handler] and [shipment](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/shipping/src/shipping_service.rs#L68) | 0 |
| Payment | [512][charge] | [PaymentService/Charge][rpc] | [JavaScript registration][server] | 0 |
| Currency | [493](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L493) | [CurrencyService/Convert](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/pb/demo.proto#L142) | [C++ method](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/currency/src/server.cpp#L205) | 4 |
| Product catalog | [476](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L476) | [ProductCatalogService/GetProduct](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/pb/demo.proto#L73) | [Go method](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/product-catalog/main.go#L388) | 2 |
| Cart | [458 and 466](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L458-L466) | [CartService/GetCart and EmptyCart](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/pb/demo.proto#L25-L26) | [C# methods](https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/cart/src/services/CartService.cs#L48-L74) | 0 |

Each search skipped two generated client files. Initially the catalog search
also returned methods in shared generated bindings, including methods belonging
to other services. Recognising common generated filenames and header comments
removed those results. A [regression test](../../crates/vizzi-core/tests/service_operations.rs)
checks the same issue with an unrelated contract and service names.

The Go client constructs stubs for several services. A method name in that file
cannot prove which stub received the call. The reader can inspect the setting
mention, invocation and contract separately. The search found the email POST
without adding a call for the unused email RPC. We did not assess every
operation, receiver or possible framework in this repository.

## Kubernetes discovery in Online Boutique

We loaded Google's [pinned Online Boutique release manifest](https://github.com/GoogleCloudPlatform/microservices-demo/blob/ff615548b8332fa7dcab72cd7a27c31770213fab/release/kubernetes-manifests.yaml)
by itself into a fresh workspace. Vizzi selected Kubernetes automatically.
An independent YAML inventory counted 12 Deployments, 12 Services and 11
ServiceAccounts. The live map showed 24 nodes, omitted the ServiceAccounts,
matched 12 selectors and resolved 16 of 17 host-and-port references. The
manifest names `shoppingassistantservice` without declaring that Service.

From `checkoutservice` we followed the [payment address](https://github.com/GoogleCloudPlatform/microservices-demo/blob/ff615548b8332fa7dcab72cd7a27c31770213fab/release/kubernetes-manifests.yaml#L215-L216)
to the Payment Service. Selecting its [selector](https://github.com/GoogleCloudPlatform/microservices-demo/blob/ff615548b8332fa7dcab72cd7a27c31770213fab/release/kubernetes-manifests.yaml#L969-L970)
opened the matching [Pod template labels](https://github.com/GoogleCloudPlatform/microservices-demo/blob/ff615548b8332fa7dcab72cd7a27c31770213fab/release/kubernetes-manifests.yaml#L918-L922)
in the Deployment. The two resources share a name and have different identities.
The second arrow describes label matching. No cluster was queried.

The [Kubernetes Service documentation](https://kubernetes.io/docs/concepts/services-networking/service/)
explains selectorless Services. The [label selector rules](https://kubernetes.io/docs/concepts/overview/working-with-objects/labels/#label-selectors)
and [DNS naming conventions](https://kubernetes.io/docs/concepts/services-networking/dns-pod-service/)
motivate the provider's namespace and matching checks. See the
[provider guide](architecture-discovery.md) for the shared validation contract.

## Relationship checks

For [milestone 5](../plans/architecture-view.md#5-richer-relationships)
we repeated the six Checkout destination searches on the 717-file
OpenTelemetry Demo archive at `a099e92e`. We used the base Compose file,
explicit `src/<role>` folders for Checkout and the six receivers, and
synthetic local addresses for the six settings. The release host read the
captured source. No application service or broker ran.

The reverse searches recovered the eight operations in the earlier
[source checks](#following-configured-addresses-into-source).
For Payment, Checkout copies a field and can substitute a different client
before the call. The candidate now shows the possible constructor,
field-name match and conditional override alongside the protobuf declaration
and JavaScript registration. Cart and Currency still have gaps in registration
evidence. This check does not establish runtime routing or automatic recovery
of the demo's Kafka setup.

The [native cases](../../crates/vizzi-core/tests/service_operations/relationships.rs)
exercise broker and RPC client binding across all 11 source analyzers.
They distinguish identical method names on different receivers and
protobuf packages, reject a wrong verb or port, and keep both possible
backends when the prefix rewrite omits its target. A caller in a separate
Compose environment stays out of the selected results. A changed route
or handler invalidates matches while an unrelated source edit permits reuse.
The [browser scenarios](../../experiments/browser/architecture-relationships.test.mjs)
check the two branches of a message trail, independent group and contract
evidence, same-named topics on distinct brokers, gateway handoff, reverse
searches from a handler and a contract, limited coverage and a narrow
Kubernetes workspace.

The serial mutation runs used the service operation test binary with
the relationship tests selected. All unmodified baselines passed. The
first run caught 24 of 26. Both survivors would admit ordinary addresses
as implementation aliases. A negative test for an unrelated upstream
caller caught those changes in a follow-up that caught all 14 selected
mutations. Another run caught 15 of 18. We added checks for a shared
direct and gateway budget, identical ports on different hosts and an
unspecified port. All ten follow-up mutations were caught. The runs overlap.
There were no build failures or timeouts, and no claim of exhaustive coverage.

Review regressions distinguish Kubernetes workloads sharing a Service,
effective routes on one manifest line, same-line RPC contracts, field-bound
clients and service inheritance. They also check mounted listener ports,
query boundaries, bounded rewrites, Rust method routers, named topics and
callback ownership. Chromium followed both direct and forwarded callers,
restored an overridden backend folder, and traced a message across a Pod
selector. A further serial run passed its unmodified baseline and caught all
23 selected native mutations without timeouts or build failures.

## Contextual navigation

On the Vizzi checkout, selecting the entry file alone produced one group.
Selecting the full `crates/vizzi/src` folder exceeded the component limits.
Even narrowing to the router and service map handler files yielded 136
entry points and 674 exits, with incomplete call coverage. That workflow
required knowledge of the files before it could help a reader find them.
The service implementation picker now requires a participant. Entry files
remain available as implementation choices, and standalone exploration
uses Browse, Dependencies and Explore.

The [navigation checks](../../experiments/browser/architecture-navigation.test.mjs)
cover the five ordinary views, delayed stale replies, live appearance
and disappearance, both direct Architecture paths and a source-only
service connection. The [native cases](../../crates/vizzi-core/tests/architecture/source_http.rs)
check independent scopes, paged systems, and all four built-in providers.

The first serial mutation run passed the baseline. Of 17 mutations,
14 were caught and one failed to compile because the view has no default
constructor. One survivor caused a disconnected Compose selection to skip
the next provider. A mixed Kubernetes and Compose fixture now checks this.
The other survivor copied the initially selected scope back onto itself.
We treat that extra clone as equivalent for correctness. There were no
timeouts.

## Opening on service connections

The program inventory described below was a previous iteration. On the
Vizzi checkout at `50aceeb` with the local source exclusions, 24 entry
files included examples, tests, a build script and support tools. No
network links connected those entries. With the new opening policy,
the same workspace shows the single-application guidance. The **Targets**
picker initially showed two files and let the reader include the other
22 explicitly. The path filter is a hint. A packaging script under
`editors` remained visible.

An optimized host opened a synthetic ten-service HTTP chain without
manifests and found all ten folders and the nine written connections.
The [native cases](../../crates/vizzi-core/tests/architecture/source_http.rs)
also exercise conflicting listeners, separate environments, scoped values,
wrong methods and ports, incomplete syntax, repeated names and lookalikes.
[Browser checks](../../experiments/browser/architecture-discovery.test.mjs)
open both ends of a direct request, start a trace from each and check the
landing guidance and optional targets on a phone-size viewport.

Two serial mutation runs passed their unmodified baselines. The first
caught 28 of 31 selected changes. We added checks for source directories
at the workspace root, nested service boundaries and loopback addresses
with incomplete listener evidence. The follow-up caught all 14 selected
mutations including the three survivors. No builds failed or timed out.

## Broader discovery checks

For [milestone 6](../plans/architecture-view.md#6-broader-discovery) we
opened the [PostHog](#posthog) descriptors and the capture binary's manifest
and entry file at `91bf421c` in a release host. The three Compose inventories
still had 61, 30 and 54 roles. Of the 30 development roles, 29 had inherited
definitions. The development view had 67 matched references, including 21
whose effective declaration came from another file. These are counts of
static findings in the selected files. We did not validate each reference
against a running deployment.

In Chromium we associated `capture`, `capture-ai` and `replay-capture`
from the development file with the one candidate at
`rust/capture/src/main.rs`. The four identities stayed separate. The
program projection had no network links. In a separate
[browser fixture](../../experiments/browser/architecture-discovery.test.mjs)
a Backstage component linked to two Compose systems, a Pod and a program.
Unlinking one deployment kept the others. The tests also revisited a
standalone declaration, switched captures, followed inherited and overridden
settings and detected a ConfigMap edit behind an unchanged reference.

The fresh source-only input was a Git archive of
[LDMud's src directory](https://github.com/ldmud/ldmud/tree/e1cbe804/src)
at `e1cbe804`. We compared the suggested files with five C definitions
of `main` in the tracked source. The initial entry landmark scan found two.
After recording entry signatures with recovery inside the body, the release
host found three, including `src/main.c` at line 275. Two were missed and
there were no spurious candidates or network links. The C grammar placed
`src/util/erq/erq.c`'s declarator inside an error node spanning lines
792–2538. `src/util/indent/indent.c` uses a K&R parameter list outside
the supported signatures. These checks measured discovery only. We did
not evaluate operation matches or reader comprehension on this input.

The [native discovery cases](../../crates/vizzi-core/tests/architecture/discovery.rs)
exercise ambiguity, bounds, namespace separation, scope isolation, precedence
and source sites. [Program selection](../../crates/vizzi-core/tests/implementation.rs)
uses all eleven analyzers. The independent provider tests reject invalid
supporting sites in the shared projection.

Three overlapping serial mutation runs passed their unmodified baselines.
The first caught 39 of 49. Four mutants failed to compile and six survived.
Five exposed missing assertions for system groups, ordinary program labels,
duplicate inheritance fields and explicit container overrides. The sixth
only stored empty inheritance chains, which contribute no evidence or
settings. The next run caught the five behaviour changes and 11 other
mutations. One new survivor reversed the condition for charging repeated
expansions. An 8 MiB budget case caught it in a follow-up that caught all
ten selected mutations. No runs timed out.

### Discovery review checks

Additional cases cover opaque replacements, empty and unreadable imports,
ConfigMap keys beginning with punctuation, same-named entities of different
kinds, replacement variables files and manifest path locations across
Cargo and npm.

We timed two synthetic projections outside the correctness suite in a
local optimized build. Opening an adaptive program map with 4,000 Python
entry files after 50,000 other files took 684–706 ms before the change
and 22–24 ms after it across three runs each. These measurements exclude
capture, HTTP and rendering. In the same harness, projecting one service
with 1,000 successive entries for the same environment key took 382 ms
before bounding history and 1.7 ms afterwards. The override measurements
were single samples, useful for identifying the growth in work.

## Visual overview baseline

For [A1](../plans/architecture-view.md#a1-open-a-visual-overview-of-the-selected-system)
we opened the packaged Architecture view with the pinned inputs above. The
OpenTelemetry Demo base diagram showed 20 services and 46 directed pairs.
With the full overlay and the explicitly selected example bindings it showed
23 services and 60 pairs, of which 41 had address evidence. The Online Boutique
diagram showed 24 nodes and 28 pairs. We followed the checkout address to the
Payment Service and its selector to the Deployment, then switched to the table.
The Service and Deployment retained separate identities throughout.

For a timing baseline we used all 717 regular files in the OpenTelemetry
Demo source archive at `a099e92e`, the base Compose selection and no variables
file. Five runs used a fresh Vizzi process, empty cache and new page each
time. The host ran the optimized Linux build with two workers on a Core
i7-13700H. Headless Chromium 156 used a 1440 × 900 viewport.

| Measurement | Median | Range |
| --- | ---: | ---: |
| Navigate to `/architecture` until the inventory appears | 722.5 ms | 672.4–756.1 ms |
| Open Overview from the initial neighbourhood | 33.3 ms | 33.2–33.4 ms |
| Select the highlighted node to open its neighbourhood | 33.4 ms | 33.2–33.5 ms |
| Refresh the diagram against the same capture | 50.0 ms | 49.8–50.3 ms |
| Native process peak resident memory | 71.6 MiB | 71.5–71.6 MiB |

The navigation measurement starts after the host announces its URL. The
interaction measurements start at a programmatic click. Each ends after
two animation frames following the DOM update. Frame waits dominate the
short interactions. Opening Overview and focusing a node triggered no new
map or code search requests. Refresh requested the map again. Memory comes
from the host's Linux `VmHWM` and excludes the browser. These samples cover
one repository and do not measure physical presentation or edit latency.

We also tried the [102-node example](../plans/architecture-view.md#a-layout-problem-to-reproduce)
in the new diagram. All nodes and 100 arrows were present. **Fit** reduced
the scale to 7.1%, so labels required zooming or switching to **Table**.
The [A3 checks](#busy-map-summaries) repeat this case with summaries.

### Checking the overview layout

The [layout tests](../../crates/vizzi/web/service-overview.test.js) exercise
arrow direction, independent cycles, loops, isolated nodes and label clearance.
The [browser test](../../experiments/browser/service-map.test.mjs) follows
the evidence in both providers and checks that filters leave nodes in place.
The [regression tests](../../experiments/browser/service-map-regressions.test.mjs)
click six adjacent arrowheads and verify the source for each one. They also
check node positions with no matching pairs and the stability of the diagram
when a pointer or keyboard selects a long connection name.

With the original and instrumented tests passing, the serial Stryker run
on [the layout module](../../crates/vizzi/web/service-overview.js) caught
237 of 245 mutations by test failure. Two timed out after removing the loop
body or the deletion that advances it. Six survived and were equivalent for
valid inputs. Three changed strict comparisons where ties were already handled
or connected endpoints necessarily occupy distinct columns. One divided by
the direction sign instead of multiplying by it. The other two swapped the
names of the port groups or indexed each gap by its right column, preserving
the same groups. No mutants were excluded from the run.

## Neighbourhood exploration

For [A2](../plans/architecture-view.md#a2-inspect-a-services-neighbours-and-come-back)
we started with the same pinned Online Boutique manifest. In the packaged
Chromium view we selected the Checkout Deployment, expanded the Payment
Service and followed the selector to the Payment Deployment. The neighbourhood
contained nine nodes and eight directed pairs. We opened the declaration
preview, closed it and returned to the 24-node overview. The Checkout node
regained keyboard focus at its original screen coordinates.

The [browser checks](../../experiments/browser/service-neighbourhood.test.mjs)
exercise two Compose branches, a reverse link, suggested folders from Go
and Python sources and a Kubernetes workload with a same-named counterpart
in another namespace. They check the return to both overview formats,
including a zoomed and scrolled diagram with a selected occurrence and a
replaced pin. Restoring that diagram issued no API requests. A second test
switches occurrences in the same pair and returns to the last row of a
scrolled table without rereading the original source windows. The checks
also exercise automatic zoom when evidence takes vertical space, collapsing
with direction filters and keyboard return to toolbar and evidence controls.

In the 102-node example we also opened the last worker from the scrolled
table, expanded the collector and inspected an incoming reference. Returning
restored the same table row, scroll offset and keyboard focus. Refresh
cleared the branches and return location. Retaining branches through edits
remains part of A8.

After adding the neighbourhood tests, the serial layout mutation run caught
304 of 312 mutations. The same two timeouts and six equivalent survivors
described above remained. Browser automation tests navigation and placement.
The effect on reader comprehension still needs a trial.

## Busy map summaries

The [A3 browser checks](../../experiments/browser/service-summary.test.mjs)
use 100 workers, a collector and an isolated node. The Compose fixture uses
services and the Kubernetes fixture uses Deployments addressing a Service
in their namespace. Both ran in the packaged app at 1440 and 390 pixels wide.
The initial Overview and **Fit** both produced a single group of 100 incoming
address neighbours. We could search for one worker, inspect the setting,
open its neighbourhood and return to the search without another discovery
or code search request. The isolated node remained accessible.

In a separate visual check the Compose worker name stayed at 13 CSS pixels
on both screens. Hiding the collector removed 100 directed pairs. Restoring
it brought all 100 back. In the pinned OpenTelemetry Demo with the full
overlay and explicitly supplied example bindings, the collector had 17
incoming address neighbours, 15 incoming startup neighbours and two outgoing
address neighbours. Hiding it removed 20 distinct pairs, leaving 40 visible.
The 19 unresolved references remained separate. Restoring the collector
returned the total to 60.

The [summary model](../../crates/vizzi/web/service-summary.js) visits the
focused participant first in a neighbourhood, even if a filter removes
all its connections. It then considers other participants in descending
order of incident pairs and skips rows whose pairs have already appeared.
Each displayed row includes every matching connection
of its participant, so a pair between two busy services can appear in
both rows. A repeated reference of the same type contributes one neighbour.
The model retains the original directed pairs and evidence sites.

The browser checks also cover returning to an isolated focus, using both
declaration controls with hidden nodes at widths from 390 to 1440 pixels,
and refreshing an empty or invalid selection into its first populated map.

The [model tests](../../crates/vizzi/web/service-summary.test.js) also cover
self-references, reversed links, overlapping groups, repeated settings and
hiding both endpoints. After passing the unmodified and instrumented baselines,
the serial Stryker run caught all 76 mutations in this module. This measures
the grouping tests separately from the browser interactions.

## Discovery coverage

For [A6](../plans/architecture-view.md#a6-explain-gaps-in-the-picture) we
opened **Coverage** on the same pinned inputs. The OpenTelemetry Demo full
overlay with explicit example bindings showed 92 matched references. Of the
231 omissions, 19 settings lacked bindings, two destinations had no match
in the selection and 210 settings had no recognised address. The last
category includes ordinary configuration. It cannot be used to estimate
the number of missing network connections.

Online Boutique showed 24 nodes and 28 matched references. Coverage
identified 11 unsupported resources, 18 settings without a recognised
address and one unmatched destination. Its link led to the
[address on line 542](https://github.com/GoogleCloudPlatform/microservices-demo/blob/ff615548b8332fa7dcab72cd7a27c31770213fab/release/kubernetes-manifests.yaml#L541-L542).
The manifest omits the destination Service. Whether it exists in another
environment remains unknown.

The [provider tests](../../crates/vizzi-core/tests/architecture.rs) cover
multiple valid selector matches, conflicting declarations, file and byte
budgets, expansion failures, sample limits and invalid source locations.
Both providers count individual indirect settings, including multiple
entries on one line. Compose distinguishes unsupported pass-through names
and nonliteral prerequisites from missing bindings and destinations.
The [host tests](../../crates/vizzi/tests/service_map.rs) and [browser
regressions](../../experiments/browser/service-map-regressions.test.mjs)
check that binding values stay out of diagnostics, empty selections retain
their reasons and source links follow the selected capture. Chromium
opened Coverage for two files listed in Compose `env_file` and two
Kubernetes references in `envFrom`. Each entry linked to its own line.

Three serial cargo-mutants runs passed their unmodified baselines.
The shared collector tests caught 22 mutations. The first provider run
caught all 25 selected mutations in omission, resolution and limit handling.
A follow-up covering YAML sequences, prerequisites and binding names caught
28 mutations. Two generated replacements failed to compile because
`Group` and `tree_sitter::Node` lack `Default`. No mutations survived or
timed out. The focused runs do not cover every parser rule.

## Large system measurements

For [milestone 4](../plans/architecture-view.md#4-large-monorepos) the
[release measurement](../../experiments/service-map/measure-scale.mjs)
uses the [same OpenTelemetry Demo source](#visual-overview-baseline)
at `a099e92e` (717 regular files, base Compose, no supplied variables).
The synthetic Compose systems have one collector, one isolated participant
and one address per worker. The reference cases have two participants
and a separate setting for every address. The host received identical
inputs for each full and compact comparison. Each row reports the median
of five runs with fresh hosts, empty caches, two workers and a 1440 × 900
Chromium viewport.

| Workload | Projection | Opening bytes | Systems inventory ms | Overview ms | Expand ms | Refresh ms | Native peak MiB |
| --- | --- | ---: | ---: | ---: | ---: | ---: | ---: |
| OpenTelemetry Demo | Full | 27,251 | 64.9 | 843.8 | 46.9 | 49.9 | 71.5 |
| OpenTelemetry Demo | Compact | 7,612 | 65.3 | 841.4 | 62.6 | 50.0 | 71.7 |
| 102 participants | Full | 67,788 | 65.0 | 128.2 | 47.1 | 50.0 | 16.2 |
| 102 participants | Compact | 11,140 | 65.7 | 153.4 | 63.3 | 50.2 | 16.3 |
| 512 participants | Full | 338,388 | 76.7 | 170.4 | 162.3 | 49.9 | 17.8 |
| 512 participants | Compact | 49,680 | 65.1 | 136.1 | 63.5 | 50.0 | 18.1 |
| 513 participants | Compact | 49,774 | 64.4 | 136.3 | 62.8 | 49.9 | 18.2 |
| 4,096 references | Full | 1,526,811 | 59.3 | 233.6 | 31.2 | 99.9 | 21.7 |
| 4,096 references | Compact | 1,959 | 49.6 | 133.4 | 64.2 | 50.1 | 21.7 |
| 4,097 references | Compact | 1,959 | 49.5 | 140.9 | 63.5 | 50.1 | 21.9 |

The full endpoint rejected all five runs at each over-limit size.
Opening bytes count the initial map response only. Overview starts at
navigation after host startup and ends with an enabled provider selector.
Systems inventory measures opening the repository dialog separately.
Expansion ends when the collector's declaration becomes available.
Refresh requests the same capture and waits for the control to re-enable.
Each measurement includes two animation frames after the DOM update.
Linux `VmHWM` measures the native process only. The current view opens in
Overview, so the navigation measurement includes work that the original
baseline measured separately. The two-way comparison here also intercepts
the projection choice in Playwright. Compare the paired rows directly.

Paging reduced transfer size. For 512 participants it also reduced the
work of expanding a hub. For the two-node map, another native request
made expansion slower. The host still resolves the complete bounded
graph for each page and the measured peak memory barely changed. On the
4,096-reference full map the overview ranged from 137.3 to 249.7 ms.
These timings do not measure comprehension, browser memory or edit latency.

The [native fixtures](../../crates/vizzi-core/tests/architecture/scale.rs)
count independently constructed participants and references on both sides
of each response limit for Compose and Kubernetes. They also check the
4,096-node index boundary, exact group pairs, cross-page locations and
the final inventory entry. The [Chromium checks](../../experiments/browser/architecture-systems.test.mjs)
cover a late response during a switch, a broken scope, temporary bindings,
a scrolled table and a pin whose final participant disappears. A capture
change rechecks code candidates. A trail can be resumed in the same
unbound configuration and capture.

Four serial mutation runs used the architecture test binary with the
`scale` filter and passed their unmodified baselines. The first caught 36
of 37. We added an assertion on outgoing counts. The second caught 21 of
22, prompting an explicit inventory page-length check. The third caught
16 of 17 and exposed a missing assertion on the exact pair's total.
The last run caught all eight selected occurrence mutations. Each prior
survivor was caught on a follow-up run. There were no timeouts or build
failures. The runs overlap and sample only the native paging logic.

Review checks exercise paged implementation choices through both the
implementation picker and handler traces. On a 515-participant Kubernetes
map, the 33rd workload remained selectable with the workload hidden and
the diagram filtered to addresses. A failed request offered a retry.
Chromium also checked configuration switches during group editing,
temporary build folders, distinct and ambiguous protobuf contracts,
member pages and focus, unpinning on empty maps, and a refresh from
513 to 512 participants. A separate serial run passed its unmodified
baseline and caught all 15 selected mutations in paging and relationship
selection, with no timeouts or build failures.

[addresses]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/.env#L81-L169
[targets]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/compose.yaml#L135-L145
[client]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L131-L145
[charge]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L503-L519
[rpc]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/pb/demo.proto#L177-L179
[server]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/payment/index.js#L39-L60
[flag]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/flagd/demo.flagd.json#L170-L178
[email-rpc]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/pb/demo.proto#L199-L201
[post]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L522-L546
[email]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/email/email_server.rb#L60-L70
[startup]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/compose.yaml#L159-L175
[abort]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L259-L272
[continue]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L326-L347
[go-quote]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L415-L431
[rust-handler]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/shipping/src/shipping_service.rs#L29-L39
[helper]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/shipping/src/shipping_service/quote.rs#L23-L30
[rust-post]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/shipping/src/shipping_service/quote.rs#L48-L73
[php]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/quote/app/routes.php#L51-L60
[shipping-config]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/compose.yaml#L660-L697
[overlay]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/compose.full.yaml#L138-L149
[publish]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/main.go#L594-L618
[topic]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/checkout/kafka/producer.go#L16-L26
[settings]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/.env#L157-L162
[csharp]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/accounting/Consumer.cs#L29-L50
[kotlin]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/fraud-detection/src/main/kotlin/frauddetection/main.kt#L29-L71
[persist]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/src/accounting/Consumer.cs#L83-L130
[database]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/compose.full.yaml#L25-L44
[core]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/compose.yaml
[full]: https://github.com/open-telemetry/opentelemetry-demo/blob/a099e92e31106ccd7466378655365bcafbfd5ccf/compose.full.yaml
[diagram]: https://github.com/open-telemetry/opentelemetry.io/blob/65ec5b460ccbd23520ef93673218059e094dc314/content/en/docs/demo/architecture.md#L12-L98
[base]: https://github.com/PostHog/posthog/blob/91bf421c3992a75773e7b2a5194978f76b57fa22/docker-compose.base.yml
[dev]: https://github.com/PostHog/posthog/blob/91bf421c3992a75773e7b2a5194978f76b57fa22/docker-compose.dev-full.yml
[hobby]: https://github.com/PostHog/posthog/blob/91bf421c3992a75773e7b2a5194978f76b57fa22/docker-compose.hobby.yml
[extends]: https://github.com/PostHog/posthog/blob/91bf421c3992a75773e7b2a5194978f76b57fa22/docker-compose.dev-full.yml#L161-L187
[capture]: https://github.com/PostHog/posthog/blob/91bf421c3992a75773e7b2a5194978f76b57fa22/docker-compose.base.yml#L560-L616
[match]: https://github.com/PostHog/posthog/blob/91bf421c3992a75773e7b2a5194978f76b57fa22/docker-compose.base.yml#L68-L97
[route]: https://github.com/PostHog/posthog/blob/91bf421c3992a75773e7b2a5194978f76b57fa22/docker-compose.base.yml#L153-L163
[consumer]: https://github.com/PostHog/posthog/blob/91bf421c3992a75773e7b2a5194978f76b57fa22/docker-compose.base.yml#L919-L926
[hobby-consumer]: https://github.com/PostHog/posthog/blob/91bf421c3992a75773e7b2a5194978f76b57fa22/docker-compose.hobby.yml#L498-L513
