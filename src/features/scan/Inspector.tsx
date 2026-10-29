import { useEffect, useRef, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import { ArrowUpRight, ChevronRight, File, Folder, Link2, Loader2 } from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import {
  cn,
  formatBytes,
  formatDate,
  formatPercent,
  percentOf,
  shortName,
} from "@/lib/format";
import type { LayoutNode, SortKey } from "@/lib/types";
import { useListNavigation } from "@/hooks/useListNavigation";
import { copyPath, createContextMenuHandler, type ContextMenuItem } from "@/lib/native-context-menu";
import { useRevealLabel } from "@/lib/useNativeLabels";
import { useAppStore } from "@/lib/store";

interface Props {
  scanId: string;
  focus: LayoutNode;
  locale: string;
  onFocus: (id: number) => void;
  onReveal: (path: string) => void;
  revealGroup?: {
    from: number;
    token: number;
    sort: "allocated" | "size";
  } | null;
}

export default function Inspector({
  scanId,
  focus,
  locale,
  onFocus,
  onReveal,
  revealGroup,
}: Props) {
  const { t } = useTranslation();
  const [sort, setSort] = useState<SortKey>("allocated");
  const [limit, setLimit] = useState(120);
  const node = useQuery({
    queryKey: ["node", scanId, focus.id],
    queryFn: () => api.scanNode(scanId, focus.id),
    staleTime: 10_000,
  });
  const children = useQuery({
    queryKey: ["children", scanId, focus.id, sort, limit],
    queryFn: () => api.scanChildren(scanId, focus.id, sort, 0, limit),
    staleTime: 3_000,
  });
  const total = focus.allocated || 1;
  const revealLabel = useRevealLabel();
  const revealedToken = useRef(0);
  const openWizard = useAppStore((state) => state.openWizard);
  const { containerRef, onKeyDown, getItemProps } = useListNavigation<HTMLDivElement>({
    itemSelector: ".child-main",
    roving: true,
  });

  useEffect(() => {
    if (!revealGroup || revealGroup.token === revealedToken.current) return;
    // The chart's group is the tail in its metric's order; putting the list in
    // that order first is what makes row `from` the first grouped entry.
    if (sort !== revealGroup.sort) {
      setSort(revealGroup.sort);
      return;
    }
    const rows = containerRef.current?.querySelectorAll<HTMLElement>(".child-row");
    const target = rows?.[revealGroup.from];
    // The list may still be fetching when the group is opened; leave the token
    // unspent so filling the rows retries the reveal.
    if (!target) return;
    revealedToken.current = revealGroup.token;
    target.scrollIntoView({ block: "center", behavior: "smooth" });
  }, [children.data?.rows.length, containerRef, revealGroup, sort]);

  return (
    <aside className="inspector" aria-label={t("inspector.children")}>
      <div className="inspector-head">
        <div className="inspector-focus">
          <span className="focus-kicker">
            {focus.id === 0 ? t("inspector.allLocations") : t("inspector.focus")}
          </span>
          <h2 dir="auto">{shortName(focus.name) || t("inspector.allLocations")}</h2>
          {node.data?.path ? (
            <button
              type="button"
              className="inspector-path"
              dir="ltr"
              onClick={() => onReveal(node.data.path)}
              title={node.data.path}
            >
              {node.data.path}
            </button>
          ) : null}
        </div>
        <div className="focus-figures">
          <div>
            <span>{formatBytes(focus.allocated, locale)}</span>
            <small>{t("inspector.allocated")}</small>
          </div>
          <div>
            <span>{formatBytes(focus.size, locale)}</span>
            <small>{t("inspector.logical")}</small>
          </div>
          <div>
            <span>{focus.child_count}</span>
            <small>{t("common.files")}</small>
          </div>
        </div>
      </div>

      <div className="inspector-toolbar">
        <h3>{t("inspector.children")}</h3>
        <div className="inspector-tools">
          <label className="sr-only" htmlFor="child-sort">
            {t("inspector.sort")}
          </label>
          <select
            id="child-sort"
            className="select compact"
            value={sort}
            onChange={(event) => setSort(event.target.value as SortKey)}
          >
            <option value="allocated">{t("inspector.sortAllocated")}</option>
            <option value="size">{t("inspector.sortSize")}</option>
            <option value="name">{t("inspector.sortName")}</option>
            <option value="mtime">{t("inspector.sortMtime")}</option>
          </select>
        </div>
      </div>

      <div className="child-list" role="list" ref={containerRef} onKeyDown={onKeyDown}>
        {children.isLoading ? (
          <div className="inline-loading">
            <Loader2 size={16} className="spin" />
            {t("inspector.loading")}
          </div>
        ) : null}
        {children.isError ? <p className="form-error">{String(children.error)}</p> : null}
        {(children.data?.rows ?? []).map((row, index) => {
          const Icon = row.is_dir
            ? Folder
            : row.kind === "symlink"
              ? Link2
              : File;
          const fraction = percentOf(row.allocated, total);
          const menuItems: ContextMenuItem[] = [
            {
              id: "open",
              label: t("common.open"),
              action: () => (row.is_dir ? onFocus(row.id) : onReveal(row.path)),
            },
            {
              id: "reveal",
              label: revealLabel,
              action: () => onReveal(row.path),
            },
            {
              id: "copy-path",
              label: t("shortcuts.copyPath"),
              action: () => void copyPath(row.path),
            },
          ];
          if (row.is_dir) {
            menuItems.push({
              id: "scan-folder",
              label: t("home.scanFolder"),
              action: () => openWizard([row.path]),
            });
          }
          const contextMenu = createContextMenuHandler("child-row", menuItems);
          return (
            <div
              className="child-row"
              role="listitem"
              key={row.id}
              onContextMenu={contextMenu}
            >
              <button
                type="button"
                className={cn("child-main", row.is_dir && "is-folder")}
                onClick={() => (row.is_dir ? onFocus(row.id) : onReveal(row.path))}
                {...getItemProps(index)}
              >
                <span className="child-icon">
                  <Icon size={15} />
                </span>
                <span className="child-copy">
                  <span className="child-name" dir="auto">
                    {row.name}
                  </span>
                  <span className="child-sub">{formatDate(new Date(row.mtime * 1000).toISOString(), locale, { year: "numeric", month: "short", day: "numeric" })}</span>
                </span>
                <span className="child-figures">
                  <strong>{formatBytes(row.allocated, locale)}</strong>
                  <small>{formatPercent(fraction, locale)}</small>
                </span>
                {row.is_dir ? <ChevronRight size={14} className="rtl-flip child-chevron" /> : <ArrowUpRight size={13} className="child-chevron" />}
              </button>
              <span className="child-bar" style={{ width: `${Math.max(1.5, fraction * 100)}%` }} />
            </div>
          );
        })}
        {children.data && children.data.rows.length === 0 && !children.isLoading ? (
          <div className="empty-inline">{t("inspector.noChildren")}</div>
        ) : null}
        {children.data?.has_more ? (
          <button type="button" className="show-more" onClick={() => setLimit((value) => value + 200)}>
            {t("inspector.showMore")}
          </button>
        ) : null}
      </div>
    </aside>
  );
}
