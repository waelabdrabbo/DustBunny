import {
  memo,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  CalendarDotsIcon,
  CaretDownIcon,
  ColumnsIcon,
  CopyIcon,
  EyeIcon,
  FileXIcon,
  FolderOpenIcon,
  ImagesIcon,
  MagnifyingGlassIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { useListNavigation } from "@/hooks/useListNavigation";
import { api } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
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
import { useAppStore } from "@/lib/store";
import { useReturnFocus } from "@/lib/useReturnFocus";
import type {
  DuplicateGroupDetail,
  DuplicateMember,
  DuplicateScanResult,
} from "@/lib/types";
import Button from "@/components/Button";
import Checkbox from "@/components/Checkbox";
import ContextMenu, { type ContextMenuEntry } from "@/components/ContextMenu";
import DialogCloseButton from "@/components/DialogCloseButton";
import DialogHeader from "@/components/DialogHeader";
import EmptyState from "@/components/EmptyState";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
import Tooltip from "@/components/Tooltip";

const THUMBNAIL_MAX_PX = 160;
const THUMBNAIL_CACHE_LIMIT = 256;
const GROUP_ROW_HEIGHT = 56;
const MEMBER_ROW_HEIGHT = 64;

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

function DuplicateThumbnail({
  member,
  size = 20,
  className,
}: {
  member: DuplicateMember;
  size?: number;
  className?: string;
}) {
  const isImage = member.file_type === "image";
  const [url, setUrl] = useState<string | null>(() =>
    member.path_b64 ? (thumbnailCache.get(member.path_b64) ?? null) : null,
  );
  const [failed, setFailed] = useState(false);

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
          loading="lazy"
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
  index: number;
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
          <span className="duplicate-member-figures">
            <strong>{formatBytes(member.allocated, locale)}</strong>
            <small>{relative}</small>
          </span>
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
              <Button
                type="button"
                size="sm"
                variant="subtle"
                icon={<ColumnsIcon size={13} />}
                onClick={() => onCompare(group.group_id, member.node_id)}
              >
                {t("cleanup.compareCopies")}
              </Button>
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
      <span className="cleanup-item-icon">
        {similarity === null ? (
          <CopyIcon size={15} />
        ) : (
          <ImagesIcon size={15} />
        )}
      </span>
      <span className="cleanup-item-copy">
        <span className="cleanup-item-title">
          <span className="cleanup-item-name" dir="auto">
            {kept?.name ?? t("cleanup.catDuplicates")}
          </span>
          <span className="cleanup-item-tag">
            {t("cleanup.groupCopies", { count: copies })}
          </span>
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
      <span className="cleanup-item-figures">
        <strong>{formatBytes(group.reclaimable_bytes, locale)}</strong>
        <small>{t("cleanup.reclaimableLabel")}</small>
      </span>
      <CaretDownIcon
        size={15}
        className={cn("cleanup-group-chevron", expanded && "is-open")}
      />
    </button>
  );
});

function CompareFact({
  label,
  children,
  ltr = false,
}: {
  label: string;
  children: ReactNode;
  ltr?: boolean;
}) {
  return (
    <div className="duplicate-compare-fact">
      <dt>{label}</dt>
      <dd dir={ltr ? "ltr" : undefined}>{children}</dd>
    </div>
  );
}

function CompareSide({
  label,
  member,
  locale,
  tone,
  revealLabel,
  onReveal,
  onPreview,
}: {
  label: string;
  member: DuplicateMember;
  locale: string;
  tone: "kept" | "candidate";
  revealLabel: string;
  onReveal: (path: string) => void;
  onPreview: (member: DuplicateMember) => void;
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
      <dl className="duplicate-compare-facts">
        {member.dimensions ? (
          <CompareFact label={t("cleanup.compareDimensions")} ltr>
            {`${member.dimensions[0]}×${member.dimensions[1]}`}
          </CompareFact>
        ) : null}
        <CompareFact label={t("cleanup.compareSize")}>
          {formatBytes(member.allocated, locale)}
        </CompareFact>
        <CompareFact label={t("cleanup.compareModified")}>
          {modified}
        </CompareFact>
        <CompareFact label={t("cleanup.comparePath")} ltr>
          <span className="duplicate-compare-path">{member.path}</span>
        </CompareFact>
      </dl>
      <div className="duplicate-compare-actions">
        {canQuickLook() ? (
          <Button
            type="button"
            size="sm"
            variant="subtle"
            icon={<EyeIcon size={13} />}
            onClick={() => onPreview(member)}
          >
            {t("common.quickLook")}
          </Button>
        ) : null}
        <Button
          type="button"
          size="sm"
          variant="subtle"
          icon={<FolderOpenIcon size={13} />}
          onClick={() => onReveal(member.path)}
        >
          {revealLabel}
        </Button>
      </div>
    </section>
  );
}

function DuplicateCompareDialog({
  group,
  candidate,
  locale,
  revealLabel,
  onReveal,
  onClose,
}: {
  group: DuplicateGroupDetail;
  candidate: DuplicateMember;
  locale: string;
  revealLabel: string;
  onReveal: (path: string) => void;
  onClose: () => void;
}) {
  const { t } = useTranslation();
  const toast = useAppStore((state) => state.toast);
  const returnFocus = useReturnFocus();
  const kept = keptMember(group);
  const similarity = groupSimilarity(group);
  if (!kept) return null;
  const delta = candidate.allocated - kept.allocated;

  const preview = (member: DuplicateMember) => {
    const index = member.node_id === kept.node_id ? 0 : 1;
    void previewPaths([kept.path, candidate.path], index).catch((error) =>
      toast({
        title: t("errors.generic"),
        message: errorMessage(error),
        tone: "danger",
      }),
    );
  };

  return (
    <Dialog.Root
      open
      onOpenChange={(open) => {
        if (!open) onClose();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content duplicate-compare-dialog"
          {...returnFocus}
        >
          <DialogHeader
            title={t("cleanup.compareTitle")}
            description={
              similarity === null
                ? t("cleanup.compareSubtitle")
                : t("cleanup.similarCaution")
            }
            actions={<DialogCloseButton />}
          />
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
              />
              <CompareSide
                label={t("cleanup.compareCandidate")}
                member={candidate}
                locale={locale}
                tone="candidate"
                revealLabel={revealLabel}
                onReveal={onReveal}
                onPreview={preview}
              />
            </div>
            <p className="duplicate-compare-delta">
              <span>
                <CalendarDotsIcon size={13} aria-hidden="true" />
                {t("cleanup.compareSizeDelta")}
              </span>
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
          <div className="dialog-actions">
            <Dialog.Close asChild>
              <Button type="button" variant="primary">
                {t("cleanup.done")}
              </Button>
            </Dialog.Close>
          </div>
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

type DuplicateListRow =
  | { kind: "group"; group: DuplicateGroupDetail }
  | { kind: "member"; group: DuplicateGroupDetail; member: DuplicateMember };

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

  const rows = useMemo(() => {
    const next: DuplicateListRow[] = [];
    for (const group of groups) {
      next.push({ kind: "group", group });
      if (!expandedGroups.has(group.group_id)) continue;
      for (const member of group.members) {
        next.push({ kind: "member", group, member });
      }
    }
    return next;
  }, [groups, expandedGroups]);

  const { containerRef, onKeyDown } = useListNavigation<HTMLDivElement>({
    itemSelector: ".cleanup-row-button",
    count: rows.length,
    onActivate: (index) => scrollToIndex.current(index),
  });

  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: rows.length,
    getScrollElement: () => containerRef.current,
    estimateSize: (index) =>
      rows[index]?.kind === "member" ? MEMBER_ROW_HEIGHT : GROUP_ROW_HEIGHT,
    overscan: 8,
    getItemKey: (index) => {
      const row = rows[index];
      if (!row) return index;
      return row.kind === "group"
        ? `group-${row.group.group_id}`
        : `member-${row.member.node_id}`;
    },
  });

  useEffect(() => {
    scrollToIndex.current = (index) =>
      virtualizer.scrollToIndex(index, { align: "auto" });
  }, [virtualizer]);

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
          const entry = rows[row.index];
          if (!entry) return null;
          const selectedCount =
            entry.kind === "group"
              ? entry.group.members.filter((member) =>
                  selected.has(member.node_id),
                ).length
              : 0;
          return (
            <div
              key={row.key}
              className="cleanup-item-slot"
              role="listitem"
              aria-posinset={row.index + 1}
              aria-setsize={rows.length}
              style={{ transform: `translateY(${row.start}px)` }}
            >
              {entry.kind === "group" ? (
                <DuplicateGroupRow
                  group={entry.group}
                  index={row.index}
                  expanded={expandedGroups.has(entry.group.group_id)}
                  selectedCount={selectedCount}
                  locale={locale}
                  onToggleGroup={onToggleGroup}
                />
              ) : (
                <DuplicateMemberRow
                  group={entry.group}
                  member={entry.member}
                  index={row.index}
                  checked={selected.has(entry.member.node_id)}
                  locale={locale}
                  onToggle={onToggleMember}
                  onKeep={onKeep}
                  onCompare={(groupId, nodeId) =>
                    setCompare({ groupId, nodeId })
                  }
                  menuItems={menuItems}
                />
              )}
            </div>
          );
        })}
      </div>
      {groups.length === 0 && loading ? (
        <div className="cleanup-loading duplicate-list-loading" role="status">
          <Spinner size={16} />
          {t("cleanup.duplicatesScanning")}
        </div>
      ) : groups.length === 0 ? (
        <EmptyState
          className="cleanup-empty-state"
          icon={MagnifyingGlassIcon}
          title={emptyLabel ?? t("cleanup.noItems")}
          action={emptyAction}
        />
      ) : null}
      {truncated ? (
        <div className="empty-inline">{t("cleanup.truncated")}</div>
      ) : null}
      {compareGroup && compareCandidate ? (
        <DuplicateCompareDialog
          group={compareGroup}
          candidate={compareCandidate}
          locale={locale}
          revealLabel={revealLabel}
          onReveal={onReveal}
          onClose={() => setCompare(null)}
        />
      ) : null}
    </div>
  );
}
