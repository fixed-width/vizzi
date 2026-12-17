# Inspect dependencies between files and directories

Open **Dependencies** from the workspace header. Find the referencing file or
directory on the left and the destination along the top. A count is the number of
observed written references. A diagonal count shows matches within that file or directory.
For deployment relationships and candidate network calls, open
[Architecture](inspect-services.md). Those relationships do not contribute
to matrix counts or cycles.

1. Select a directory label to see its immediate children. Use **Up** to return,
   or enter a captured path in **Directory** and select **Go**. Use **Previous** and
   **Next** for additional rows and columns in the same directory. Select the icon
   beside a file row to open the file in the Source browser. The icon is available
   when the matrix shows the latest capture.
2. Choose **By dependency** to put destinations first where possible. An outline
   marks links that participate in an observed cycle. Expand a directory to check
   its individual files. A cycle between directories can involve different files
   on each side.
3. Select a count to see the relationship types and the source behind it.
   Use Left and Right to move between counts in reading order. Type in **Filter source
   evidence** to narrow the results by path, written reference or relationship kind.
   Use CamelHumps such as `HRC` for `HttpRequestClient`, or enable **Regex** for a
   regular expression. Scroll the evidence list to load more results. Select a source location
   to preview the captured lines. **Open in Browse** opens current
   evidence in the editor tab when embedded or in a separate browser tab. Select
   **×** in the evidence panel to give the matrix the full width again.
4. Check the **Incomplete coverage** notice above the grid for omissions and limits
   reached on this page. Open **Coverage details** in the side inspector and select
   the matching reason to see affected files or written references. Select a path to
   preview its captured source. Expand **Counts by language** for the scan totals,
   including files captured for browsing such as READMEs and project manifests.
   Matches outside the current directory or page appear separately above the grid.
   Use **Refresh to latest** after saving changes to redraw from the new capture.

The view recognizes quoted C/C++ includes, explicit relative JavaScript and TypeScript
imports and re-exports, relative Python imports, Ruby `require_relative`, Go imports
matched to captured packages, and Rust file-scope module declarations, literal
includes and declared Cargo path dependencies. Each rule works from captured
source. Blank cells show zero observed matches. Build settings, dynamically loaded
code, and language-level name resolution can reveal additional relationships.

## Check project progress

The first grid stays usable while Vizzi scans more source on that page.
With no language server, choose **Stop source scan** to keep the grid or
**Scan more source** to continue. You can scan more source from a retained
capture after an edit. Choose **Refresh to latest** to use the new source.

By default, Vizzi then scans remaining root pages one at a time. Each root
directory includes its descendants. Opening another page gives that page
priority. **Pause project scan** stops background work. Choose **Resume
project scan** to continue or **Retry project scan** after an interruption.
Leaving Dependencies cancels active work. Returning can reuse cached results.

The project summary counts each root page once, even if you visit several
subdirectories. Check the numbers of partial, skipped and unsupported files.
Processing every page does not establish that every relationship was resolved.
The grid, cycles and **Coverage details** describe the page in view. Open
**Scan settings** to [preview files and try different limits](configure-vizzi.md#adjust-dependency-scanning).
The size preview includes code in the source spool. Source excerpts and
evidence refer to the original captured bytes even after a saved edit.

With a [configured language server or editor-shared provider](configure-language-servers.md),
Vizzi automatically checks supported import, include, type and call positions on the
displayed page. Returning to a recent directory or page restores its saved matrix. The source-backed grid stays available while the status
shows which provider is working and what percentage of the selected positions it has
checked. Large scans can show a preview of the first checked positions.
Counts and cycles may change as the remaining lookups finish. Select any
populated cell to inspect the evidence available so far. **Stop language-server
analysis** keeps the displayed results. Select **Resolve with language servers** to resume. A verified destination takes precedence at the same position. The inspector
labels language-server evidence, and **Coverage details** reports provider misses,
unplaced external destinations and deferred lookups. In page mode, open a
smaller directory when files compete for the scan budget. Per-file
safeguards still apply.
Use **Refresh to latest** after a saved edit to analyze the new capture.

Verified external packages and libraries appear as columns on the right. Click a
count to see the workspace references and their target file or archive member.
**Coverage details** reports external destinations that could not be placed in a column.
