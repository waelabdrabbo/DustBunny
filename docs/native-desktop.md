# Native desktop behavior

DustBunny keeps the OS frame on every platform. The macOS work adds an overlay title bar,
vibrancy, a native app menu, in-app context menus and native alerts, and desktop density. Windows and
Linux keep their native frames; their material/menu work is deferred while development happens
on macOS.

## Window chrome

| Concern         | Implementation                                                                                                                                                                                                                                        |
| --------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Title bar       | macOS `titleBarStyle: "Overlay"` + `hiddenTitle: true`; native traffic lights stay top-left at `(20, 18)`                                                                                                                                             |
| Drag region     | `src/components/WindowDragStrip.tsx`: a 38px empty strip with `data-tauri-drag-region`; Tauri handles drag and double-click zoom. Capability: `core:window:allow-start-dragging`                                                                      |
| Content inset   | `--titlebar-height: 38px` on `[data-platform="macos"]`; `.app-main` is clipped and padded by it, so the rail, the fixed page header, and the scrolled body all start below the traffic lights                                                         |
| Material        | `src-tauri/src/window_chrome.rs`: macOS `UnderWindowBackground` vibrancy; `app_info.window_material` drives `data-material="vibrancy"`; the rail is transparent, `.app-main` stays opaque                                                             |
| Theme           | `set_window_theme` follows the app theme (`system`/`dark`/`light`) so the native frame never mismatches the content; `system` re-resolves once the native appearance lands, because WKWebView can keep the previous `prefers-color-scheme` for a beat |
| Lifecycle       | `visible: false` until the frontend calls `app_ready`; a 3s Rust fail-safe shows the window if the frontend fails. macOS close hides the window and `RunEvent::Reopen` shows it again; `Cmd+Q` still quits                                            |
| Geometry        | `window-state.json` v1 in the app data dir, saved on close/exit, restored at startup, clamped to a connected monitor                                                                                                                                  |
| Caption buttons | Never custom. Windows keeps native caption buttons/Snap Layouts; Linux keeps its GTK frame                                                                                                                                                            |
| App menu        | `src/lib/native-menu.ts` installs the macOS app menu (Settings… `Cmd+,`, File/Edit/View/Window/Help) through `Menu.setAsAppMenu`; predefined items take localized labels (`About DustBunny`, `Zoom`, …) and keep their native behavior                |
| Context menu    | `src/components/ContextMenu.tsx`: a Radix trigger wraps each row/card, so right-click and the keyboard context-menu key open it at the pointer; items come from the caller, styled by `.menu-content`/`.menu-item`                                    |
| File menu       | New Scan `Cmd+N` and Open Folder… `Cmd+O` (both open the folder picker and start the scan), Close Window `Cmd+W`                                                                                                                                      |

## Input and chrome defaults

- `body { user-select: none }`; only `input`, `textarea`, `select`, `[contenteditable]`, and
  `.selectable` data allow selection.
- Arrow cursor on buttons, links, nav items, and chart nodes; no hand cursor for desktop controls.
- `overscroll-behavior: none` on the root, `contain` on internal scrollers; custom scrollbar CSS
  removed.
- Images/SVGs are not draggable as web elements; `dragover`/`drop` are guarded; Tauri's
  `onDragDropEvent` starts a scan with the dropped folders.
- The webview context menu is suppressed outside text fields; rows/cards/search results open
  the app's Radix context menu (`Open`, `Show in Finder`, `Copy path`, `Pin`, `Delete`, …).

## Keyboard and dialogs

- Shortcuts resolve through `src/lib/commands.ts` with the platform modifier only
  (`Cmd` on macOS, `Ctrl` elsewhere); they never fire while a Radix dialog is open or while a
  select/combobox/text field is focused (except `Cmd/Ctrl+,`). Surfaces register their own
  commands while mounted (`registerCommand`), so a menu item and its key run the same handler.
- Lists follow the platform: type-ahead over `data-name` (700 ms prefix window), PageUp/PageDown,
  `Cmd/Ctrl+↑/↓` for the ends.
- The explorer's rows also take Shift-click range, `Cmd/Ctrl`-click toggle, `Shift+Cmd/Ctrl+C`
  copy the selection's paths, and `Delete` to stage the selection in the tray. The Edit menu
  keeps the standard text-editing items; copying rows is its own command.
- A click selects. A double-click or Enter acts: a folder drills in, a file reveals in Finder.
  Space runs Quick Look on the focused row (macOS; the command answers `unsupported` elsewhere).
- Permanent deletion confirms in an alert (`confirmDestructive`), never by typing a word.
- Work that finishes while the window is hidden sets a Dock badge and asks for attention; the
  next focus clears both. `set_busy` blocks quitting while a cleanup or debloat apply is running
  and the app asks before letting the quit through.
- Search palette: combobox semantics, `aria-activedescendant`, ids, scroll-into-view,
  Home/End/PageUp/PageDown, `Cmd/Ctrl+Enter` reveal. The nested reveal button was removed from
  the option.
- Global search opens from the field-shaped launcher at the top of the rail, above the nav
  (`src/features/search/SearchLauncher.tsx`). Recent queries are stored locally; the explorer's
  `Search here` and a folder's `Search in this folder` open the scan source with that folder as a
  hidden scope, while `All indexed files` drops the scope and searches the whole index.
- Scan tabs: `aria-controls`/`tabpanel`, roving tabindex, arrow/Home/End navigation (RTL-aware).
- Inspector/History/Cleanup/Home lists support arrow/Home/End focus.
- Snapshot deletion asks in an in-app Radix alert dialog with the localized Delete/Cancel
  labels; `window.confirm` and native message sheets are gone.
- The only native picker left is the folder chooser (`pick_folder`): choosing a directory is
  an OS capability, not a styled control.
- The cleanup review shortcut advertised in the sheet (`Cmd/Ctrl+Enter`) is implemented.
- The shortcut sheet and search hint read the platform modifier from `app_info.platform`, not
  the deprecated `navigator.platform`.
- Settings apply the theme and language immediately (the native frame follows) without discarding
  other unsaved draft edits. Save still applies the rest of the form.
- Arabic home/search are fully localized: the used/free figures use translated templates, and LTR
  figures such as `407 GB / 460 GB` opt into `dir="ltr"` so they do not reverse in RTL.

## Page frame and scrolling

`src/app/Page.tsx` gives every route one desktop frame:

```html
<div class="page page-mode-scroll|page-mode-fill">
  <header class="page-head">…</header>
  <div class="page-scroll"><div class="page-body">…</div></div>
</div>
```

- `.app-main` is the clipped frame (`overflow: hidden`, `padding-block-start: var(--titlebar-height)`).
  The page header stays on screen; only the body moves, so content can never slide under the
  traffic lights.
- `.page-scroll` is the scroller in `mode="scroll"` (Settings, Help, Home, Compare, and Cleanup's
  start, progress, and error stages). `Page` resets it on route changes and adds the header
  hairline once it is scrolled.
- `mode="fill"` removes the body scroller and lets the page's own panes scroll (Scan results,
  Scan tabs, History, and Cleanup's results). The explorer and History lists own their
  scrollbars, and the chart canvas fills its pane instead of using a fixed viewport-height band.
- Hash deep links (for example `#/settings#index` from search) scroll inside `.page-scroll` with
  a 12px scroll margin.
- Help's contents rail pins inside `.page-scroll`; the Cleanup results workspace fills its pane
  and scrolls only its item list.

## Density

- 13px base type, 30–32px controls, 4/6/10px radii, 208px rail, 24–32px page padding.
- The marketing hero was replaced with a compact summary (104px ring, 28px total).
- Explorer is a real split view: a keyboard-accessible 7px separator with a visible 1px grip,
  280–380px inspector width, persisted as `dustbunny.inspectorWidth`; no single-column stacking.
- The rail collapses manually (64px) and remembers `dustbunny.railCollapsed`; the automatic
  viewport collapse was removed. The 1140×700 minimum window keeps its labels.
- The window's minimum size (1140×700, in `tauri.conf.json` and `tauri.macos.conf.json`) is
  the only narrow layout: there are no viewport breakpoints, and pane-sized components adapt with
  container queries. At the minimum, Home keeps four start cards per row.
- Help keeps a wrapped contents index instead of hiding it, and the Shortcuts button stays in the
  same row.
- The page entry animation and full-window dialog blur were removed.

## Windows and Linux (deferred)

- Native decorations and caption buttons are preserved; there is no custom title bar.
- `titleBarStyle`/`hiddenTitle`/`trafficLightPosition` are macOS-only keys and are ignored.
- `transparent` is set only in `tauri.macos.conf.json`; other platforms stay opaque.
- Mica/Acrylic, Windows/Linux native menu bars, and their visual QA are not part of this phase.
- Shared code remains platform-aware: modifier labels, reveal labels, context menus, window
  theme, and window-state persistence work cross-platform; only the macOS material is verified.

## Manual QA (macOS)

1. Launch with the e2e harness or `pnpm tauri:dev`; the window appears already rendered, with no
   white flash and no title text.
2. Traffic lights are top-left; dragging the 38px strip moves the window; double-clicking it
   zooms. The rail and page start below the strip.
3. The rail shows the desktop through vibrancy in light, dark, and system appearance; content
   stays opaque and readable.
4. The menu bar shows DustBunny, File, Edit, View, Window, Help; Settings… opens the settings dialog
   with `Cmd+,`; every menu item routes correctly.
5. `Cmd+K`, `Cmd+N`, `Cmd+O`, `Cmd+,`, `Cmd+/`, `F1`, `?`, `Esc` behave; they do nothing while a
   modal is open or a select is focused. `Cmd+O` opens the folder picker and starts the scan.
6. Right-click a history card, inspector row, cleanup item, search result, or recent scan: a
   native menu appears with Finder/copy/delete actions.
7. Delete a scan: a native alert appears; Cancel leaves it, Delete removes it.
8. Close the window: the app stays in the Dock; clicking the Dock icon restores it with its
   previous size/position.
9. Drag a folder from Finder: the drop overlay appears; dropping starts the scan of that folder.
10. Text cannot be selected in the rail/headers; paths remain selectable; inputs work.
11. Trackpad scroll at the end of a list does not bounce the whole page.
12. Resize the inspector with the separator and arrow keys; the 1px grip is visible at rest,
    reload and confirm the width persists.
13. Collapse/expand the rail; reload and confirm the state persists.
14. Check Arabic at 1440 and 1140: the menu is fully Arabic, the home figures read
    `53.9 GB متاح من 460 GB`, the volume pair stays `used / total`, search meta/kind/Manage are
    Arabic, and the footer says `إظهار في Finder`.
15. Scroll Settings, Help, and Scan: the header (title, subtitle, primary action) stays on screen
    and no content enters the 38px title-bar strip.
16. Scan results fills the window at 1440×900 and 1140×700; the inspector list scrolls inside its
    card and both charts resize with the pane. History's list scrolls under a fixed header.
17. Point at a button, rail item, row, or menu item: the cursor stays an arrow.
18. Click a file row: it selects and no Finder window opens. Double-click it: Finder opens once.
    Space previews the selection in one Quick Look panel, starting at its first row; the arrow
    keys walk the rest and Escape closes it. `Shift+Cmd+C` copies its path, `Delete` stages the
    selection in the trash tray, and the Edit menu still copies text in a field.
19. Shift-click a third row: all three select. `Cmd`-click one: it deselects.
20. Open File: Quick Look, Show in Finder, Copy Path, and Move to Trash are greyed out until a
    scan row list is on screen; Sunburst, Treemap, and Live updates follow an open scan.
21. Open Review cleanup, choose Delete permanently: no word to type; the app asks in an alert
    before anything is removed.
22. Open any dialog: the window behind it dims but does not blur.
23. Start a scan, close the window, let it finish: the Dock tile bounces and shows a badge;
    clicking the app clears both and the title returns to DustBunny.
24. Scroll History, open a scan, come back: History is where it was; the scan reopens on the
    folder it was showing. Relaunch: the app opens the last static surface, not Home.

## Known limits

- macOS 12/Safari 15 does not support `overscroll-behavior`; the rubber-band fix is reliable on
  macOS 13+.
- Dragging a row out to Finder is not offered: `@tauri-apps/api` 2.12.4 exposes whole-window
  dragging only, so it needs a native bridge before it can be promised.
- Quick Look is macOS only; the menu item and Space handler are hidden elsewhere.
- The overlay strip keeps its 38px inset in fullscreen; hiding it in fullscreen is a follow-up.
- Synthetic probe events cannot exercise native menu accelerators or Tauri's native drag
  double-click; those are manual checks.
- Native screenshots require Screen Recording permission; CI runners generally lack it.
- Mica/Acrylic and the Windows/Linux menu bar are deferred.
