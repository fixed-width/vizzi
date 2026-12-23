# Follow calls, callers and references

Use Explore to read related functions without replacing earlier context.
Start Vizzi [on your project](run-workspace.md), or use the guided
[Python](../tutorials/python-call-trail.md), [Rust](../tutorials/rust-call-trail.md),
[Ruby](../tutorials/ruby-call-trail.md) or
[C/C++](../tutorials/cpp-call-trail.md) lesson.

## Open a function

From Architecture, select a service and use the named action, such as
**Explore Main**. For multiple starts, open **Choose entry point** and
check the file and line. The starting function opens in the active task
with the code visible. Choose **Calls** to see possible project matches first. A name match
still needs checking. Use the named return action to revisit the service.

Choose **Explore** in the header, then select **Add function**, enter a function
or qualified name, and wait for the matches. Results update after a short pause while
you type; press Enter or select **Find functions** to search immediately.
Choose the result using its name and source path. Qualified Rust names such as
`Greeter::greet` are accepted; supported separator forms are in the
[workspace reference](../reference/workspace.md).

Use a CamelHumps abbreviation such as `rf` to find `read_file` or `ReadFile`.
Enable **Regex** to use a pattern such as `^read_.*file$`. Regex ignores case by
default and can match function names, displayed qualified names, and source paths.

If repository search is limited, enter a workspace-relative path such as `src/lib.rs`
in **Source file path (optional)**. Leave the name field empty to browse functions in
that file.

## Open a call beside its caller

Click a highlighted call name and choose **Open definition**. Ctrl-click or Cmd-click
follows directly. With the keyboard, Tab to a call and press Enter, Space or Down for
its menu; Ctrl/Cmd+Enter follows directly. Escape closes the menu and returns focus.

Use the same action on written Rust `name!(…)` and C/C++ function-like macro calls in
live bubbles. Macro definitions and references use a
[configured language provider](configure-language-servers.md). Reference coverage
depends on the provider, including which calls through import aliases it reports.
[Assign a language to ambiguous C/C++ headers](browse-source.md#show-cc-source) so
Vizzi can open macro definitions in them.

A proven unique destination opens directly. A sole complete name candidate can also
open directly, retaining its weaker candidate status. If Vizzi offers choices, inspect
names, containing declarations and file paths before choosing. A matching name alone
is not proof of a call target; see [call destinations](../explanation/call-destinations.md).

The caller remains visible. Follow another step or return to an earlier bubble to open
another branch. Opening an existing destination reveals it without changing the zoom.
Arrows and their hover details show the relationship's evidence or historical status.
Hover a destination bubble to highlight its source call lines; hovering the lines
highlights opened destinations and arrows.

**Calls** lists written calls when their names cannot be decorated in the current source
section. If a later page fails to load, use **More written calls** to retry
from the last page you received.

Scroll inside a bubble to continue reading a long function. Use **Previous section**
or **Next section** to jump, or use [layout controls](manage-tasks.md) to make room.

## Find callers or other references

Open a bubble's **⋯** menu and choose **Find callers** or **Find references**. A result
stack opens alongside the source. Hover or focus an available row for a preview. Choose
**Open live source** on a caller row to open the current declaration with its supported
connection to the target. If that declaration has an open comparison, choose **Show
comparison** to expand its bubbles and return to their revisions and reading positions.
If several comparisons are open, the choices include their revision, line and destination
bubble number. A non-call reference opens its containing declaration.
Locations outside an admitted declaration
can be listed without an openable function bubble.

The stack identifies semantic language results or name-based candidates. Without a
semantic provider, references fall back to written-call candidates and cannot enumerate
all function-value uses. [Configure a language server](configure-language-servers.md)
for Python, Rust or C/C++ to use semantic definitions and references.

Use Previous/Next to page results. Counts report admitted matches, omitted results and
known locations outside captured source. Several calls in one function can produce
several rows. **Repository updated** means results need **Refresh**, even if a different
file changed. No results do not prove a function is unused.

## Continue in the editor

Use **Editor** to open a current bubble at its original declaration line in VS Code.
Saving a source location first is optional. Changed or unverifiable working-file bytes
can prevent the handoff. [Configure the editor](investigate-with-vscode.md) if needed.

Use [live/pinned views](follow-live-changes.md) when the project changes, or
[groups and the task shelf](manage-tasks.md) to keep the reading arrangement.
