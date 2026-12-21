import { Fragment, useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import { FileIcon, FolderIcon, HardDrivesIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import { useFeedback } from "@/lib/feedback";
import { useRowFeedback } from "@/lib/useRowFeedback";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  formatRelative,
  pluralize,
} from "@/lib/format";
import type { TrashEntry, TrashOverview } from "@/lib/types";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import Checkbox from "@/components/Checkbox";
import CleanupResultDialog, {
  type CleanupResultSummary,
} from "@/components/CleanupResultDialog";
import EmptyState from "@/components/EmptyState";
import RowFeedback from "@/components/RowFeedback";
import RowMark from "@/components/RowMark";
import SearchField from "@/components/SearchField";
import SectionFeedback from "@/components/SectionFeedback";
import SectionHeading from "@/components/SectionHeading";
import SelectionBar, {
  SelectionSummary,
  SelectionSummaryMark,
} from "@/components/SelectionBar";
import SizeFigure from "@/components/SizeFigure";
import Tag from "@/components/Tag";
import Toolbar from "@/components/Toolbar";

const NO_ENTRIES: TrashEntry[] = [];
const SECTION = "trash-pane";

function matches(entry: TrashEntry, needle: string): boolean {
  if (!needle) return true;
  return (
    entry.name.toLowerCase().includes(needle) ||
    (entry.original_path?.toLowerCase().includes(needle) ?? false)
  );
}

/**
 * The Trash pane's one read of the Trash and everything done to it: the
 * header, the list and the selection bar all draw from this state.
 */
export function useTrashPane(enabled: boolean, onChanged: () => void) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const queryClient = useQueryClient();
  const feedback = useFeedback();
  const rows = useRowFeedback<string>();
  const [search, setSearch] = useState("");
  const [selected, setSelected] = useState<ReadonlySet<string>>(
    () => new Set(),
  );
  const [restoringPath, setRestoringPath] = useState<string | null>(null);
  const [emptyingMount, setEmptyingMount] = useState<string | null>(null);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);

  const overview = useQuery({
    queryKey: ["trashOverview"],
    queryFn: (): Promise<TrashOverview | null> =>
      typeof api.trashOverview === "function"
        ? api.trashOverview()
        : Promise.resolve(null),
    enabled,
  });

  const entries = overview.data?.entries ?? NO_ENTRIES;
  const needle = search.trim().toLowerCase();
  const visible = useMemo(
    () => entries.filter((entry) => matches(entry, needle)),
    [entries, needle],
  );
  const selectedEntries = useMemo(
    () => entries.filter((entry) => selected.has(entry.path_b64)),
    [entries, selected],
  );
  const selectedBytes = selectedEntries.reduce(
    (total, entry) => total + entry.bytes,
    0,
  );
  const allVisibleSelected =
    visible.length > 0 &&
    visible.every((entry) => selected.has(entry.path_b64));
  const anyVisibleSelected = visible.some((entry) =>
    selected.has(entry.path_b64),
  );

  const refresh = () => {
    void queryClient.invalidateQueries({ queryKey: ["trashOverview"] });
    void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
    void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
    void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
    onChanged();
  };

  const forget = (paths: Iterable<string>) => {
    const gone = new Set(paths);
    setSelected((current) => {
      const next = new Set(current);
      for (const path of gone) next.delete(path);
      return next;
    });
  };

  const toggle = (pathB64: string) =>
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(pathB64)) next.delete(pathB64);
      else next.add(pathB64);
      return next;
    });

  const selectVisible = () =>
    setSelected((current) => {
      const next = new Set(current);
      for (const entry of visible) next.add(entry.path_b64);
      return next;
    });

  const clearVisible = () => forget(visible.map((entry) => entry.path_b64));

  const restoreOne = useMutation({
    mutationFn: (pathB64: string) => api.trashRestore(pathB64),
    onSuccess: (_res, pathB64) => {
      setRestoringPath(null);
      rows.clear(pathB64);
      forget([pathB64]);
      refresh();
    },
    onError: (err, pathB64) => {
      setRestoringPath(null);
      rows.report(pathB64, {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const restoreSelected = useMutation({
    mutationFn: async (paths: string[]) => {
      const restored: string[] = [];
      const failed: Array<{ path: string; message: string }> = [];
      for (const path of paths) {
        try {
          await api.trashRestore(path);
          restored.push(path);
        } catch (err) {
          failed.push({ path, message: errorMessage(err) });
        }
      }
      return { restored, failed };
    },
    onSuccess: ({ restored, failed }) => {
      forget(restored);
      for (const path of restored) rows.clear(path);
      for (const { path, message } of failed) {
        rows.report(path, {
          tone: "error",
          title: t("errors.generic"),
          message,
        });
      }
      if (restored.length > 0) {
        feedback.notifySection(SECTION, {
          tone: "success",
          title: t(
            pluralize(
              restored.length,
              "cleanup.trashRestoredOne",
              "cleanup.trashRestoredMany",
            ),
            { count: formatCount(restored.length, locale) },
          ),
        });
      }
      refresh();
    },
  });

  const deleteSelected = useMutation({
    mutationFn: ({ paths }: { paths: string[]; beforeBytes: number }) =>
      api.trashDelete(paths, true),
    onSuccess: (res, { paths, beforeBytes }) => {
      const failed = new Set(res.errors.map((error) => error.path));
      forget(
        paths.filter((path) => {
          const entry = entries.find((item) => item.path_b64 === path);
          return !entry || !failed.has(entry.path);
        }),
      );
      setResultSummary({
        title: t("cleanup.trashDeletedTitle"),
        removed: res.removed,
        failed: res.failed,
        bytes: res.bytes,
        beforeBytes: Math.max(beforeBytes, res.bytes),
        mode: "permanent",
        errors: res.errors,
        showTrash: false,
      });
      setResultOpen(true);
      refresh();
    },
    onError: (err) => {
      feedback.notifySection(SECTION, {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const emptyVolume = useMutation({
    mutationFn: ({ mount }: { mount: string; beforeBytes: number }) =>
      api.trashEmptyVolume(mount, true),
    onSuccess: (res, { beforeBytes }) => {
      setEmptyingMount(null);
      setResultSummary({
        title: t("cleanup.trashEmptiedTitle"),
        removed: res.removed,
        failed: 0,
        bytes: res.bytes,
        beforeBytes: Math.max(beforeBytes, res.bytes),
        mode: "permanent",
        showTrash: false,
      });
      setResultOpen(true);
      refresh();
    },
    onError: (err) => {
      setEmptyingMount(null);
      feedback.notifySection(SECTION, {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(err),
      });
    },
  });

  const busy =
    restoreSelected.isPending ||
    deleteSelected.isPending ||
    restoreOne.isPending;

  const requestDelete = async () => {
    if (busy || selectedEntries.length === 0) return;
    const returnFocus =
      document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null;
    const ok = await confirmDestructive({
      title: t("cleanup.trashDeleteConfirmTitle"),
      message: t(
        pluralize(
          selectedEntries.length,
          "cleanup.trashDeleteConfirmBodyOne",
          "cleanup.trashDeleteConfirmBodyMany",
        ),
        {
          count: formatCount(selectedEntries.length, locale),
          size: formatBytes(selectedBytes, locale),
        },
      ),
      okLabel: t("cleanup.deletePermanently"),
      cancelLabel: t("common.cancel"),
      tone: "danger",
      returnFocus,
    });
    if (ok) {
      deleteSelected.mutate({
        paths: selectedEntries.map((entry) => entry.path_b64),
        beforeBytes: selectedBytes,
      });
    }
  };

  const requestEmptyVolume = async (
    mount: string,
    items: number,
    bytes: number,
  ) => {
    const ok = await confirmDestructive({
      title: t("cleanup.emptyTrashConfirmTitle"),
      message: t("cleanup.emptyTrashConfirmBody", {
        count: formatCount(items, locale),
        size: formatBytes(bytes, locale),
      }),
      okLabel: t("cleanup.emptyTrash"),
      cancelLabel: t("common.cancel"),
      tone: "danger",
    });
    if (ok) {
      setEmptyingMount(mount);
      emptyVolume.mutate({ mount, beforeBytes: bytes });
    }
  };

  return {
    overview,
    search,
    setSearch,
    visible,
    selected,
    selectedEntries,
    selectedBytes,
    allVisibleSelected,
    anyVisibleSelected,
    toggle,
    selectVisible,
    clearVisible,
    clearSelection: () => setSelected(new Set()),
    rows,
    restoringPath,
    restore: (pathB64: string) => {
      setRestoringPath(pathB64);
      restoreOne.mutate(pathB64);
    },
    restoreSelected: () =>
      restoreSelected.mutate(selectedEntries.map((entry) => entry.path_b64)),
    restoringSelected: restoreSelected.isPending,
    requestDelete,
    deleting: deleteSelected.isPending,
    busy,
    emptyingMount,
    requestEmptyVolume,
    resultSummary,
    resultOpen,
    setResultOpen,
  };
}

export type TrashPaneState = ReturnType<typeof useTrashPane>;

export function TrashToolbar({ pane }: { pane: TrashPaneState }) {
  const { t } = useTranslation();
  return (
    <Toolbar className="cleanup-list-tools">
      <SearchField
        containerClassName="cleanup-search"
        value={pane.search}
        onChange={pane.setSearch}
        placeholder={t("cleanup.searchPlaceholder")}
        label={t("cleanup.searchPlaceholder")}
        clearLabel={t("common.clear")}
      />
    </Toolbar>
  );
}

export function TrashList({ pane }: { pane: TrashPaneState }) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const data = pane.overview.data;
  if (!data || !data.supported) return null;
  const externalVolumes = data.volumes.filter((volume) => volume.is_external);

  return (
    <div className="trash-browser">
      <SectionFeedback anchor={SECTION} className="cleanup-scan-note" />
      {externalVolumes.length > 0 && !pane.search ? (
        <section className="trash-section">
          <SectionHeading
            level={3}
            compact
            title={t("cleanup.externalTrashTitle")}
          />
          <div className="trash-list">
            {externalVolumes.map((volume) => (
              <div key={volume.volume_id} className="trash-row is-volume">
                <RowMark>
                  <HardDrivesIcon size={15} />
                </RowMark>
                <div className="trash-row-copy">
                  <span className="trash-row-name">{volume.volume_name}</span>
                  <span className="trash-row-path" dir="ltr">
                    {volume.mount}
                  </span>
                </div>
                <SizeFigure
                  value={formatBytes(volume.bytes, locale)}
                  caption={t("cleanup.trashItemCount", {
                    count: formatCount(volume.items, locale),
                  })}
                  size="sm"
                />
                <Button
                  type="button"
                  size="sm"
                  variant="danger-ghost"
                  disabled={
                    volume.items === 0 || pane.emptyingMount === volume.mount
                  }
                  loading={pane.emptyingMount === volume.mount}
                  onClick={() =>
                    void pane.requestEmptyVolume(
                      volume.mount,
                      volume.items,
                      volume.bytes,
                    )
                  }
                >
                  {t("cleanup.emptyTrash")}
                </Button>
              </div>
            ))}
          </div>
        </section>
      ) : null}

      {pane.visible.length > 0 ? (
        <div className="trash-list">
          {pane.visible.map((entry) => {
            const checked = pane.selected.has(entry.path_b64);
            return (
              <Fragment key={entry.path_b64}>
                <div className={cn("trash-row", checked && "is-selected")}>
                  <label className="cleanup-check">
                    <Checkbox
                      checked={checked}
                      onChange={() => pane.toggle(entry.path_b64)}
                      aria-label={`${t("cleanup.select")} ${entry.name}`}
                    />
                  </label>
                  <button
                    type="button"
                    className="cleanup-item-main"
                    onClick={() => pane.toggle(entry.path_b64)}
                  >
                    <RowMark className={cn(entry.is_dir && "folder")}>
                      {entry.is_dir ? (
                        <FolderIcon size={15} />
                      ) : (
                        <FileIcon size={15} />
                      )}
                    </RowMark>
                    <span className="trash-row-copy">
                      <span className="trash-row-name" dir="auto">
                        {entry.name}
                        {entry.is_external ? (
                          <Tag tone="quiet">{entry.volume_name}</Tag>
                        ) : null}
                      </span>
                      {entry.original_path ? (
                        <span className="trash-row-path" dir="ltr">
                          {compactPath(entry.original_path, 72)}
                        </span>
                      ) : null}
                    </span>
                    <SizeFigure
                      value={formatBytes(entry.bytes, locale)}
                      caption={
                        entry.deleted_at
                          ? formatRelative(
                              new Date(entry.deleted_at * 1000).toISOString(),
                              locale,
                            )
                          : undefined
                      }
                      size="sm"
                    />
                  </button>
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    disabled={pane.busy}
                    loading={pane.restoringPath === entry.path_b64}
                    onClick={() => pane.restore(entry.path_b64)}
                  >
                    {t("cleanup.trashRestore")}
                  </Button>
                </div>
                <RowFeedback
                  feedback={pane.rows.items.get(entry.path_b64) ?? null}
                  onDismiss={() => pane.rows.clear(entry.path_b64)}
                />
              </Fragment>
            );
          })}
        </div>
      ) : data.entries.length > 0 ? (
        <EmptyState
          className="cleanup-empty-state"
          level={3}
          title={t("cleanup.noMatches")}
        />
      ) : data.restricted ? null : (
        <EmptyState
          illustration={<BrandIllustration kind="clean" />}
          size="large"
          level={3}
          title={t("cleanup.trashEmptyTitle")}
          body={t("cleanup.trashEmptyBody")}
        />
      )}
      <CleanupResultDialog
        open={pane.resultOpen}
        onOpenChange={pane.setResultOpen}
        summary={pane.resultSummary}
      />
    </div>
  );
}

export function TrashSelectionBar({ pane }: { pane: TrashPaneState }) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const data = pane.overview.data;
  if (!data?.supported || data.entries.length === 0) return null;
  const count = pane.selectedEntries.length;
  return (
    <SelectionBar
      value={count > 0 ? formatBytes(pane.selectedBytes, locale) : undefined}
      hint={
        count === 0 ? (
          t("cleanup.trashSelectHint")
        ) : (
          <span className="selection-bar-hint-row">
            <SelectionSummary
              locale={locale}
              items={pane.selectedEntries.map((entry) => ({
                id: entry.path_b64,
                name: entry.name,
                icon: (
                  <SelectionSummaryMark>
                    {entry.is_dir ? (
                      <FolderIcon size={12} />
                    ) : (
                      <FileIcon size={12} />
                    )}
                  </SelectionSummaryMark>
                ),
              }))}
            />
          </span>
        )
      }
    >
      {count > 0 ? (
        <>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={pane.busy}
            onClick={pane.clearSelection}
          >
            {t("common.clear")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="ghost"
            disabled={pane.busy}
            loading={pane.restoringSelected}
            onClick={pane.restoreSelected}
          >
            {t("cleanup.trashRestore")}
          </Button>
          <Button
            type="button"
            size="sm"
            variant="danger"
            disabled={pane.busy}
            loading={pane.deleting}
            onClick={() => void pane.requestDelete()}
          >
            {t("cleanup.deletePermanently")}
          </Button>
        </>
      ) : null}
    </SelectionBar>
  );
}
