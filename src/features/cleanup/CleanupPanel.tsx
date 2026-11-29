import {
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
} from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  ArrowClockwiseIcon,
  ArrowSquareOutIcon,
  CheckIcon,
  ClockCounterClockwiseIcon,
  DownloadSimpleIcon,
  FolderOpenIcon,
  GearSixIcon,
  SlidersHorizontalIcon,
  WarningIcon,
  XIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api, onDuplicatesProgress } from "@/lib/api";
import { isInBackground, signalBackgroundCompletion } from "@/lib/window";
import { errorMessage } from "@/lib/errors";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  ltr,
  pluralize,
} from "@/lib/format";
import { cleanupCategoryKey, cleanupDefinitionKey } from "@/lib/cleanupLabels";
import { copyPath } from "@/lib/clipboard";
import { categoryIcon } from "./categoryIcons";
import type { ContextMenuEntry } from "@/components/ContextMenu";
import { confirmDestructive } from "@/lib/confirm";
import { useRevealLabel } from "@/lib/useNativeLabels";
import EmptyState from "@/components/EmptyState";
import SearchField from "@/components/SearchField";
import SelectionBar from "@/components/SelectionBar";
import Notice from "@/components/Notice";
import Tag from "@/components/Tag";
import { isEditableTarget, isModalOpen, matchesModifier } from "@/lib/platform";
import { useAppStore } from "@/lib/store";
import { useHeldValue } from "@/lib/useHeldValue";
import { useReducedMotion } from "@/lib/useReducedMotion";
import BrandIllustration from "@/components/BrandIllustration";
import CleanupItemList, { type CleanupListRow } from "./CleanupItemList";
import CleanupHistory from "./CleanupHistory";
import DuplicateGroupList, {
  applyKeptChoice,
  groupSimilarity,
  keptMember,
} from "./DuplicateGroupRow";
import { TrashBrowserSection } from "./ProCleanupViews";
import ExportDialog from "@/components/ExportDialog";
import Select from "@/components/Select";
import type {
  CategorySummary,
  CleanupCategory,
  CleanupItem,
  CleanupPlan,
  CleanupResult,
  DuplicateGroupDetail,
  DuplicateKeepRule,
  DuplicateMember,
  DuplicateProgressEvent,
  DuplicateScanResult,
  FileType,
  PerceptualHashAlgorithm,
  SimilarMediaOptions,
} from "@/lib/types";

import Button from "@/components/Button";
import Switch from "@/components/Switch";
import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";
import Spinner from "@/components/Spinner";
import DialogCloseButton from "@/components/DialogCloseButton";
import Tooltip from "@/components/Tooltip";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
import SegmentedControl from "@/components/SegmentedControl";
import InlineLoading from "@/components/InlineLoading";
import ProgressBar from "@/components/ProgressBar";
import Rail, { RailHead } from "@/components/Rail";
import {
  DeleteModeField,
  ReviewLedger,
  ReviewList,
  ReviewPath,
  ReviewRow,
  ReviewWarning,
} from "@/components/Review";
import RowMark from "@/components/RowMark";
import Toolbar from "@/components/Toolbar";
interface Props {
  scanId: string;
  embedded?: boolean;
}

const categoryOrder: CleanupCategory[] = [
  "caches",
  "logs",
  "developer_artifacts",
  "ai_tools",
  "app_leftovers",
  "system_data",
  "installers",
  "temp",
  "old_downloads",
  "old_files",
  "duplicates",
  "structural",
  "large_files",
  "trash",
];

const NO_ITEMS: CleanupItem[] = [];

interface DuplicateGroup {
  key: number;
  kept: CleanupItem;
  extras: CleanupItem[];
  copies: number;
}

type CleanupTypeFilter = "all" | "video" | "image" | "other";

const typeFilterOrder: CleanupTypeFilter[] = ["all", "video", "image", "other"];

const typeFilterKey: Record<CleanupTypeFilter, string> = {
  all: "filterAll",
  video: "filterVideos",
  image: "filterImages",
  other: "filterOther",
};

function matchesTypeFilter(
  fileType: FileType,
  filter: CleanupTypeFilter,
): boolean {
  if (filter === "all") return true;
  if (filter === "video") return fileType === "video";
  if (filter === "image") return fileType === "image";
  return fileType !== "video" && fileType !== "image";
}

function matchesSearch(query: string, values: string[]): boolean {
  return !query || values.some((value) => value.toLowerCase().includes(query));
}

function useAnimatedNumber(
  target: number,
  active: boolean,
  reducedMotion: boolean,
): number {
  const [value, setValue] = useState(target);
  useEffect(() => {
    if (!active || reducedMotion || target <= 0) {
      setValue(target);
      return;
    }
    let frame = 0;
    const start = performance.now();
    const duration = 620;
    const step = (now: number) => {
      const progress = Math.min(1, (now - start) / duration);
      const eased = 1 - (1 - progress) ** 3;
      setValue(Math.round(target * eased));
      if (progress < 1) frame = requestAnimationFrame(step);
    };
    setValue(0);
    frame = requestAnimationFrame(step);
    return () => cancelAnimationFrame(frame);
  }, [active, reducedMotion, target]);
  return value;
}

function AnimatedFreedBytes({
  bytes,
  active,
  reducedMotion,
  locale,
}: {
  bytes: number;
  active: boolean;
  reducedMotion: boolean;
  locale: string;
}) {
  const value = useAnimatedNumber(bytes, active, reducedMotion);
  return <p className="result-figure">{formatBytes(value, locale)}</p>;
}

const REVIEW_VIRTUALIZE_THRESHOLD = 80;
const REVIEW_ROW_HEIGHT = 34;

function CleanupReviewList({
  items,
  selectedById,
  locale,
}: {
  items: CleanupPlan["items"];
  selectedById: ReadonlyMap<number, CleanupItem>;
  locale: string;
}) {
  const { t } = useTranslation();
  const scrollRef = useRef<HTMLDivElement>(null);
  const virtualize = items.length > REVIEW_VIRTUALIZE_THRESHOLD;
  // eslint-disable-next-line react-hooks/incompatible-library
  const virtualizer = useVirtualizer({
    count: virtualize ? items.length : 0,
    getScrollElement: () => scrollRef.current,
    estimateSize: () => REVIEW_ROW_HEIGHT,
    overscan: 10,
  });

  const renderRow = (
    item: CleanupPlan["items"][number],
    style?: CSSProperties,
  ) => {
    const duplicate = selectedById.get(item.node_id)?.duplicate;
    return (
      <ReviewRow
        key={item.node_id}
        style={style}
        safety={item.safety}
        path={
          <ReviewPath
            path={item.path}
            hint={
              duplicate && !duplicate.kept
                ? t("cleanup.duplicateKept", { name: duplicate.kept_name })
                : undefined
            }
          />
        }
        tag={
          duplicate ? (
            <Tooltip
              hint={
                duplicate.kept ? t("cleanup.duplicateOriginalNote") : undefined
              }
            >
              <span
                className={cn("cleanup-item-tag", duplicate.kept && "kept")}
              >
                {t(
                  duplicate.kept
                    ? "cleanup.duplicateOriginalBadge"
                    : "cleanup.duplicateExtraBadge",
                )}
              </span>
            </Tooltip>
          ) : undefined
        }
        size={formatBytes(item.allocated, locale)}
      />
    );
  };

  if (!virtualize) {
    return <ReviewList>{items.map((item) => renderRow(item))}</ReviewList>;
  }

  return (
    <ReviewList ref={scrollRef}>
      <div
        style={{
          position: "relative",
          blockSize: virtualizer.getTotalSize(),
        }}
      >
        {virtualizer.getVirtualItems().map((slot) => {
          const item = items[slot.index];
          if (!item) return null;
          return renderRow(item, {
            position: "absolute",
            insetInline: 0,
            insetBlockStart: 0,
            transform: `translateY(${slot.start}px)`,
          });
        })}
      </div>
    </ReviewList>
  );
}

export default function CleanupPanel({ scanId, embedded = false }: Props) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const revealLabel = useRevealLabel();
  const platform = useAppStore((state) => state.platform);
  const defaultDeleteMode = useAppStore((state) => state.deleteMode);
  const toast = useAppStore((state) => state.toast);
  const queryClient = useQueryClient();
  const [category, setCategory] = useState<CleanupCategory | null>(null);
  const [selected, setSelected] = useState<Set<number>>(new Set());
  const [expandedGroups, setExpandedGroups] = useState<Set<number>>(new Set());
  const [typeFilter, setTypeFilter] = useState<CleanupTypeFilter>("all");
  const [search, setSearch] = useState("");
  const deferredSearch = useDeferredValue(search);
  const [reviewOpen, setReviewOpen] = useState(false);
  const [plan, setPlan] = useState<CleanupPlan | null>(null);
  const shownPlan = useHeldValue(reviewOpen, plan);
  const [mode, setMode] = useState<"trash" | "permanent">(defaultDeleteMode);
  const [result, setResult] = useState<CleanupResult | null>(null);
  const [resultOpen, setResultOpen] = useState(false);
  const [resultBeforeBytes, setResultBeforeBytes] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [rulesOpen, setRulesOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [ignoredPaths, setIgnoredPaths] = useState<Set<string>>(new Set());
  const [keepRule, setKeepRule] = useState<DuplicateKeepRule>("oldest");
  const [preferFolder, setPreferFolder] = useState<string | null>(null);
  const [includeSimilar, setIncludeSimilar] = useState(false);
  const [similarOptions, setSimilarOptions] = useState<SimilarMediaOptions>({
    threshold_pct: 90,
    algorithm: "d_hash",
    include_video: false,
    include_audio: false,
  });
  const [zeroLossBusy, setZeroLossBusy] = useState(false);
  const [duplicateData, setDuplicateData] =
    useState<DuplicateScanResult | null>(null);
  const [duplicateBusy, setDuplicateBusy] = useState<"scan" | "rule" | null>(
    null,
  );
  const [duplicateError, setDuplicateError] = useState<string | null>(null);
  const [cancelingDuplicates, setCancelingDuplicates] = useState(false);
  const [duplicateEpoch, setDuplicateEpoch] = useState(0);
  const [duplicatesRequested, setDuplicatesRequested] = useState(false);
  const [duplicateProgress, setDuplicateProgress] =
    useState<DuplicateProgressEvent | null>(null);
  const adoptedCachedDuplicates = useRef<string | null>(null);
  const duplicateRun = useRef(0);
  const cancelingDuplicateScan = useRef(false);
  const seededDuplicates = useRef(false);
  const initialDuplicateScan = useRef<string | null>(null);
  const effectiveDuplicateRef = useRef<DuplicateScanResult | null>(null);
  const reducedMotion = useReducedMotion();

  const cleanup = useQuery({
    queryKey: ["cleanupScan", scanId],
    queryFn: () => api.cleanupScan(scanId),
    enabled: Boolean(scanId),
    staleTime: 60_000,
  });
  const activity = useQuery({
    queryKey: ["cleanupActivity"],
    queryFn: api.cleanupActivity,
  });
  const settingsQuery = useQuery({
    queryKey: ["settings"],
    queryFn: api.settingsGet,
    enabled: rulesOpen || category === "duplicates",
  });
  const trashInfo = useQuery({
    queryKey: ["trashInfo"],
    queryFn: api.trashInfo,
    enabled: category === "trash",
  });
  const trashBrowsable =
    category === "trash" && Boolean(trashInfo.data?.supported);
  const rawItems = cleanup.data?.items ?? NO_ITEMS;
  const items = useMemo(
    () =>
      ignoredPaths.size === 0
        ? rawItems
        : rawItems.filter((item) => !ignoredPaths.has(item.path)),
    [ignoredPaths, rawItems],
  );
  const initializedScan = useRef<string | null>(null);

  useEffect(() => {
    const data = cleanup.data;
    if (!data || initializedScan.current === data.scan_id) return;
    initializedScan.current = data.scan_id;
    setSelected(new Set());
    const available = new Set(data.categories.map((entry) => entry.category));
    setCategory(
      categoryOrder.find((value) => available.has(value)) ??
        data.categories[0]?.category ??
        null,
    );
  }, [cleanup.data]);

  const duplicateExtraCount = useMemo(
    () =>
      (duplicateData?.groups ?? []).reduce(
        (count, group) =>
          count + group.members.filter((member) => !member.kept).length,
        0,
      ),
    [duplicateData],
  );
  const summaries = useMemo(() => {
    const map = new Map<CleanupCategory, CategorySummary>();
    for (const summary of cleanup.data?.categories ?? [])
      map.set(summary.category, summary);
    if (!map.has("duplicates")) {
      map.set("duplicates", {
        category: "duplicates",
        label: "",
        count: duplicateExtraCount,
        bytes: duplicateData?.reclaimed_bytes ?? 0,
        safe_bytes: 0,
      });
    }
    return map;
  }, [cleanup.data, duplicateData?.reclaimed_bytes, duplicateExtraCount]);

  // The backend lists only the redundant copies. Surface the copy it keeps as
  // a selectable row too, so a group can be reviewed as a whole and the user
  // can still decide to remove that copy as well.
  const keptCopies = useMemo(() => {
    const map = new Map<number, CleanupItem>();
    for (const item of items) {
      const duplicate = item.duplicate;
      if (!duplicate || map.has(duplicate.kept_node_id)) continue;
      map.set(duplicate.kept_node_id, {
        node_id: duplicate.kept_node_id,
        scan_id: item.scan_id,
        category: "duplicates",
        safety: "review",
        name: duplicate.kept_name,
        path: duplicate.kept_path,
        path_b64: "",
        size: duplicate.kept_allocated,
        allocated: duplicate.kept_allocated,
        mtime: duplicate.kept_mtime,
        is_dir: false,
        file_type: duplicate.kept_file_type,
        reason: "",
        duplicate: { ...duplicate, kept: true },
      });
    }
    return map;
  }, [items]);

  const duplicateGroups = useMemo(() => {
    const groups = new Map<number, DuplicateGroup>();
    for (const extra of items) {
      if (extra.category !== "duplicates") continue;
      const duplicate = extra.duplicate;
      if (!duplicate) continue;
      const existing = groups.get(duplicate.kept_node_id);
      if (existing) {
        existing.extras.push(extra);
        continue;
      }
      const kept = keptCopies.get(duplicate.kept_node_id);
      if (!kept) continue;
      groups.set(duplicate.kept_node_id, {
        key: duplicate.kept_node_id,
        kept,
        extras: [extra],
        copies: duplicate.copies,
      });
    }
    return [...groups.values()];
  }, [items, keptCopies]);

  const fallbackDuplicateResult = useMemo<DuplicateScanResult | null>(() => {
    if (duplicateGroups.length === 0) return null;
    const groups: DuplicateGroupDetail[] = duplicateGroups.map((group) => ({
      group_id: group.key,
      match_kind: { exact_bytes: null },
      reclaimable_bytes: group.extras.reduce(
        (sum, extra) => sum + extra.allocated,
        0,
      ),
      members: [
        {
          node_id: group.kept.node_id,
          path: group.kept.path,
          path_b64: group.kept.path_b64,
          name: group.kept.name,
          allocated: group.kept.allocated,
          mtime: group.kept.mtime,
          file_type: group.kept.file_type,
          dimensions: null,
          kept: true,
        },
        ...group.extras.map((extra) => ({
          node_id: extra.node_id,
          path: extra.path,
          path_b64: extra.path_b64,
          name: extra.name,
          allocated: extra.allocated,
          mtime: extra.mtime,
          file_type: extra.file_type,
          dimensions: null,
          kept: false,
        })),
      ],
    }));
    return {
      scan_id: scanId,
      groups,
      reclaimed_bytes: groups.reduce(
        (sum, group) => sum + group.reclaimable_bytes,
        0,
      ),
      hashed_files: 0,
      truncated: Boolean(cleanup.data?.duplicates_truncated),
      similar: {
        enabled: false,
        truncated: false,
        canceled: false,
        scanned_images: 0,
        duration_ms: 0,
      },
      duration_ms: 0,
    };
  }, [cleanup.data?.duplicates_truncated, duplicateGroups, scanId]);

  const effectiveDuplicateResult = duplicateData ?? fallbackDuplicateResult;
  useEffect(() => {
    effectiveDuplicateRef.current = effectiveDuplicateResult;
  }, [effectiveDuplicateResult]);
  const duplicateGroupsForView = useMemo(
    () => effectiveDuplicateResult?.groups ?? [],
    [effectiveDuplicateResult],
  );

  const duplicateMemberItems = useMemo(() => {
    const map = new Map<number, CleanupItem>();
    const result = effectiveDuplicateResult;
    if (!result) return map;
    for (const group of result.groups) {
      const kept = keptMember(group);
      if (!kept) continue;
      for (const member of group.members) {
        map.set(member.node_id, {
          node_id: member.node_id,
          scan_id: result.scan_id,
          category: "duplicates",
          safety: "review",
          name: member.name,
          path: member.path,
          path_b64: member.path_b64,
          size: member.allocated,
          allocated: member.allocated,
          mtime: member.mtime,
          is_dir: false,
          file_type: member.file_type as FileType,
          reason: "",
          duplicate: {
            kept_name: kept.name,
            kept_path: kept.path,
            kept_node_id: kept.node_id,
            kept_allocated: kept.allocated,
            kept_mtime: kept.mtime,
            kept_file_type: kept.file_type as FileType,
            copies: group.members.length,
            kept: member.kept,
          },
        });
      }
    }
    return map;
  }, [effectiveDuplicateResult]);

  const allItems = useMemo(() => {
    const byId = new Map<number, CleanupItem>();
    for (const item of items) {
      if (item.category === "duplicates" && duplicateMemberItems.size > 0) {
        continue;
      }
      byId.set(item.node_id, item);
    }
    for (const [id, duplicate] of duplicateMemberItems) {
      byId.set(id, duplicate);
    }
    return [...byId.values()];
  }, [duplicateMemberItems, items]);

  const normalizedQuery = deferredSearch.trim().toLowerCase();

  const visibleDuplicateGroups = useMemo(() => {
    if (category !== "duplicates") return [];
    return duplicateGroupsForView.filter((group) => {
      const kept = keptMember(group);
      return (
        Boolean(kept) &&
        matchesTypeFilter(kept!.file_type as FileType, typeFilter) &&
        matchesSearch(normalizedQuery, [
          ...group.members.flatMap((member) => [member.name, member.path]),
        ])
      );
    });
  }, [category, duplicateGroupsForView, typeFilter, normalizedQuery]);

  const categoryItems = useMemo(
    () =>
      category ? items.filter((item) => item.category === category) : items,
    [items, category],
  );
  const typeCounts = useMemo(() => {
    const counts = { video: 0, image: 0, other: 0 };
    const fileTypes =
      category === "duplicates"
        ? duplicateGroupsForView.map(
            (group) => keptMember(group)?.file_type ?? "other",
          )
        : categoryItems.map((item) => item.file_type);
    for (const fileType of fileTypes) {
      if (fileType === "video") counts.video += 1;
      else if (fileType === "image") counts.image += 1;
      else counts.other += 1;
    }
    return counts;
  }, [category, categoryItems, duplicateGroupsForView]);
  const presentTypes = typeFilterOrder.filter(
    (value) => value !== "all" && typeCounts[value] > 0,
  );
  const typeFilterChoices: CleanupTypeFilter[] =
    presentTypes.length > 1 ? ["all", ...presentTypes] : [];
  const typeFilterAvailable =
    typeFilter === "all" || typeCounts[typeFilter] > 0;

  useEffect(() => {
    if (!typeFilterAvailable) setTypeFilter("all");
  }, [typeFilterAvailable]);
  const visibleItems = useMemo(
    () =>
      categoryItems.filter(
        (item) =>
          matchesTypeFilter(item.file_type, typeFilter) &&
          matchesSearch(normalizedQuery, [item.name, item.path]),
      ),
    [categoryItems, typeFilter, normalizedQuery],
  );

  const rows = useMemo<CleanupListRow[]>(
    () => visibleItems.map((item) => ({ kind: "item", item })),
    [visibleItems],
  );

  const duplicateItemForMember = useCallback(
    (member: DuplicateMember) => duplicateMemberItems.get(member.node_id),
    [duplicateMemberItems],
  );
  const visibleDuplicateExtras = useMemo(
    () =>
      visibleDuplicateGroups.flatMap((group) =>
        group.members
          .filter((member) => !member.kept)
          .map(duplicateItemForMember)
          .filter((item): item is CleanupItem => Boolean(item)),
      ),
    [duplicateItemForMember, visibleDuplicateGroups],
  );
  const visibleDuplicateSelectable = useMemo(
    () =>
      visibleDuplicateGroups.flatMap((group) =>
        group.members
          .map(duplicateItemForMember)
          .filter((item): item is CleanupItem => Boolean(item)),
      ),
    [duplicateItemForMember, visibleDuplicateGroups],
  );
  const visibleExtras =
    category === "duplicates" ? visibleDuplicateExtras : visibleItems;
  const visibleSelectable =
    category === "duplicates" ? visibleDuplicateSelectable : visibleItems;
  const visibleSelectedCount = useMemo(
    () =>
      visibleSelectable.reduce(
        (count, item) => (selected.has(item.node_id) ? count + 1 : count),
        0,
      ),
    [visibleSelectable, selected],
  );
  const visibleKept =
    category === "duplicates" ? visibleDuplicateGroups.length : 0;
  const visibleSafeCount = useMemo(
    () => visibleExtras.filter((item) => item.safety === "safe").length,
    [visibleExtras],
  );
  const allDuplicateExtras = useMemo(
    () =>
      duplicateGroupsForView.flatMap((group) =>
        group.members
          .filter((member) => !member.kept)
          .map((member) => member.node_id),
      ),
    [duplicateGroupsForView],
  );
  const allDuplicateMemberIds = useMemo(
    () =>
      duplicateGroupsForView.flatMap((group) =>
        group.members.map((member) => member.node_id),
      ),
    [duplicateGroupsForView],
  );
  const duplicateSelectionCount = useMemo(
    () =>
      allDuplicateMemberIds.reduce(
        (count, id) => (selected.has(id) ? count + 1 : count),
        0,
      ),
    [allDuplicateMemberIds, selected],
  );
  const allExtrasSelected = useMemo(
    () =>
      allDuplicateExtras.length > 0 &&
      allDuplicateExtras.every((id) => selected.has(id)),
    [allDuplicateExtras, selected],
  );
  const selectTargetIds = useMemo(() => {
    if (category === "duplicates") {
      return visibleDuplicateExtras.map((item) => item.node_id);
    }
    if (visibleSafeCount > 0) {
      return visibleExtras
        .filter((item) => item.safety === "safe")
        .map((item) => item.node_id);
    }
    return visibleItems
      .filter((item) => !item.duplicate?.kept && item.safety !== "risky")
      .map((item) => item.node_id);
  }, [
    category,
    visibleDuplicateExtras,
    visibleExtras,
    visibleSafeCount,
    visibleItems,
  ]);
  const allTargetsSelected = useMemo(
    () =>
      selectTargetIds.length > 0 &&
      selectTargetIds.every((id) => selected.has(id)),
    [selectTargetIds, selected],
  );
  const hasCategoryItems =
    category === "duplicates"
      ? duplicateGroupsForView.length > 0
      : categoryItems.length > 0;
  const listFiltered = typeFilter !== "all" || normalizedQuery !== "";
  const selectedItems = useMemo(
    () => allItems.filter((item) => selected.has(item.node_id)),
    [allItems, selected],
  );
  const selectedBytes = useMemo(
    () => selectedItems.reduce((sum, item) => sum + item.allocated, 0),
    [selectedItems],
  );
  const selectedBytesByCategory = useMemo(() => {
    const map = new Map<CleanupCategory, number>();
    for (const item of allItems) {
      if (!selected.has(item.node_id)) continue;
      map.set(item.category, (map.get(item.category) ?? 0) + item.allocated);
    }
    return map;
  }, [allItems, selected]);
  const hasLeftovers = useMemo(
    () => selectedItems.some((item) => item.category === "app_leftovers"),
    [selectedItems],
  );
  const visibleBytes = useMemo(
    () => visibleExtras.reduce((sum, item) => sum + item.allocated, 0),
    [visibleExtras],
  );
  const totalBytes = useMemo(
    () => items.reduce((sum, item) => sum + item.allocated, 0),
    [items],
  );
  const selectedById = useMemo(
    () => new Map(selectedItems.map((item) => [item.node_id, item])),
    [selectedItems],
  );
  const duplicatesTruncated = Boolean(
    cleanup.data?.duplicates_truncated || duplicateData?.truncated,
  );
  const similarSummary = duplicateData?.similar ?? null;
  const duplicateConflicts = useMemo(() => {
    const selectedPaths = new Set(selectedItems.map((item) => item.path));
    const kept = new Set<string>();
    for (const item of selectedItems) {
      if (
        item.duplicate &&
        !item.duplicate.kept &&
        selectedPaths.has(item.duplicate.kept_path)
      ) {
        kept.add(item.duplicate.kept_path);
      }
    }
    return kept.size;
  }, [selectedItems]);

  const toggleGroup = useCallback((key: number) => {
    setExpandedGroups((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
      return next;
    });
  }, []);

  const toggle = useCallback((id: number) => {
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const fail = useCallback((err: unknown) => {
    const message = errorMessage(err);
    setError(message);
  }, []);

  const reveal = useCallback(
    (path: string) => {
      void api.revealPath(path).catch(fail);
    },
    [fail],
  );

  // Trashed bytes are still on disk: the result points at the Trash instead of
  // claiming the space back.
  const showTrash = useCallback(() => {
    void api.openTrash().catch((err: unknown) => {
      toast({
        title: t("errors.generic"),
        message: errorMessage(err),
        tone: "danger",
      });
    });
  }, [t, toast]);

  const ignorePath = useMutation({
    mutationFn: (path: string) => api.cleanupIgnoreAdd(path),
    onMutate: (path) => {
      setIgnoredPaths((current) => {
        const next = new Set(current);
        next.add(path);
        return next;
      });
    },
    onSuccess: (_settings, path) => {
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupSummary"] });
      void queryClient.invalidateQueries({ queryKey: ["settings"] });
      toast({
        title: t("cleanup.ignoredToast"),
        message: path,
        tone: "neutral",
        action: {
          label: t("cleanup.undo"),
          onClick: () => {
            setIgnoredPaths((current) => {
              const next = new Set(current);
              next.delete(path);
              return next;
            });
            void api.cleanupIgnoreRemove(path).then(() => {
              void queryClient.invalidateQueries({
                queryKey: ["cleanupScan", scanId],
              });
              void queryClient.invalidateQueries({ queryKey: ["settings"] });
            });
          },
        },
      });
    },
    onError: (err, path) => {
      setIgnoredPaths((current) => {
        const next = new Set(current);
        next.delete(path);
        return next;
      });
      fail(err);
    },
  });

  const saveThresholds = useMutation({
    mutationFn: async (patch: {
      cleanup_large_file_mb?: number;
      cleanup_old_file_days?: number;
      cleanup_old_download_days?: number;
    }) => {
      const current = settingsQuery.data ?? (await api.settingsGet());
      return api.settingsSet({ ...current, ...patch });
    },
    onSuccess: (next) => {
      queryClient.setQueryData(["settings"], next);
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupSummary"] });
    },
    onError: fail,
  });

  const saveDuplicateSettings = useMutation({
    mutationFn: async (patch: {
      duplicate_keep_rule?: DuplicateKeepRule;
      similar_media_enabled?: boolean;
    }) => {
      const current = settingsQuery.data ?? (await api.settingsGet());
      return api.settingsSet({ ...current, ...patch });
    },
    onSuccess: (next) => {
      queryClient.setQueryData(["settings"], next);
    },
    onError: fail,
  });

  const adoptDuplicateResult = useCallback((next: DuplicateScanResult) => {
    const previous = effectiveDuplicateRef.current;
    const idsOf = (value: DuplicateScanResult | null) =>
      new Set(
        value?.groups.flatMap((group) =>
          group.members.map((member) => member.node_id),
        ) ?? [],
      );
    const previousIds = idsOf(previous);
    const nextIds = idsOf(next);
    const previousKept = new Set(
      previous?.groups.flatMap((group) =>
        group.members
          .filter((member) => member.kept)
          .map((member) => member.node_id),
      ) ?? [],
    );
    const nextKept = next.groups.flatMap((group) =>
      group.members
        .filter((member) => member.kept)
        .map((member) => member.node_id),
    );
    setSelected((current) => {
      let changed = false;
      const selection = new Set(current);
      for (const id of nextKept) {
        if (previousKept.has(id)) continue;
        if (selection.delete(id)) changed = true;
      }
      for (const id of previousIds) {
        if (nextIds.has(id)) continue;
        if (selection.delete(id)) changed = true;
      }
      return changed ? selection : current;
    });
    setDuplicateData(next);
    setDuplicateError(null);
  }, []);

  const runDuplicateScan = useCallback(
    async (
      similar: boolean,
      rule: DuplicateKeepRule,
      prefer: string | null,
      optionsOverride?: SimilarMediaOptions,
    ) => {
      const run = ++duplicateRun.current;
      cancelingDuplicateScan.current = false;
      setCancelingDuplicates(false);
      setDuplicatesRequested(true);
      setDuplicateProgress(null);
      setDuplicateBusy("scan");
      setDuplicateError(null);
      try {
        const result = optionsOverride
          ? await api.duplicatesScan(
              scanId,
              similar,
              rule,
              prefer,
              optionsOverride,
            )
          : await api.duplicatesScan(scanId, similar, rule, prefer);
        if (run !== duplicateRun.current) return;
        cancelingDuplicateScan.current = false;
        setCancelingDuplicates(false);
        adoptDuplicateResult(result);
        setDuplicateProgress(null);
        setDuplicateBusy(null);
      } catch (error) {
        if (run !== duplicateRun.current) return;
        const canceled = cancelingDuplicateScan.current;
        cancelingDuplicateScan.current = false;
        setCancelingDuplicates(false);
        setDuplicateProgress(null);
        setDuplicateBusy(null);
        if (!canceled) setDuplicateError(errorMessage(error));
      }
    },
    [adoptDuplicateResult, scanId],
  );

  const [optionsOpen, setOptionsOpen] = useState(false);
  const [draftSimilar, setDraftSimilar] = useState(false);
  const [draftOptions, setDraftOptions] =
    useState<SimilarMediaOptions>(similarOptions);

  const openSearchOptions = useCallback(() => {
    setDraftSimilar(includeSimilar);
    setDraftOptions(similarOptions);
    setOptionsOpen(true);
  }, [includeSimilar, similarOptions]);

  const selectedExactGroups = useMemo(() => {
    const groups = duplicateData?.groups ?? [];
    return groups
      .filter((group) => groupSimilarity(group) === null)
      .map((group) => {
        const kept = keptMember(group);
        const targets = group.members.filter(
          (member) => !member.kept && selected.has(member.node_id),
        );
        return kept && targets.length > 0 ? { kept, targets } : null;
      })
      .filter((entry): entry is NonNullable<typeof entry> => entry !== null);
  }, [duplicateData?.groups, selected]);

  const runZeroLossDedup = useCallback(async () => {
    if (selectedExactGroups.length === 0 || zeroLossBusy) return;
    const totalTargets = selectedExactGroups.reduce(
      (sum, entry) => sum + entry.targets.length,
      0,
    );
    const totalReclaim = selectedExactGroups.reduce(
      (sum, entry) =>
        sum + entry.targets.reduce((acc, m) => acc + m.allocated, 0),
      0,
    );
    const confirmed = await confirmDestructive({
      title: t("cleanup.zeroLossConfirmTitle"),
      message: t("cleanup.zeroLossConfirmBody", {
        count: formatCount(totalTargets, locale),
        size: formatBytes(totalReclaim, locale),
      }),
      okLabel: t("cleanup.zeroLossAction"),
      cancelLabel: t("common.cancel"),
      tone: "primary",
    });
    if (!confirmed) return;

    setZeroLossBusy(true);
    let replaced = 0;
    let bytesReclaimed = 0;
    let failed = 0;
    try {
      for (const entry of selectedExactGroups) {
        const res = await api.duplicatesDeduplicateZeroLoss(
          scanId,
          entry.kept.path_b64,
          entry.targets.map((m) => m.path_b64),
          "auto",
        );
        replaced += res.replaced;
        bytesReclaimed += res.bytes_reclaimed;
        failed += res.failed;
      }
      toast({
        title: t("cleanup.zeroLossDoneTitle"),
        message: t("cleanup.zeroLossDoneBody", {
          count: formatCount(replaced, locale),
          size: formatBytes(bytesReclaimed, locale),
        }),
        tone: failed > 0 ? "neutral" : "success",
      });
      setSelected(new Set());
      setDuplicateData(null);
      setDuplicateEpoch((v) => v + 1);
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
    } catch (err) {
      fail(err);
    } finally {
      setZeroLossBusy(false);
    }
  }, [
    fail,
    locale,
    queryClient,
    scanId,
    selectedExactGroups,
    t,
    toast,
    zeroLossBusy,
  ]);

  const applyDuplicateRule = useCallback(
    async (
      rule: DuplicateKeepRule,
      prefer: string | null,
      revertTo?: DuplicateKeepRule,
    ) => {
      const run = ++duplicateRun.current;
      setDuplicateBusy("rule");
      setDuplicateError(null);
      try {
        const result = await api.duplicatesApplyRule(scanId, rule, prefer);
        if (run !== duplicateRun.current) return;
        adoptDuplicateResult(result);
        setDuplicateBusy(null);
      } catch (error) {
        if (run !== duplicateRun.current) return;
        setDuplicateBusy(null);
        setDuplicateError(errorMessage(error));
        if (revertTo) setKeepRule(revertTo);
      }
    },
    [adoptDuplicateResult, scanId],
  );

  const keepDuplicateMember = useCallback(
    (groupId: number, nodeId: number) => {
      const current = effectiveDuplicateRef.current;
      if (!current || duplicateBusy) return;
      adoptDuplicateResult(applyKeptChoice(current, groupId, nodeId));
    },
    [adoptDuplicateResult, duplicateBusy],
  );

  const changeKeepRule = useCallback(
    (value: string) => {
      if (duplicateBusy) return;
      const rule = value as DuplicateKeepRule;
      if (rule === keepRule) return;
      const previous = keepRule;
      setKeepRule(rule);
      saveDuplicateSettings.mutate({ duplicate_keep_rule: rule });
      if (duplicateData) void applyDuplicateRule(rule, preferFolder, previous);
    },
    [
      applyDuplicateRule,
      duplicateBusy,
      duplicateData,
      keepRule,
      preferFolder,
      saveDuplicateSettings,
    ],
  );

  const choosePreferFolder = useCallback(async () => {
    try {
      const folder = await api.pickFolder(t("cleanup.preferFolderTitle"));
      if (!folder) return;
      setPreferFolder(folder);
      if (!duplicateBusy && duplicateData) {
        void applyDuplicateRule(keepRule, folder);
      }
    } catch (error) {
      setDuplicateError(errorMessage(error));
    }
  }, [applyDuplicateRule, duplicateBusy, duplicateData, keepRule, t]);

  const clearPreferFolder = useCallback(() => {
    if (duplicateBusy) return;
    setPreferFolder(null);
    if (duplicateData) void applyDuplicateRule(keepRule, null);
  }, [applyDuplicateRule, duplicateBusy, duplicateData, keepRule]);

  const applySearchOptions = useCallback(() => {
    setOptionsOpen(false);
    if (duplicateBusy) return;
    const similarChanged = draftSimilar !== includeSimilar;
    const optionsChanged =
      JSON.stringify(draftOptions) !== JSON.stringify(similarOptions);
    if (!similarChanged && !optionsChanged) return;
    setIncludeSimilar(draftSimilar);
    setSimilarOptions(draftOptions);
    if (similarChanged) {
      saveDuplicateSettings.mutate({ similar_media_enabled: draftSimilar });
    }
    if (duplicateData && (similarChanged || draftSimilar)) {
      void runDuplicateScan(
        draftSimilar,
        keepRule,
        preferFolder,
        draftSimilar ? draftOptions : undefined,
      );
    }
  }, [
    draftOptions,
    draftSimilar,
    duplicateBusy,
    duplicateData,
    includeSimilar,
    keepRule,
    preferFolder,
    runDuplicateScan,
    saveDuplicateSettings,
    similarOptions,
  ]);

  const cancelDuplicateScan = useCallback(() => {
    if (duplicateBusy !== "scan" || cancelingDuplicates) return;
    cancelingDuplicateScan.current = true;
    setCancelingDuplicates(true);
    void api.duplicatesCancel(scanId).catch((error) => {
      cancelingDuplicateScan.current = false;
      setCancelingDuplicates(false);
      setDuplicateError(errorMessage(error));
    });
  }, [cancelingDuplicates, duplicateBusy, scanId]);

  const selectAllDuplicateExtras = useCallback(() => {
    setSelected((current) => {
      const next = new Set(current);
      for (const id of allDuplicateExtras) next.add(id);
      return next;
    });
  }, [allDuplicateExtras]);

  const clearDuplicateSelection = useCallback(() => {
    setSelected((current) => {
      const next = new Set(current);
      for (const id of allDuplicateMemberIds) next.delete(id);
      return next;
    });
  }, [allDuplicateMemberIds]);

  useEffect(() => {
    const settings = settingsQuery.data;
    if (!settings || seededDuplicates.current) return;
    seededDuplicates.current = true;
    setKeepRule(settings.duplicate_keep_rule ?? "oldest");
    setIncludeSimilar(settings.similar_media_enabled ?? false);
  }, [settingsQuery.data]);

  const cachedDuplicates = useQuery({
    queryKey: ["duplicatesCached", scanId],
    queryFn: () => api.duplicatesCached(scanId),
    enabled: Boolean(scanId),
    staleTime: 0,
  });

  useEffect(() => {
    const cached = cachedDuplicates.data;
    if (!cached || adoptedCachedDuplicates.current === scanId) return;
    adoptedCachedDuplicates.current = scanId;
    if (duplicateData || duplicateBusy) return;
    setDuplicatesRequested(true);
    adoptDuplicateResult(cached);
  }, [
    adoptDuplicateResult,
    cachedDuplicates.data,
    duplicateBusy,
    duplicateData,
    scanId,
  ]);

  useEffect(() => {
    if (duplicateBusy !== "scan") return;
    let active = true;
    let stop: (() => void) | undefined;
    void onDuplicatesProgress((event) => {
      if (event.scan_id === scanId) setDuplicateProgress(event);
    })
      .then((unlisten) => {
        if (active) stop = unlisten;
        else unlisten();
      })
      .catch(() => {});
    return () => {
      active = false;
      stop?.();
    };
  }, [duplicateBusy, scanId]);

  const startDuplicateSearch = useCallback(() => {
    if (duplicateBusy) return;
    void runDuplicateScan(
      includeSimilar,
      keepRule,
      preferFolder,
      includeSimilar ? similarOptions : undefined,
    );
  }, [
    duplicateBusy,
    includeSimilar,
    keepRule,
    preferFolder,
    runDuplicateScan,
    similarOptions,
  ]);

  useEffect(() => {
    if (duplicateEpoch === 0 || !duplicatesRequested) return;
    if (category !== "duplicates" || !cleanup.data) return;
    const key = `${scanId}:${duplicateEpoch}`;
    if (initialDuplicateScan.current === key) return;
    initialDuplicateScan.current = key;
    void runDuplicateScan(includeSimilar, keepRule, preferFolder);
  }, [
    category,
    cleanup.data,
    duplicateEpoch,
    duplicatesRequested,
    includeSimilar,
    keepRule,
    preferFolder,
    runDuplicateScan,
    scanId,
  ]);

  const duplicateShare =
    duplicateProgress && duplicateProgress.total > 0
      ? duplicateProgress.done / duplicateProgress.total
      : 0;
  const duplicatePhaseLabel = cancelingDuplicates
    ? t("cleanup.cancelingDuplicates")
    : duplicateProgress?.phase === "similar"
      ? t("cleanup.duplicatesSimilarPhase")
      : t("cleanup.duplicatesScanning");

  const emptyTrash = useMutation({
    mutationFn: () => api.trashEmpty(true),
    onSuccess: (res) => {
      toast({
        title: t("cleanup.trashEmptiedTitle"),
        message: t("cleanup.trashEmptiedBody", {
          count: formatCount(res.removed, locale),
          size: formatBytes(res.bytes, locale),
        }),
        tone: "success",
      });
      void queryClient.invalidateQueries({ queryKey: ["trashInfo"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
    },
    onError: fail,
  });

  const requestEmptyTrash = async () => {
    if (emptyTrash.isPending) return;
    const returnFocus =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const info = trashInfo.data;
    const confirmed = await confirmDestructive({
      title: t("cleanup.emptyTrashConfirmTitle"),
      message: t("cleanup.emptyTrashConfirmBody", {
        count: formatCount(info?.items ?? 0, locale),
        size: formatBytes(info?.bytes ?? 0, locale),
      }),
      okLabel: t("cleanup.emptyTrash"),
      cancelLabel: t("common.cancel"),
      tone: "danger",
      returnFocus,
    });
    if (confirmed) emptyTrash.mutate();
  };

  const menuItems = useCallback(
    (item: CleanupItem, checked: boolean): ContextMenuEntry[] => {
      const entries: ContextMenuEntry[] = [
        { label: revealLabel, onSelect: () => reveal(item.path) },
        {
          label: t("shortcuts.copyPath"),
          onSelect: () => void copyPath(item.path),
        },
        { separator: true },
        {
          label: checked ? t("cleanup.deselect") : t("cleanup.select"),
          onSelect: () => toggle(item.node_id),
        },
      ];
      if (item.category !== "trash") {
        entries.push({
          label: t("cleanup.ignorePath"),
          onSelect: () => ignorePath.mutate(item.path),
        });
      }
      return entries;
    },
    [ignorePath, reveal, revealLabel, t, toggle],
  );

  const duplicateMenuItems = useCallback(
    (member: DuplicateMember, checked: boolean) => {
      const item = duplicateMemberItems.get(member.node_id);
      return item ? menuItems(item, checked) : [];
    },
    [duplicateMemberItems, menuItems],
  );

  const [evictingCloud, setEvictingCloud] = useState(false);

  const evictSelectedCloud = async () => {
    const cloudIds = selectedItems
      .filter((item) => item.category === "cloud_local_copies")
      .map((item) => item.node_id);
    if (cloudIds.length === 0 || evictingCloud) return;
    setEvictingCloud(true);
    try {
      const result = await api.reclaimEvictCloud(scanId, cloudIds);
      toast({
        title: t("reclaim.evictDoneTitle"),
        message:
          result.warnings.length > 0
            ? result.warnings[0]!
            : t("reclaim.reclaimedSummary", {
                size: formatBytes(result.bytes_reclaimed, locale),
              }),
        tone: result.warnings.length > 0 ? "neutral" : "success",
      });
      setSelected(new Set());
      await queryClient.invalidateQueries({
        queryKey: ["cleanupScan", scanId],
      });
      await queryClient.invalidateQueries({ queryKey: ["children", scanId] });
    } catch (error) {
      toast({
        title: t("reclaim.evictFailed"),
        message: errorMessage(error),
        tone: "danger",
      });
    } finally {
      setEvictingCloud(false);
    }
  };

  const preview = useMutation({
    mutationFn: () =>
      api.cleanupPreview(
        scanId,
        selectedItems.map((item) => ({
          node_id: item.node_id,
          category: item.category,
          safety: item.safety,
        })),
      ),
    onSuccess: (next) => {
      setPlan(next);
      setMode(settingsQuery.data?.delete_mode ?? defaultDeleteMode);
      setError(null);
      setResult(null);
      setReviewOpen(true);
    },
    onError: fail,
  });

  const previewMutate = preview.mutate;
  const previewPending = preview.isPending;

  useEffect(() => {
    const handler = (event: KeyboardEvent) => {
      if (event.defaultPrevented || isModalOpen()) return;
      if (!matchesModifier(event, platform) || event.key !== "Enter") return;
      if (isEditableTarget(event.target)) return;
      if (selectedItems.length === 0 || previewPending) return;
      event.preventDefault();
      previewMutate();
    };
    window.addEventListener("keydown", handler);
    return () => window.removeEventListener("keydown", handler);
  }, [platform, previewMutate, previewPending, selectedItems.length]);

  const execute = useMutation({
    mutationFn: () => api.cleanupExecute(plan!.token, mode, true),
    onSuccess: (next) => {
      setResultBeforeBytes(totalBytes);
      setResult(next);
      setResultOpen(true);
      setPlan(null);
      setReviewOpen(false);
      setSelected(new Set());
      setDuplicateData(null);
      setDuplicateEpoch((value) => value + 1);
      if (isInBackground()) {
        void signalBackgroundCompletion(t("cleanup.resultTitle"));
      }
      void queryClient.invalidateQueries({ queryKey: ["scan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["layout", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["children", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["coverage", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupScan", scanId] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupSummary"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["trashInfo"] });
      void queryClient.invalidateQueries({ queryKey: ["history"] });
    },
    onError: fail,
  });

  useEffect(() => {
    void api.setBusy(execute.isPending).catch(() => {});
  }, [execute.isPending]);

  useEffect(
    () => () => {
      void api.setBusy(false).catch(() => {});
    },
    [],
  );

  const requestExecute = async () => {
    if (!plan || execute.isPending) return;
    if (mode === "permanent") {
      const returnFocus =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const confirmed = await confirmDestructive({
        title: t("cleanup.confirmPermanentTitle"),
        message: t("cleanup.confirmPermanentBody", {
          count: plan.items.length,
          size: formatBytes(plan.total_allocated, locale),
        }),
        okLabel: t("cleanup.deletePermanently"),
        cancelLabel: t("common.cancel"),
        tone: "danger",
        returnFocus,
      });
      if (!confirmed) return;
    }
    execute.mutate();
  };

  if (cleanup.isLoading) {
    return <InlineLoading label={t("common.loading")} />;
  }

  if (cleanup.isError) {
    return (
      <EmptyState
        size="large"
        icon={WarningIcon}
        level={2}
        title={t("errors.generic")}
        body={errorMessage(cleanup.error)}
        action={{
          label: t("common.retry"),
          primary: true,
          onClick: () => cleanup.refetch(),
        }}
      />
    );
  }

  if (items.length === 0) {
    return (
      <EmptyState
        size="large"
        illustration={<BrandIllustration kind="clean" />}
        level={2}
        title={t("cleanup.emptyTitle")}
        body={t("cleanup.emptyBody")}
      />
    );
  }

  return (
    <div className="cleanup-workspace">
      {error ? (
        <div className="cleanup-error">
          <WarningIcon size={15} />
          <span>{error}</span>
          <IconButton
            type="button"
            size="sm"
            onClick={() => setError(null)}
            label={t("common.close")}
          >
            <XIcon size={13} />
          </IconButton>
        </div>
      ) : null}

      <div className="cleanup-layout">
        <Rail className="cleanup-rail" label={t("cleanup.categories")}>
          <RailHead
            className="cleanup-rail-head"
            eyebrow={t("cleanup.suggestions")}
            value={formatBytes(totalBytes, locale)}
            caption={t(
              pluralize(
                items.length,
                "cleanup.itemCountOne",
                "cleanup.itemCountMany",
              ),
              { count: formatCount(items.length, locale) },
            )}
          />
          <div className="cleanup-rail-list">
            {categoryOrder
              .filter((value) => summaries.has(value))
              .map((value) => {
                const summary = summaries.get(value)!;
                const Icon = categoryIcon[value];
                const label = t(`cleanup.${cleanupCategoryKey[value]}`);
                const selectedForCategory =
                  selectedBytesByCategory.get(value) ?? 0;
                return (
                  <button
                    type="button"
                    key={value}
                    data-cleanup-category={value}
                    className={cn(
                      "cleanup-cat",
                      category === value && "is-active",
                    )}
                    aria-pressed={category === value}
                    onClick={() => setCategory(value)}
                  >
                    <RowMark className="cleanup-cat-icon">
                      <Icon size={15} />
                    </RowMark>
                    <span className="cleanup-cat-copy">
                      <strong>{label}</strong>
                      <small dir={value === "duplicates" ? undefined : "ltr"}>
                        {value !== "duplicates"
                          ? `${formatBytes(selectedForCategory, locale)} / ${formatBytes(summary.bytes, locale)}`
                          : duplicateBusy === "scan"
                            ? t("cleanup.duplicatesRailProgress", {
                                percent: Math.floor(duplicateShare * 100),
                              })
                            : duplicateData
                              ? `${t("cleanup.extraCount", { count: summary.count })} · ${formatBytes(summary.bytes, locale)}`
                              : t("cleanup.duplicatesNotChecked")}
                      </small>
                      {value === "duplicates" && duplicateBusy === "scan" ? (
                        <ProgressBar
                          className="cleanup-cat-progress"
                          value={duplicateShare}
                          label={t("cleanup.duplicatesSearching")}
                        />
                      ) : null}
                    </span>
                  </button>
                );
              })}
          </div>
        </Rail>

        <section className="cleanup-ledger">
          <div className="cleanup-ledger-head">
            <div>
              <h2>
                {category
                  ? t(`cleanup.${cleanupCategoryKey[category]}`)
                  : t("cleanup.items")}
              </h2>
              {category === "trash" &&
              trashInfo.data?.supported &&
              !trashInfo.data.restricted &&
              !listFiltered ? null : (
                <p hidden={category === "duplicates" && !duplicateData}>
                  {category === "duplicates"
                    ? `${t("cleanup.duplicateSummary", {
                        extras: visibleExtras.length,
                        kept: visibleKept,
                      })} · ${formatBytes(visibleBytes, locale)}`
                    : `${t(
                        pluralize(
                          visibleExtras.length,
                          "cleanup.itemCountOne",
                          "cleanup.itemCountMany",
                        ),
                        { count: formatCount(visibleExtras.length, locale) },
                      )} · ${formatBytes(visibleBytes, locale)}`}
                </p>
              )}
              {category ? (
                <p className="cleanup-cat-def">
                  {t(`cleanup.${cleanupDefinitionKey[category]}`)}
                </p>
              ) : null}
            </div>
            <div className="cleanup-ledger-end">
              <div className="cleanup-ledger-tools">
                <IconButton
                  type="button"
                  size="sm"
                  onClick={() => setRulesOpen(true)}
                  label={t("cleanup.rulesAction")}
                >
                  <SlidersHorizontalIcon />
                </IconButton>
                <IconButton
                  type="button"
                  size="sm"
                  onClick={() => setHistoryOpen(true)}
                  label={t("cleanup.historyAction")}
                >
                  <ClockCounterClockwiseIcon />
                </IconButton>
                <IconButton
                  type="button"
                  size="sm"
                  onClick={() => setExportOpen(true)}
                  label={t("export.shortAction")}
                >
                  <DownloadSimpleIcon />
                </IconButton>
              </div>
              {category === "duplicates" ? (
                duplicateData ? (
                  <div className="cleanup-ledger-actions">
                    <TextButton
                      type="button"
                      disabled={
                        allExtrasSelected || allDuplicateExtras.length === 0
                      }
                      onClick={selectAllDuplicateExtras}
                    >
                      {t("cleanup.selectAllExtras")}
                    </TextButton>
                    <TextButton
                      type="button"
                      disabled={duplicateSelectionCount === 0}
                      onClick={clearDuplicateSelection}
                    >
                      {t("cleanup.clearSelection")}
                    </TextButton>
                  </div>
                ) : null
              ) : trashBrowsable ? null : (
                <div className="cleanup-ledger-actions">
                  {selectTargetIds.length > 0 ? (
                    <TextButton
                      type="button"
                      disabled={allTargetsSelected}
                      onClick={() =>
                        setSelected((current) => {
                          const next = new Set(current);
                          for (const id of selectTargetIds) next.add(id);
                          return next;
                        })
                      }
                    >
                      {visibleSafeCount > 0
                        ? t("cleanup.selectSafe")
                        : t("cleanup.selectAllItems")}
                    </TextButton>
                  ) : null}
                  {visibleSelectable.length > 0 ? (
                    <TextButton
                      type="button"
                      disabled={visibleSelectedCount === 0}
                      onClick={() =>
                        setSelected((current) => {
                          const next = new Set(current);
                          for (const item of visibleSelectable) {
                            next.delete(item.node_id);
                          }
                          return next;
                        })
                      }
                    >
                      {t("cleanup.deselectAll")}
                    </TextButton>
                  ) : null}
                </div>
              )}
            </div>
          </div>

          {category === "duplicates" ? (
            <>
              <div
                className="cleanup-duplicates-bar"
                role="group"
                aria-label={t("cleanup.duplicatesTools")}
              >
                <div className="cleanup-duplicates-field">
                  <span>{t("cleanup.keepRule")}</span>
                  <Select
                    className="compact"
                    aria-label={t("cleanup.keepRule")}
                    value={keepRule}
                    disabled={duplicateBusy !== null}
                    onValueChange={changeKeepRule}
                    options={[
                      { value: "oldest", label: t("cleanup.keepRuleOldest") },
                      { value: "newest", label: t("cleanup.keepRuleNewest") },
                      {
                        value: "shortest_path",
                        label: t("cleanup.keepRuleShortestPath"),
                      },
                      {
                        value: "deepest_path",
                        label: t("cleanup.keepRuleDeepestPath"),
                      },
                      {
                        value: "highest_resolution",
                        label: t("cleanup.keepRuleHighestResolution"),
                      },
                    ]}
                  />
                </div>
                <div className="cleanup-duplicates-folders">
                  <Tooltip
                    label={t("cleanup.preferFolder")}
                    value={preferFolder ?? undefined}
                    hint={
                      preferFolder ? t("cleanup.preferFolderHint") : undefined
                    }
                  >
                    <IconButton
                      type="button"
                      size="sm"
                      tooltip={false}
                      label={
                        preferFolder
                          ? t("cleanup.preferFolderSet", {
                              folder: ltr(compactPath(preferFolder, 28)),
                            })
                          : t("cleanup.preferFolder")
                      }
                      disabled={duplicateBusy !== null}
                      onClick={() => void choosePreferFolder()}
                    >
                      <FolderOpenIcon />
                    </IconButton>
                  </Tooltip>
                  {preferFolder ? (
                    <IconButton
                      type="button"
                      size="sm"
                      label={t("cleanup.clearPreferFolder")}
                      disabled={duplicateBusy !== null}
                      onClick={clearPreferFolder}
                    >
                      <XIcon size={12} aria-hidden="true" />
                    </IconButton>
                  ) : null}
                </div>
                <div className="cleanup-duplicates-end">
                  {includeSimilar ? (
                    <Tag tone="quiet">{t("cleanup.similarOnTag")}</Tag>
                  ) : null}
                  {selectedExactGroups.length > 0 ? (
                    <Button
                      type="button"
                      size="sm"
                      variant="ghost"
                      loading={zeroLossBusy}
                      disabled={duplicateBusy !== null || zeroLossBusy}
                      onClick={() => void runZeroLossDedup()}
                    >
                      {t("cleanup.zeroLossAction")}
                    </Button>
                  ) : null}
                  <IconButton
                    type="button"
                    size="sm"
                    label={t("cleanup.duplicateOptions")}
                    disabled={duplicateBusy !== null}
                    onClick={openSearchOptions}
                  >
                    <GearSixIcon />
                  </IconButton>
                  {duplicateData ? (
                    <IconButton
                      type="button"
                      size="sm"
                      label={t("cleanup.searchDuplicatesAgain")}
                      disabled={duplicateBusy !== null}
                      onClick={startDuplicateSearch}
                    >
                      <ArrowClockwiseIcon />
                    </IconButton>
                  ) : null}
                </div>
                {duplicateBusy === "rule" ? (
                  <span className="duplicate-scan-status" role="status">
                    <Spinner size={12} />
                    {t("cleanup.applyingKeepRule")}
                  </span>
                ) : null}
              </div>
              {duplicateBusy === "scan" ? (
                <div className="duplicate-progress">
                  <div className="duplicate-progress-head">
                    <span role="status">{duplicatePhaseLabel}</span>
                    {duplicateProgress && duplicateProgress.total > 0 ? (
                      <span className="duplicate-progress-count">
                        {t(
                          duplicateProgress.phase === "similar"
                            ? "cleanup.duplicatesSimilarProgress"
                            : "cleanup.duplicatesProgress",
                          {
                            done: formatCount(duplicateProgress.done, locale),
                            total: formatCount(duplicateProgress.total, locale),
                          },
                        )}
                      </span>
                    ) : null}
                  </div>
                  <ProgressBar
                    value={duplicateShare}
                    label={t("cleanup.duplicatesSearching")}
                  />
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    className="duplicate-progress-cancel"
                    disabled={cancelingDuplicates}
                    onClick={cancelDuplicateScan}
                  >
                    {t("common.cancel")}
                  </Button>
                </div>
              ) : null}
              {!duplicateData && duplicateBusy !== "scan" ? (
                <EmptyState
                  icon={categoryIcon.duplicates}
                  size="large"
                  level={3}
                  className="duplicate-start"
                  title={t("cleanup.findDuplicatesTitle")}
                  body={t("cleanup.findDuplicatesBody")}
                  action={{
                    label: t("cleanup.findDuplicatesAction"),
                    primary: true,
                    disabled: duplicateBusy !== null,
                    onClick: startDuplicateSearch,
                  }}
                />
              ) : null}
              {duplicatesTruncated ? (
                <Notice variant="note" className="cleanup-scan-note">
                  {t("cleanup.duplicatesPartial")}
                </Notice>
              ) : null}
              {similarSummary?.truncated ? (
                <Notice
                  variant="note"
                  tone="warning"
                  className="cleanup-scan-note"
                >
                  {t("cleanup.similarTruncated")}
                </Notice>
              ) : null}
              {similarSummary?.canceled ? (
                <Notice variant="note" className="cleanup-scan-note">
                  {t("cleanup.similarCanceled")}
                </Notice>
              ) : null}
              {includeSimilar &&
              similarSummary &&
              !similarSummary.enabled &&
              duplicateBusy === null ? (
                <Notice variant="note" className="cleanup-scan-note">
                  {t("cleanup.similarUnavailable")}
                </Notice>
              ) : null}
              {duplicateError ? (
                <Notice
                  variant="note"
                  tone="warning"
                  icon={WarningIcon}
                  className="cleanup-scan-note"
                  actions={
                    <TextButton
                      type="button"
                      onClick={() =>
                        void runDuplicateScan(
                          includeSimilar,
                          keepRule,
                          preferFolder,
                        )
                      }
                    >
                      {t("common.retry")}
                    </TextButton>
                  }
                >
                  {duplicateError}
                </Notice>
              ) : null}
            </>
          ) : null}

          {category === "trash" && trashInfo.data?.supported ? (
            <>
              <div className="cleanup-trash-bar">
                <div className="cleanup-trash-copy">
                  <strong>
                    {trashInfo.data.restricted
                      ? t("cleanup.trashRestricted")
                      : t("cleanup.trashStats", {
                          count: formatCount(trashInfo.data.items, locale),
                          size: formatBytes(trashInfo.data.bytes, locale),
                        })}
                  </strong>
                </div>
                <div className="cleanup-trash-actions">
                  <IconButton
                    type="button"
                    size="sm"
                    onClick={() => void api.openTrash().catch(fail)}
                    label={t("cleanup.openTrash")}
                  >
                    <ArrowSquareOutIcon />
                  </IconButton>
                  <Button
                    type="button"
                    size="sm"
                    variant="danger-ghost"
                    disabled={
                      emptyTrash.isPending ||
                      (!trashInfo.data.restricted && trashInfo.data.items === 0)
                    }
                    loading={emptyTrash.isPending}
                    onClick={() => void requestEmptyTrash()}
                  >
                    {t("cleanup.emptyTrash")}
                  </Button>
                </div>
              </div>
              <TrashBrowserSection
                onChanged={() => {
                  void queryClient.invalidateQueries({
                    queryKey: ["cleanupScan", scanId],
                  });
                  void queryClient.invalidateQueries({
                    queryKey: ["cleanupActivity"],
                  });
                }}
              />
            </>
          ) : null}

          {(category === "duplicates" && !duplicateData) ||
          trashBrowsable ? null : (
            <Toolbar className="cleanup-list-tools">
              <SearchField
                containerClassName="cleanup-search"
                value={search}
                onChange={setSearch}
                placeholder={t("cleanup.searchPlaceholder")}
                label={t("cleanup.searchPlaceholder")}
                clearLabel={t("common.clear")}
              />
              {typeFilterChoices.length > 0 ? (
                <SegmentedControl
                  className="cleanup-type-filter"
                  label={t("cleanup.filterLabel")}
                  value={typeFilter}
                  onChange={setTypeFilter}
                  options={typeFilterChoices.map((value) => ({
                    value,
                    label: t(`cleanup.${typeFilterKey[value]}`),
                  }))}
                />
              ) : null}
            </Toolbar>
          )}

          {category === "duplicates" ? (
            !duplicateData ? null : (
              <DuplicateGroupList
                groups={visibleDuplicateGroups}
                expandedGroups={expandedGroups}
                selected={selected}
                locale={locale}
                truncated={duplicatesTruncated}
                loading={
                  duplicateBusy === "scan" &&
                  duplicateGroupsForView.length === 0
                }
                resetKey={category}
                emptyLabel={
                  listFiltered && hasCategoryItems
                    ? t("cleanup.noMatches")
                    : undefined
                }
                emptyAction={
                  listFiltered && hasCategoryItems
                    ? {
                        label: t("cleanup.clearFilters"),
                        onClick: () => {
                          setSearch("");
                          setTypeFilter("all");
                        },
                      }
                    : undefined
                }
                onToggleGroup={toggleGroup}
                onToggleMember={toggle}
                onKeep={keepDuplicateMember}
                onReveal={reveal}
                revealLabel={revealLabel}
                menuItems={duplicateMenuItems}
              />
            )
          ) : trashBrowsable ? null : (
            <CleanupItemList
              rows={rows}
              selected={selected}
              locale={locale}
              truncated={Boolean(cleanup.data?.truncated)}
              resetKey={category}
              emptyLabel={
                listFiltered && hasCategoryItems
                  ? t("cleanup.noMatches")
                  : undefined
              }
              emptyAction={
                listFiltered && hasCategoryItems
                  ? {
                      label: t("cleanup.clearFilters"),
                      onClick: () => {
                        setSearch("");
                        setTypeFilter("all");
                      },
                    }
                  : undefined
              }
              onToggle={toggle}
              onToggleGroup={toggleGroup}
              menuItems={menuItems}
            />
          )}

          <SelectionBar
            label={t("cleanup.selectedCount", { count: selectedItems.length })}
            value={formatBytes(selectedBytes, locale)}
            hint={
              selectedItems.length === 0 ? (
                t("cleanup.selectHint")
              ) : category === "cloud_local_copies" ? (
                <Tag tone="quiet">{t("reclaim.keepsCloudCopy")}</Tag>
              ) : undefined
            }
          >
            {category === "cloud_local_copies" ? (
              <Button
                variant={embedded ? "ghost" : "primary"}
                disabled={selectedItems.length === 0 || evictingCloud}
                loading={evictingCloud}
                onClick={() => void evictSelectedCloud()}
              >
                {t("reclaim.evictAction")}
              </Button>
            ) : (
              <Button
                variant={embedded ? "ghost" : "primary"}
                disabled={selectedItems.length === 0 || preview.isPending}
                onClick={() => preview.mutate()}
              >
                {t("cleanup.review")}
              </Button>
            )}
          </SelectionBar>
        </section>
      </div>

      <Dialog.Root open={reviewOpen} onOpenChange={setReviewOpen}>
        <DialogShell
          title={t("cleanup.review")}
          description={t("cleanup.reviewSubtitle")}
          className="cleanup-dialog"
        >
          {shownPlan ? (
            <>
              <div className="dialog-body">
                <ReviewLedger>
                  {t(
                    pluralize(
                      shownPlan.items.length,
                      "cleanup.ledgerOne",
                      "cleanup.ledgerMany",
                    ),
                    {
                      count: formatCount(shownPlan.items.length, locale),
                      size: formatBytes(shownPlan.total_allocated, locale),
                      mode:
                        mode === "permanent"
                          ? t("cleanup.deletePermanently")
                          : t("cleanup.moveToTrash"),
                    },
                  )}
                </ReviewLedger>
                <CleanupReviewList
                  items={shownPlan.items}
                  selectedById={selectedById}
                  locale={locale}
                />
                {shownPlan.warnings.map((warning) => (
                  <ReviewWarning key={warning}>{warning}</ReviewWarning>
                ))}
                {duplicateConflicts > 0 ? (
                  <ReviewWarning>
                    {t("cleanup.duplicateAllSelected")}
                  </ReviewWarning>
                ) : null}
                {hasLeftovers ? (
                  <ReviewWarning>{t("cleanup.leftoverWarning")}</ReviewWarning>
                ) : null}
                <DeleteModeField value={mode} onChange={setMode} />
              </div>
              <DialogActions>
                <Dialog.Close asChild>
                  <Button type="button" variant="ghost">
                    {t("common.cancel")}
                  </Button>
                </Dialog.Close>
                <Button
                  variant={mode === "permanent" ? "danger" : "primary"}
                  disabled={execute.isPending}
                  loading={execute.isPending}
                  onClick={() => void requestExecute()}
                >
                  {mode === "permanent"
                    ? t("cleanup.executeDelete", {
                        size: formatBytes(shownPlan.total_allocated, locale),
                      })
                    : t("cleanup.executeTrash", {
                        size: formatBytes(shownPlan.total_allocated, locale),
                      })}
                </Button>
              </DialogActions>
            </>
          ) : (
            <InlineLoading label={t("cleanup.preflight")} />
          )}
        </DialogShell>
      </Dialog.Root>

      <Dialog.Root open={resultOpen} onOpenChange={setResultOpen}>
        <DialogShell className="cleanup-result-dialog">
          <DialogCloseButton />
          <div className="result-icon">
            <CheckIcon size={24} />
          </div>
          <Dialog.Title className="dialog-title">
            {t("cleanup.resultTitle")}
          </Dialog.Title>
          {result ? (
            <AnimatedFreedBytes
              bytes={result.bytes}
              active={resultOpen}
              reducedMotion={reducedMotion}
              locale={locale}
            />
          ) : null}
          {result && result.bytes > 0 ? (
            <div className="result-meter" aria-hidden="true">
              <div className="result-meter-track">
                <span
                  className="result-meter-remaining"
                  style={{
                    inlineSize: `${Math.max(
                      6,
                      Math.round(
                        (Math.max(0, resultBeforeBytes - result.bytes) /
                          Math.max(resultBeforeBytes, result.bytes, 1)) *
                          100,
                      ),
                    )}%`,
                  }}
                />
                <span className="result-meter-freed" />
              </div>
              <div className="result-meter-labels">
                <span>
                  {formatBytes(
                    Math.max(resultBeforeBytes, result.bytes),
                    locale,
                  )}
                </span>
                <span>
                  →{" "}
                  {formatBytes(
                    Math.max(0, resultBeforeBytes - result.bytes),
                    locale,
                  )}
                </span>
              </div>
            </div>
          ) : null}
          <Dialog.Description className="dialog-desc">
            {result
              ? t(
                  pluralize(
                    result.removed,
                    mode === "permanent"
                      ? "cleanup.resultDeletedOne"
                      : "cleanup.resultMovedOne",
                    mode === "permanent"
                      ? "cleanup.resultDeletedMany"
                      : "cleanup.resultMovedMany",
                  ),
                  { count: formatCount(result.removed, locale) },
                )
              : ""}
          </Dialog.Description>
          {result && mode === "trash" && result.removed > 0 ? (
            <>
              <p className="result-note">{t("cleanup.resultTrashNote")}</p>
              <TextButton
                type="button"
                className="result-note-action"
                onClick={showTrash}
              >
                {t("cleanup.showTrash")}
              </TextButton>
            </>
          ) : null}
          {result && result.failed > 0 ? (
            <div className="cleanup-result-errors">
              <p className="form-error">
                {t("cleanup.resultFailed", { count: result.failed })}
              </p>
              {result.errors.slice(0, 8).map((failure) => (
                <div key={failure.path}>
                  <span dir="ltr">{failure.path}</span>
                  <small>{failure.message}</small>
                </div>
              ))}
            </div>
          ) : null}
          {activity.data && activity.data.session_count > 0 ? (
            <p className="result-total">
              {activity.data.unknown_bytes > 0
                ? t("cleanup.activityAllTimeUnknown", {
                    deleted: formatBytes(activity.data.deleted_bytes, locale),
                    trashed: formatBytes(activity.data.trashed_bytes, locale),
                    unknown: formatBytes(activity.data.unknown_bytes, locale),
                  })
                : t("cleanup.activityAllTime", {
                    deleted: formatBytes(activity.data.deleted_bytes, locale),
                    trashed: formatBytes(activity.data.trashed_bytes, locale),
                  })}
            </p>
          ) : null}
          <DialogActions>
            <Button
              type="button"
              onClick={() => setResultOpen(false)}
              variant="primary"
            >
              {t("cleanup.done")}
            </Button>
          </DialogActions>
        </DialogShell>
      </Dialog.Root>

      <Dialog.Root open={optionsOpen} onOpenChange={setOptionsOpen}>
        <DialogShell
          title={t("cleanup.duplicateOptionsTitle")}
          description={t("cleanup.duplicateOptionsSubtitle")}
          className="cleanup-rules-dialog"
        >
          <div className="dialog-body cleanup-rules-body">
            <div className="cleanup-rule-row">
              <span>{t("cleanup.includeSimilar")}</span>
              <Switch
                aria-label={t("cleanup.includeSimilar")}
                checked={draftSimilar}
                onCheckedChange={setDraftSimilar}
              />
            </div>
            <div className="cleanup-rule-row">
              <span>{t("cleanup.similarAlgoLabel")}</span>
              <Select
                aria-label={t("cleanup.similarAlgoLabel")}
                value={draftOptions.algorithm}
                disabled={!draftSimilar}
                onValueChange={(value) =>
                  setDraftOptions((current) => ({
                    ...current,
                    algorithm: value as PerceptualHashAlgorithm,
                  }))
                }
                options={[
                  { value: "d_hash", label: "dHash" },
                  { value: "p_hash", label: "pHash (DCT)" },
                ]}
              />
            </div>
            <div className="cleanup-rule-row">
              <span>{t("cleanup.similarThresholdLabel")}</span>
              <Select
                aria-label={t("cleanup.similarThresholdLabel")}
                value={String(draftOptions.threshold_pct)}
                disabled={!draftSimilar}
                onValueChange={(value) =>
                  setDraftOptions((current) => ({
                    ...current,
                    threshold_pct: Number(value),
                  }))
                }
                options={[
                  { value: "80", label: "80%" },
                  { value: "85", label: "85%" },
                  { value: "90", label: "90%" },
                  { value: "95", label: "95%" },
                ]}
              />
            </div>
            <div className="cleanup-rule-row">
              <span>{t("cleanup.similarVideos")}</span>
              <Switch
                aria-label={t("cleanup.similarVideos")}
                checked={draftOptions.include_video}
                disabled={!draftSimilar}
                onCheckedChange={(checked) =>
                  setDraftOptions((current) => ({
                    ...current,
                    include_video: checked,
                  }))
                }
              />
            </div>
            <div className="cleanup-rule-row">
              <span>{t("cleanup.similarAudio")}</span>
              <Switch
                aria-label={t("cleanup.similarAudio")}
                checked={draftOptions.include_audio}
                disabled={!draftSimilar}
                onCheckedChange={(checked) =>
                  setDraftOptions((current) => ({
                    ...current,
                    include_audio: checked,
                  }))
                }
              />
            </div>
          </div>
          <DialogActions>
            <Button type="button" onClick={() => setOptionsOpen(false)}>
              {t("common.cancel")}
            </Button>
            <Button
              type="button"
              variant="primary"
              onClick={applySearchOptions}
            >
              {t("cleanup.applyOptions")}
            </Button>
          </DialogActions>
        </DialogShell>
      </Dialog.Root>

      <Dialog.Root open={rulesOpen} onOpenChange={setRulesOpen}>
        <DialogShell
          title={t("cleanup.rulesTitle")}
          description={t("cleanup.rulesSubtitle")}
          className="cleanup-rules-dialog"
        >
          <div className="dialog-body cleanup-rules-body">
            <div className="cleanup-rule-row">
              <span>{t("cleanup.ruleLargeFiles")}</span>
              <Select
                aria-label={t("cleanup.ruleLargeFiles")}
                value={String(settingsQuery.data?.cleanup_large_file_mb ?? 500)}
                onValueChange={(value) =>
                  saveThresholds.mutate({
                    cleanup_large_file_mb: Number(value),
                  })
                }
                options={[
                  { value: "100", label: "100 MB" },
                  { value: "250", label: "250 MB" },
                  { value: "500", label: "500 MB" },
                  { value: "1024", label: "1 GB" },
                  { value: "2048", label: "2 GB" },
                ]}
              />
            </div>
            <div className="cleanup-rule-row">
              <span>{t("cleanup.ruleOldFiles")}</span>
              <Select
                aria-label={t("cleanup.ruleOldFiles")}
                value={String(settingsQuery.data?.cleanup_old_file_days ?? 365)}
                onValueChange={(value) =>
                  saveThresholds.mutate({
                    cleanup_old_file_days: Number(value),
                  })
                }
                options={[
                  {
                    value: "90",
                    label: t("cleanup.daysCount", { count: 90 }),
                  },
                  {
                    value: "180",
                    label: t("cleanup.daysCount", { count: 180 }),
                  },
                  {
                    value: "365",
                    label: t("cleanup.daysCount", { count: 365 }),
                  },
                  {
                    value: "730",
                    label: t("cleanup.daysCount", { count: 730 }),
                  },
                ]}
              />
            </div>
            <div className="cleanup-rule-row">
              <span>{t("cleanup.ruleOldDownloads")}</span>
              <Select
                aria-label={t("cleanup.ruleOldDownloads")}
                value={String(
                  settingsQuery.data?.cleanup_old_download_days ?? 30,
                )}
                onValueChange={(value) =>
                  saveThresholds.mutate({
                    cleanup_old_download_days: Number(value),
                  })
                }
                options={[
                  {
                    value: "14",
                    label: t("cleanup.daysCount", { count: 14 }),
                  },
                  {
                    value: "30",
                    label: t("cleanup.daysCount", { count: 30 }),
                  },
                  {
                    value: "90",
                    label: t("cleanup.daysCount", { count: 90 }),
                  },
                  {
                    value: "180",
                    label: t("cleanup.daysCount", { count: 180 }),
                  },
                ]}
              />
            </div>
          </div>
          <DialogActions>
            <Button
              type="button"
              variant="primary"
              onClick={() => setRulesOpen(false)}
            >
              {t("cleanup.done")}
            </Button>
          </DialogActions>
        </DialogShell>
      </Dialog.Root>

      <CleanupHistory
        open={historyOpen}
        onOpenChange={setHistoryOpen}
        locale={locale}
      />

      <ExportDialog
        open={exportOpen}
        onOpenChange={setExportOpen}
        scanId={scanId}
        target="cleanup"
        defaultStem="dustbunny-cleanup"
        locale={locale}
      />
    </div>
  );
}
