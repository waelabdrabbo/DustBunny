import { useEffect, useMemo, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowsClockwiseIcon,
  BrainIcon,
  CheckCircleIcon,
  CaretDownIcon,
  CircleIcon,
  CodeIcon,
  CubeIcon,
  ShieldCheckIcon,
  TerminalIcon,
  WarningIcon,
  XCircleIcon,
} from "@phosphor-icons/react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { api, onRuntimesProgress } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import { cn, formatBytes, formatCount, formatRelative } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import type {
  RuntimeGroup,
  RuntimeItem,
  RuntimeKind,
  RuntimePlan,
  RuntimePlanStep,
} from "@/lib/types";
import { useReturnFocus } from "@/lib/useReturnFocus";
import Button from "@/components/Button";
import DialogCloseButton from "@/components/DialogCloseButton";
import DialogHeader from "@/components/DialogHeader";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import RetryAction from "@/components/RetryAction";
import Select from "@/components/Select";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
import Tooltip from "@/components/Tooltip";
import RuntimeMark from "./RuntimeMark";

export const runtimesQueryKey = ["runtimes"] as const;

const aiRuntimes: RuntimeKind[] = [
  "ollama",
  "lm_studio",
  "hugging_face",
  "comfy_ui",
];
const containerRuntimes: RuntimeKind[] = ["docker", "podman"];
const sdkRuntimes: RuntimeKind[] = ["xcode", "package_manager"];

type ModelSort = "size" | "recent";
type StepState = "pending" | "running" | "done" | "failed";

function mtimeIso(mtime: number | null): string | null {
  return mtime ? new Date(mtime * 1000).toISOString() : null;
}

export function itemTitle(item: RuntimeItem, t: TFunction): string {
  switch (item.kind) {
    case "model":
    case "dataset":
      return item.name;
    case "package_cache":
      return t(`runtimes.package.${item.name}`, { defaultValue: item.name });
    case "simulator_runtime":
      return t("runtimes.kind.simulator_runtime", { name: item.name });
    case "device_support":
      return item.name;
    default:
      return t(`runtimes.kind.${item.kind}`);
  }
}

export function sortModels(items: RuntimeItem[], sort: ModelSort) {
  return [...items].sort((left, right) =>
    sort === "size"
      ? right.bytes - left.bytes || left.name.localeCompare(right.name)
      : (right.mtime ?? 0) - (left.mtime ?? 0) ||
        left.name.localeCompare(right.name),
  );
}

function CommandPreview({ command }: { command: string[] }) {
  return (
    <code className="runtimes-command" dir="ltr">
      {command.join(" ")}
    </code>
  );
}

function SafetyTag({ item }: { item: Pick<RuntimeItem, "safety"> }) {
  const { t } = useTranslation();
  if (item.safety !== "risky") return null;
  return <Tag tone="danger">{t("apps.safetyRisky")}</Tag>;
}

function RuntimeRow({
  item,
  checked,
  onToggle,
}: {
  item: RuntimeItem;
  checked: boolean;
  onToggle: (id: string) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const title = itemTitle(item, t);
  const ltrTitle = item.kind === "model" || item.kind === "dataset";
  const meta: string[] = [];
  if (item.detail) meta.push(item.detail);
  if (item.count !== null) {
    meta.push(
      t(`runtimes.count.${item.kind}`, {
        count: item.count,
        formatted: formatCount(item.count, locale),
        defaultValue: formatCount(item.count, locale),
      }),
    );
  }
  const when = mtimeIso(item.mtime);
  return (
    <li
      className={cn("runtimes-row", checked && "is-selected")}
      data-runtime-item={item.id}
    >
      <label className="runtimes-row-check">
        <input
          type="checkbox"
          className="runtimes-check"
          checked={checked}
          onChange={() => onToggle(item.id)}
          aria-label={t("runtimes.selectItem", { name: title })}
        />
      </label>
      <button
        type="button"
        className="runtimes-row-main"
        aria-pressed={checked}
        onClick={() => onToggle(item.id)}
      >
        <span className="runtimes-row-copy">
          <span className="runtimes-row-title">
            <strong dir={ltrTitle ? "ltr" : "auto"}>{title}</strong>
            <SafetyTag item={item} />
            {item.in_use ? (
              <Tag tone="warning">{t("runtimes.inUse")}</Tag>
            ) : null}
          </span>
          <span className="runtimes-row-meta">
            {meta.map((part, index) => (
              <span key={`${part}-${index}`} dir="auto">
                {part}
              </span>
            ))}
            {when ? (
              <span dir="auto">
                {t("runtimes.modified", { when: formatRelative(when, locale) })}
              </span>
            ) : null}
            {item.shared_bytes > 0 ? (
              <span className="runtimes-shared" dir="auto">
                {t("runtimes.sharedLayers", {
                  size: formatBytes(item.shared_bytes, locale),
                })}
              </span>
            ) : null}
          </span>
          {item.command ? <CommandPreview command={item.command} /> : null}
        </span>
        <span className="runtimes-row-size">
          {item.measuring ? (
            <Spinner size={12} />
          ) : (
            formatBytes(item.bytes, locale)
          )}
        </span>
      </button>
    </li>
  );
}

function GroupStatus({ group }: { group: RuntimeGroup }) {
  const { t } = useTranslation();
  if (group.status === "ready") return null;
  return (
    <p className="runtimes-status" role="status">
      <WarningIcon size={14} aria-hidden="true" />
      {t(`runtimes.status.${group.status}`, {
        runtime: t(`runtimes.runtime.${group.runtime}`),
      })}
    </p>
  );
}

function TriCheckbox({
  ids,
  selected,
  label,
  onToggle,
}: {
  ids: string[];
  selected: Set<string>;
  label: string;
  onToggle: (on: boolean) => void;
}) {
  const picked = ids.filter((id) => selected.has(id)).length;
  const all = ids.length > 0 && picked === ids.length;
  const some = picked > 0 && !all;
  const input = useRef<HTMLInputElement>(null);
  useEffect(() => {
    if (input.current) input.current.indeterminate = some;
  }, [some]);
  return (
    <input
      ref={input}
      type="checkbox"
      className="runtimes-check"
      checked={all}
      disabled={ids.length === 0}
      onChange={() => onToggle(!all)}
      aria-label={label}
    />
  );
}

function GroupHead({
  group,
  open,
  selected,
  onToggleOpen,
  onToggleItems,
}: {
  group: RuntimeGroup;
  open: boolean;
  selected: Set<string>;
  onToggleOpen: () => void;
  onToggleItems: (on: boolean) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const runtime = t(`runtimes.runtime.${group.runtime}`);
  const daemon = containerRuntimes.includes(group.runtime);
  const ids = group.items.filter((item) => !item.in_use).map((item) => item.id);
  const count = group.items.length;
  const picked = ids.filter((id) => selected.has(id)).length;
  const toggle = (
    <button
      type="button"
      className="runtimes-group-main"
      aria-expanded={open}
      aria-controls={count > 0 ? `runtimes-group-${group.runtime}` : undefined}
      onClick={onToggleOpen}
    >
      <RuntimeMark runtime={group.runtime} />
      <span className="runtimes-group-identity">
        <span className="runtimes-group-title">
          <strong>{runtime}</strong>
          {daemon ? (
            <Tag tone={group.status === "ready" ? "live" : "warning"}>
              {t(
                group.status === "ready"
                  ? "runtimes.daemonRunning"
                  : "runtimes.daemonStopped",
              )}
            </Tag>
          ) : null}
          {picked > 0 ? (
            <span className="runtimes-group-selected">
              {t("runtimes.groupSelected", {
                count: picked,
                formatted: formatCount(picked, locale),
              })}
            </span>
          ) : null}
        </span>
        {count > 0 ? (
          <span className="runtimes-group-subtitle">
            <span>
              {t("runtimes.groupItems", {
                count,
                formatted: formatCount(count, locale),
              })}
            </span>
            {group.location ? (
              <>
                <span className="runtimes-group-dot" aria-hidden="true">
                  ·
                </span>
                <span className="runtimes-group-path" dir="ltr">
                  {group.location}
                </span>
              </>
            ) : null}
          </span>
        ) : null}
      </span>
      <span className="runtimes-group-size">
        {group.items.some((item) => item.measuring) ? (
          <Spinner size={10} />
        ) : (
          formatBytes(group.total_bytes, locale)
        )}
      </span>
      <CaretDownIcon
        size={14}
        className={cn(
          "runtimes-group-chevron",
          open && "is-open",
          count === 0 && "is-idle",
        )}
        aria-hidden="true"
      />
    </button>
  );
  return (
    <div className="runtimes-group-head">
      <label className="runtimes-group-check">
        <TriCheckbox
          ids={ids}
          selected={selected}
          label={t("runtimes.selectAllIn", { section: runtime })}
          onToggle={onToggleItems}
        />
      </label>
      <Tooltip value={group.location ?? undefined}>{toggle}</Tooltip>
    </div>
  );
}

function SelectAll({
  ids,
  selected,
  label,
  onToggle,
}: {
  ids: string[];
  selected: Set<string>;
  label: string;
  onToggle: (on: boolean) => void;
}) {
  const { t } = useTranslation();
  return (
    <label className="runtimes-bulk">
      <TriCheckbox
        ids={ids}
        selected={selected}
        label={label}
        onToggle={onToggle}
      />
      <span>{t("common.all")}</span>
    </label>
  );
}

function SectionHead({
  id,
  icon: Icon,
  title,
  actions,
  className,
}: {
  id: string;
  icon: typeof BrainIcon;
  title: string;
  actions?: React.ReactNode;
  className?: string;
}) {
  return (
    <header className={cn("runtimes-section-head", className)}>
      <h2 id={id}>
        <Icon size={18} aria-hidden="true" />
        {title}
      </h2>
      {actions ? (
        <div className="runtimes-section-actions">{actions}</div>
      ) : null}
    </header>
  );
}

function RuntimeReviewDialog({
  itemIds,
  onClose,
}: {
  itemIds: string[] | null;
  onClose: () => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const toast = useAppStore((state) => state.toast);
  const queryClient = useQueryClient();
  const returnFocus = useReturnFocus();
  const [plan, setPlan] = useState<RuntimePlan | null>(null);
  const [planError, setPlanError] = useState<string | null>(null);
  const [executeError, setExecuteError] = useState<string | null>(null);
  const [steps, setSteps] = useState<Record<string, StepState>>({});
  const lastRequest = useRef<string[] | null>(null);

  const planMutation = useMutation({
    mutationFn: (ids: string[]) => api.runtimesPlan(ids),
    onMutate: () => {
      setPlan(null);
      setPlanError(null);
      setExecuteError(null);
      setSteps({});
    },
    onSuccess: (next) => setPlan(next),
    onError: (error) => setPlanError(errorMessage(error)),
  });

  const requestPlan = planMutation.mutate;
  useEffect(() => {
    if (!itemIds || lastRequest.current === itemIds) return;
    lastRequest.current = itemIds;
    requestPlan(itemIds);
  }, [itemIds, requestPlan]);

  const executeMutation = useMutation({
    mutationFn: async (current: RuntimePlan) => {
      setSteps(
        Object.fromEntries(current.steps.map((step) => [step.id, "pending"])),
      );
      const unlisten = await onRuntimesProgress((event) => {
        if (event.token !== current.token) return;
        setSteps((previous) => ({
          ...previous,
          [event.id]:
            event.phase === "started"
              ? "running"
              : event.ok
                ? "done"
                : "failed",
        }));
      });
      try {
        return await api.runtimesExecute(current.token);
      } finally {
        unlisten();
      }
    },
    onSuccess: (result) => {
      const message = t("runtimes.resultMessage", {
        count: result.removed,
        size: formatBytes(result.bytes, locale),
      });
      toast({
        title: t("runtimes.resultTitle"),
        message:
          result.failed > 0
            ? `${message} · ${t("cleanup.resultFailed", { count: result.failed })}`
            : message,
        tone: result.failed > 0 ? "neutral" : "success",
      });
      void queryClient.invalidateQueries({ queryKey: runtimesQueryKey });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      if (result.failed === 0) {
        setPlan(null);
        onClose();
      } else {
        const failure = result.steps.find((step) => !step.ok)?.message;
        setExecuteError(failure ?? null);
      }
    },
    onError: (error) => setExecuteError(errorMessage(error)),
  });

  const running = executeMutation.isPending;
  const finished = executeMutation.isSuccess;
  const stepIcon = (step: RuntimePlanStep) => {
    const state = steps[step.id];
    if (state === "running") return <Spinner size={14} />;
    if (state === "done")
      return <CheckCircleIcon size={14} className="runtimes-step-done" />;
    if (state === "failed")
      return <XCircleIcon size={14} className="runtimes-step-failed" />;
    if (state === "pending")
      return <CircleIcon size={14} className="runtimes-step-pending" />;
    return (
      <span className={cn("safety-dot", step.safety)} aria-hidden="true" />
    );
  };

  return (
    <Dialog.Root
      open={Boolean(itemIds)}
      onOpenChange={(next) => {
        if (!next && !running) onClose();
      }}
    >
      {itemIds ? (
        <Dialog.Portal>
          <Dialog.Overlay className="dialog-overlay" />
          <Dialog.Content
            className="dialog-content cleanup-dialog runtimes-review-dialog"
            {...returnFocus}
          >
            <DialogHeader
              title={t("runtimes.reviewTitle")}
              description={t("runtimes.reviewExplanation")}
              actions={<DialogCloseButton />}
            />
            <div className="dialog-body runtimes-review-body">
              {planError ? (
                <div className="apps-review-error" role="alert">
                  <p className="form-error">{t("runtimes.planFailed")}</p>
                  <small>{planError}</small>
                  <RetryAction
                    label={t("common.retry")}
                    onClick={() => itemIds && requestPlan(itemIds)}
                  />
                </div>
              ) : plan ? (
                <>
                  <p className="cleanup-review-ledger">
                    <ShieldCheckIcon size={14} aria-hidden="true" />
                    <span>
                      {t("runtimes.ledger", {
                        count: plan.steps.length,
                        size: formatBytes(plan.total_bytes, locale),
                      })}
                    </span>
                  </p>
                  <ol
                    className="runtimes-review-list"
                    aria-label={t("runtimes.stepsLabel")}
                  >
                    {plan.steps.map((step) => (
                      <li
                        key={step.id}
                        className="runtimes-review-step"
                        data-step-state={steps[step.id] ?? "planned"}
                      >
                        <span className="runtimes-review-state">
                          {stepIcon(step)}
                        </span>
                        <div className="runtimes-review-copy">
                          <span className="runtimes-review-title">
                            <RuntimeMark runtime={step.runtime} />
                            <strong
                              dir={
                                step.kind === "model" || step.kind === "dataset"
                                  ? "ltr"
                                  : "auto"
                              }
                            >
                              {itemTitle(
                                {
                                  ...step,
                                  detail: null,
                                  measuring: false,
                                  shared_bytes: 0,
                                  count: null,
                                  mtime: null,
                                  default_selected: false,
                                  command: step.command,
                                  path: null,
                                  requires_daemon: false,
                                  in_use: false,
                                },
                                t,
                              )}
                            </strong>
                          </span>
                          {step.command ? (
                            <span className="runtimes-review-action">
                              <TerminalIcon size={13} aria-hidden="true" />
                              <span>{t("runtimes.willRun")}</span>
                              <CommandPreview command={step.command} />
                            </span>
                          ) : (
                            <span className="runtimes-review-action">
                              <span>
                                {t("runtimes.willTrash", {
                                  count: step.paths.length,
                                })}
                              </span>
                              {step.paths.map((path) => (
                                <Tooltip value={path} key={path}>
                                  <span
                                    className="cleanup-review-path"
                                    dir="ltr"
                                    tabIndex={0}
                                  >
                                    {path}
                                  </span>
                                </Tooltip>
                              ))}
                            </span>
                          )}
                        </div>
                        <span className="runtimes-row-size">
                          {formatBytes(step.bytes, locale)}
                        </span>
                      </li>
                    ))}
                  </ol>
                  {plan.warnings.map((warning) => (
                    <p className="cleanup-warning" key={warning}>
                      <WarningIcon size={14} aria-hidden="true" /> {warning}
                    </p>
                  ))}
                </>
              ) : (
                <div className="cleanup-loading">
                  <Spinner size={18} /> {t("runtimes.planProgress")}
                </div>
              )}
              {executeError ? (
                <p className="form-error" role="alert">
                  {executeError}
                </p>
              ) : null}
            </div>
            <div className="dialog-actions">
              <Dialog.Close asChild>
                <Button type="button" variant="ghost" disabled={running}>
                  {finished ? t("common.close") : t("common.cancel")}
                </Button>
              </Dialog.Close>
              {!finished ? (
                <Button
                  variant="primary"
                  disabled={!plan || plan.steps.length === 0 || running}
                  loading={running}
                  onClick={() => plan && executeMutation.mutate(plan)}
                >
                  {t("runtimes.execute", {
                    size: formatBytes(plan?.total_bytes ?? 0, locale),
                  })}
                </Button>
              ) : null}
            </div>
          </Dialog.Content>
        </Dialog.Portal>
      ) : null}
    </Dialog.Root>
  );
}

export default function RuntimesPanel() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const queryClient = useQueryClient();
  const toast = useAppStore((state) => state.toast);
  const query = useQuery({
    queryKey: runtimesQueryKey,
    queryFn: () => api.runtimesProbe(false),
    staleTime: 60_000,
  });
  const refresh = useMutation({
    mutationFn: () => api.runtimesProbe(true),
    onSuccess: (groups) => queryClient.setQueryData(runtimesQueryKey, groups),
    onError: (error) =>
      toast({
        title: t("runtimes.errorTitle"),
        message: errorMessage(error),
        tone: "danger",
      }),
  });
  const [selected, setSelected] = useState<Set<string>>(new Set());
  const [expanded, setExpanded] = useState<Set<RuntimeKind>>(new Set());
  const [sort, setSort] = useState<ModelSort>("size");
  const [review, setReview] = useState<string[] | null>(null);
  const seen = useRef<Set<string>>(new Set());

  const groups = useMemo(() => query.data ?? [], [query.data]);
  const items = useMemo(() => groups.flatMap((group) => group.items), [groups]);

  useEffect(() => {
    const available = new Set(items.map((item) => item.id));
    const fresh = items.filter((item) => !seen.current.has(item.id));
    seen.current = available;
    setSelected((current) => {
      const next = new Set([...current].filter((id) => available.has(id)));
      for (const item of fresh) {
        if (item.default_selected) next.add(item.id);
      }
      const unchanged =
        next.size === current.size && [...next].every((id) => current.has(id));
      return unchanged ? current : next;
    });
  }, [items]);

  const toggle = (id: string) =>
    setSelected((current) => {
      const next = new Set(current);
      if (next.has(id)) next.delete(id);
      else next.add(id);
      return next;
    });

  const setMany = (ids: string[], on: boolean) =>
    setSelected((current) => {
      const next = new Set(current);
      for (const id of ids) {
        if (on) next.add(id);
        else next.delete(id);
      }
      return next;
    });

  const toggleGroup = (runtime: RuntimeKind) =>
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(runtime)) next.delete(runtime);
      else next.add(runtime);
      return next;
    });

  const bulkControl = (title: string, groupItems: RuntimeItem[]) => {
    const ids = groupItems
      .filter((item) => !item.in_use)
      .map((item) => item.id);
    return (
      <SelectAll
        ids={ids}
        selected={selected}
        label={t("runtimes.selectAllIn", { section: title })}
        onToggle={(on) => setMany(ids, on)}
      />
    );
  };

  const selectedItems = items.filter((item) => selected.has(item.id));
  const selectedBytes = selectedItems.reduce(
    (total, item) => total + item.bytes,
    0,
  );
  const inGroups = (kinds: RuntimeKind[]) =>
    groups.filter((group) => kinds.includes(group.runtime));
  const aiGroups = inGroups(aiRuntimes).map((group) => ({
    ...group,
    items: sortModels(group.items, sort),
  }));
  const aiItems = aiGroups.flatMap((group) => group.items);
  const containerGroups = inGroups(containerRuntimes);
  const sdkGroups = inGroups(sdkRuntimes);
  const measuring = items.some((item) => item.measuring);
  const selectedMeasuring = selectedItems.some((item) => item.measuring);
  const refreshing = refresh.isPending;

  if (query.isPending) {
    return (
      <div className="runtimes-view" aria-busy="true">
        <div className="cleanup-loading">
          <Spinner size={18} /> {t("runtimes.probing")}
        </div>
      </div>
    );
  }

  if (query.isError && !query.data) {
    return (
      <div className="runtimes-view">
        <EmptyState
          size="large"
          icon={WarningIcon}
          title={t("runtimes.errorTitle")}
          detail={errorMessage(query.error)}
          action={{
            label: t("common.retry"),
            primary: true,
            onClick: () => void query.refetch(),
          }}
        />
      </div>
    );
  }

  if (groups.length === 0) {
    return (
      <div className="runtimes-view">
        <EmptyState
          size="large"
          icon={CubeIcon}
          title={t("runtimes.emptyTitle")}
          body={t("runtimes.emptyBody")}
          action={{
            label: t("runtimes.refresh"),
            onClick: () => refresh.mutate(),
          }}
        />
      </div>
    );
  }

  const panelControls = (
    <>
      <span className="runtimes-measuring" role="status">
        {measuring ? (
          <>
            <Spinner size={12} /> {t("runtimes.measuring")}
          </>
        ) : null}
      </span>
      <IconButton
        size="sm"
        label={t("runtimes.refresh")}
        disabled={refreshing}
        onClick={() => refresh.mutate()}
      >
        {refreshing ? <Spinner size={12} /> : <ArrowsClockwiseIcon />}
      </IconButton>
    </>
  );

  const groupBlocks = (
    list: RuntimeGroup[],
    emptyNote: (group: RuntimeGroup) => string | null,
  ) =>
    list.map((group) => {
      const note = emptyNote(group);
      const open = expanded.has(group.runtime);
      const ids = group.items
        .filter((item) => !item.in_use)
        .map((item) => item.id);
      return (
        <div
          className={cn("runtimes-group", open && "is-open")}
          key={group.runtime}
        >
          <GroupHead
            group={group}
            open={open}
            selected={selected}
            onToggleOpen={() => toggleGroup(group.runtime)}
            onToggleItems={(on) => setMany(ids, on)}
          />
          <GroupStatus group={group} />
          {group.items.length === 0 && note ? (
            <p className="runtimes-note">{note}</p>
          ) : null}
          {open && group.items.length > 0 ? (
            <ul
              className="runtimes-list runtimes-group-items"
              id={`runtimes-group-${group.runtime}`}
            >
              {group.items.map((item) => (
                <RuntimeRow
                  key={item.id}
                  item={item}
                  checked={selected.has(item.id)}
                  onToggle={toggle}
                />
              ))}
            </ul>
          ) : null}
        </div>
      );
    });

  const sections: {
    id: string;
    icon: typeof BrainIcon;
    title: string;
    actions?: React.ReactNode;
    content: React.ReactNode;
  }[] = [];

  if (aiGroups.length > 0) {
    sections.push({
      id: "runtimes-ai",
      icon: BrainIcon,
      title: t("runtimes.sectionAi"),
      actions: (
        <>
          <div className="runtimes-sort">
            <span className="field-label">{t("apps.sortLabel")}</span>
            <Select
              aria-label={t("apps.sortLabel")}
              value={sort}
              onValueChange={(value) => setSort(value as ModelSort)}
              options={[
                { value: "size", label: t("runtimes.sortSize") },
                { value: "recent", label: t("runtimes.sortRecent") },
              ]}
            />
          </div>
          {bulkControl(t("runtimes.sectionAi"), aiItems)}
        </>
      ),
      content: groupBlocks(aiGroups, () => t("runtimes.nothingStored")),
    });
  }

  if (containerGroups.length > 0) {
    sections.push({
      id: "runtimes-containers",
      icon: CubeIcon,
      title: t("runtimes.sectionContainers"),
      actions: bulkControl(
        t("runtimes.sectionContainers"),
        containerGroups.flatMap((group) => group.items),
      ),
      content: groupBlocks(containerGroups, (group) =>
        group.status === "ready" ? t("runtimes.nothingToPrune") : null,
      ),
    });
  }

  if (sdkGroups.length > 0) {
    sections.push({
      id: "runtimes-sdks",
      icon: CodeIcon,
      title: t("runtimes.sectionSdks"),
      actions: bulkControl(
        t("runtimes.sectionSdks"),
        sdkGroups.flatMap((group) => group.items),
      ),
      content: groupBlocks(sdkGroups, () => t("runtimes.nothingStored")),
    });
  }

  const [lead, ...rest] = sections;
  if (!lead) return null;

  return (
    <div className="runtimes-view">
      <section className="runtimes-panel" aria-label={t("runtimes.title")}>
        <SectionHead
          className="runtimes-panel-head"
          id={lead.id}
          icon={lead.icon}
          title={lead.title}
          actions={
            <>
              {lead.actions}
              {panelControls}
            </>
          }
        />
        <div className="runtimes-scroll">
          <section className="runtimes-section" aria-labelledby={lead.id}>
            {lead.content}
          </section>
          {rest.map((section) => (
            <section
              className="runtimes-section"
              aria-labelledby={section.id}
              key={section.id}
            >
              <SectionHead
                id={section.id}
                icon={section.icon}
                title={section.title}
                actions={section.actions}
              />
              {section.content}
            </section>
          ))}
        </div>

        <div className="runtimes-footer apps-footer">
          <span className="apps-footer-figure">
            <strong>{formatBytes(selectedBytes, locale)}</strong>
            <small>
              {t("runtimes.footerSelected", {
                count: selectedItems.length,
                formatted: formatCount(selectedItems.length, locale),
              })}
            </small>
          </span>
          <Button
            variant="primary"
            disabled={selectedItems.length === 0 || selectedMeasuring}
            onClick={(event) => {
              event.currentTarget.focus();
              setReview(selectedItems.map((item) => item.id));
            }}
          >
            {t("runtimes.review")}
          </Button>
        </div>
      </section>

      <RuntimeReviewDialog itemIds={review} onClose={() => setReview(null)} />
    </div>
  );
}
