import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { FileIcon, FolderIcon } from "@phosphor-icons/react";
import { DisclosureChevron } from "@/components/Disclosure";
import { cn, formatBytes, signedText } from "@/lib/format";
import type { CatalogChange } from "@/lib/types";

export interface DiffTreeNode {
  key: string;
  name: string;
  fullPath: string;
  isDir: boolean;
  baseAllocated: number;
  targetAllocated: number;
  delta: number;
  children: DiffTreeNode[];
}

export function buildDiffTree(
  folders: CatalogChange[],
  files: CatalogChange[],
): DiffTreeNode[] {
  const byPath = new Map<string, DiffTreeNode>();

  const ensureNode = (rawPath: string, isDir: boolean): DiffTreeNode => {
    const normalized = rawPath.replace(/\\/g, "/").replace(/\/+$/, "") || "/";
    const existing = byPath.get(normalized);
    if (existing) {
      if (isDir) existing.isDir = true;
      return existing;
    }
    const cut = normalized.lastIndexOf("/");
    const name = cut >= 0 ? normalized.slice(cut + 1) || "/" : normalized;
    const node: DiffTreeNode = {
      key: normalized,
      name,
      fullPath: rawPath,
      isDir,
      baseAllocated: 0,
      targetAllocated: 0,
      delta: 0,
      children: [],
    };
    byPath.set(normalized, node);
    return node;
  };

  for (const row of folders) {
    const node = ensureNode(row.path, true);
    node.baseAllocated = row.base_allocated;
    node.targetAllocated = row.target_allocated;
    node.delta = row.delta;
  }

  for (const row of files) {
    const node = ensureNode(row.path, false);
    node.baseAllocated = row.base_allocated;
    node.targetAllocated = row.target_allocated;
    node.delta = row.delta;
  }

  const roots: DiffTreeNode[] = [];
  const allNodes = [...byPath.values()].sort(
    (a, b) => a.key.length - b.key.length,
  );

  for (const node of allNodes) {
    let parent: DiffTreeNode | undefined;
    let cursor = node.key;
    while (true) {
      const cut = cursor.lastIndexOf("/");
      if (cut <= 0) break;
      cursor = cursor.slice(0, cut);
      const candidate = byPath.get(cursor);
      if (candidate && candidate !== node) {
        parent = candidate;
        break;
      }
    }
    if (parent) {
      parent.isDir = true;
      parent.children.push(node);
    } else {
      roots.push(node);
    }
  }

  const sortRec = (nodes: DiffTreeNode[]) => {
    nodes.sort((a, b) => Math.abs(b.delta) - Math.abs(a.delta));
    for (const node of nodes) {
      if (node.children.length > 0) sortRec(node.children);
    }
  };
  sortRec(roots);
  return roots;
}

export default function VisualTreeDiff({
  folders,
  files,
  locale,
}: {
  folders: CatalogChange[];
  files: CatalogChange[];
  locale: string;
}) {
  const { t } = useTranslation();
  const roots = useMemo(() => buildDiffTree(folders, files), [folders, files]);
  const [collapsed, setCollapsed] = useState<Set<string>>(() => new Set());

  const maxAbs = useMemo(() => {
    let max = 1;
    const walk = (nodes: DiffTreeNode[]) => {
      for (const n of nodes) {
        max = Math.max(
          max,
          Math.abs(n.delta),
          n.baseAllocated,
          n.targetAllocated,
        );
        walk(n.children);
      }
    };
    walk(roots);
    return max;
  }, [roots]);

  const toggle = (key: string) => {
    setCollapsed((prev) => {
      const next = new Set(prev);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  };

  const flatRows = useMemo(() => {
    const out: { node: DiffTreeNode; depth: number }[] = [];
    const walk = (nodes: DiffTreeNode[], depth: number) => {
      for (const node of nodes) {
        out.push({ node, depth });
        if (node.children.length > 0 && !collapsed.has(node.key)) {
          walk(node.children, depth + 1);
        }
      }
    };
    walk(roots, 0);
    return out;
  }, [roots, collapsed]);
  const hasExpandable = useMemo(
    () => flatRows.some(({ node }) => node.children.length > 0),
    [flatRows],
  );

  return (
    <section
      className="visual-tree-diff"
      aria-label={t("history.visualTreeDiff")}
    >
      <div className="tree-diff-header">
        <span className="tree-diff-col is-path">{t("inspector.name")}</span>
        <span className="tree-diff-col is-base">
          {t("history.baseSnapshot")}
        </span>
        <span className="tree-diff-col is-target">
          {t("history.targetSnapshot")}
        </span>
        <span className="tree-diff-col is-delta">{t("history.netChange")}</span>
      </div>
      <ul className="tree-diff-list">
        {flatRows.map(({ node, depth }) => {
          const hasChildren = node.children.length > 0;
          const isCollapsed = collapsed.has(node.key);
          const toneClass =
            node.delta > 0 ? "is-growth" : node.delta < 0 ? "is-shrink" : "";
          const basePct = Math.max(
            2,
            Math.round((node.baseAllocated / maxAbs) * 100),
          );
          const targetPct = Math.max(
            2,
            Math.round((node.targetAllocated / maxAbs) * 100),
          );
          const deltaLabel =
            node.delta === 0
              ? "—"
              : signedText(
                  node.delta > 0 ? "+" : "−",
                  formatBytes(Math.abs(node.delta), locale),
                );
          return (
            <li className={cn("tree-diff-row", toneClass)} key={node.key}>
              <div
                className="tree-diff-cell is-path"
                style={
                  depth > 0
                    ? { paddingInlineStart: `${depth * 16}px` }
                    : undefined
                }
              >
                {hasChildren ? (
                  <button
                    type="button"
                    className="tree-diff-twist"
                    aria-expanded={!isCollapsed}
                    aria-label={
                      isCollapsed ? t("common.expand") : t("common.collapse")
                    }
                    onClick={() => toggle(node.key)}
                  >
                    <DisclosureChevron
                      open={!isCollapsed}
                      placement="leading"
                      size={12}
                    />
                  </button>
                ) : hasExpandable ? (
                  <span className="tree-diff-twist-spacer" aria-hidden="true" />
                ) : null}
                {node.isDir ? (
                  <FolderIcon size={13} className="tree-diff-icon" />
                ) : (
                  <FileIcon size={13} className="tree-diff-icon" />
                )}
                <span className="tree-diff-name" dir="auto">
                  {node.name}
                </span>
              </div>
              <div className="tree-diff-cell is-base">
                <span className="tree-diff-bar-track" aria-hidden="true">
                  <span
                    className="tree-diff-bar is-base"
                    style={{
                      inlineSize: `${node.baseAllocated > 0 ? basePct : 0}%`,
                    }}
                  />
                </span>
                <span className="tree-diff-bytes">
                  {formatBytes(node.baseAllocated, locale)}
                </span>
              </div>
              <div className="tree-diff-cell is-target">
                <span className="tree-diff-bar-track" aria-hidden="true">
                  <span
                    className={cn("tree-diff-bar", toneClass || "is-neutral")}
                    style={{
                      inlineSize: `${node.targetAllocated > 0 ? targetPct : 0}%`,
                    }}
                  />
                </span>
                <span className="tree-diff-bytes">
                  {formatBytes(node.targetAllocated, locale)}
                </span>
              </div>
              <div className="tree-diff-cell is-delta">
                <strong className={cn("tree-diff-delta", toneClass)}>
                  {deltaLabel}
                </strong>
              </div>
            </li>
          );
        })}
      </ul>
    </section>
  );
}
