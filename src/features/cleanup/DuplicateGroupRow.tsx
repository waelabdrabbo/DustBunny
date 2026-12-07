import { memo, useEffect, useMemo, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowsLeftRightIcon,
  CopyIcon,
  EyeIcon,
  FileXIcon,
  FolderOpenIcon,
  ImagesIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { useListNavigation } from "@/hooks/useListNavigation";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import type { FeedbackItem } from "@/lib/feedback";
import {
  cn,
  compactPath,
  formatBytes,
  formatDate,
  formatPercent,
  formatRelative,
  signedText,
} from "@/lib/format";
import { canQuickLook, previewPaths } from "@/lib/quickLook";
import { useRowFeedback } from "@/lib/useRowFeedback";
import type {
  DuplicateGroupDetail,
  DuplicateMember,
  DuplicateScanResult,
} from "@/lib/types";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import Checkbox from "@/components/Checkbox";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import Collapse from "@/components/Collapse";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import Tag from "@/components/Tag";
import Tooltip from "@/components/Tooltip";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
import { DisclosureChevron } from "@/components/Disclosure";
import SizeFigure from "@/components/SizeFigure";
import StatList from "@/components/StatList";
import RowMark from "@/components/RowMark";
import RowFeedback from "@/components/RowFeedback";

const THUMBNAIL_MAX_PX = 160;
const THUMBNAIL_CACHE_LIMIT = 256;
const GROUP_ROW_HEIGHT = 56;

const thumbnailCache = new Map<string, string | null>();
const thumbnailRequests = new Map<string, Promise<string | null>>();

function cacheThumbnail(pathB64: string, value: string | null): void {
  thumbnailCache.set(pathB64, value);
  if (thumbnailCache.size <= THUMBNAIL_CACHE_LIMIT) return;
  const oldest = thumbnailCache.keys().next().value;
  if (oldest !== undefined) thumbnailCache.delete(oldest);
}

function loadThumbnail(pathB64: string): Promise<string | null> {
  const cached = thumbnailCache.get(pathB64);
  if (cached !== undefined) return Promise.resolve(cached);
  const pending = thumbnailRequests.get(pathB64);
  if (pending) return pending;
  const request = Promise.resolve()
    .then(() => api.mediaThumbnail(pathB64, THUMBNAIL_MAX_PX))
    .then((url) => {
      const value = typeof url === "string" && url.length > 0 ? url : null;
      cacheThumbnail(pathB64, value);
      return value;
    })
    .catch(() => {
      cacheThumbnail(pathB64, null);
      return null;
    })
    .finally(() => {
      thumbnailRequests.delete(pathB64);
    });
  thumbnailRequests.set(pathB64, request);
  return request;
}

/** The similarity a group reports, or `null` when it is an exact byte match. */
export function groupSimilarity(group: DuplicateGroupDetail): number | null {
  const kind = group.match_kind;
  if (!kind || typeof kind === "string") return null;
  if ("similar_image" in kind && kind.similar_image) {
    return kind.similar_image.similarity_pct;
  }
  if ("similar_video" in kind && kind.similar_video) {
    return kind.similar_video.similarity_pct;
  }
  if ("similar_audio" in kind && kind.similar_audio) {
    return kind.similar_audio.similarity_pct;
  }
  return null;
}

export function keptMember(
  group: DuplicateGroupDetail,
): DuplicateMember | undefined {
  return group.members.find((member) => member.kept) ?? group.members[0];
}

/**
 * Re-elects a kept copy in memory: the plan changes, no file is re-read and
 * nothing is touched on disk.
 */
export function applyKeptChoice(
  result: DuplicateScanResult,
  groupId: number,
  nodeId: number,
): DuplicateScanResult {
  let changed = false;
  const groups = result.groups.map((group) => {
    if (group.group_id !== groupId) return group;
    const candidate = group.members.find((member) => member.node_id === nodeId);
    if (!candidate || candidate.kept) return group;
    changed = true;
    const members = group.members.map((member) => ({
      ...member,
      kept: member.node_id === nodeId,
    }));
    const reclaimable = members.reduce(
      (sum, member) => (member.kept ? sum : sum + member.allocated),
      0,
    );
    return { ...group, members, reclaimable_bytes: reclaimable };
  });
  if (!changed) return result;
  return {
    ...result,
    groups,
    reclaimed_bytes: groups.reduce(
      (sum, group) => sum + group.reclaimable_bytes,
      0,
    ),
  };
}

export function DuplicateThumbnail({
  member,
  size = 20,
  className,
}: {
  member: DuplicateMember;
  size?: number;
  className?: string;
}) {
  const isImage = member.file_type === "image";
  const thumbnailKey = member.path_b64 || member.path;
  const [url, setUrl] = useState<string | null>(() =>
    member.path_b64 ? (thumbnailCache.get(member.path_b64) ?? null) : null,
  );
  const [failed, setFailed] = useState(false);
  const [shownKey, setShownKey] = useState(thumbnailKey);
  if (shownKey !== thumbnailKey) {
    setShownKey(thumbnailKey);
    setUrl(
      member.path_b64 ? (thumbnailCache.get(member.path_b64) ?? null) : null,
    );
    setFailed(false);
  }

  useEffect(() => {
    if (!isImage || !member.path_b64) return;
    let mounted = true;
    void loadThumbnail(member.path_b64).then((value) => {
      if (mounted) setUrl(value);
    });
    return () => {
      mounted = false;
    };
  }, [isImage, member.path_b64]);

  const Icon = isImage ? ImagesIcon : FileXIcon;

  return (
    <span
      className={cn("duplicate-thumb", className)}
      aria-hidden="true"
      data-has-thumbnail={url && !failed ? "true" : "false"}
    >
      {url && !failed ? (
        <img
          src={url}
          alt=""
          draggable={false}
          onError={() => setFailed(true)}
        />
      ) : (
        <Icon size={size} />
      )}
    </span>
  );
}

const DuplicateMemberRow = memo(function DuplicateMemberRow({
  group,
  member,
  index,
  checked,
  locale,
  onToggle,
  onKeep,
  onCompare,
  menuItems,
}: {
  group: DuplicateGroupDetail;
  member: DuplicateMember;
  /** The row's place in keyboard order; absent while its group is closed. */
  index: number | undefined;
  checked: boolean;
  locale: string;
  onToggle: (nodeId: number) => void;
  onKeep: (groupId: number, nodeId: number) => void;
  onCompare: (groupId: number, nodeId: number) => void;
  menuItems: (member: DuplicateMember, checked: boolean) => ContextMenuEntry[];
}) {
  const { t } = useTranslation();
  const relative =
    member.mtime > 0
      ? formatRelative(new Date(member.mtime * 1000).toISOString(), locale)
      : "—";
  const dimensions = member.dimensions
    ? `${member.dimensions[0]}×${member.dimensions[1]}`
    : null;
  const role = member.kept
    ? t("cleanup.duplicateKeptBadge")
    : t("cleanup.duplicateExtraBadge");

  return (
    <ContextMenu items={menuItems(member, checked)}>
      <div
        className={cn(
          "cleanup-item duplicate-member",
          checked && "is-selected",
        )}
      >
        <label className="cleanup-check">
          <Checkbox
            checked={checked}
            onChange={() => onToggle(member.node_id)}
            aria-label={`${t("cleanup.select")} ${member.name} (${role})`}
          />
        </label>
        <button
          type="button"
          className="cleanup-item-main cleanup-row-button duplicate-member-main"
          data-index={index}
          onClick={() => onToggle(member.node_id)}
        >
          <DuplicateThumbnail member={member} size={18} />
          <span className="duplicate-member-copy">
            <span className="cleanup-item-title">
              <span className="cleanup-item-name" dir="auto">
                {member.name}
              </span>
              {member.kept ? (
                <Tag tone="live" className="duplicate-kept-tag">
                  {t("cleanup.duplicateKeptBadge")}
                </Tag>
              ) : null}
              {dimensions ? (
                <span className="duplicate-resolution" dir="ltr">
                  {dimensions}
                </span>
              ) : null}
            </span>
            <Tooltip value={member.path}>
              <span className="duplicate-member-path" dir="ltr">
                {compactPath(member.path, 72)}
              </span>
            </Tooltip>
          </span>
          <SizeFigure
            className="duplicate-member-figures"
            value={formatBytes(member.allocated, locale)}
            caption={relative}
            size="md"
          />
        </button>
        <span className="duplicate-member-actions">
          {member.kept ? null : (
            <>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => onKeep(group.group_id, member.node_id)}
              >
                {t("cleanup.keepThisCopy")}
              </Button>
              <IconButton
                type="button"
                size="sm"
                onClick={() => onCompare(group.group_id, member.node_id)}
                label={t("cleanup.compareCopies")}
              >
                <ArrowsLeftRightIcon />
              </IconButton>
            </>
          )}
        </span>
      </div>
    </ContextMenu>
  );
});

export const DuplicateGroupRow = memo(function DuplicateGroupRow({
  group,
  index,
  expanded,
  selectedCount,
  locale,
  onToggleGroup,
}: {
  group: DuplicateGroupDetail;
  index: number;
  expanded: boolean;
  selectedCount: number;
  locale: string;
  onToggleGroup: (groupId: number) => void;
}) {
  const { t } = useTranslation();
  const kept = keptMember(group);
  const similarity = groupSimilarity(group);
  const copies = group.members.length;
  const similarityLabel =
    similarity === null
      ? t("cleanup.exactMatch")
      : t("cleanup.similarPercent", {
          percent: formatPercent(similarity / 100, locale, 0),
        });

  useEffect(() => {
    for (const member of group.members) {
      if (member.file_type === "image" && member.path_b64) {
        void loadThumbnail(member.path_b64);
      }
    }
  }, [group.members]);

  return (
    <button
      type="button"
      className="cleanup-item-main cleanup-group-main duplicate-group-main cleanup-row-button"
      data-index={index}
      data-duplicate-group={group.group_id}
      aria-expanded={expanded}
      data-name={kept?.name}
      onClick={() => onToggleGroup(group.group_id)}
    >
      <RowMark className="cleanup-item-icon">
        {similarity === null ? (
          <CopyIcon size={15} />
        ) : (
          <ImagesIcon size={15} />
        )}
      </RowMark>
      <span className="cleanup-item-copy">
        <span className="cleanup-item-title">
          <span className="cleanup-item-name" dir="auto">
            {kept?.name ?? t("cleanup.catDuplicates")}
          </span>
          <Tag tone="quiet" className="cleanup-item-tag">
            {t("cleanup.groupCopies", { count: copies })}
          </Tag>
          <Tag
            tone={similarity === null ? "quiet" : "warning"}
            className="duplicate-match-pill"
          >
            {similarityLabel}
          </Tag>
        </span>
        <span className="cleanup-group-note duplicate-group-note">
          {similarity === null ? null : (
            <>
              <WarningIcon size={11} aria-hidden="true" />
              {t("cleanup.similarCaution")} ·{" "}
            </>
          )}
          {t("cleanup.selectedCount", { count: selectedCount })}
        </span>
      </span>
      <SizeFigure
        className="cleanup-item-figures"
        value={formatBytes(group.reclaimable_bytes, locale)}
        caption={t("cleanup.reclaimableLabel")}
      />
      <DisclosureChevron open={expanded} />
    </button>
  );
});

function CompareSide({
  label,
  member,
  locale,
  tone,
  revealLabel,
  onReveal,
  onPreview,
  feedback,
  onDismissFeedback,
}: {
  label: string;
  member: DuplicateMember;
  locale: string;
  tone: "kept" | "candidate";
  revealLabel: string;
  onReveal: (path: string) => void;
  onPreview: (member: DuplicateMember) => void;
  feedback: FeedbackItem | null;
  onDismissFeedback: () => void;
}) {
  const { t } = useTranslation();
  const modified =
    member.mtime > 0
      ? formatDate(new Date(member.mtime * 1000).toISOString(), locale)
      : "—";
  return (
    <section className={cn("duplicate-compare-side", `is-${tone}`)}>
      <header className="duplicate-compare-side-head">
        <Tag tone={tone === "kept" ? "live" : "neutral"}>{label}</Tag>
        <strong dir="auto">{member.name}</strong>
      </header>
      <DuplicateThumbnail member={member} size={26} className="is-large" />
      <StatList
        className="duplicate-compare-facts"
        items={[
          ...(member.dimensions
            ? [
                {
                  label: t("cleanup.compareDimensions"),
                  value: `${member.dimensions[0]}×${member.dimensions[1]}`,
                  ltr: true,
                },
              ]
            : []),
          {
            label: t("cleanup.compareSize"),
            value: formatBytes(member.allocated, locale),
          },
          {
            label: t("cleanup.compareModified"),
            value: modified,
          },
          {
            label: t("cleanup.comparePath"),
            value: (
              <span className="duplicate-compare-path">{member.path}</span>
            ),
            ltr: true,
          },
        ]}
      />
      <div className="duplicate-compare-actions">
        {canQuickLook() ? (
          <IconButton
            type="button"
            size="sm"
            onClick={() => onPreview(member)}
            label={t("common.quickLook")}
          >
            <EyeIcon />
          </IconButton>
        ) : null}
        <IconButton
          type="button"
          size="sm"
          onClick={() => onReveal(member.path)}
          label={revealLabel}
        >
          <FolderOpenIcon />
        </IconButton>
      </div>
      <RowFeedback feedback={feedback} onDismiss={onDismissFeedback} />
    </section>
  );
}

function DuplicateCompareDialog({
  open,
  group,
  candidate,
  locale,
  revealLabel,
  onReveal,
  onKeep,
  onClose,
}: {
  open: boolean;
  group: DuplicateGroupDetail;
  candidate: DuplicateMember;
  locale: string;
  revealLabel: string;
  onReveal: (path: string) => void;
  onKeep: (groupId: number, nodeId: number) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const rows = useRowFeedback<number>();
  const kept = keptMember(group);
  const similarity = groupSimilarity(group);
  if (!kept) return null;
  const delta = candidate.allocated - kept.allocated;

  const preview = (member: DuplicateMember) => {
    const index = member.node_id === kept.node_id ? 0 : 1;
    void previewPaths([kept.path, candidate.path], index).catch((error) =>
      rows.report(member.node_id, {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      }),
    );
  };

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next) onClose();
      }}
    >
      <DialogShell
        title={t("cleanup.compareTitle")}
        description={
          similarity === null
            ? t("cleanup.compareSubtitle")
            : t("cleanup.similarCaution")
        }
        className="duplicate-compare-dialog"
      >
        <div className="dialog-body duplicate-compare-body">
          <div className="duplicate-compare-grid">
            <CompareSide
              label={t("cleanup.compareKept")}
              member={kept}
              locale={locale}
              tone="kept"
              revealLabel={revealLabel}
              onReveal={onReveal}
              onPreview={preview}
              feedback={rows.items.get(kept.node_id) ?? null}
              onDismissFeedback={() => rows.clear(kept.node_id)}
            />
            <CompareSide
              label={t("cleanup.compareCandidate")}
              member={candidate}
              locale={locale}
              tone="candidate"
              revealLabel={revealLabel}
              onReveal={onReveal}
              onPreview={preview}
              feedback={rows.items.get(candidate.node_id) ?? null}
              onDismissFeedback={() => rows.clear(candidate.node_id)}
            />
          </div>
          <p className="duplicate-compare-delta">
            <span>{t("cleanup.compareSizeDelta")}</span>
            <strong>
              {delta === 0
                ? formatBytes(0, locale)
                : signedText(
                    delta > 0 ? "+" : "−",
                    formatBytes(Math.abs(delta), locale),
                  )}
            </strong>
          </p>
        </div>
        <DialogActions>
          <Button
            type="button"
            variant="ghost"
            onClick={() => {
              onKeep(group.group_id, candidate.node_id);
              onClose();
            }}
          >
            {t("cleanup.keepThisCopy")}
          </Button>
          <Dialog.Close asChild>
            <Button type="button" variant="primary">
              {t("cleanup.done")}
            </Button>
          </Dialog.Close>
        </DialogActions>
      </DialogShell>
    </Dialog.Root>
  );
}

export interface DuplicateGroupListProps {
  groups: DuplicateGroupDetail[];
  expandedGroups: ReadonlySet<number>;
  selected: ReadonlySet<number>;
  locale: string;
  truncated: boolean;
  loading?: boolean;
  resetKey?: string | null;
  emptyLabel?: string;
  emptyAction?: { label: string; onClick: () => void };
  onToggleGroup: (groupId: number) => void;
  onToggleMember: (nodeId: number) => void;
  onKeep: (groupId: number, nodeId: number) => void;
  onReveal: (path: string) => void;
  revealLabel: string;
  menuItems?: (member: DuplicateMember, checked: boolean) => ContextMenuEntry[];
}

export default function DuplicateGroupList({
  groups,
  expandedGroups,
  selected,
  locale,
  truncated,
  loading = false,
  resetKey,
  emptyLabel,
  emptyAction,
  onToggleGroup,
  onToggleMember,
  onKeep,
  onReveal,
  revealLabel,
  menuItems = () => [],
}: DuplicateGroupListProps) {
  const { t } = useTranslation();
  const scrollToIndex = useRef<(index: number) => void>(() => {});
  const [compare, setCompare] = useState<{
    groupId: number;
    nodeId: number;
  } | null>(null);
  const [compareOpen, setCompareOpen] = useState(false);

  const layout = useMemo(() => {
    const headerIndex: number[] = [];
    const groupOfRow: number[] = [];
    groups.forEach((group, groupIndex) => {
      headerIndex.push(groupOfRow.length);
      groupOfRow.push(groupIndex);
      if (!expandedGroups.has(group.group_id)) return;
      for (let member = 0; member < group.members.length; member += 1) {
        groupOfRow.push(groupIndex);
      }
    });
    return { headerIndex, groupOfRow, rowCount: groupOfRow.length };
  }, [groups, expandedGroups]);

  const { containerRef, onKeyDown } = useListNavigation<HTMLDivElement>({
    itemSelector: ".cleanup-row-button",
    count: layout.rowCount,
    onActivate: (index) => scrollToIndex.current(index),
  });

  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: groups.length,
    getScrollElement: () => containerRef.current,
    estimateSize: () => GROUP_ROW_HEIGHT,
    gap: 2,
    paddingEnd: 8,
    overscan: 6,
    getItemKey: (index) => groups[index]?.group_id ?? index,
  });

  useEffect(() => {
    scrollToIndex.current = (index) => {
      const groupIndex = layout.groupOfRow[index];
      if (groupIndex === undefined) return;
      virtualizer.scrollToIndex(groupIndex, { align: "auto" });
    };
  }, [virtualizer, layout]);

  const previousResetKey = useRef(resetKey);
  useEffect(() => {
    if (previousResetKey.current === resetKey) return;
    previousResetKey.current = resetKey;
    virtualizer.scrollToOffset(0);
  }, [resetKey, virtualizer]);

  const compareGroup = compare
    ? groups.find((group) => group.group_id === compare.groupId)
    : undefined;
  const compareCandidate =
    compare && compareGroup
      ? compareGroup.members.find((member) => member.node_id === compare.nodeId)
      : undefined;

  return (
    <div
      className="cleanup-items"
      role="list"
      ref={containerRef}
      onKeyDown={onKeyDown}
    >
      <div
        className="cleanup-items-inner"
        style={{ height: `${virtualizer.getTotalSize()}px` }}
      >
        {virtualizer.getVirtualItems().map((row) => {
          const group = groups[row.index];
          if (!group) return null;
          const expanded = expandedGroups.has(group.group_id);
          const header = layout.headerIndex[row.index] ?? 0;
          const selectedCount = group.members.filter((member) =>
            selected.has(member.node_id),
          ).length;
          return (
            <div
              key={row.key}
              ref={virtualizer.measureElement}
              data-index={row.index}
              className={cn(
                "cleanup-item-slot duplicate-group",
                expanded && "is-open",
              )}
              style={{ transform: `translateY(${row.start}px)` }}
            >
              <div
                role="listitem"
                aria-posinset={header + 1}
                aria-setsize={layout.rowCount}
              >
                <DuplicateGroupRow
                  group={group}
                  index={header}
                  expanded={expanded}
                  selectedCount={selectedCount}
                  locale={locale}
                  onToggleGroup={onToggleGroup}
                />
              </div>
              <Collapse open={expanded}>
                {group.members.map((member, memberIndex) => (
                  <div
                    key={member.node_id}
                    role="listitem"
                    aria-posinset={
                      expanded ? header + memberIndex + 2 : undefined
                    }
                    aria-setsize={expanded ? layout.rowCount : undefined}
                  >
                    <DuplicateMemberRow
                      group={group}
                      member={member}
                      index={expanded ? header + memberIndex + 1 : undefined}
                      checked={selected.has(member.node_id)}
                      locale={locale}
                      onToggle={onToggleMember}
                      onKeep={onKeep}
                      onCompare={(groupId, nodeId) => {
                        setCompare({ groupId, nodeId });
                        setCompareOpen(true);
                      }}
                      menuItems={menuItems}
                    />
                  </div>
                ))}
              </Collapse>
            </div>
          );
        })}
      </div>
      {groups.length === 0 && !loading ? (
        <EmptyState
          className="cleanup-empty-state"
          illustration={<BrandIllustration kind="search-empty" />}
          title={emptyLabel ?? t("cleanup.noItems")}
          action={emptyAction}
        />
      ) : null}
      {truncated ? (
        <div className="empty-inline">{t("cleanup.truncated")}</div>
      ) : null}
      {compareGroup && compareCandidate ? (
        <DuplicateCompareDialog
          open={compareOpen}
          group={compareGroup}
          candidate={compareCandidate}
          locale={locale}
          revealLabel={revealLabel}
          onReveal={onReveal}
          onKeep={onKeep}
          onClose={() => setCompareOpen(false)}
        />
      ) : null}
    </div>
  );
}
