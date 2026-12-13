# Looking inside a service

Which parts of Checkout handle an order? Which of them can charge a card?
The first question asks for a map of responsibilities. The second needs a
path from an operation to a particular call. A useful architecture view
should let a reader ask both questions without losing their place.

**Recommendation for Vizzi.** Open a service, a monolith or a standalone
program as a map of its internal structure. Selecting an entry point should
highlight the relevant paths on that map. Keep the rest available for
context. Let the reader inspect the evidence for each step in Explore and
return to the same selection.

This is a targeted December 2026 review for contributors. It covers published
architecture recovery and visualisation research, tool documentation and
[three source inspections](../development/service-internals-evidence.md).
The proposed interactions still need reader trials. For deployment boundaries
and communication between services, see [the earlier research](service-maps.md).

## What counts as a component?

The [C4 component model](https://c4model.com/abstractions/component) groups
related behaviour behind an interface. Packaging and deployment answer
different questions. A component might be several classes implementing an
interface, a group of functions in one file, or a plugin with several hooks.
The [component diagram](https://c4model.com/diagrams/component) keeps relevant
external neighbours visible while opening one unit.

The distinction matters in practice. In our [Go example](../development/service-internals-evidence.md#several-responsibilities-in-one-go-file),
payment, email and message publication share a file and receiver type. In
our [Python example](../development/service-internals-evidence.md#a-python-program-with-replaceable-behaviour),
one extension point spans a caller, a hook specification and replaceable
implementations. In [Vizzi itself](../development/service-internals-evidence.md#two-routes-in-one-rust-module),
two operations share a module and a worker while asking different questions
of the source engine.

A directory is a useful starting point. Calling it “Order processing”
adds a claim about responsibility. Let the reader see who supplied that
name and which code it covers. Allow two useful descriptions of the same
code, such as business capabilities and technical layers. Neither needs
to determine the only way a reader can explore the service.

## How existing tools find the boundaries

| Approach | What the tool can show | What Vizzi could reuse |
| --- | --- | --- |
| [Spring Modulith](https://docs.spring.io/spring-modulith/reference/fundamentals.html) | Its default Java package convention identifies application modules. Explicit interfaces refine what other modules can use. Its [generated documentation](https://docs.spring.io/spring-modulith/reference/documentation.html) lists exposed beans and events alongside diagrams. | Open a component to see what enters and leaves it. Identify the convention that supplied each boundary. |
| [Structurizr component finder](https://docs.structurizr.com/java/component/introduction) | The PetClinic walkthrough iterates on rules for identifying controllers, repositories and their supporting types. | Show which rule matched. Leave unassigned helpers visible and limit conventions to the frameworks that use them. |
| [Grimp](https://grimp.readthedocs.io/en/stable/usage.html) | Python import relationships can be inspected as direct occurrences or chains between modules and packages. | A summary link should open the underlying references. Distinguish a direct import, a chain of imports and an invoked operation. |
| [go-callvis](https://github.com/ondrajz/go-callvis) | Readers can focus a package and group functions by package or methods by receiver type. | Preserve a useful fallback when the project has no domain model. Keep functions accessible even when a single receiver groups the entire service. |

These are examples of different inputs and interactions. We did not benchmark
the products. A rule that requires a running framework or a successful build
cannot be the only way into a local source map.

## How much can be recovered automatically?

### Combine declarations with a reader's model

[Ducasse and Pollet, TSE 2009](https://doi.org/10.1109/TSE.2009.19) distinguish
recovery that starts with implementation facts, recovery guided by an expected
architecture, and combinations of the two. [Murphy, Notkin and Sullivan, FSE 1995](https://www.cs.ubc.ca/~murphy/papers/rm/reflexion_model_fse95.pdf)
let an engineer map source entities to a proposed high-level model and examine
agreements, unexpected dependencies and missing expected connections.

For Vizzi, start with what the capture can establish. Readers could name a
group, split a file by declaration or mark code as shared. Keep the original
facts available when changing that interpretation. An expected link missing
from a partial analysis is an open question.

### Compare clustering with simpler ways of grouping

[Lutellier et al., ICSE 2015](https://jgarcia.ics.uci.edu/wp-content/uploads/archdeps_icse_seip_2015.pdf)
evaluated nine variants of six recovery techniques on five projects. Symbol
dependencies generally improved recovery over include dependencies, yet
the authors still found low overall accuracy. A cluster can also be internally
cohesive at a much finer granularity than the architecture a reader needs.

[Zhang et al., ESEC/FSE 2023](https://arxiv.org/abs/2311.04643) combined
typed dependencies, source text and folder structure. Their evaluation
against nine reference architectures reports improvements over prior
techniques. Those results concern file groupings. Even perfect file
assignments would leave the different roles inside Checkout's file hidden.

Try package and folder grouping first. Evaluate dependency clustering and
then the added value of names and text against that baseline. Ask for the
evidence behind borderline assignments and allow shared or unassigned code.
A suggested partition should be easy to discard.

The [first grouping comparison](../development/service-internals-evidence.md#held-out-comparison)
found different trade-offs when the same responsibilities were arranged
in different files. Vizzi therefore offers [manual responsibility groups](../how-to/inspect-services.md#group-code-by-responsibility)
alongside the structural map. A shared helper stays one participant with
separate incoming references. A boundary around its callers would suggest
a common purpose that the source alone does not establish.

### Treat model assistance as an experiment

[Wang et al., 2026 preprint](https://arxiv.org/abs/2610.36894) use model-derived
file responsibilities alongside a dependency graph and examine uncertain
assignments against code evidence. They report improved average recovery
scores on 12 projects. [Quadri's 2026 master's thesis](https://yorkspace.library.yorku.ca/items/6fe7510a-aa36-47d7-b45d-27df0438ae27)
reports that directory structure and recall of familiar project names can
explain apparent successes in the methods studied. The studies use different
methods. Neither establishes an accuracy level for Vizzi.

Test naming an existing group separately from choosing its members. Compare
repeated runs, rename familiar examples, vary the folder layout and include
an unfamiliar repository. Require links to supporting declarations. An
optional suggestion can describe a group but cannot supply a missing call.

## What can an operation path establish?

An entry point may be a route, command, subscriber, job, callback or public
function. Starting at a concrete entry point makes it possible to ask which
part of a large component is relevant.

| Evidence | A safe claim | An open question |
| --- | --- | --- |
| Declaration or registration | This handler is associated with this route or hook. | Which configuration activates it? |
| Call site and definition | This call refers to this definition under the analysis used. | Which implementation executes for a particular receiver? |
| Candidate from syntax | The spelling and available context fit this destination. | Can the caller be bound to that target? |
| Value flow | A value may reach this argument through these assignments. | Do the required branches run together? |
| Recorded execution | These events were seen in this scenario. | Which paths and versions were outside the recording? |

**Keep gaps visible.** [Sui et al., ICSE 2020](https://ecs.wgtn.ac.nz/foswiki/pub/Main/JensDietrich/recall.pdf)
compared static call graphs with test executions of 31 Java programs. They
reported median recall of 0.884 in their baseline, with native code and
JVM-initiated invocations among the sources of missed behaviour. Their
measure depends on the tests and analysis settings. For a hook or indirect
call, show what is known on either side and let readers inspect alternatives.

**Ask about values separately.** The [CodeQL data flow documentation](https://codeql.github.com/docs/writing-codeql-queries/about-data-flow-analysis/)
distinguishes relationships within one function from propagation through
calls and object properties. The latter costs more and depends on the
available models. A path from a request handler to a database client alone
cannot answer whether a particular request field reaches a write. Start
with a selected value and destination if this question warrants analysis.

**Keep a trace tied to a scenario.** [Cornelissen, Zaidman and van Deursen,
TSE 2011](https://azaidman.github.io/publications/cornelissenTSE2010.pdf)
studied 34 people doing eight Checkstyle tasks. For the six tasks used in
the main analysis, the group with Eclipse and the Extravis trace viewer
took 22% less time and scored 43% higher on correctness than the Eclipse
group. The study used one Java system and prepared recordings. Test an
optional trace alongside the static map and keep unobserved branches accessible.

## How to show the structure without losing the reader

[SHriMP](https://chisel.cs.uvic.ca/pubs/storey-CHI2002.pdf) demonstrated
nested views that replace a summary with more detail in context. A useful
adaptation is to open a component where it sits and keep the selected
service's callers and destinations at the boundary. At the next level,
use [Explore's working set](visual-working-sets.md) for readable functions.

Layout affects the task. [Dashuber and Philippsen, 2022](https://link.springer.com/article/10.1007/s42979-022-01404-6)
compared two layouts of SolrJ with 30 professional engineers. Thirteen of
15 in the dependency-layered view identified the entry class, compared with
one of 15 in the treemap group. The treemap group found hotspots faster.
The experiment used two 3D layouts on one library. For Vizzi, compare a
stable package layout with one organised around entry points. Measure both
finding the first step and returning to a different branch.

For the first trial, give both layouts the same facts and controls. In one,
arrange parts by package and open a selected package in place. In the other,
place entry points along one side and outgoing interactions along the other,
with internal components between them. Keep the positions fixed when a reader
switches operations. In the Vizzi example, selecting the map request should
highlight discovery, leave code search visible but dimmed, and let the reader
open the shared worker from either branch. Include a list with equivalent
keyboard navigation and explicit relationship labels in both layouts.

## Implications for Vizzi

1. **Choose the code in scope.** Use selected captured roots or declarations.
   A discovered participant may suggest roots. Several roles can share code.
   For standalone programs use Browse, Dependencies and Explore. The
   [navigation checks](../development/service-map-evidence.md#contextual-navigation)
   explain why this workflow starts at a service.
2. **Build a structural view.** Reuse [module evidence](../visual/MODULES_TECH.md),
   [entry point landmarks](../reference/languages.md#execution-entry-point-landmarks)
   and the individual [reference kinds](../../crates/vizzi-core/src/dependency_matrix.rs).
   Preserve source sites and coverage before grouping. The matrix's displayed
   cell counts cannot identify which functions are connected.
3. **Focus an operation.** Expand relevant declarations and show incoming
   registrations, local steps and outgoing calls. Joining two edges through
   a collapsed component requires evidence connecting the actual members.
   Keep alternatives and unsupported steps visible. Carry the selected
   operation across the next service boundary only with matching evidence.
4. **Keep the map useful without enrichment.** Use captured syntax and
   labelled source groups when no stronger information is available. C and
   C++ currently lack [module cues](../reference/languages.md). An explicit
   file group can still hold functions, includes and their source locations.
   Keep deployment providers independent of language and framework rules.

The first [component map trial](../plans/architecture-view.md#2-inside-one-service-or-application)
should compare the map with Browse, Dependencies and Explore on identical
source. Record supported answers, false connections, missed alternatives,
time to the relevant source and whether readers can get back. Measure grouping
quality, operation matching and reader comprehension independently.
