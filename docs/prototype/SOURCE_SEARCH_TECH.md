# Coordinated source search

The [behaviour contract](SOURCE_SEARCH_PRODUCT.md) covers the Source browser and
the Saved locations entry point.

## Query and presentation

The pinned linked view query projects the map, a bounded match page and the inspector
from one observation. Match scope, map type filtering and declaration admission use
the captured documents. Like companion discovery, source search traverses all their
lexical facts, including those outside the call-oriented structural projection.
Source identities use the selected document version and declaration entity.
Diagnostic callers use the path-only view filter by default.

The source search options feed the same pinned query. Literal matching retains
its lexical ranking and can preserve case. Regex matching compiles one Rust
pattern on a fresh search and ranks simple-name and basename matches before
qualified-name and path-only matches. Compilation errors are returned with the
empty match page so the inspector can keep its selection.

The native application retains one ranked search keyed by snapshot, query text, directory,
file types and matching options. Linked views reuse the ranking and matched-file positions
when opening a result or paging the map. The retained query strings and position arrays
have an 8 MiB allowance. Larger queries and evicted rankings are evaluated exactly on the
requested snapshot. The cache stores positions and metadata without holding snapshot handles.
Concurrent searches can complete in any order. Ranking replacement respects request
order, including requests that reused the retained ranking.

The browser debounces search input through the linked-view controller. Scrolling near
the end of the match list fetches a match-only page from the same snapshot through
`/api/matches` and appends the returned rows. The map, inspector and navigation trail stay
in place. Changing the search resets the list, and a mode change also resets the map page.
The navigation trail restores both search options when revisiting a result. The browser
applies a destination after checking its captured identity. The companion uses its existing
preview for direct structural trial sessions.

The Matches list grows the scrollbar as new result pages arrive. It renders the visible
rows, four extra ranks on each side, and any focused match. It keeps up to six pages and
refetches an evicted page when a reader scrolls back. A failed page can be retried while
other pages remain available. Rows expose their absolute positions in the ranked results.
The row height follows the rendered name and path typography. The same-snapshot browser
session stores the result count, visited extent, and a reading anchor with rank and pixel
inset. Restoration can extend the visited extent when a taller viewport needs more room
to reach the saved position.

## Validation

Exercise exact and qualified matching, duplicate declarations, path-only hits,
type and directory scoping, result paging and map membership with deterministic
native fixtures. Exercise the coordinated map, results, source and history through
Chromium, and check the saved cards and the direct structural trial route. Run the
workspace baseline checks and focused low-concurrency mutation testing.

Formatting, Clippy, 923 workspace tests and the 92-file browser suite passed. Four
queries against the local lpc-rs capture returned every legacy destination, and the
browser suite exercised map paging in a fixture with more than 2,000 files.

Browser regressions cover typing during a match request, clearing a search revisited
through Back, revealing a deeply nested tile and reopening the current location. All
four failed on the original implementation and passed after the fixes.

In a separate warm release-host run on lpc-rs, 30 stdio requests each for
`read_file`, `reader` and `src/compiler/mod.rs` had medians of 18–42 ms and
95th percentiles of 21–44 ms. Timing includes stdio transport and JSON decoding.

The ranking-reuse comparison ran both optimized hosts on the same 66,594-file Linux
capture with a populated analysis cache. Searching for `init` returned 61,467 matches.
The projected results agreed before and after the change.

| Request | Previous median | Updated median |
| --- | ---: | ---: |
| First results | 217.37 ms | 189.07 ms |
| Second results page | 208.26 ms | 0.39 ms |
| Open a match | 216.75 ms | 3.05 ms |
| Page the filtered map | 214.64 ms | 0.80 ms |
| Return after a different query | 208.87 ms | 189.12 ms |

Each cell represents 12 timed stdio requests on one host, including transport and JSON
decoding. The first request and return after a different query both build a ranking.

The Matches list windowing probe used the same Linux archive and `init` query. A
1,440×900 headless Chromium session visited 100 pages in each build. At that point,
the list had 2,400 mounted rows before windowing and 14 after. Saving the reading
position went from 2,373 row measurements and a discarded 765,277-character
serialization to a rank and pixel inset with no row measurements. Chromium's measured
page embedder heap after collection was 30.4 MiB before and 1.9 MiB after. These are
point samples of the page on one host.

The focused ranking-reuse mutation run caught 22 distinct variants after adding the
invalid-pattern file-type regression. One additional variant failed to build.

The search projection mutation run caught 9 variants and 3 failed to build. The
matcher and map paging run caught 14, with 6 build failures and one equivalent
survivor. In `exact_scope`, replacing `<` with `<=` is equivalent because the key
ends in a slash and normalized captured file paths forbid trailing slashes. Both
runs passed their unmodified baseline.

The CamelHumps ranking regression covers later, tighter alignments within a name.
Chromium checks the ordering of Rust, Python and JavaScript declarations and a
filename. Five queries on the Vizzi checkout returned the same destinations before
and after scoring, with the reported `modCon` test declaration moving from first
to seventh.

The focused CamelHumps run and follow-up both passed their unmodified baselines.
Tests caught 44 of 49 distinct variants, including two caught after extending
the prefix ranking test. Two variants failed to build and three were equivalent.
The equivalent variants bypassed the ASCII subsequence prefilter, removed the
constant one from every word span, or included the current prefix in its own
update range. The full matcher already enforces the subsequence condition, the
constant leaves ordering intact, and writing the same start back to the current
prefix has no effect.

The review follow-up checks repository-wide ranking across C++ and Rust and
file-scoped C++ ranking in Chromium. The chooser uses the captured unqualified
name when scoring CamelHumps. A focused mutation run caught six variants after
its unmodified baseline passed. One variant failed to build.

An optimized host stopped scoring each name at its first one-word match. On
113,750 generated Rust declarations with `contiguous` as the second word and a
long suffix, the median of 15 uncached match-page requests dropped from 128.5 ms
to 28.6 ms. Both builds returned the same match count and first page.

The ranking refinement uses [IntelliJ IDEA's search by name](https://www.jetbrains.com/help/idea/searching-everywhere.html)
as a behavioral reference and scores matches in the Rust matcher. Each query
prefix keeps the alignment with the fewest potential gaps for a future completion,
followed by capital matches, a name-start match and the number of pieces used.
A one-word match can end the scan once it matches all typed capitals and no
ongoing match from the start of the name can outrank it.

On the same generated fixture, the median went from 27.3 ms before the refinement
to 33.4 ms after it. Five queries on the Vizzi checkout kept the same result sets,
and the highest-ranked `modCon` result became `moduleContours`.

Focused tests caught 16 of 17 distinct ranking variants across the initial run
and follow-up. The equivalent variant added twice the matched-word count to
the starting position. The start only breaks ties between matches with the same
matched-word count, so adding that amount leaves their order intact.

Match case keeps capital scoring aligned to the original query characters.
The name matcher bundled with IntelliJ IDEA 2026.2.4 scored `ReadFile`, `a_RF`,
and `z_ReadFile` in that order for `RF` in both case modes. Native search and
Chromium use that ordering as a regression case, with Rust and JavaScript
declarations and a filename in the browser fixture. Focused mutation testing
caught all nine variants of the updated capital scoring and name-start logic.

On the generated fixture, the median uncached search went from 25.4 ms to
31.7 ms after the acronym ranking correction.

Probes against the bundled IntelliJ matcher found that `modCon` requires the
letters after `C` to continue contiguously. `modcon`, `Modcon`, and `MODCON`
also admit the scattered match. The shared Rust matcher now applies that
rule to mixed-case queries. It keeps adjacent characters eligible across a
CamelCase or numeric boundary and permits jumps to typed capitals or digits.
The two matchers admitted the same sets across 736 generated names for
`modCon` in both case modes and `Modcon` and `MODCON` with case matching off.
The Vizzi checkout returns six results for `modCon`, led by `moduleContours`.
The focused mutation run caught nine variants. A follow-up test for replacing
an earlier partial match caught the tenth.
On the generated performance fixture, the median of 15 uncached requests was
38.9 ms before the matching change and 38.8 ms after it.
