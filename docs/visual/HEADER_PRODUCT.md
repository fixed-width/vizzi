# Navigation between views

For contributors maintaining Vizzi's shared browser interface.

The shared navigation row places the Vizzi home link before **Browse** (`/browse`),
**Explore** (`/explore`), **Dependencies** (`/dependencies`), **Compare** (`/compare`)
and **Saved locations** (`/investigate#saved`), followed by the **Settings** cog.
**Architecture** (`/architecture`) appears between Explore and Dependencies
when the automatic [discovery check](../development/architecture-discovery.md#register-and-verify)
finds a relationship between distinct participants. An active map can
also supply that evidence directly. Keep this link absent until the check
succeeds. Ignore superseded answers. When a focused link disappears, move
keyboard focus to Dependencies. The visible current link uses
`aria-current="page"`. Links navigate
in the same tab. The launch URL (`/`) and a new VS Code tab open Browse by default.
Opening the tab is confirmed as soon as the header is visible. Opening a specific file
waits for captured source and space in the code pane.

Existing `/workspace`, `/dependency-matrix`, and `/review` URLs still open their views.
`/dependencies/services` opens Architecture with the same active link and editor
delivery mode as `/architecture`. A reveal keeps Architecture visible. Opening a
file, call or review from the editor switches to the corresponding view.
Older `/explore` file links with an `editor-file` fragment continue to open in Browse.
The bare `/investigate` route also opens Saved locations.

Mode-specific actions occupy a second row. Workspace task/group and bubble controls,
source/review history, and location actions retain their current behaviour. Status text
belongs beside the controls for the view it describes. Settings always starts with
**Theme**. **Code layout** follows it in code views and shares one preference.
**Module outlines** follows **Code layout** in Explore. **Project setup**
opens the pre-index configuration page at `/setup` and is omitted on that page.
In a separate source tab opened from Architecture, the Architecture link
and the explicit return button both address the originating map. Preserve
ordinary navigation if that map is gone and for modified clicks. Embedded
panels continue to use same-tab navigation. Service launches keep the
departure through Browse and Explore. If the map has moved, offer to resume
the earlier position while keeping the current one recoverable. Warn before
leaving when a panel cannot retain the evidence.

View switching and location actions stay outside Settings. Menu exclusivity, outside
dismissal and Escape/focus return work consistently across views.

The shared header module owns link definitions, current-view indication, common settings
and menu behaviour. Each page supplies its existing controls and any extra settings through
one installation interface. Theme application stays with the existing appearance module,
including the source browser's palette callback. Moving between modes retains theme,
code layout and saved call-workspace state. When readers return to Browse in
the same tab, it restores the last accepted selection, search and map context, including
the browsing map that clearing a search brings back. Reading positions and loaded matches
are restored when their captured source still matches. For long result lists, the browser
resumes at the saved result and loads surrounding matches as needed. A map in fit mode
refits if the pane size changed while the reader was away.

For every new view, define what a same-tab return restores and test a
round trip through another header link. The header’s `rememberPosition`
hook saves a bounded reading position at page hide and returns a one-shot
reader. Bind the saved position to the workspace or host and revalidate
its source coordinates before use. The Architecture view tries a smaller
navigation-only record if the full position exceeds the storage budget.
Reloading resets the map position. Explicitly saved source assignments use
a separate tab record for the same host and capture. Keep temporary
configuration contents and source windows out of both records.

Use the existing **×** close control with a descriptive accessible name
for dismissing dialogs, panels and choices.

Reuse the existing Noto Sans/DejaVu Sans type and theme variables. The light palette remains
paper `#ffffff`, background `#f3f6f9`, text `#183044`, muted `#526477`, border `#b8c7d6`
and accent `#265dc5`; dark mode uses the existing theme equivalents. Keep the brand at 23px,
navigation/actions around 12–13px and status at 11–12px. Use alignment and the selected-view
indicator to establish hierarchy, without adding decorative motion or a new palette.

On wide screens, navigation sits between the brand and Settings. On narrow screens it
wraps onto its own row; actions wrap independently. Links, menus and settings stay inside
the viewport and retain visible keyboard focus. The header must not cover source controls.

Validate real navigation with and without a connected system, theme persistence, task restoration,
keyboard/menu behaviour, narrow layouts and both colour schemes. Exercise the shared module
through its rendered interface, including its extra-settings seam.

[Validation evidence](../../experiments/visual/HEADER_RESULTS.md) records the browser,
native and mutation checks and their limits.
