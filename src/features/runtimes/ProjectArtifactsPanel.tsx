import { useCallback, useMemo, useState } from "react";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowsClockwiseIcon,
  FolderOpenIcon,
  PackageIcon,
  WarningIcon,
} from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import {
  cn,
  compactPath,
  formatBytes,
  formatCount,
  formatRelative,
} from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type { DeleteMode, ProjectArtifactKind } from "@/lib/types";
import Button from "@/components/Button";
import Checkbox from "@/components/Checkbox";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import InlineLoading from "@/components/InlineLoading";
import SearchField from "@/components/SearchField";
import Select from "@/components/Select";
import SelectionBar from "@/components/SelectionBar";
import SizeFigure from "@/components/SizeFigure";
import Tag from "@/components/Tag";

type SortMode = "stale" | "size";
type KindFilter = "all" | ProjectArtifactKind;

export default function ProjectArtifactsPanel() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const revealLabel = useRevealLabel();
  const toast = useAppStore((s) => s.toast);
  const queryClient = useQueryClient();

  const [customRoots, setCustomRoots] = useState<string[] | null>(null);
  const [search, setSearch] = useState("");
  const [kindFilter, setKindFilter] = useState<KindFilter>("all");
  const [sortMode, setSortMode] = useState<SortMode>("stale");
  const [selected, setSelected] = useState<Set<string>>(new Set());

  const sweep = useQuery({
    queryKey: ["projectArtifacts", customRoots],
    queryFn: () => api.runtimesSweepProjects(customRoots),
  });

  const visible = useMemo(() => {
    const query = search.trim().toLowerCase();
    const list = (sweep.data?.artifacts ?? []).filter((item) => {
      if (kindFilter !== "all" && item.kind !== kindFilter) return false;
      if (!query) return true;
      return (
        item.project_name.toLowerCase().includes(query) ||
        item.artifact_path.toLowerCase().includes(query) ||
        item.artifact_name.toLowerCase().includes(query)
      );
    });
    return [...list].sort((a, b) =>
      sortMode === "size"
        ? b.bytes - a.bytes || a.project_mtime - b.project_mtime
        : a.project_mtime - b.project_mtime || b.bytes - a.bytes,
    );
  }, [sweep.data?.artifacts, search, kindFilter, sortMode]);

  const selectedItems = useMemo(
    () => visible.filter((item) => selected.has(item.id)),
    [visible, selected],
  );
  const selectedBytes = useMemo(
    () => selectedItems.reduce((sum, item) => sum + item.bytes, 0),
    [selectedItems],
  );

  const toggle = useCallback((id: string) => {
    setSelected((prev) => {
      const next = new Set(prev);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });
  }, []);

  const clean = useMutation({
    mutationFn: ({ mode }: { mode: DeleteMode }) =>
      api.runtimesCleanProjectArtifacts(
        selectedItems.map((i) => i.artifact_path),
        mode,
        true,
      ),
    onSuccess: (res) => {
      setSelected(new Set());
      toast({
        title: t("runtimes.projectsCleanedTitle"),
        message: t("runtimes.projectsCleanedBody", {
          count: formatCount(res.removed, locale),
          size: formatBytes(res.bytes, locale),
        }),
        tone: res.failed > 0 ? "neutral" : "success",
      });
      void queryClient.invalidateQueries({ queryKey: ["projectArtifacts"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
    },
    onError: (err) => {
      toast({
        title: t("errors.generic"),
        message: errorMessage(err),
        tone: "danger",
      });
    },
  });

  const runClean = async (mode: DeleteMode) => {
    if (selectedItems.length === 0 || clean.isPending) return;
    const confirmed = await confirmDestructive({
      title:
        mode === "permanent"
          ? t("runtimes.projectsConfirmPermanentTitle")
          : t("runtimes.projectsConfirmTrashTitle"),
      message: t("runtimes.projectsConfirmBody", {
        count: formatCount(selectedItems.length, locale),
        size: formatBytes(selectedBytes, locale),
      }),
      okLabel:
        mode === "permanent"
          ? t("cleanup.deletePermanently")
          : t("cleanup.moveToTrash"),
      cancelLabel: t("common.cancel"),
      tone: mode === "permanent" ? "danger" : "primary",
    });
    if (confirmed) clean.mutate({ mode });
  };

  return (
    <div className="runtimes-panel">
      <div className="runtimes-panel-head">
        <SearchField
          value={search}
          onChange={setSearch}
          placeholder={t("runtimes.projectsSearchPlaceholder")}
          label={t("runtimes.projectsSearchPlaceholder")}
          clearLabel={t("common.clear")}
        />
        <div className="pro-cleanup-toolbar-end">
          <Select
            aria-label={t("runtimes.projectsFilterKind")}
            value={kindFilter}
            onValueChange={(v) => setKindFilter(v as KindFilter)}
            options={[
              { value: "all", label: t("runtimes.categoryAll") },
              { value: "node_modules", label: "node_modules" },
              { value: "rust_target", label: "Rust target/" },
              { value: "python_venv", label: "Python .venv" },
              { value: "next_build", label: "Next.js .next" },
              { value: "gradle_build", label: "Gradle build/" },
            ]}
          />
          <Select
            aria-label={t("runtimes.projectsSortLabel")}
            value={sortMode}
            onValueChange={(v) => setSortMode(v as SortMode)}
            options={[
              { value: "stale", label: t("runtimes.projectsSortStale") },
              { value: "size", label: t("runtimes.sortSize") },
            ]}
          />
          <IconButton
            type="button"
            size="sm"
            label={t("common.chooseFolder")}
            onClick={async () => {
              const picked = await api.pickFolder(t("common.chooseFolder"));
              if (picked) {
                setCustomRoots([picked]);
                setSelected(new Set());
              }
            }}
          >
            <FolderOpenIcon />
          </IconButton>
          <IconButton
            type="button"
            size="sm"
            label={t("runtimes.refresh")}
            onClick={() => void sweep.refetch()}
          >
            <ArrowsClockwiseIcon />
          </IconButton>
        </div>
      </div>

      <div className="runtimes-scroll">
        {sweep.isLoading ? (
          <InlineLoading label={t("runtimes.projectsScanning")} />
        ) : sweep.isError ? (
          <EmptyState
            icon={WarningIcon}
            surface="card"
            title={t("errors.generic")}
            body={errorMessage(sweep.error)}
            action={{
              label: t("common.retry"),
              primary: true,
              onClick: () => void sweep.refetch(),
            }}
          />
        ) : visible.length === 0 ? (
          <EmptyState
            icon={PackageIcon}
            surface="card"
            title={t("runtimes.projectsEmptyTitle")}
            body={t("runtimes.projectsEmptyBody")}
          />
        ) : (
          <div className="pro-cleanup-card">
            <div className="pro-cleanup-card-list">
              {visible.map((item) => {
                const checked = selected.has(item.id);
                const when =
                  item.project_mtime > 0
                    ? formatRelative(
                        new Date(item.project_mtime * 1000).toISOString(),
                        locale,
                      )
                    : null;
                return (
                  <div
                    key={item.id}
                    className={cn("pro-cleanup-row", checked && "is-selected")}
                  >
                    <label className="cleanup-check">
                      <Checkbox
                        checked={checked}
                        onChange={() => toggle(item.id)}
                        aria-label={`${item.project_name} ${item.artifact_name}`}
                      />
                    </label>
                    <div className="pro-cleanup-row-copy">
                      <div className="pro-cleanup-row-title">
                        <strong>{item.project_name}</strong>
                        <Tag tone="quiet">{item.artifact_name}</Tag>
                      </div>
                      <p className="pro-cleanup-row-path" dir="ltr">
                        {compactPath(item.artifact_path, 76)}
                      </p>
                    </div>
                    <SizeFigure
                      value={formatBytes(item.bytes, locale)}
                      caption={
                        when ? t("runtimes.modified", { when }) : undefined
                      }
                      size="sm"
                    />
                    <IconButton
                      type="button"
                      size="sm"
                      label={revealLabel}
                      onClick={() => void api.revealPath(item.artifact_path)}
                    >
                      <FolderOpenIcon size={14} />
                    </IconButton>
                  </div>
                );
              })}
            </div>
          </div>
        )}
      </div>

      <SelectionBar
        label={t("runtimes.footerSelected", {
          count: selectedItems.length,
          formatted: formatCount(selectedItems.length, locale),
        })}
        value={formatBytes(selectedBytes, locale)}
      >
        <Button
          type="button"
          variant="danger-ghost"
          disabled={selectedItems.length === 0 || clean.isPending}
          onClick={() => void runClean("permanent")}
        >
          {t("cleanup.deletePermanently")}
        </Button>
        <Button
          type="button"
          variant="primary"
          disabled={selectedItems.length === 0 || clean.isPending}
          loading={clean.isPending}
          onClick={() => void runClean("trash")}
        >
          {t("cleanup.moveToTrash")}
        </Button>
      </SelectionBar>
    </div>
  );
}
