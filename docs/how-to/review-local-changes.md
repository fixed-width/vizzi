# Review working changes or two Git commits

Start Vizzi [on the Git repository](run-workspace.md), then choose **Compare**.
To review before live exploration starts, open the printed server address with `/compare`
appended. The review captures only the repository path you select.

With the VS Code extension, open Source Control (**Ctrl+Shift+G**), hover over the
**Changes** header above the commit-message box, then click its **⋯** menu.
Choose **Vizzi: Compare Revisions…** and pick the base and target revisions, or
choose **Vizzi: Compare Working Changes
with HEAD** for saved local edits. Both actions start Vizzi and open its review tab.
They are also in the Command Palette. See the
[extension guide](../../editors/vscode/INSTALL.md#compare-revisions-or-working-changes).

## Choose a base revision

Compare pre-fills **Base revision** for either mode and shows how it chose the value.
Type another revision to override the suggestion for this comparison. To set a
default for the workspace, put `base` under [`[compare]` in your Vizzi config](../reference/configuration.md#compare-base).

With one remote, Vizzi uses its cached default branch when it resolves locally. If
there are competing cached defaults, the form offers them as choices. Otherwise,
a single local branch named `main`, `master`, or `trunk` provides an inferred
default. When there is no clear default, Compare starts with `HEAD`. A branch base
uses the branch tip at capture time. Enter `HEAD` to compare only saved local changes
against the checked-out commit.

## Compare working changes

Choose **Working tree**, check the **Base revision** and **Repository path**, then select
**Compare with working tree**. Use `.` or blank for the repository root. The path is a
literal file/directory under that root, not a revision.

The working side shows files as they were saved on disk. It includes staged and unstaged
changes and untracked files that Git hasn’t ignored. Open **Comparison details** to
check the base commit, repository path, and when Vizzi read the files.

## Compare existing commits

Choose **Two commits**, enter the base and **Target revision**, then select **Compare
commits**. Branches, tags, `HEAD~1`, `HEAD^^` and unique short hashes use Git's local
revision resolution. Both sides resolve once; the right pane is labelled **Target**.
Working disk edits are not part of that comparison.

The requested objects must exist locally. A shallow checkout can lack parent commits;
make that history available outside Vizzi or choose an available revision. Capture never
fetches. Invalid revisions or paths show an error while retaining the previous comparison.

## Read changes and surrounding code

Choose a file from **Files**. Use **Previous change**, **Next change**, or **Jump to
change** to reveal the corresponding ranges on each side. On a narrow screen, switch
between **Base** and **Working** or **Target**. Each side keeps its reading position.
Open **Declarations** in a pane to jump to a declaration in that version. Use **Show
unchanged files** and **Filter files** to find related code in the comparison.

Use **Back** and **Forward**, or the browser’s history buttons, to return to a file or
change in the current comparison. Drag dividers to resize the file list, paired panes
or declaration lists. Focus a divider and use Left/Right, Shift for a larger step,
or Home/End for its limits.

Use the file page controls or the **Earlier changes…** and **Later changes…** choices
when more results remain. Only loaded change ranges receive addition/removal backgrounds.
Syntax colours are independent of those backgrounds. Open **File details** to check
exact line and byte ranges when whitespace or final-newline edits look alike. Long
lines have First/Earlier/Later/Last fragment controls.

Missing, empty, unsupported-encoding and unobserved source have different availability
labels. An unavailable hunk is not evidence of equality.

## Refresh or replace a comparison

**Refresh** reads files from disk again and compares them with the same base commit.
It keeps the file selection and filters where possible. You stay at the same position
in unchanged files. In a changed file, Vizzi takes you to the selected declaration if
it’s still there, or to the top of the file. Use **Jump to change** to select a change
again.

Open **Edit comparison** and submit another pair to change either revision or the
repository path. **Close** ends the comparison. Refreshing or replacing a comparison
also makes its old Back and Forward locations unavailable. If another comparison is
ready, **Open current comparison** takes you there.

Compare reconnects and retries temporary loading failures automatically. If loading
still fails, use **Try again** when it appears. If a new comparison fails to open,
you can keep reading the previous one. After a server restart, open the desired
revisions again. See [storage](../reference/storage.md).

**Settings → Theme** is shared with the other views. Dismiss transient error/notice
banners with their × controls; this does not close the comparison.
