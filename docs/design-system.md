# DustBunny design system

The interface is one ground, one ink, one data accent and no boxes. A surface is separated
from the one behind it by a step in tone, never by a border at rest; an action is separated
from the page by a fill, never by an outline. Paths here are inside `crates/dustbunny-gpui`. Every colour and shadow
comes from the `tokens!` table in `src/theme.rs` — components consume semantic names, never raw hex.

## Principles

1. **Tone, not lines.** No `border` at rest on cards, panels, inputs, buttons, chips, table
   rows or dialogs. Elevation is a lightness step — `bg` → `surface` → `surface_raised` —
   plus one soft shadow from the scale. A shadow never pairs with a border, and a surface uses
   the scale rather than a hand-written value. `border` and `border_strong` remain declared
   for the few places that draw a mark rather than a container (a legend dot, a chart axis).
2. **Colour is data.** The cyan accent marks data only: chart marks, usage bars, progress,
   pending changes. Everything you act on speaks in ink (`text`): the focus ring, field
   focus, checked controls, the chosen option, hover on a link or chip. The accent never
   fills or tints a button, tab, nav item, chip or banner. Status colours (`positive`,
   `negative`, `warning`, `info`) are text and marks only, on a pale tint of themselves.
3. **The primary action is inversion.** `variant="primary"` is white-on-black in the dark
   theme and black-on-white in the light theme. There is one primary action per screen.
4. **A control's label lives in a tooltip or in its text, never both.** An action whose icon
   implies it is an `IconButton` (round, label in the tooltip); an action that needs its words
   is a `Button` with no icon. Navigation keeps its labels.
5. **One radius family.** Cards, panels and notices 14px; dialogs and the floating selection
   bar 16px; text fields, tooltips, popover items and icon tiles of 32px or more 10px; small
   marks and the checkbox 6px; buttons, text buttons, breadcrumbs, icon buttons, tags, chips,
   suggestion chips, segmented controls, compact selects, search fields, the rail search
   launcher and rail links round; a collapsed rail draws its launcher and links as circles.
   Nothing in between.
6. **Type does the hierarchy.** Two or three sizes carry a screen: a 17px page or dialog title
   (`fs_heading`; a page title off macOS is 21–24px), 16px section headings, 13–14px body,
   12px meta. Weights stop at 600. No uppercase tracked labels, no eyebrow above a heading.

## Tokens

Read the `tokens!` table in [theme.rs](../crates/dustbunny-gpui/src/theme.rs) for the values,
dark then light; `radius`, `control` and `fs` sizes are constants above it. The roles:

| Group        | Tokens                                                                                                          | Use                                                                                                                                                         |
| ------------ | --------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Ground       | `bg`, `bg_elevated`                                                                                             | The window; the rail shares it, so the rail has no rule between it and the page                                                                             |
| Surfaces     | `surface`, `surface_raised`, `surface_hover`, `surface_sunken`                                                  | Cards, floating layers, hover fills, wells. One step between each                                                                                           |
| Selection    | `active`, `row_hover`, `row_selected`                                                                           | A hovered or chosen row; the selected row must not look like a hover                                                                                        |
| Controls     | `control_bg`, `control_bg_hover`                                                                                | Secondary buttons, icon buttons on hover, switches, chips, kbd                                                                                              |
| Fields       | `field_bg`                                                                                                      | Inputs, selects, the search field, the search launcher, the shortcut recorder                                                                               |
| Tracks       | `track`, `track_active`                                                                                         | Segmented controls and progress tracks                                                                                                                      |
| Primary      | `primary_fill`, `primary_ink`, `primary_fill_hover`                                                             | The one primary action, by inversion                                                                                                                        |
| Ink          | `text`, `text_soft`, `muted`, `focus`                                                                           | Primary text, secondary text, meta. `focus` is `text`, so a ring matches the control it surrounds                                                           |
| Accent       | `accent`, `accent_ink`, `accent_text`, `accent_wash`                                                            | Data marks only. `accent_text` is the readable accent on a ground                                                                                           |
| Status       | `positive`, `negative`, `warning`, `info`, `negative_soft`                                                      | State words, dots and pale pills                                                                                                                            |
| Radius       | `radius_xs`, `radius_sm`, `radius_md`, `radius_lg`, `radius_pill`                                               | 6 / 10 / 14 / 16 / round                                                                                                                                    |
| Control size | `control_sm`, `control_md`, `control_lg`, `control_icon`, `control_icon_sm`                                     | 28 / 32 / 36 / 32 / 28                                                                                                                                      |
| Shadow       | `shadow_card`, `shadow_raised`, `shadow_head`, `shadow_control`, `shadow_thumb`, `shadow_soft`, `shadow_dialog` | A resting surface, a lifted card, a scrolled page head, the primary pill, a switch thumb, a menu/tooltip/popover, a dialog. All are two-layer and low-alpha |
| Type         | `fs_micro` … `fs_title`                                                                                         | 11 / 12 / 13 / 14 / 15 / 16 / 17 / 24 / 32                                                                                                                  |

Every token declares both themes. The tests in `src/theme.rs` hold the contrast floors (7:1 for
body text, 4.5:1 for meta and status text, 3:1 for marks and focus), and the one in
`src/features/runtimes/marks.rs` holds every runtime mark at 3:1 on its tile.

## Components

- **Button** (`src/components/button.rs`) — text only, no icon slot. `ButtonVariant`: default
  (control fill), primary (inverted), ghost (transparent), subtle (quiet text), danger,
  danger-ghost.
- **IconButton** (same file) — a round 32px (or 28px) control for one icon. Its label is
  required: it is the accessible name and the tooltip.
- **Hint** (`src/components/tooltip.rs`) — the shared hover and focus tooltip: `label` for a
  name, `value` for a path, `hint` for a sentence, `key` and `rows` for structured lines.
- **Fields** — `TextField`, `SearchField`, `Select`: filled `field_bg`, 10px radius, no
  border. Focus is an inset 1.5px ring in `focus` (`Tokens::field_ring`), so it survives a
  scroll container's edge. A compact `Select` in a toolbar and every `SearchField` take the
  pill radius to match the round controls beside them.
- **Cards and panels** — `surface`, 14px radius, no border, `shadow_card` at rest. A
  clickable card may raise its shadow on hover to `shadow_raised`. A floating layer
  (dialog, menu, tooltip, popover) uses `shadow_soft` or `shadow_dialog`. A page
  head takes `shadow_head` only once the body scrolls under it. A full-height pane that meets
  a footer keeps an inset at the end of the page body, so its bottom shadow can paint
  instead of being clipped at the footer. Nothing else casts.
- **Rows** — a list row owns its own radius and hover fill; rows are separated by 2px of
  space, not by a rule. A row inside a hoverable card takes that card's `surface_hover`
  rather than `row_hover`, so the two fills never stack into a third tone. A table header
  is 12px `muted` sentence case on the surface, with no band and no rule.
- **Tags, chips, kbd** — round, filled `control_bg` (or a 13% status tint), 22px tall,
  sentence case. `Kbd` is 20px round.
- **Segmented control, tabs** — a `track` pill containing `track_active` pills. An active
  tab is a filled pill, not an underline.
- **Switch** — a filled track: `control_bg` off, `text` on, with a `bg` thumb.
- **Checkbox** — unchecked is an empty square drawn by an inset 1.5px `muted` ring (`text`
  on hover), so it reads at 3:1 on a card, a hovered row and a selected row; checked is a
  `text` fill with a `bg` check and no ring.

## What the system bans

- Corner toasts or floating error/warning banners. Warnings and errors stay inline (on the
  control, in the row, in the section that owns it, in the dialog, or at the page head) until
  dismissed; transient success confirmations appear in the single bottom-center dark pill.
- Borders, hairlines, rules and dashed boxes.
- A shadow outside the scale, a coloured glow, or a shadow on a control that is not the
  primary pill, a switch thumb or a floating layer.
- The accent on buttons, tabs, navigation or chips; a second accent family.
- Icons beside words on an action (`Scan settings`, `Refresh`, `Open in Finder`): the action
  is either an `IconButton` with its label in the tooltip, or a `Button` with words only.
- Uppercase letter-spaced labels, eyebrow labels above headings, index numbers, monospace
  outside code.
- Gradients on surfaces, glows, glass, tinted icon squares on cards, sparklines on KPIs.

## Adding a surface

1. Pick a tone step, not a border: page → `surface` → `surface_raised`.
2. Use `radius_md` for a container and `radius_sm` for its controls.
3. If two things looked separated only by a line, separate them with space, a tone step, or
   `shadow_card` + `radius_md`.
4. If a control lost its outline and now floats, give it `control_bg` or `field_bg`.
5. Add no new hex. If a role is missing, add the token to both theme blocks and cover it in
   the contrast test in `src/theme.rs`.

## Checking a change

- `cargo test -p dustbunny-gpui`, which also checks the copy.
- `DUSTBUNNY_GALLERY=1 cargo run -p dustbunny-gpui` shows every shared control.
- A change is finished when the page, in dark, light and Arabic, shows no border, no icon beside a
  label on an action, and no surface that has nothing to separate it from the one behind it.
