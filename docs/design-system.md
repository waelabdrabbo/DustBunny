# DustBunny design system

The interface is one ground, one ink, one data accent and no boxes. A surface is separated
from the one behind it by a step in tone, never by a border at rest; an action is separated
from the page by a fill, never by an outline. Everything in `src/styles/app.css` derives from
the tokens in this file — components consume semantic names, never raw hex.

## Principles

1. **Tone, not lines.** No `border` at rest on cards, panels, inputs, buttons, chips, table
   rows or dialogs. Elevation is a lightness step — `--bg` → `--surface` → `--surface-raised` —
   plus one soft shadow from the scale. A shadow never pairs with a border, and a surface uses
   the scale rather than a hand-written value. `--border` and `--border-strong` remain declared
   for the few places that draw a mark rather than a container (a legend dot, a chart axis).
2. **Colour is data.** The cyan accent marks data only: chart marks, usage bars, progress,
   pending changes. Everything you act on speaks in ink (`--text`): the focus ring, field
   focus, checked controls, the chosen option, hover on a link or chip. The accent never
   fills or tints a button, tab, nav item, chip or banner. Status colours (`--positive`,
   `--negative`, `--warning`, `--info`) are text and marks only, on a pale tint of themselves.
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
   (`--fs-heading`; a page title off macOS is 21–24px), 16px section headings, 13–14px body,
   12px meta. Weights stop at 600. No uppercase tracked labels, no eyebrow above a heading.

## Tokens

Read the `:root` and `:root[data-theme="light"]` blocks in [app.css](../src/styles/app.css)
for the values. The roles:

| Group        | Tokens                                                                                                                        | Use                                                                                                                                                         |
| ------------ | ----------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Ground       | `--bg`, `--bg-elevated`                                                                                                       | The window; the rail shares it, so the rail has no rule between it and the page                                                                             |
| Surfaces     | `--surface`, `--surface-raised`, `--surface-hover`, `--surface-sunken`                                                        | Cards, floating layers, hover fills, wells. One step between each                                                                                           |
| Selection    | `--active`, `--row-hover`, `--row-selected`                                                                                   | A hovered or chosen row; the selected row must not look like a hover                                                                                        |
| Controls     | `--control-bg`, `--control-bg-hover`                                                                                          | Secondary buttons, icon buttons on hover, switches, chips, kbd                                                                                              |
| Fields       | `--field-bg`                                                                                                                  | Inputs, selects, the search field, the search launcher, the shortcut recorder                                                                               |
| Tracks       | `--track`, `--track-active`                                                                                                   | Segmented controls and progress tracks                                                                                                                      |
| Primary      | `--primary-fill`, `--primary-ink`, `--primary-fill-hover`                                                                     | The one primary action, by inversion                                                                                                                        |
| Ink          | `--text`, `--text-soft`, `--muted`, `--focus`                                                                                 | Primary text, secondary text, meta. `--focus` is `--text`, so a ring matches the control it surrounds                                                       |
| Accent       | `--accent`, `--accent-ink`, `--accent-text`, `--accent-wash`                                                                  | Data marks only. `--accent-text` is the readable accent on a ground                                                                                         |
| Status       | `--positive`, `--negative`, `--warning`, `--info`, `--negative-soft`                                                          | State words, dots and pale pills                                                                                                                            |
| Radius       | `--radius-xs`, `--radius-sm`, `--radius-md`, `--radius-lg`, `--radius-pill`                                                   | 6 / 10 / 14 / 16 / round                                                                                                                                    |
| Control size | `--control-sm`, `--control-md`, `--control-lg`, `--control-icon`, `--control-icon-sm`                                         | 28 / 32 / 36 / 32 / 28                                                                                                                                      |
| Shadow       | `--shadow-card`, `--shadow-raised`, `--shadow-head`, `--shadow-control`, `--shadow-thumb`, `--shadow-soft`, `--shadow-dialog` | A resting surface, a lifted card, a scrolled page head, the primary pill, a switch thumb, a menu/tooltip/popover, a dialog. All are two-layer and low-alpha |
| Type         | `--fs-micro` … `--fs-title`                                                                                                   | 11 / 12 / 13 / 14 / 15 / 16 / 17 / 24 / 32                                                                                                                  |

Dark and light declare the same token set; `src/styles/theme.test.ts` fails a theme that
drops one or breaks the contrast floors (7:1 for body text, 4.5:1 for meta and status text,
3:1 for marks and focus). It also holds every runtime mark at 3:1 on its tile in both themes.

## Components

- **Button** (`src/components/Button.tsx`) — text only, no icon slot. `variant`: default (control fill),
  primary (inverted), ghost (transparent), subtle (quiet text), danger, danger-ghost.
- **IconButton** (`src/components/IconButton.tsx`) — a round 32px (or 28px `sm`) control for
  one icon. `label` is required: it is the accessible name and the tooltip. Pass
  `tooltip={false}` only when an outer `Tooltip` already explains it. A new icon-only action is
  an `IconButton`, never a raw `<button><svg/></button>`; a control that already owns CSS for a
  compound affordance (the live-updates chip) keeps it and carries a `Tooltip`.
- **Tooltip** (`src/components/Tooltip.tsx`) — the shared hover/focus hint; one provider in
  `App.tsx`. `label` for a name, `value` for a path, `hint` for a sentence, `content` for a
  legend or other structured rows. Never a native `title`.
- **Fields** — `TextField`, `SearchField`, `Select`: filled `--field-bg`, 10px radius, no
  border. Focus is an inset 1.5px ring in `--focus`, drawn on `:focus` (not `:focus-visible`),
  so it survives a scroll container's edge. A `compact` `Select` sits in a toolbar beside
  segmented controls and icon buttons, so it takes the pill radius to match the row; every
  `SearchField` is a 32px pill for the same reason. A toolbar `Select` that needs a name
  takes an `icon` and an `aria-label` instead of a visible label.
- **Cards and panels** — `--surface`, 14px radius, no border, `--shadow-card` at rest. A
  clickable card may raise its shadow on hover to `--shadow-raised`. A floating layer
  (dialog, menu, tooltip, popover) uses `--shadow-soft` or `--shadow-dialog`. A page
  head takes `--shadow-head` only once the body scrolls under it. A full-height pane that meets
  a footer keeps a `--space-5` block-end inset in the page body, so its bottom shadow can paint
  instead of being clipped at the footer. Nothing else casts.
- **Rows** — a list row owns its own radius and hover fill; rows are separated by 2px of
  space, not by a rule. A row inside a hoverable card takes that card's `--surface-hover`
  rather than `--row-hover`, so the two fills never stack into a third tone. A table header
  is 12px `--muted` sentence case on the surface, with no band and no rule.
- **Tags, chips, kbd** — round, filled `--control-bg` (or a 13% status tint), 22px tall,
  sentence case. `Kbd` is 20px round.
- **Segmented control, tabs** — a `--track` pill containing `--track-active` pills. An active
  tab is a filled pill, not an underline.
- **Switch** — a filled track: `--control-bg` off, `--text` on, with a `--bg` thumb.
- **Checkbox** — unchecked is an empty square drawn by an inset 1.5px `--muted` ring (`--text`
  on hover), so it reads at 3:1 on a card, a hovered row and a selected row; checked is a
  `--text` fill with a `--bg` check and no ring.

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

1. Pick a tone step, not a border: page → `--surface` → `--surface-raised`.
2. Use `--radius-md` for a container and `--radius-sm` for its controls.
3. If two things looked separated only by a line, separate them with space, a tone step, or
   `--shadow-card` + `--radius-md`.
4. If a control lost its outline and now floats, give it `--control-bg` or `--field-bg`.
5. Add no new hex. If a role is missing, add the token to both theme blocks and cover it in
   `theme.test.ts`.

## Checking a change

- `pnpm typecheck`, `pnpm lint`, `pnpm test`, `pnpm i18n:check`, `pnpm rtl:check`.
- Rendered layout, scroll and computed styles go through the native probe:
  `pnpm ui:probe probe --suite shell,density,controls,a11y`, then
  `pnpm ui:probe shot --route "#/" --theme dark --name home` for the eyes.
- A change is finished when the dark and light screenshots show no border, no icon beside a
  label on an action, and no surface that has nothing to separate it from the one behind it.
