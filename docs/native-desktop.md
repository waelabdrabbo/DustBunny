# Native desktop behavior

DustBunny keeps the OS frame on every platform. The macOS work adds an overlay title bar,
vibrancy, a native app menu, native context menus and alerts, and desktop density. Windows and
Linux keep their native frames; their material/menu work is deferred while development happens
on macOS.

## Window chrome

| Concern | Implementation |
|---|---|
| Title bar | macOS `titleBarStyle: "Overlay"` + `hiddenTitle: true`; native traffic lights stay top-left at `(20, 18)` |
| Drag region | `src/components/WindowDragStrip.tsx`: a 38px empty strip with `data-tauri-drag-region`; Tauri handles drag and double-click zoom. Capability: `core:window:allow-start-dragging` |
| Content inset | `--titlebar-height: 38px` on `[data-platform="macos"]`; rail and page get matching top padding |
| Material | `src-tauri/src/window_chrome.rs`: macOS `UnderWindowBackground` vibrancy; `app_info.window_material` drives `data-material="vibrancy"`; the rail is transparent, `.app-main` stays opaque |
| Theme | `set_window_theme` follows the app theme (`system`/`dark`/`light`) so the native frame never mismatches the content |
| Lifecycle | `visible: false` until the frontend calls `app_ready`; a 3s Rust fail-safe shows the window if the frontend fails. macOS close hides the window and `RunEvent::Reopen` shows it again; `Cmd+Q` still quits |
| Geometry | `window-state.json` v1 in the app data dir, saved on close/exit, restored at startup, clamped to a connected monitor |
| Caption buttons | Never custom. Windows keeps native caption buttons/Snap Layouts; Linux keeps its GTK frame |
| App menu | `src/lib/native-menu.ts` installs the macOS app menu (Settings… `Cmd+,`, File/Edit/View/Window/Help) through `Menu.setAsAppMenu` |

## Input and chrome defaults

- `body { user-select: none }`; only `input`, `textarea`, `select`, `[contenteditable]`, and
  `.selectable` data allow selection.
- Arrow cursor on buttons, links, nav items, and chart nodes; no hand cursor for desktop controls.
- `overscroll-behavior: none` on the root, `contain` on internal scrollers; custom scrollbar CSS
  removed.
- Images/SVGs are not draggable as web elements; `dragover`/`drop` are guarded; Tauri's
  `onDragDropEvent` opens the scan wizard with dropped folders.
- The webview context menu is suppressed outside text fields; rows/cards/search results open
  native menus (`Open`, `Show in Finder`, `Copy path`, `Pin`, `Delete`, …).

## Keyboard and dialogs

- Shortcuts resolve through `src/lib/commands.ts` with the platform modifier only
  (`Cmd` on macOS, `Ctrl` elsewhere); they never fire while a Radix dialog is open or while a
  select/combobox/text field is focused (except `Cmd/Ctrl+,`).
- Search palette: combobox semantics, `aria-activedescendant`, ids, scroll-into-view,
  Home/End/PageUp/PageDown, `Cmd/Ctrl+Enter` reveal. The nested reveal button was removed from
  the option.
- Scan tabs: `aria-controls`/`tabpanel`, roving tabindex, arrow/Home/End navigation (RTL-aware).
- Inspector/History/Cleanup/Home lists support arrow/Home/End focus.
- Snapshot deletion uses the dialog plugin (`confirm_action`) with the localized Delete/Cancel
  labels; `window.confirm` is gone.
- The cleanup review shortcut advertised in the sheet (`Cmd/Ctrl+Enter`) is implemented.
- The shortcut sheet and search hint read the platform modifier from `app_info.platform`, not
  the deprecated `navigator.platform`.

## Density

- 13px base type, 30–32px controls, 4/6/10px radii, 208px rail, 24–32px page padding.
- The marketing hero was replaced with a compact summary (104px ring, 28px total).
- Explorer is a real split view: a keyboard-accessible 7px separator, 280–520px inspector width,
  persisted as `dustbunny.inspectorWidth`; no single-column stacking at 1080px.
- The rail collapses manually (64px) and remembers `dustbunny.railCollapsed`; the automatic
  viewport collapse was removed. The 980px minimum window keeps its labels.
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
4. The menu bar shows DustBunny, File, Edit, View, Window, Help; Settings… opens the settings page
   with `Cmd+,`; every menu item routes correctly.
5. `Cmd+K`, `Cmd+O`, `Cmd+,`, `Cmd+/`, `F1`, `?`, `Esc` behave; they do nothing while a modal is
   open or a select is focused.
6. Right-click a history card, inspector row, cleanup item, search result, or recent scan: a
   native menu appears with Finder/copy/delete actions.
7. Delete a scan: a native alert appears; Cancel leaves it, Delete removes it.
8. Close the window: the app stays in the Dock; clicking the Dock icon restores it with its
   previous size/position.
9. Drag a folder from Finder: the drop overlay appears; dropping opens the scan wizard prefilled.
10. Text cannot be selected in the rail/headers; paths remain selectable; inputs work.
11. Trackpad scroll at the end of a list does not bounce the whole page.
12. Resize the inspector with the separator and arrow keys; reload and confirm the width persists.
13. Collapse/expand the rail; reload and confirm the state persists.
14. Check Arabic at 1440 and 1024: all new chrome uses logical properties, menus/accelerators stay
    physical, paths remain LTR.

## Known limits

- macOS 12/Safari 15 does not support `overscroll-behavior`; the rubber-band fix is reliable on
  macOS 13+.
- The overlay strip keeps its 38px inset in fullscreen; hiding it in fullscreen is a follow-up.
- Synthetic probe events cannot exercise native menu accelerators or Tauri's native drag
  double-click; those are manual checks.
- Native screenshots require Screen Recording permission; CI runners generally lack it.
- Mica/Acrylic and the Windows/Linux menu bar are deferred.
- Secondary search-overlay copy (index CTA/empty states) is still English; the primary labels,
  placeholders, and footer are localized.
