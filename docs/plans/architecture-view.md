# Architecture view backlog

The goal is to help someone new to a large, mixed-language repository build
a picture of the system, then check that picture against the code. These
are proposed changes to [Architecture](../how-to/inspect-services.md) in
priority order.

| Priority | Reader's question | First useful result |
| --- | --- | --- |
| [1. See the system](#1-see-the-system) | What is here, how does it fit together and where should I zoom in? | Open a map, find a service, inspect a connection and return to the same place. |
| [2. Follow a request or event](#2-follow-a-request-or-event) | How might this operation get from one service to the next? | Keep two hops and their source evidence visible together, then follow a message to its subscribers. |
| [3. Discover more systems](#3-discover-more-systems) | What can I learn when the deployment files are incomplete, split up or absent? | Start from source or a catalogue and connect discoveries explicitly. |

**Start with A1–A3.** They can use the graphs Vizzi already produces. Try
the [orientation task](#how-to-decide-what-works) before investing in a new
layout engine or another parser. B1 can use the same interactions once that
round trip works.

## Starting point

[The current view](https://github.com/fixed-width/vizzi/pull/144) opens on
the node with the most incoming and outgoing references combined in one Docker
Compose project or Kubernetes manifest folder. The graph shows one neighbourhood.
**Overview** lists outgoing pairs in a table. Readers can filter, inspect
references, revisit pairs, pin one excerpt and search a configured address for
HTTP and gRPC candidates. A refresh clears the pairs and pin.

The first map should account for **every participant in the selected configuration**.
The repository may describe several incompatible systems. A repository overview
should expose those choices and their boundaries. For example, the
[PostHog inventories](../development/service-map-evidence.md#posthog) reuse
definitions across environments. Combining them would add a subscriber to a
configuration that never declared it.

### A layout problem to reproduce

At `9445c17`, a 1440 × 900 Chromium viewport showed 14 of 100 workers fully
onscreen at first. **Fit** showed all 100, shrinking the 13 px name text to
about 1.5 px. The disconnected participant was available in the inventory and
table. Both discovery methods gave the same result.

To repeat, supply the [browser view](../../crates/vizzi/web/service-map.js)
with 100 distinct nodes each addressing one collector, plus one isolated node.
Use Compose services, then Kubernetes workloads addressing a Service. Count
non-centre node boxes fully inside the graph before and after **Fit** and
multiply the name font size by the scene scale. This checks layout with
synthetic responses. It measures neither discovery speed nor comprehension.
The [OpenTelemetry Demo inspection](../development/service-map-evidence.md#how-far-would-a-compose-only-map-get)
found 15 of 51 startup pairs pointing at one collector.

## 1. See the system

### A1. Open a visual overview of the selected system

Add a diagram to **Overview**. Show the selected scope, configuration and
capture. Reuse the [nodes and written references](../development/architecture-discovery.md)
already loaded for the table. Keep the table available for exact lookup
and keyboard navigation. Opening the diagram needs no code search.

**Check** a small system with a cycle, an isolated worker, two references from
one caller to one destination and a reverse link. The isolated worker appears
on the map. The two references form one directed pair with two inspectable
occurrences. The reverse pair is separate. Changing the evidence filter updates
both views.

### A2. Zoom into a service and come back

Select a service in A1 to reveal its declaration, any suggested source folders
and incoming and outgoing neighbours by relationship type.
Expand a neighbour in place, then inspect a connection. Keep the route back
visible. Restore positions, filters, viewport, selection and pinned evidence
on return.

**Check** that a reader can follow a workload → Service → matching workload,
open its declaration and return to the same overview by keyboard. Repeat with
a Compose chain. A second branch leaves the first available. Same-named
resources in different namespaces stay distinct.

### A3. Keep busy maps readable

Summarise large neighbour sets by direction and relationship with a count
and searchable members. Let the reader hide and restore shared infrastructure.
Have **Fit** switch to summaries at the normal label size when individual
names would become illegible.
Once A1–A3 work together, try the diagram as the landing view.

**Check** the [102-node example](#a-layout-problem-to-reproduce). The summary
shows 100 workers addressing the collector. Reveal any worker by name
without zooming the whole diagram. The isolated node remains discoverable.
Hiding the collector reports 100 hidden pairs. Count these separately from unresolved
references and other omissions. Repeat on a narrow screen.

### A4. Group services by a boundary the reader recognises

Offer declared boundaries such as a namespace and let readers create their
own groups. Label the source of each grouping and retain an ungrouped area.
Expand a group connection to see the exact pairs and their evidence.

**Check** a group containing X and Y with links A → X and Y → B. Collapsing
the group must never create an A → B path. A shared image, directory or binary
alone cannot merge roles. Changing a group leaves the evidence unchanged.

### A5. Show the repository's available systems

List available scopes across discovery methods in one repository overview.
Show their inputs, which selection is active and which scopes remain unexplored.
Load details on demand. Let readers switch and return without losing their place.

**Check** a repository with local Compose, staging and production manifests
and repeated service names. Each map stays separate. A broken scope leaves
the others usable. Returning to a configuration that needs transient bindings
prompts for any missing inputs without silently changing its meaning.

### A6. Explain gaps in the picture

Extend today's Coverage totals with reasons and safe source locations. Distinguish
missing inputs, unsupported syntax, unresolved destinations, competing targets
and exhausted budgets. Offer a next action where possible. Keep an unknown
target distinct from a confirmed external service.

**Check** a missing variable, an undeclared destination and an oversized
manifest. A reader can distinguish the reasons even on an empty map. A
selector with several valid matches retains them all. Diagnostics never
disclose binding values.

### A7. Explore a scope larger than one graph response

Measure the cost of inventory, overview, expansion, refresh and peak memory
separately. Provide bounded summaries and fetch neighbours and occurrences on
demand. Preserve the [current limits](../how-to/inspect-services.md#when-a-connection-is-missing)
until the new path can report exactly what it has covered.

**Check** 512 and 513 nodes, then 4,096 and 4,097 references independently.
Find the last participant and its incoming links without loading every detail
into the browser. Cancelling a request or editing the input cannot mix captures.
Compare results with an independently counted inventory.

### A8. Return to a map after edits

Keep the reader's groups, viewport and open evidence when refreshing an
unchanged selection. Recheck locations against the new capture and make stale
or missing evidence explicit. Keep user-supplied variables out of saved state.

**Check** a refresh after an unrelated edit, a moved declaration and a deleted
service. Unchanged context survives. A pin from the old capture stays labelled
with its original source. A reused name cannot silently retarget it.

## 2. Follow a request or event

### B1. Keep a branching trail across services

Build on A2 and the existing **Find code** candidates. Let readers start at
either end, add a second hop and branch from an earlier one. Show which steps
are configuration, possible calls or the reader's own choices. Two adjacent
arrows alone cannot establish execution order.

**Check** a Go caller → Rust handler → Python handler with two different
paths. Open a sibling call and return to the original pair, preserving both
operation selections and the pin. If the middle handler has no evidence of
making the second call, mark the gap.

### B2. Follow a message through its channel

Show publisher → topic on a specific broker → subscribers. Expose the publish
site, message contract when known, subscriptions and consumer groups independently.
Reuse B1 for each branch. A broker address alone supports only an address link.
Keep channel evidence independent of the HTTP and gRPC lookup fields.

**Check** one producer, two subscribers and an identically named topic on a
different broker. Both subscribers on the selected broker are reachable.
Neither gains a direct call from the producer. A startup prerequisite can
point the opposite way without reversing message flow.

### B3. Move between a service and its implementation

Let the reader associate one or more captured code folders with a role, see
where suggestions came from and reuse that choice across connections. Open
a candidate handler in Explore, follow a helper and return to the trail.
From a source location, let readers find every associated service.

**Check** three roles sharing a binary. The shared source offers all three.
Choosing one service constrains the search without assigning it exclusive
ownership. A Kubernetes selector with two matches offers both workloads.

### B4. Explain how an HTTP request reaches a handler

Extend verb and literal path matching with separately inspectable evidence
for ports, base paths, route templates and gateway rewrites. Start with a
literal prefix rewrite. Leave dynamic or ambiguous segments visible as gaps.

**Check** two services exposing the same verb and path behind different
routes. Removing the distinguishing rule restores ambiguity. Reject a wrong
verb or a match based only on the final path segment.

### B5. Connect a gRPC invocation to its receiver

Follow the configured target into client construction, invocation, qualified
protobuf operation and server registration. Show where the chain is uncertain.

**Check** two clients in one file with the same method name and different
targets. The selected receiver distinguishes them. An unused generated client
or an uncalled RPC declaration supplies no invocation.

### B6. Find possible callers from a handler or contract

Use B3–B5 to look upstream across unopened folders in the selected system.
Report the scope searched, partial results and the evidence for each caller.
Reuse unchanged results and invalidate matches affected by changed routing.

**Check** a caller outside the current folder, a second caller in a different
environment and an unrelated method with the same name. Only the in-scope
match appears. Exhausting a scan budget cannot yield a definitive “no callers”.

## 3. Discover more systems

Keep the [provider interface](../development/architecture-discovery.md).
Providers own parsing and scope rules. The shared view owns navigation,
grouping and evidence. Today the configuration switch assumes an overlay and
bindings, and code lookup expects a host and setting. Extend those capabilities
when an item needs a different input. Exercise that change with the independent
[test provider](../../crates/vizzi-core/tests/architecture.rs) and both live providers.

| Item | Reader outcome | Acceptance example |
| --- | --- | --- |
| **C1. Start from source** | With no deployment descriptors, map candidate programs from captured [entry points](../reference/languages.md#execution-entry-point-landmarks) and project metadata. | Two executable targets and a shared library remain distinguishable. Imports and entry points alone create no network links. Test utilities remain identifiable as candidates. |
| **C2. Read a service catalogue** | Try a non-deployment source such as Backstage for declared systems, owners, components and APIs. Reuse A4 for grouping. | A catalogue-only workspace opens in the same viewer. Duplicate names in separate namespaces stay distinct. Declared API use remains distinct from a matched call. |
| **C3. Reconcile selected sources** | Let readers link a logical service to specific roles, workloads and source targets across the scopes in A5. Show each mapping's basis, including reader choices. | One component maps to two deployments. Conflicting names or environments stay separate unless explicitly associated. Removing a mapping restores the original views and facts. |
| **C4. Resolve split Compose projects** | Follow captured `extends` definitions and show the origin of inherited and overridden settings. | An override supersedes its base. A cycle, missing file or path outside capture yields a diagnostic. An unselected sibling project contributes nothing. |
| **C5. Resolve indirect Kubernetes configuration** | Follow explicit, in-scope ConfigMap references to address settings and show both declarations. | Same-named ConfigMaps in two namespaces resolve locally. Missing keys stay unresolved. Secret references remain opaque. |

## Later opportunities

- **Change review.** Compare two configurations or revisions. Open before and
  after evidence for a changed route or subscriber. Distinguish removed links
  from reduced coverage and list potential consumers for review.
- **Data stores.** Follow reads and writes to a store. Two clients of the
  same database remain independent unless there is evidence connecting them.
- **Observed requests.** Explore an explicitly imported trace with its time
  range, environment and missing spans. Show a recording separately when
  its deployed revision cannot be related to the source capture.

## How to decide what works

Use the [research questions](../explanation/service-maps.md#what-to-test-first)
and [repository evidence](../development/service-map-evidence.md) to compare
each milestone with the current workflow on the same inputs.

1. **Orientation.** In Online Boutique, start at the overview. Find checkout,
   follow its payment address to the Service, identify the selected workload
   and return. Record wrong turns, supporting lines and loss of context.
2. **Flow.** In a small mixed-language system, follow a two-hop request and
   a message with two subscribers. Ask which evidence supports each step and
   which steps could be missing. Compare with search and source navigation.
3. **Discovery.** Use the PostHog shared-binary case and a fresh repository
   outside the development examples. Count correct, missed and spurious
   participants, relationships and operation matches separately.

Keep repository-specific names and groupings in fixtures. Check shared
behaviour across every supported language and provider. Use small positive
and negative fixtures for correctness and optimized builds on large repositories
for performance. Record reader outcomes separately from automated checks.
Architecture evidence stays out of the file and directory dependency matrix.
