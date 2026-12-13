# Seeing a whole system across language and service boundaries

How could someone new to a large monorepo find the services involved in checkout,
follow an order across the network and see who might need to review a change?

**Give the reader a map of the whole system and let them open one interaction at
a time.** Start with the systems, services, workers, external peers and data stores
visible in a chosen configuration. Show how they are grouped. Selecting a service
should reveal its callers and destinations. Selecting a connection should bring the
client, contract, routing configuration and handler into the same working set.

This is a research proposal for Vizzi contributors, dated 11 December 2026.
It draws on a targeted literature search, published tool behaviour and
[repository inspections](../development/service-map-evidence.md).
The [standalone reading experiment](../../experiments/service-map/README.md)
demonstrates the interaction on a fixed snapshot. Vizzi now also has a
[live service map](../how-to/inspect-services.md) with an on-demand search for
possible HTTP and gRPC operations. A reader study and evaluation of matching
accuracy remain open.

For the next level of detail, see [looking inside a service](service-internals.md).
It examines how to connect an incoming operation to particular outgoing calls
through the code in between.

## From the overview to the code

[Robi Möller's walkthrough](https://www.robimoller.com/blog/article/2026/12/visualizing-code-helps-a-lot)
starts with people, an application and external systems. Opening a box reveals
components. Highlighting commits puts changes back in that context. When the author
looks for the main agent loop, the map runs out of detail. For Vizzi that is a
natural point to open [source fragments](visual-working-sets.md) beside the map.

[The Hacker News discussion](https://news.ycombinator.com/item?id=50843876)
raises a harder problem than drawing boxes. [One reader asks](https://news.ycombinator.com/item?id=50844933)
which services a component calls, who calls it, and which services it needs to work.
The last question requires different evidence. In the [OpenTelemetry Demo](../development/service-map-evidence.md#opentelemetry-demo),
Checkout waits for Payment and Email to be healthy at startup. During an order,
a charge error fails the request while an email error produces a warning.
A single arrow labelled “depends on” loses the distinction.

## How existing tools approach the problem

These are documented capabilities. The last column gives our interpretation for
Vizzi. We did not benchmark the products against each other.

| Starting point | How the reader explores | What to borrow or check |
| --- | --- | --- |
| [Atlas](https://github.com/papapitufo/atlas) | Claude proposes functional groups. A builder adds repository facts. Boxes expand in place, connections meet at labelled boundaries and commits highlight changes. | Keep the reader oriented during expansion. Distinguish suggested groups from declarations in the repository. |
| [C4](https://c4model.com/abstractions/microservices), [LikeC4](https://likec4.dev/dsl/views/) and [Structurizr](https://docs.structurizr.com/dsl/cookbook/implied-relationships/) | Ownership changes the level at which a service appears. Different views select from one model. A child relationship can imply one between parents. | Let readers expand a summary to see the actual participants. A team boundary and a deployment boundary can differ. |
| [Backstage](https://backstage.io/docs/features/software-catalog/descriptor-format/) and [EventCatalog](https://www.eventcatalog.dev/docs/development/guides/domains/visualize-domains/domain-diagram) | A catalogue names owners, systems, APIs and resources. EventCatalog moves from domains to services and stores, then messages and channels. | Reuse a team's vocabulary when available. Keep channels visible so producers and subscribers can be inspected independently. |
| [Nx](https://nx.dev/docs/features/explore-graph) | A monorepo project graph supports proximity filters, folder expansion, paths between projects and inspection of the files behind a link. | Reuse the navigation. An import of a shared library contributes a project dependency, with no evidence of a network call. |
| [Kythe](https://kythe.io/docs/schema/#generates) and [Code System Graph](https://github.com/dertin/code-system-graph) | Kythe links specifications to generated symbols across languages. Code System Graph joins client, contract and server evidence using supported framework patterns and reports ambiguous matches. | Keep the contract accessible between caller and handler. Generating a client says nothing about whether anyone invokes it. |
| [Cilium Hubble](https://docs.cilium.io/en/stable/observability/hubble/) and [Grafana Tempo](https://grafana.com/docs/tempo/latest/metrics-from-traces/service_graphs/) | Hubble maps observed network flows. Tempo pairs trace spans for calls and messaging and can represent uninstrumented peers. | A flow can identify peers without identifying a handler. Keep time range, environment, missing spans and inferred peers visible. |
| [Datadog](https://docs.datadoghq.com/tracing/services/services_map/) and [AppMap](https://appmap.io/docs/reference/guides/using-appmap-diagrams) | Datadog groups observed dependencies by team or application. AppMap presents recorded execution as a dependency map, a sequence or a trace. | Offer a service overview and a separate view of one execution. Ordering needs a particular scenario or recording. |

## What the literature establishes

### Recovering the structure

- [Murphy, Notkin and Sullivan, FSE 1995](https://www.cs.ubc.ca/~murphy/papers/rm/fse95.html)
  mapped source entities to an engineer's high-level model and exposed disagreements.
  The idea applies to a service catalogue and its implementation too. A mismatch is
  worth investigating, particularly when extraction is incomplete.
- [Schneider et al., Empirical Software Engineering 2025, §§2.3 and 4.1](https://link.springer.com/article/10.1007/s10664-025-10686-2)
  compared static tools against manually prepared models of 17 small to medium
  Java applications, mostly using Spring. Code2DFD scored **0.98 for components,
  0.87 for connections and 0.66 for REST endpoints** on F1, a measure combining
  precision and recall. Good service discovery can coexist with poor endpoint
  recovery. These scores cannot predict polyglot results.
- [Manglaras et al., 2026 preprint](https://arxiv.org/html/2602.08166v1)
  describe ModARO, which combines technology-specific extractors and resolves
  links after merging their outputs. That makes it possible to analyse services
  independently. The authors leave real-world evaluation and a standard model
  schema to future work.
- [Liljas et al., ESEM 2026](https://drops.dagstuhl.de/entities/document/10.4230/LIPIcs.ESEM.2026.62)
  tested two models with repository tools over 17 Java systems and 20 runs per
  system. Both missed relationships, and service connections were hardest.
  This study evaluated a particular agent design. It gives no accuracy estimate
  for Atlas. Model-suggested labels and groupings could still help navigation.

### Observing behaviour at scale

- [Gortney et al., IEEE Access 2022](https://doi.org/10.1109/ACCESS.2022.3221130)
  distinguish service graphs, endpoint call graphs and business process models
  in their systematic mapping study. [Uber's production example](https://www.uber.com/us/en/blog/automated-dependency-analysis/)
  shows why the distinction matters. Its proxy knew the calling service and target
  procedure. Identifying the incoming operation that caused a call required
  context from inside the caller.
- [Dapper](https://research.google/pubs/dapper-a-large-scale-distributed-systems-tracing-infrastructure/)
  used sampling and instrumentation in shared libraries to keep tracing affordable.
  [Huye, Shkuro and Sambasivan, USENIX ATC 2023](https://www.usenix.org/system/files/atc23-huye.pdf)
  report over 180,000 communication edges at Meta. Their trace analysis found
  truncated paths, particularly at depth. Missing observations cannot rule out
  a dependency, even with extensive production instrumentation.
- [Chabbi et al., RPCShield, SOSP 2026](https://www.cs.ubc.ca/~bestchai/papers/sosp26-rpcshield.pdf)
  analyse how failures propagate through Go and Java callers at Uber. An
  endpoint's coupling to a downstream failure requires its own analysis.
  Simply traversing reachable services would overstate the impact.

### Choosing the view

- [Baltes et al., VISSOFT 2023](https://assets.empirical-software.engineering/pdf/vissoft23-service-depencency-viz.pdf)
  describe how SAP used metadata for hundreds of services. Highlighting incoming
  dependencies, limiting depth and adding release history helped identify
  consumers of retiring services. This is experience with a maintained catalogue.
- [André et al., VISSOFT 2025](https://www.inf.usi.ch/phd/raglianti/publications/Andre2025c.pdf)
  generated data-access treemaps for ten systems and studied six professional
  developers qualitatively. Participants used grouping and code navigation to
  explore services and compare versions. The study concerns data access and
  provides little basis for choosing a layout for request paths.
- [Okoe, Jianu and Kobourov, 2018](https://openaccess.city.ac.uk/id/eprint/19215/1/node-link-diagrams%20%281%29.pdf)
  found a connectivity advantage for node-link diagrams over matrices in their
  network tasks. The dataset and interactions differed from Vizzi's. Test a
  focused path view alongside the [existing matrix](../visual/DEPENDENCY_MATRIX_PRODUCT.md),
  which already lets a reader inspect the evidence for a pair of directories.

## What a connection could mean in Vizzi

The [PostHog example](../development/service-map-evidence.md#posthog) has three
separately routed services built from the same Rust binary. The OpenTelemetry
example has a declared email RPC and an instantiated client, yet the order
confirmation travels over HTTP. Those two counterexamples suggest a way to
organise the evidence.

1. **Identify the scope.** Keep the captured revision and selected deployment
   configuration visible. Let a logical service relate to several workloads, and
   a source target to several services. Keep external, unmapped and ambiguous
   participants visible. Even a [Kubernetes Service](https://kubernetes.io/docs/concepts/services-networking/service/#services-without-selectors)
   can point outside the cluster.
2. **Connect the two ends through a contract and a destination.** For HTTP,
   follow the configured host, gateway rewrites, method and route template.
   For gRPC, follow the target, package, service and method through generated
   bindings. For messaging, match the broker, topic and message schema, retaining
   consumer groups. Show reads and writes against the store. Two clients of one
   database need no direct arrow between them.
3. **Show the basis of each claim.** A declaration, a configured route, a
   possible call in source and an observed request can coexist. Give each its
   own location or trace reference. A missing binding leaves a candidate.
   A trace import would need [service identity](https://opentelemetry.io/docs/specs/semconv/registry/entities/service/),
   environment, time window and evidence linking the deployed version to the
   source capture. Otherwise the observation stays separate.
4. **Preserve the reader's place.** Start grouped by a declared system or a
   reader's chosen grouping. Offer an inventory for finding disconnected or
   ungrouped services. Expand one neighbourhood in place, filter by direction
   and relationship, and count hidden neighbours separately from unresolved
   targets. Keep infrastructure such as telemetry collectors available as a
   filter. Never turn two unrelated calls through different members of a
   collapsed group into a single request path.
5. **Review changes against the same scope.** Highlight a changed route,
   contract, subscriber or configuration with before and after evidence.
   Separate changed evidence from lost coverage and keep unaffected landmarks
   in place. A candidate consumer is a lead for review, with no guarantee of
   breakage.

## Keeping a large monorepo readable

Consider [the demo's 51 startup relationships](../development/service-map-evidence.md#how-far-would-a-compose-only-map-get).
Fifteen point to the telemetry collector. A developer changing telemetry needs
that fan-in. A developer tracing an order can hide the collector and still see
how many connections the filter removed. Switching to message flow should
reverse the visual direction between Kafka and its consumers, with the label
changing from “waits for” to “read by”. The underlying records stay distinct.

For Vizzi, try indexing small facts per input and joining them within a
configuration. A change to a gateway rule can alter many destinations without a
single caller changing. Invalidate the affected matches and retain the source
facts that still apply. The overview can request counts of distinct neighbouring
services. Expanding one pair can then fetch its operations and source locations
on demand. Keeping an index in both directions would let “who uses this?” work
even when the callers are in unopened directories.

## What to test first

The [hand-checked map with source links](../../experiments/service-map/README.md)
covers the first two tasks below. [Vizzi's design](../../DESIGN.md) favours local
reading without a build. A fixed example lets us test the interaction before
investing in framework recognition or requiring telemetry. PostHog provides
a separate test of service identity for a later trial.

| Task for a reader unfamiliar with the repository | What a correct answer demonstrates |
| --- | --- |
| Follow checkout to the quote calculation and back. | Distinguish the Go → Rust and Rust → PHP requests and find the two different route spellings. |
| Review a change to the order message. Switch from full to core configuration. | Identify both Kafka subscribers in the full configuration and explain why they disappear. Distinguish the separate email request. |
| Review a change to the shared PostHog capture binary, then a change limited to the replay route. | Find three configured roles in the first case and one matching route in the second. |

Compare with repository search, source navigation and the directory matrix.
Record correct answers, supporting locations, false conclusions, time and
whether readers can return to their original context. Compare paths using the
same available files in both conditions. A scripted walkthrough can check the
links but cannot establish a comprehension benefit.

Automated recovery would need a separate evaluation. The [current capture rules](../../crates/vizzi-core/src/policy.rs)
include named Compose files, Kubernetes manifests, Backstage descriptors and protobuf schemas. Environment files require
an explicit selection in the map. The example also
contains Kotlin and PHP outside [current language support](../reference/languages.md).
Keep configuration inputs explicit and avoid collecting secrets. Test shared
behaviour across every supported language and provider, recording gaps by
framework and protocol. Check service identity, links and endpoint matches
separately against independently labelled examples, including competing routes,
unresolved addresses and unused clients. Measure opening, updates, memory and
interaction separately on a large monorepo. Neither of the repository inspections
establishes performance at that scale.
