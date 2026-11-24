import {
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { useVirtualizer } from "@tanstack/react-virtual";
import {
  AlertTriangle,
  Check,
  Download,
  ExternalLink,
  History,
  ShieldCheck,
  SlidersHorizontal,
  Trash2,
  X,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { isInBackground, signalBackgroundCompletion } from "@/lib/window";
import { errorMessage } from "@/lib/errors";
import { cn, formatBytes, formatCount, pluralize } from "@/lib/format";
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
import { isEditableTarget, isModalOpen, matchesModifier } from "@/lib/platform";
import { useAppStore } from "@/lib/store";
import { useReducedMotion } from "@/lib/useReducedMotion";
import { useReturnFocus } from "@/lib/useReturnFocus";
import BrandIllustration from "@/components/BrandIllustration";
import CleanupItemList, { type CleanupListRow } from "./CleanupItemList";
import CleanupHistory from "./CleanupHistory";
import ExportDialog from "@/components/ExportDialog";
import Select from "@/components/Select";
import type {
  CategorySummary,
  CleanupCategory,
  CleanupItem,
  CleanupPlan,
  CleanupResult,
  FileType,
} from "@/lib/types";

import Button from "@/components/Button";
import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";
import Tag from "@/components/Tag";
import Spinner from "@/components/Spinner";
import DialogHeader from "@/components/DialogHeader";
import DialogCloseButton from "@/components/DialogCloseButton";
import Tooltip from "@/components/Tooltip";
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
  "temp",
  "old_downloads",
  "old_files",
  "duplicates",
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

  const renderRow = (item: CleanupPlan["items"][number]) => {
    const duplicate = selectedById.get(item.node_id)?.duplicate;
    return (
      <>
        <span className={cn("safety-dot", item.safety)} />
        <Tooltip
          hint={
            duplicate && !duplicate.kept
              ? t("cleanup.duplicateKept", {
                  name: duplicate.kept_name,
                })
              : undefined
          }
        >
          <span className="cleanup-review-path" dir="ltr" tabIndex={0}>
            {item.path}
          </span>
        </Tooltip>
        {duplicate ? (
          <Tooltip
            hint={
              duplicate.kept ? t("cleanup.duplicateOriginalNote") : undefined
            }
          >
            <span className={cn("cleanup-item-tag", duplicate.kept && "kept")}>
              {t(
                duplicate.kept
                  ? "cleanup.duplicateOriginalBadge"
                  : "cleanup.duplicateExtraBadge",
              )}
            </span>
          </Tooltip>
        ) : null}
        <span>{formatBytes(item.allocated, locale)}</span>
      </>
    );
  };

  if (!virtualize) {
    return (
      <div className="cleanup-review-list">
        {items.map((item) => (
          <div className="cleanup-review-row" key={item.node_id}>
            {renderRow(item)}
          </div>
        ))}
      </div>
    );
  }

  return (
    <div className="cleanup-review-list" ref={scrollRef}>
      <div
        style={{
          position: "relative",
          blockSize: virtualizer.getTotalSize(),
        }}
      >
        {virtualizer.getVirtualItems().map((slot) => {
          const item = items[slot.index];
          if (!item) return null;
          return (
            <div
              className="cleanup-review-row"
              key={item.node_id}
              style={{
                position: "absolute",
                insetInline: 0,
                insetBlockStart: 0,
                transform: `translateY(${slot.start}px)`,
              }}
            >
              {renderRow(item)}
            </div>
          );
        })}
      </div>
    </div>
  );
}

export default function CleanupPanel({ scanId, embedded = false }: Props) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const revealLabel = useRevealLabel();
  const platform = useAppStore((state) => state.platform);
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
  const [mode, setMode] = useState<"trash" | "permanent">("trash");
  const [result, setResult] = useState<CleanupResult | null>(null);
  const [resultOpen, setResultOpen] = useState(false);
  const [resultBeforeBytes, setResultBeforeBytes] = useState(0);
  const [error, setError] = useState<string | null>(null);
  const [historyOpen, setHistoryOpen] = useState(false);
  const [rulesOpen, setRulesOpen] = useState(false);
  const [exportOpen, setExportOpen] = useState(false);
  const [ignoredPaths, setIgnoredPaths] = useState<Set<string>>(new Set());
  const reducedMotion = useReducedMotion();
  const reviewFocus = useReturnFocus();
  const resultFocus = useReturnFocus();
  const rulesFocus = useReturnFocus();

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
    enabled: rulesOpen,
  });
  const trashInfo = useQuery({
    queryKey: ["trashInfo"],
    queryFn: api.trashInfo,
    enabled: category === "trash",
  });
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

  const summaries = useMemo(() => {
    const map = new Map<CleanupCategory, CategorySummary>();
    for (const summary of cleanup.data?.categories ?? [])
      map.set(summary.category, summary);
    return map;
  }, [cleanup.data]);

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

  const allItems = useMemo(() => {
    const byId = new Map(items.map((item) => [item.node_id, item]));
    for (const [id, kept] of keptCopies) {
      if (!byId.has(id)) byId.set(id, kept);
    }
    return [...byId.values()];
  }, [items, keptCopies]);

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

  const normalizedQuery = deferredSearch.trim().toLowerCase();

  const visibleGroups = useMemo(() => {
    if (category !== "duplicates") return [];
    return duplicateGroups.filter((group) => {
      const children = [group.kept, ...group.extras];
      return (
        matchesTypeFilter(group.kept.file_type, typeFilter) &&
        matchesSearch(normalizedQuery, [
          group.kept.name,
          ...children.flatMap((item) => [item.name, item.path]),
        ])
      );
    });
  }, [category, duplicateGroups, typeFilter, normalizedQuery]);

  const categoryItems = useMemo(
    () =>
      category ? items.filter((item) => item.category === category) : items,
    [items, category],
  );
  const typeCounts = useMemo(() => {
    const counts = { video: 0, image: 0, other: 0 };
    const fileTypes =
      category === "duplicates"
        ? duplicateGroups.map((group) => group.kept.file_type)
        : categoryItems.map((item) => item.file_type);
    for (const fileType of fileTypes) {
      if (fileType === "video") counts.video += 1;
      else if (fileType === "image") counts.image += 1;
      else counts.other += 1;
    }
    return counts;
  }, [category, categoryItems, duplicateGroups]);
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

  const plainRows = useMemo<CleanupListRow[]>(
    () =>
      category === "duplicates"
        ? []
        : visibleItems.map((item) => ({ kind: "item", item })),
    [category, visibleItems],
  );

  const duplicateRows = useMemo<CleanupListRow[]>(() => {
    if (category !== "duplicates") return [];
    const next: CleanupListRow[] = [];
    for (const group of visibleGroups) {
      const expanded = expandedGroups.has(group.key);
      const children = [group.kept, ...group.extras];
      const selectedChildren = children.filter((item) =>
        selected.has(item.node_id),
      );
      next.push({
        kind: "group",
        key: group.key,
        name: group.kept.name,
        copies: group.copies,
        allocated: selectedChildren.reduce(
          (sum, item) => sum + item.allocated,
          0,
        ),
        selected: selectedChildren.length,
        expanded,
      });
      if (expanded) {
        for (const child of children) {
          next.push({ kind: "item", item: child, nested: true });
        }
      }
    }
    return next;
  }, [category, visibleGroups, expandedGroups, selected]);

  const rows = category === "duplicates" ? duplicateRows : plainRows;

  const visibleExtras = useMemo(
    () =>
      category === "duplicates"
        ? visibleGroups.flatMap((group) => group.extras)
        : visibleItems,
    [category, visibleGroups, visibleItems],
  );
  const visibleSelectable = useMemo(
    () =>
      category === "duplicates"
        ? visibleGroups.flatMap((group) => [group.kept, ...group.extras])
        : visibleItems,
    [category, visibleGroups, visibleItems],
  );
  const visibleSelectedCount = useMemo(
    () =>
      visibleSelectable.reduce(
        (count, item) => (selected.has(item.node_id) ? count + 1 : count),
        0,
      ),
    [visibleSelectable, selected],
  );
  const visibleKept = category === "duplicates" ? visibleGroups.length : 0;
  const visibleSafeCount = useMemo(
    () => visibleExtras.filter((item) => item.safety === "safe").length,
    [visibleExtras],
  );
  const selectTargetIds = useMemo(() => {
    if (category === "duplicates") {
      return visibleExtras.map((item) => item.node_id);
    }
    if (visibleSafeCount > 0) {
      return visibleExtras
        .filter((item) => item.safety === "safe")
        .map((item) => item.node_id);
    }
    return visibleItems
      .filter((item) => !item.duplicate?.kept && item.safety !== "risky")
      .map((item) => item.node_id);
  }, [category, visibleExtras, visibleSafeCount, visibleItems]);
  const allTargetsSelected = useMemo(
    () =>
      selectTargetIds.length > 0 &&
      selectTargetIds.every((id) => selected.has(id)),
    [selectTargetIds, selected],
  );
  const hasCategoryItems = categoryItems.length > 0;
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
  const selectedById = useMemo(() => {
    const map = new Map(selectedItems.map((item) => [item.node_id, item]));
    for (const [id, kept] of keptCopies) {
      if (map.has(id)) map.set(id, kept);
    }
    return map;
  }, [selectedItems, keptCopies]);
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
    return (
      <div className="cleanup-loading">
        <Spinner size={18} />
        {t("common.loading")}
      </div>
    );
  }

  if (cleanup.isError) {
    return (
      <EmptyState
        size="large"
        icon={AlertTriangle}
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
          <AlertTriangle size={15} />
          <span>{error}</span>
          <IconButton
            type="button"
            size="sm"
            onClick={() => setError(null)}
            label={t("common.close")}
          >
            <X size={13} />
          </IconButton>
        </div>
      ) : null}

      <div className="cleanup-layout">
        <aside className="cleanup-rail" aria-label={t("cleanup.categories")}>
          <div className="cleanup-rail-head">
            <span className="micro-label">{t("cleanup.suggestions")}</span>
            <strong>{formatBytes(totalBytes, locale)}</strong>
            <small>
              {t(
                pluralize(
                  items.length,
                  "cleanup.itemCountOne",
                  "cleanup.itemCountMany",
                ),
                { count: formatCount(items.length, locale) },
              )}
            </small>
          </div>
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
                    <span className="cleanup-cat-icon">
                      <Icon size={15} />
                    </span>
                    <span className="cleanup-cat-copy">
                      <strong>{label}</strong>
                      <small dir={value === "duplicates" ? undefined : "ltr"}>
                        {value === "duplicates"
                          ? `${t("cleanup.extraCount", { count: summary.count })} · ${formatBytes(summary.bytes, locale)}`
                          : `${formatBytes(selectedForCategory, locale)} / ${formatBytes(summary.bytes, locale)}`}
                      </small>
                    </span>
                  </button>
                );
              })}
          </div>
        </aside>

        <section className="cleanup-ledger">
          <div className="cleanup-ledger-head">
            <div>
              <h2>
                {category
                  ? t(`cleanup.${cleanupCategoryKey[category]}`)
                  : t("cleanup.items")}
              </h2>
              <p>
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
              {category ? (
                <p className="cleanup-cat-def">
                  {t(`cleanup.${cleanupDefinitionKey[category]}`)}
                </p>
              ) : null}
            </div>
            <div className="cleanup-ledger-end">
              <div className="cleanup-ledger-tools">
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  icon={<SlidersHorizontal size={13} />}
                  onClick={() => setRulesOpen(true)}
                  aria-label={t("cleanup.rulesTitle")}
                >
                  {t("cleanup.rulesAction")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  icon={<History size={13} />}
                  onClick={() => setHistoryOpen(true)}
                  aria-label={t("cleanup.historyTitle")}
                >
                  {t("cleanup.historyAction")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  icon={<Download size={13} />}
                  onClick={() => setExportOpen(true)}
                  aria-label={t("export.menuAction")}
                >
                  {t("export.shortAction")}
                </Button>
              </div>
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
                    {category === "duplicates"
                      ? t("cleanup.selectDuplicates")
                      : visibleSafeCount > 0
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
            </div>
          </div>

          {category === "duplicates" && cleanup.data?.duplicates_truncated ? (
            <Notice variant="note" className="cleanup-scan-note">
              {t("cleanup.duplicatesPartial")}
            </Notice>
          ) : null}

          {category === "trash" && trashInfo.data?.supported ? (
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
                <Button
                  type="button"
                  size="sm"
                  variant="ghost"
                  icon={<ExternalLink size={13} />}
                  onClick={() => void api.openTrash().catch(fail)}
                >
                  {t("cleanup.openTrash")}
                </Button>
                <Button
                  type="button"
                  size="sm"
                  variant="danger-ghost"
                  disabled={
                    emptyTrash.isPending ||
                    (!trashInfo.data.restricted && trashInfo.data.items === 0)
                  }
                  loading={emptyTrash.isPending}
                  icon={<Trash2 size={13} />}
                  onClick={() => void requestEmptyTrash()}
                >
                  {t("cleanup.emptyTrash")}
                </Button>
              </div>
            </div>
          ) : null}

          <div className="cleanup-list-tools">
            <SearchField
              containerClassName="cleanup-search"
              value={search}
              onChange={setSearch}
              placeholder={t("cleanup.searchPlaceholder")}
              label={t("cleanup.searchPlaceholder")}
              clearLabel={t("common.clear")}
            />
            {typeFilterChoices.length > 0 ? (
              <div
                className="segmented cleanup-type-filter"
                role="group"
                aria-label={t("cleanup.filterLabel")}
              >
                {typeFilterChoices.map((value) => (
                  <button
                    key={value}
                    type="button"
                    data-cleanup-filter={value}
                    className={typeFilter === value ? "is-active" : ""}
                    aria-pressed={typeFilter === value}
                    onClick={() => setTypeFilter(value)}
                  >
                    {t(`cleanup.${typeFilterKey[value]}`)}
                  </button>
                ))}
              </div>
            ) : null}
          </div>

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

          <SelectionBar
            label={t("cleanup.selectedCount", { count: selectedItems.length })}
            value={formatBytes(selectedBytes, locale)}
            hint={
              selectedItems.length === 0 ? t("cleanup.selectHint") : undefined
            }
          >
            <Button
              variant={embedded ? "ghost" : "primary"}
              disabled={selectedItems.length === 0 || preview.isPending}
              icon={<Trash2 size={15} />}
              onClick={() => preview.mutate()}
            >
              {t("cleanup.review")}
            </Button>
          </SelectionBar>
        </section>
      </div>

      <Dialog.Root open={reviewOpen} onOpenChange={setReviewOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content
            className="dialog-content cleanup-dialog"
            {...reviewFocus}
          >
            <DialogHeader
              title={t("cleanup.review")}
              description={t("cleanup.reviewSubtitle")}
              actions={<DialogCloseButton />}
            />
            {plan ? (
              <>
                <div className="dialog-body">
                  <div className="cleanup-review-summary">
                    <div>
                      <span>
                        {t("cleanup.selectedCount", {
                          count: plan.items.length,
                        })}
                      </span>
                      <strong>
                        {formatBytes(plan.total_allocated, locale)}
                      </strong>
                    </div>
                    <Tag>{t("cleanup.reviewNote")}</Tag>
                  </div>
                  <p className="cleanup-review-ledger">
                    <ShieldCheck size={14} aria-hidden="true" />
                    <span>
                      {t(
                        pluralize(
                          plan.items.length,
                          "cleanup.ledgerOne",
                          "cleanup.ledgerMany",
                        ),
                        {
                          count: formatCount(plan.items.length, locale),
                          size: formatBytes(plan.total_allocated, locale),
                          mode:
                            mode === "permanent"
                              ? t("cleanup.deletePermanently")
                              : t("cleanup.moveToTrash"),
                        },
                      )}
                    </span>
                  </p>
                  <CleanupReviewList
                    items={plan.items}
                    selectedById={selectedById}
                    locale={locale}
                  />
                  {plan.warnings.map((warning) => (
                    <p className="cleanup-warning" key={warning}>
                      <AlertTriangle size={14} /> {warning}
                    </p>
                  ))}
                  {duplicateConflicts > 0 ? (
                    <p className="cleanup-warning">
                      <AlertTriangle size={14} />{" "}
                      {t("cleanup.duplicateAllSelected")}
                    </p>
                  ) : null}
                  {hasLeftovers ? (
                    <p className="cleanup-warning">
                      <AlertTriangle size={14} /> {t("cleanup.leftoverWarning")}
                    </p>
                  ) : null}
                  <div className="cleanup-mode">
                    <span className="field-label">{t("cleanup.mode")}</span>
                    <div
                      className="segmented wide"
                      role="group"
                      aria-label={t("cleanup.mode")}
                    >
                      <button
                        type="button"
                        className={mode === "trash" ? "is-active" : ""}
                        aria-pressed={mode === "trash"}
                        onClick={() => setMode("trash")}
                      >
                        <Trash2 size={13} /> {t("cleanup.moveToTrash")}
                      </button>
                      <button
                        type="button"
                        className={
                          mode === "permanent" ? "is-active danger" : ""
                        }
                        aria-pressed={mode === "permanent"}
                        onClick={() => setMode("permanent")}
                      >
                        {t("cleanup.deletePermanently")}
                      </button>
                    </div>
                  </div>
                  {mode === "permanent" ? (
                    <div className="permanent-warning">
                      <AlertTriangle size={16} />
                      <div>
                        <strong>{t("cleanup.permanentWarning")}</strong>
                      </div>
                    </div>
                  ) : null}
                </div>
                <div className="dialog-actions">
                  <Dialog.Close asChild>
                    <Button type="button" variant="ghost">
                      {t("common.cancel")}
                    </Button>
                  </Dialog.Close>
                  <Button
                    variant={mode === "permanent" ? "danger" : "primary"}
                    disabled={execute.isPending}
                    loading={execute.isPending}
                    icon={<Trash2 size={15} />}
                    onClick={() => void requestExecute()}
                  >
                    {mode === "permanent"
                      ? t("cleanup.executeDelete", {
                          size: formatBytes(plan.total_allocated, locale),
                        })
                      : t("cleanup.executeTrash", {
                          size: formatBytes(plan.total_allocated, locale),
                        })}
                  </Button>
                </div>
              </>
            ) : (
              <div className="cleanup-loading">
                <Spinner size={18} /> {t("cleanup.preflight")}
              </div>
            )}
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root open={resultOpen} onOpenChange={setResultOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content
            className="dialog-content cleanup-result-dialog"
            {...resultFocus}
          >
            <DialogCloseButton />
            <div className="result-icon">
              <Check size={24} />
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
                <p className="result-note">{t("cleanup.trashReassurance")}</p>
                <p className="result-note">
                  {t("cleanup.resultTrashWaiting", {
                    size: formatBytes(result.bytes, locale),
                  })}
                </p>
                <TextButton
                  type="button"
                  className="result-note-action"
                  onClick={showTrash}
                >
                  {t("cleanup.showTrash")}
                </TextButton>
              </>
            ) : null}
            {result && mode === "permanent" && result.removed > 0 ? (
              <p className="result-note">
                {t("cleanup.resultDeletedNote", {
                  size: formatBytes(result.bytes, locale),
                })}
              </p>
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
            <div className="dialog-actions">
              <Button
                type="button"
                onClick={() => setResultOpen(false)}
                variant="primary"
              >
                {t("cleanup.done")}
              </Button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      </Dialog.Root>

      <Dialog.Root open={rulesOpen} onOpenChange={setRulesOpen}>
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content
            className="dialog-content cleanup-rules-dialog"
            {...rulesFocus}
          >
            <DialogHeader
              title={t("cleanup.rulesTitle")}
              description={t("cleanup.rulesSubtitle")}
              actions={<DialogCloseButton />}
            />
            <div className="dialog-body cleanup-rules-body">
              <div className="cleanup-rule-row">
                <span>{t("cleanup.ruleLargeFiles")}</span>
                <Select
                  aria-label={t("cleanup.ruleLargeFiles")}
                  value={String(
                    settingsQuery.data?.cleanup_large_file_mb ?? 500,
                  )}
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
                  value={String(
                    settingsQuery.data?.cleanup_old_file_days ?? 365,
                  )}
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
            <div className="dialog-actions">
              <Button
                type="button"
                variant="primary"
                onClick={() => setRulesOpen(false)}
              >
                {t("cleanup.done")}
              </Button>
            </div>
          </Dialog.Content>
        </Dialog.Portal>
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
