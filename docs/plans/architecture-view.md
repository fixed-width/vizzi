# Architecture view backlog

The goal is to help someone new to a large, mixed-language repository build
a picture of the system, then check that picture against the code. Start with
orientation, follow work across services, then broaden discovery. Each milestone
below delivers a workflow a reader can try in [Architecture](../how-to/inspect-services.md).

The [Architecture and source navigation proposal](architecture-and-source-navigation.md)
revisits which view should own the workflows in milestones 2, 3 and 7.
The items below record the original scope and delivery checks.

| Milestone | Items in delivery order | What a reader can do |
| --- | --- | --- |
| [1. System overview](#1-system-overview) | A1, A2, A3, A6 | Find a service, inspect its neighbours and explain gaps in the map. |
| [2. Inside one service or application](#2-inside-one-service-or-application) | S1, S2, S3 | Open a discovered service and locate its components, entry points and exits. |
| [3. Follow an operation](#3-follow-an-operation) | S4, B3, B1 | Trace a possible request across services, inspect the code in Explore and return. |
| [4. Large monorepos](#4-large-monorepos) | A4, A5, A7, A8 | Navigate groups and environments, explore large scopes and resume after edits. |
| [5. Richer relationships](#5-richer-relationships) | B2, B4, B5, B6 | Follow messages, resolve HTTP and gRPC candidates and find possible callers. |
| [6. Broader discovery](#6-broader-discovery) | C1, C2, C3, C4, C5 | Discover programs and combine evidence across repository layouts. |
| [7. Architectural interpretation](#7-architectural-interpretation) | S5, S6 | Describe an application by responsibility and evaluate suggested groupings. |

Item IDs stay stable across milestones. Each milestone has a completion
check for the whole workflow and individual checks for its items. Use the
[same evaluation method](#how-to-decide-what-works) across milestones.

## Starting point

[The initial view](https://github.com/fixed-width/vizzi/pull/144) opened on
the node with the most incoming and outgoing references combined in one Docker
Compose project or Kubernetes manifest folder. The graph showed one neighbourhood.
**Overview** listed outgoing pairs in a table. Readers can filter, inspect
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

## 1. System overview

Use the graphs that Compose and Kubernetes already supply. Establish a
performance baseline with an optimized build on a representative monorepo. Record
inventory and overview times, expansion latency, refresh time and peak memory
separately. Repeat these measurements in milestone 4.

**Done when** a reader can follow checkout's payment address in
[Online Boutique](../development/service-map-evidence.md#kubernetes-discovery-in-online-boutique)
to the Service and matching workload, inspect both declarations and return to
the same overview. They can distinguish a hidden connection from an unresolved
one and find any worker in the 102-node example at a readable size.

### A1. Open a visual overview of the selected system

Implemented in [Architecture → Overview](../how-to/inspect-services.md).
See the [diagram checks and timing baseline](../development/service-map-evidence.md#visual-overview-baseline).

Add a diagram to **Overview**. Show the selected scope, configuration and
capture. Reuse the [nodes and written references](../development/architecture-discovery.md)
already loaded for the table. Keep the table available for exact lookup
and keyboard navigation. Opening the diagram needs no code search.

**Check** a small system with a cycle, an isolated worker, two references from
one caller to one destination and a reverse link. The isolated worker appears
on the map. The two references form one directed pair with two inspectable
occurrences. The reverse pair is separate. Changing the evidence filter updates
both views.

### A2. Inspect a service's neighbours and come back

Implemented in [Explore a branch and return](../how-to/inspect-services.md#explore-a-branch-and-return).
See the [neighbourhood checks](../development/service-map-evidence.md#neighbourhood-exploration).

Select a service in A1 to reveal its declaration, any suggested source folders
and incoming and outgoing neighbours by relationship type. Expand a neighbour
in place, then inspect a connection. Keep the route back visible. Restore
positions, filters, viewport, selection and pinned evidence on return. S1
uses this selection to open the implementation.

**Check** that a reader can follow a workload → Service → matching workload,
open its declaration and return to the same overview by keyboard. Repeat with
a Compose chain. A second branch leaves the first available. Same-named
resources in different namespaces stay distinct.

### A3. Keep busy maps readable

Implemented in [Read a busy map](../how-to/inspect-services.md#read-a-busy-map).
See the [busy map checks](../development/service-map-evidence.md#busy-map-summaries).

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

### A6. Explain gaps in the picture

Implemented in [Coverage](../how-to/inspect-services.md#when-a-connection-is-missing).
See the [discovery coverage checks](../development/service-map-evidence.md#discovery-coverage).

Extend today's Coverage totals with reasons and safe source locations. Distinguish
missing inputs, unsupported syntax, unresolved destinations, competing targets
and exhausted budgets. Offer a next action where possible. Keep an unknown
target distinct from a confirmed external service.

**Check** a missing variable, an undeclared destination and an oversized
manifest. A reader can distinguish the reasons even on an empty map. A
selector with several valid matches retains them all. Diagnostics never
disclose binding values.

## 2. Inside one service or application

Enter from a participant on the system map. The
[research](../explanation/service-internals.md) suggests keeping the component
map visible when a reader selects an operation. The [source checks](../development/service-internals-evidence.md)
show where a directory hierarchy alone misses important distinctions.

**Done when** a reader can inspect a discovered service, find the code
behind a component and identify where work enters
and leaves it. They can inspect the evidence behind a boundary and tell
when a registration has several possible implementations.

### S1. Choose the implementation to open

Implemented in [Implementation](../how-to/inspect-services.md#choose-an-implementation).
See the [source selection checks](../development/service-internals-evidence.md#implementation-selection).

Enter from A2 and select captured folders, an executable target or a
declaration for the chosen participant. Show why each source root was suggested. Let the
reader narrow or combine roots and reuse the choice for this role. Keep the
selected role, configuration and capture visible when they exist.

**Check** that a standalone command alone leaves Architecture out of the
header. A discovered service can have several entry points. Three deployed roles can
share one binary. Selecting one leaves the other roles intact. A Kubernetes
Service with two matching workloads lets the reader choose which to inspect.

### S2. Map the internal components

Implemented in [Component map](../how-to/inspect-services.md#inspect-the-component-map).
See the [component checks](../development/service-internals-evidence.md#component-map).

Start with declared modules, packages and explicit component definitions
where available. Show the basis of each boundary. Fall back to clearly
labelled file groups or individual declarations. Expand a group in place to
inspect its members, interfaces and typed relationships. Make each count
open the contributing source occurrences. Keep large groups expandable on
demand and show how many members are hidden.

**Check** a package spanning several files and a service implemented in one
file. Both can be opened down to their functions. Shared helpers, unassigned
files, cycles and isolated parts remain discoverable. An import and a call
between the same two groups retain distinct meanings. No grouping changes
the Dependencies matrix.

### S3. Locate entry points and exits

Implemented in [Entry points and exits](../how-to/inspect-services.md#locate-entry-points-and-exits).
See the [entry and exit checks](../development/service-internals-evidence.md#entry-points-and-exits).

Show how work enters each part and where it can leave. Include commands,
public functions, registered handlers, subscribers and callbacks when evidence
exists. Link outgoing calls, published messages and data access to their
source sites. Distinguish registrations, implementations and possible targets.

**Check** a worker with no HTTP listener and an application with replaceable
plugins. A hook exposes its contract and possible implementations. An
unresolved callback stays visible. A configured broker with no publish site
adds no publication. A recognised network call links back to its system peer
when the selected configuration supports that match.

## 3. Follow an operation

Connect the component map to Explore before adding a second service.
Use the existing HTTP and gRPC candidates to cross a service boundary.

**Done when** a reader can follow a two-hop request in a mixed-language
system, inspect a helper in Explore, branch to a sibling call and return
without losing the original trail. They can point to the source supporting
each hop and identify a missing link inside the middle service.

### S4. Follow one operation through the map

Implemented in [Follow operation](../how-to/inspect-services.md#follow-an-operation).
See the [operation checks](../development/service-internals-evidence.md#operation-trails).

Select an entry point or exit to highlight the supporting calls in either
direction. Preserve surrounding components and external peers. Show the steps
behind a collapsed path, mark breaks and keep alternatives available. Open a
step's source beside the map. B3 adds the round trip through Explore. Label a
static path as possible and reserve execution order for recorded evidence.

**Check** two handlers in one module that share a worker and invoke different
subsystems. Following either handler must exclude the other handler's
destination unless a concrete path connects them. Repeat with an indirect
call, a cycle and an exhausted search budget. Surface the unresolved step or
limit. Returning restores the same map, operation and branch.

### B3. Move between Architecture, Explore and source

Implemented in [Find in Architecture](../how-to/inspect-services.md#return-from-explore-or-browse).

Reuse S1's association between roles and code. Open a handler or helper
from S4 in Explore at the same source version. Follow a call and return
to the trail. From a source location, find every associated component and role.

**Check** three roles sharing a binary. The shared source offers all three.
Choosing one restores its map without assigning it exclusive ownership.
An expired capture offers a deliberate refresh and preserves the old location.

### B1. Keep a branching trail across services

Implemented in [Operation trail](../how-to/inspect-services.md#build-a-trail-across-services).

Connect S4 to the existing **Find code** candidates. Carry a selected outgoing
call to the possible entry points of the next service. Let readers start at
either end, add a second hop and branch from an earlier one. Show which steps
are configuration, possible calls or the reader's own choices. Two adjacent
arrows alone cannot establish execution order.

**Check** a Go caller → Rust handler → Python handler with two different
paths. Open a sibling call and return to the original pair, preserving both
operation selections and the pin. If the middle handler has no evidence of
making the second call, mark the gap.

## 4. Large monorepos

Use the measurements from milestone 1 to compare the cost of loading the
whole graph with fetching details on demand. Check the same inputs and
record where each approach reaches its limits.

**Done when** a reader can switch between environments with repeated service
names, expand a group, find a participant beyond the original response limits
and refresh after an edit. The inventory agrees with an independent count,
the environments stay distinct and unchanged evidence remains in place.

### A4. Group services by a boundary the reader recognises

Implemented in [Groups](../how-to/inspect-services.md#group-services).

Offer declared boundaries such as a namespace and let readers create their
own groups. Label the source of each grouping and retain an ungrouped area.
Expand a group connection to see the exact pairs and their evidence.

**Check** a group containing X and Y with links A → X and Y → B. Collapsing
the group must never create an A → B path. A shared image, directory or binary
alone cannot merge roles. Changing a group leaves the evidence unchanged.

### A5. Show the repository's available systems

Implemented in [Systems](../how-to/inspect-services.md#switch-between-systems).

List available scopes across discovery methods in one repository overview.
Show their inputs, which selection is active and which scopes remain unexplored.
Load details on demand. Let readers switch and return without losing their place.

**Check** a repository with local Compose, staging and production manifests
and repeated service names. Each map stays separate. A broken scope leaves
the others usable. Returning to a configuration that needs transient bindings
prompts for any missing inputs without silently changing its meaning.

### A7. Explore a scope larger than one graph response

Implemented in [paged maps](../how-to/inspect-services.md#explore-a-paged-map).
See the [scale measurements](../development/service-map-evidence.md#large-system-measurements).

Measure the cost of inventory, overview, expansion, refresh and peak memory
separately. Provide bounded summaries and fetch neighbours and occurrences on
demand. Preserve the [current limits](../how-to/inspect-services.md#when-a-connection-is-missing)
until the new path can report exactly what it has covered.

**Check** 512 and 513 nodes, then 4,096 and 4,097 references independently.
Find the last participant and its incoming links without loading every detail
into the browser. Cancelling a request or editing the input cannot mix captures.
Compare results with an independently counted inventory.

### A8. Return to a map after edits

Implemented in [refresh and return](../how-to/inspect-services.md#refresh-after-edits).

Keep the reader's groups, viewport and open evidence when refreshing an
unchanged selection. Recheck locations against the new capture and make stale
or missing evidence explicit. Keep user-supplied variables out of saved state.

**Check** a refresh after an unrelated edit, a moved declaration and a deleted
service. Unchanged context survives. A pin from the old capture stays labelled
with its original source. A reused name cannot silently retarget it.

## 5. Richer relationships

Extend the trail from milestone 3 to messages and refine the evidence
behind candidate requests. Use those matches to work backwards from a
handler or contract.

**Done when** a reader can follow one publication to two subscribers on the
same broker and exclude a same-named topic on another broker. For HTTP and
gRPC they can find a caller outside the open folder, explain the match and
recognise ambiguity when the distinguishing evidence is removed.

### B2. Follow a message through its channel

Implemented in [Relationships → Messages](../how-to/inspect-services.md#follow-a-message).
See the [relationship checks](../development/service-map-evidence.md#relationship-checks).

Show publisher → topic on a specific broker → subscribers. Expose the publish
site, message contract when known, subscriptions and consumer groups independently.
Reuse B1 for each branch. A broker address alone supports only an address link.
Keep channel evidence independent of the HTTP and gRPC lookup fields.

**Check** one producer, two subscribers and an identically named topic on a
different broker. Both subscribers on the selected broker are reachable.
Neither gains a direct call from the producer. A startup prerequisite can
point the opposite way without reversing message flow.

### B4. Explain how an HTTP request reaches a handler

Implemented in [HTTP routing evidence](../how-to/inspect-services.md#check-http-routing).

Extend verb and literal path matching with separately inspectable evidence
for ports, base paths, route templates and gateway rewrites. Start with a
literal prefix rewrite. Leave dynamic or ambiguous segments visible as gaps.

**Check** two services exposing the same verb and path behind different
routes. Removing the distinguishing rule restores ambiguity. Reject a wrong
verb or a match based only on the final path segment.

### B5. Connect a gRPC invocation to its receiver

Implemented in [gRPC receiver evidence](../how-to/inspect-services.md#check-a-grpc-receiver).

Follow the configured target into client construction, invocation, qualified
protobuf operation and server registration. Show where the chain is uncertain.

**Check** two clients in one file with the same method name and different
targets. The selected receiver distinguishes them. An unused generated client
or an uncalled RPC declaration supplies no invocation.

### B6. Find possible callers from a handler or contract

Implemented in [Find possible callers](../how-to/inspect-services.md#find-possible-callers).

Use B3–B5 to look upstream across unopened folders in the selected system.
Report the scope searched, partial results and the evidence for each caller.
Reuse unchanged results and invalidate matches affected by changed routing.

**Check** a caller outside the current folder, a second caller in a different
environment and an unrelated method with the same name. Only the in-scope
match appears. Exhausting a scan budget cannot yield a definitive “no callers”.

## 6. Broader discovery

Implemented through the [provider interface](../development/architecture-discovery.md).
Providers own parsing and scope rules. The shared view owns navigation,
grouping, evidence and reader associations. See the
[broader discovery checks](../development/service-map-evidence.md#broader-discovery-checks).

**Done when** a reader can discover HTTP connections in a source-only
repository and open a system from a catalogue. In a mixed repository they
can connect a component to selected deployments, trace settings to their
origins and remove an association without changing the original facts.
Check the [PostHog shared-binary case](../development/service-map-evidence.md#posthog)
and a fresh repository.

### C1. Discover candidate programs automatically

Available in [Implementation → Targets](../how-to/inspect-services.md#discover-programs).
The [system opening policy](../how-to/inspect-services.md#open-a-system-map)
reserves the overview for connections. [HTTP in source](../how-to/inspect-services.md#follow-http-in-source)
can supply evidence in a repository without a deployment descriptor.

Suggest implementation targets for an existing participant from captured
[entry points](../reference/languages.md#execution-entry-point-landmarks)
and project metadata. Keep standalone code exploration in Browse,
Dependencies and Explore.

**Check** that two executable targets and a shared library remain distinguishable.
Imports and entry points alone create no network links. Test utilities remain
identifiable as candidates.

### C2. Read a service catalogue

Implemented in [Backstage catalogue](../how-to/inspect-services.md#read-a-catalogue).

Try a non-deployment source such as Backstage for declared systems, owners,
components and APIs. Reuse A4 for grouping.

**Check** that a catalogue-only workspace opens in the same viewer.
Duplicate names in separate namespaces stay distinct. Declared API use
remains distinct from a matched call.

### C3. Reconcile selected sources

Implemented in [Associations](../how-to/inspect-services.md#associate-participants-across-systems).

Let readers link a logical service to specific roles, workloads and source
targets across the scopes in A5. Show each mapping's basis, including reader
choices.

**Check** that one component maps to two deployments. Conflicting names or
environments stay separate unless explicitly associated. Removing a mapping
restores the original views and facts.

### C4. Resolve split Compose projects

Implemented in [Compose inheritance](../how-to/inspect-services.md#check-a-split-compose-project).

Follow captured `extends` definitions and show the origin of inherited and
overridden settings.

**Check** that an override supersedes its base. A cycle, missing file or path
outside capture yields a diagnostic. An unselected sibling project contributes
nothing.

### C5. Resolve indirect Kubernetes configuration

Implemented in [ConfigMap settings](../how-to/inspect-services.md#trace-a-configmap-setting).

Follow explicit, in-scope ConfigMap references to address settings and show
both declarations.

**Check** that same-named ConfigMaps in two namespaces resolve locally.
Missing keys stay unresolved. Secret references remain opaque.

## 7. Architectural interpretation

Start with the structural map from milestone 2 and the refresh behaviour
from milestone 4. Try reader-defined boundaries before evaluating automation.

**Done when** a reader can switch between a structural view and a view by
responsibility without losing source evidence. Record whether suggestions
improve accuracy and reduce correction effort on unfamiliar code. A decision
to keep manual grouping alone is a valid outcome of the evaluation.

### S5. Describe the same application in different ways

Implemented in [By responsibility](../how-to/inspect-services.md#group-code-by-responsibility).

Let readers build a second view by responsibility alongside the original
structural view. Support splitting a file by declaration, combining parts
across folders and marking code as shared. Keep reader labels, framework rules
and source facts distinguishable. Recheck memberships after edits using A8.

**Check** an application organised by technical layer. Regroup it by business
capability, inspect a shared repository from both views and remove the custom
group. All source links and original memberships survive. A moved or deleted
member needs visible revalidation.

### S6. Evaluate automatic grouping before adopting it

[Automated comparison and decision](../development/service-internals-evidence.md#responsibility-grouping)
recorded. Keep manual grouping in the product. Automatic proposals remain in
the [offline experiment](../../experiments/service-map/grouping/README.md).
Independent reader accuracy and actual editing effort remain unmeasured.

Compare file and package grouping with dependency clustering, then add source
text and naming cues. Evaluate optional model-generated names separately
from group membership. Explain proposed members and allow rejection. Keep
the entire S1–S4 workflow available offline without a model.

**Check** a held-out application, a changed folder layout and renamed
identifiers. Record correction effort, misleading labels, unstable assignments
and reader accuracy across repeated runs. Keep suggestions experimental
unless they improve on the simpler view without adding false connections.

## Later opportunities

- **Change review.** Compare two configurations or revisions. Open before and
  after evidence for a changed route or subscriber. Distinguish removed links
  from reduced coverage and list potential consumers for review.
- **Data stores.** Follow reads and writes to a store. Two clients of the
  same database remain independent unless there is evidence connecting them.
- **Value flow.** Select a request field and a possible write. Show supported
  assignments and transformations, pausing at unknown calls. A reachable
  write alone cannot establish that the field gets there.
- **Observed requests.** Explore an explicitly imported trace with its time
  range, environment and missing spans. Show a recording separately when
  its deployed revision cannot be related to the source capture.

## How to decide what works

Use the [research questions](../explanation/service-maps.md#what-to-test-first)
and [repository evidence](../development/service-map-evidence.md) to compare
each milestone with the current workflow on the same inputs.

- For orientation and navigation, record wrong turns, supporting locations,
  elapsed time and whether readers can return to their starting point.
- For components and operations, try the [three source questions](../development/service-internals-evidence.md#checks-to-carry-into-a-reader-trial)
  with the map and with Browse, Dependencies and Explore. Record false paths
  and overlooked alternatives. Ask what supports each request or message step
  and where evidence could be missing.
- For discovery, count correct, missed and spurious participants, relationships
  and operation matches separately.

Keep repository-specific names and groupings in fixtures. Check shared
behaviour across every supported language and provider. Use small positive
and negative fixtures for correctness and optimized builds on large repositories
for performance. Record reader outcomes separately from automated checks.
Architecture evidence stays out of the file and directory dependency matrix.
