# History compare pane: summary band and tabbed changes

## Why

The comparison pane in the scan page's History panel (`src/features/history/CompareDetail.tsx`,
rendered by `src/features/scan/HistoryPanel.tsx`) stacks every section in one column across a
pane that is often 1,500px wide. The net change sits alone, six totals rows put their label and
value at opposite edges, four large headings each carry their own top margin, and an empty list
still takes a padded block. The goal is the same information with far less empty space.

## Goals

- One row of figures for the net change and the totals.
- One change list at a time, picked with a switch, filling the rest of the pane.
- No empty section is ever drawn.

## Non-goals

- The "no changes" and "not recorded" pane messages, the date header and the History list on the
  left stay as they are.
- No new data: the pane shows what `HistoryComparison` already carries.

## Anti-goals

- A tab that opens on an empty list when another list has rows.
- Hiding a scope, options or coverage mismatch warning.

## Approaches

- **Summary band plus tabs (chosen).** Totals in one band; folders, files and types behind a
  `SegmentedControl`. Fills the width, never shows an empty list; one list visible at a time.
- **Two columns.** Summary on the left, all three lists on the right. Everything visible at once,
  but the right column is a long scroll and the left half stays mostly empty.

## Design

1. **Summary band** — `StatList variant="figures"` across the pane, in this order:
   - On disk: the signed net change as the large figure (growth/shrink colour as today), base →
     target as its caption.
   - Logical size, Files, Folders, Scope completeness, Coverage issues: the signed delta as the
     figure (`—` when unchanged, muted), base → target as the caption.
   - Duration is dropped: it is scan timing, not a change on disk.
   - The "Exact tree diff" tag moves to the date header line.
2. **Warnings** — the scope, options and coverage mismatch warnings sit directly under the band,
   unchanged.
3. **Changes** — only when `detail_recorded`:
   - A `SegmentedControl` labelled "Changes" with one segment per list that has rows, in the order
     Files, Folders, Types, each label carrying its count ("Files 1").
   - It opens on the first list with rows. With a single non-empty list the switch is not drawn;
     the list shows under a compact `SectionHeading`.
   - With no rows in any list, one quiet line replaces the whole block.
   - File and folder rows keep today's row (name, path, butterfly bar, signed delta, base →
     target) and the "Show more" button; types keep today's bar rows.
4. **Footnote** — `catalogNote` / `detailMissing` stays as the last line.
5. **Spacing** — section margins shrink to the 16px step; the pane's 24px padding stays.

## Left to the builder

- Strings: a "Changes" group label and the count format for segment labels go in
  `src/i18n/locales/{en,ar}.json`; strings that become unused (`history.compareTotals`,
  `history.duration`, the three per-list empty messages if nothing else uses them) are removed.
- CSS that only served the old layout (`.compare-hero` pane overrides, `.compare-counts`,
  `.compare-changes h2`) is removed; new rules use tokens and logical properties.
- `CompareDetail.test.tsx` is updated: band figures, default tab, hidden empty tabs, switching
  lists, warnings still shown. The density probe in `scripts/ui/probe/suites.mjs` is checked for
  selectors that move.
