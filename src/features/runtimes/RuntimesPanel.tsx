import { useEffect, useMemo, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import { useMutation, useQuery, useQueryClient } from "@tanstack/react-query";
import {
  ArrowsClockwiseIcon,
  CheckCircleIcon,
  CircleIcon,
  FolderOpenIcon,
  ShieldCheckIcon,
  SortAscendingIcon,
  TerminalIcon,
  WarningIcon,
  XCircleIcon,
} from "@phosphor-icons/react";
import type { TFunction } from "i18next";
import { useTranslation } from "react-i18next";
import { api, onRuntimesProgress } from "@/lib/api";
import { confirmDestructive } from "@/lib/confirm";
import { errorMessage } from "@/lib/errors";
import {
  outcomeTone,
  useFeedback,
  useFeedbackState,
  type FeedbackItem,
} from "@/lib/feedback";
import { signalIfInBackground } from "@/lib/window";
import { useRowFeedback } from "@/lib/useRowFeedback";
import {
  cn,
  formatBytes,
  formatCount,
  formatRelative,
  pluralize,
} from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { useHeldValue } from "@/lib/useHeldValue";
import { useRevealLabel } from "@/lib/useNativeLabels";
import type {
  DeleteMode,
  RuntimeGroup,
  RuntimeItem,
  RuntimeKind,
  RuntimePlan,
  RuntimePlanStep,
  SafetyLevel,
} from "@/lib/types";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import CleanupResultDialog, {
  type CleanupResultSummary,
} from "@/components/CleanupResultDialog";
import SelectionBar, { SelectionSummary } from "@/components/SelectionBar";
import Checkbox from "@/components/Checkbox";
import Collapse from "@/components/Collapse";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import Notice from "@/components/Notice";
import SearchField from "@/components/SearchField";
import SegmentedControl from "@/components/SegmentedControl";
import Select from "@/components/Select";
import SizeFigure from "@/components/SizeFigure";
import Spinner from "@/components/Spinner";
import Tag from "@/components/Tag";
import Tooltip from "@/components/Tooltip";
import Toolbar, { ToolbarSkeleton } from "@/components/Toolbar";
import RowFeedback from "@/components/RowFeedback";
import SectionFeedback from "@/components/SectionFeedback";
import RuntimeMark from "./RuntimeMark";
import DialogShell from "@/components/DialogShell";
import DialogActions from "@/components/DialogActions";
import InlineLoading from "@/components/InlineLoading";
import LoadingState from "@/components/LoadingState";
import Skeleton from "@/components/Skeleton";
import {
  DeleteModeField,
  ReviewError,
  ReviewLedger,
  ReviewPath,
  ReviewSummary,
  ReviewWarning,
} from "@/components/Review";
import { DisclosureChevron } from "@/components/Disclosure";

export const runtimesQueryKey = ["runtimes"] as const;

const aiRuntimes: RuntimeKind[] = [
  "ollama",
  "lm_studio",
  "hugging_face",
  "comfy_ui",
  "local_ai",
];
const containerRuntimes: RuntimeKind[] = [
  "docker",
  "podman",
  "orb_stack",
  "colima",
  "lima",
  "rancher_desktop",
  "wsl2",
];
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
    case "ai_engine":
    case "image_item":
    case "container_item":
    case "volume_item":
    case "vm_disk":
    case "simulator_device":
    case "xcode_previews":
    case "xcode_cache":
    case "device_support":
      return item.name;
    case "derived_data":
      return item.name === "DerivedData"
        ? t("runtimes.kind.derived_data")
        : item.name;
    case "archives":
      return item.name === "Archives" ? t("runtimes.kind.archives") : item.name;
    case "package_cache":
      return t(`runtimes.package.${item.name}`, { defaultValue: item.name });
    case "simulator_runtime":
      return t("runtimes.kind.simulator_runtime", { name: item.name });
    default:
      return t(`runtimes.kind.${item.kind}`, { defaultValue: item.name });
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
  revealLabel,
  feedback,
  onDismissFeedback,
  onToggle,
  onReveal,
}: {
  item: RuntimeItem;
  checked: boolean;
  revealLabel: string;
  feedback: FeedbackItem | null;
  onDismissFeedback: () => void;
  onToggle: (id: string) => void;
  onReveal: (path: string) => void;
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
        <Checkbox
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
            {item.command ? <CommandPreview command={item.command} /> : null}
          </span>
        </span>
        <SizeFigure
          className="runtimes-row-size"
          value={
            item.measuring ? (
              <Spinner size={12} />
            ) : (
              formatBytes(item.bytes, locale)
            )
          }
        />
      </button>
      {item.path ? (
        <span className="runtimes-row-action">
          <IconButton
            size="sm"
            label={revealLabel}
            onClick={() => onReveal(item.path!)}
          >
            <FolderOpenIcon size={14} />
          </IconButton>
        </span>
      ) : null}
      <RowFeedback feedback={feedback} onDismiss={onDismissFeedback} />
    </li>
  );
}

function StepOutputDisclosure({
  label,
  output,
}: {
  label: string;
  output: string;
}) {
  const [open, setOpen] = useState(false);
  return (
    <div className="runtimes-step-log">
      <button
        type="button"
        className="runtimes-step-log-toggle"
        aria-expanded={open}
        onClick={() => setOpen((current) => !current)}
      >
        <DisclosureChevron open={open} placement="leading" size={12} />
        <span>{label}</span>
      </button>
      <Collapse open={open}>
        <pre dir="ltr">
          <code>{output}</code>
        </pre>
      </Collapse>
    </div>
  );
}

function GroupStatus({ group }: { group: RuntimeGroup }) {
  const { t } = useTranslation();
  if (group.status === "ready") return null;
  return (
    <Notice
      variant="note"
      tone="warning"
      icon={WarningIcon}
      role="status"
      className="runtimes-status"
    >
      {t(`runtimes.status.${group.status}`, {
        runtime: t(`runtimes.runtime.${group.runtime}`),
      })}
    </Notice>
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
  return (
    <Checkbox
      indeterminate={some}
      checked={all}
      disabled={ids.length === 0}
      onChange={() => onToggle(!all)}
      aria-label={label}
    />
  );
}

function groupKey(group: Pick<RuntimeGroup, "runtime" | "location">): string {
  return group.location ? `${group.runtime}:${group.location}` : group.runtime;
}

function daemonStatusBadge(status: RuntimeGroup["status"]): {
  tone: "live" | "warning" | "danger";
  key: string;
} {
  switch (status) {
    case "ready":
      return { tone: "live", key: "runtimes.daemonRunning" };
    case "timed_out":
      return { tone: "warning", key: "runtimes.daemonTimedOut" };
    case "failed":
      return { tone: "danger", key: "runtimes.daemonFailed" };
    default:
      return { tone: "warning", key: "runtimes.daemonStopped" };
  }
}

function GroupHead({
  group,
  controlsId,
  open,
  selected,
  revealLabel,
  feedback,
  onDismissFeedback,
  onToggleOpen,
  onToggleItems,
  onReveal,
}: {
  group: RuntimeGroup;
  controlsId: string;
  open: boolean;
  selected: Set<string>;
  revealLabel: string;
  feedback: FeedbackItem | null;
  onDismissFeedback: () => void;
  onToggleOpen: () => void;
  onToggleItems: (on: boolean) => void;
  onReveal: (path: string) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const runtime = t(`runtimes.runtime.${group.runtime}`);
  const daemon = containerRuntimes.includes(group.runtime);
  const badge = daemonStatusBadge(group.status);
  const ids = group.items.filter((item) => !item.in_use).map((item) => item.id);
  const count = group.items.length;
  const picked = ids.filter((id) => selected.has(id)).length;
  const toggle = (
    <button
      type="button"
      className="runtimes-group-main"
      aria-expanded={open}
      aria-controls={count > 0 ? controlsId : undefined}
      onClick={onToggleOpen}
    >
      <RuntimeMark runtime={group.runtime} />
      <span className="runtimes-group-identity">
        <span className="runtimes-group-title">
          <strong>{runtime}</strong>
          {daemon ? <Tag tone={badge.tone}>{t(badge.key)}</Tag> : null}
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
      <DisclosureChevron
        className="runtimes-group-chevron"
        open={open}
        idle={count === 0}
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
      {toggle}
      {group.location ? (
        <span className="runtimes-group-action">
          <IconButton
            size="sm"
            label={revealLabel}
            onClick={() => onReveal(group.location!)}
          >
            <FolderOpenIcon size={14} />
          </IconButton>
        </span>
      ) : null}
      <RowFeedback feedback={feedback} onDismiss={onDismissFeedback} />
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
  title,
  actions,
  className,
  level = 2,
}: {
  id: string;
  title: string;
  actions?: React.ReactNode;
  className?: string;
  level?: 2 | 3;
}) {
  const Heading = level === 3 ? "h3" : "h2";
  return (
    <header className={cn("runtimes-section-head", className)}>
      <Heading id={id}>{title}</Heading>
      {actions ? (
        <div className="runtimes-section-actions">{actions}</div>
      ) : null}
    </header>
  );
}

function RuntimeReviewDialog({
  itemIds,
  totalInventoryBytes,
  onClose,
  onResult,
}: {
  itemIds: string[] | null;
  totalInventoryBytes: number;
  onClose: () => void;
  onResult: (summary: CleanupResultSummary) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const feedback = useFeedbackState();
  const defaultDeleteMode = useAppStore((state) => state.deleteMode);
  const queryClient = useQueryClient();
  const [planState, setPlanState] = useState<{
    itemIds: string[];
    plan: RuntimePlan;
  } | null>(null);
  const plan =
    itemIds && planState?.itemIds === itemIds ? planState.plan : null;
  const shownIds = useHeldValue(Boolean(itemIds), itemIds);
  const shownPlan = useHeldValue(Boolean(itemIds), plan);
  const [planError, setPlanError] = useState<string | null>(null);
  const [executeErrors, setExecuteErrors] = useState<string[]>([]);
  const [stepOutputs, setStepOutputs] = useState<Record<string, string>>({});
  const [steps, setSteps] = useState<Record<string, StepState>>({});
  const [deleteMode, setDeleteMode] = useState<DeleteMode>(defaultDeleteMode);
  const lastRequest = useRef<string[] | null>(null);

  const planMutation = useMutation({
    mutationFn: (ids: string[]) => api.runtimesPlan(ids),
    onMutate: () => {
      setPlanState(null);
      setPlanError(null);
      setExecuteErrors([]);
      setStepOutputs({});
      setSteps({});
      setDeleteMode(defaultDeleteMode);
    },
    onSuccess: (next, variables) =>
      setPlanState({ itemIds: variables, plan: next }),
    onError: (error) => setPlanError(errorMessage(error)),
  });

  const requestPlan = planMutation.mutate;
  useEffect(() => {
    if (!itemIds || lastRequest.current === itemIds) return;
    lastRequest.current = itemIds;
    requestPlan(itemIds);
  }, [itemIds, requestPlan]);

  const hasFileSteps = Boolean(
    shownPlan?.steps.some((step) => step.paths.length > 0),
  );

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
        const usePermanent =
          deleteMode === "permanent" &&
          current.steps.some((step) => step.paths.length > 0);
        return usePermanent
          ? await api.runtimesExecute(current.token, "permanent", true)
          : await api.runtimesExecute(current.token);
      } finally {
        unlisten();
      }
    },
    onSuccess: (result) => {
      const outputs: Record<string, string> = {};
      for (const step of result.steps) {
        if (step.output) outputs[step.id] = step.output;
      }
      setStepOutputs(outputs);
      void queryClient.invalidateQueries({ queryKey: runtimesQueryKey });
      void queryClient.invalidateQueries({ queryKey: ["cleanupActivity"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupJournal"] });
      void queryClient.invalidateQueries({ queryKey: ["cleanupReceipts"] });
      const hasOutputs = Object.keys(outputs).length > 0;
      if (!hasOutputs) {
        const errors = result.steps
          .filter((step) => !step.ok)
          .map((step) => ({
            path: step.id,
            message: step.message ?? t("errors.generic"),
          }));
        setPlanState(null);
        onClose();
        onResult({
          title: t("runtimes.resultTitle"),
          removed: result.removed,
          failed: result.failed,
          bytes: result.bytes,
          beforeBytes: totalInventoryBytes,
          mode: result.trashed_bytes > 0 ? "trash" : "permanent",
          errors,
          showTrash: result.trashed_bytes > 0,
        });
      } else {
        const message = t("runtimes.resultMessage", {
          count: result.removed,
          size: formatBytes(result.bytes, locale),
        });
        signalIfInBackground(t("runtimes.resultTitle"));
        feedback.notifySection("runtimes-removal", {
          tone: outcomeTone(result.removed, result.failed),
          title: t("runtimes.resultTitle"),
          message:
            result.failed > 0
              ? `${message} · ${t("cleanup.resultFailed", { count: result.failed })}`
              : message,
        });
        if (result.failed > 0) {
          const failures = result.steps
            .filter((step) => !step.ok)
            .map((step) => step.message)
            .filter((message): message is string => Boolean(message));
          setExecuteErrors(failures);
        }
      }
    },
    onError: (error) => setExecuteErrors([errorMessage(error)]),
  });

  const requestExecute = async () => {
    if (!plan || running) return;
    if (hasFileSteps && deleteMode === "permanent") {
      const returnFocusTarget =
        document.activeElement instanceof HTMLElement
          ? document.activeElement
          : null;
      const confirmed = await confirmDestructive({
        title: t("cleanup.confirmPermanentTitle"),
        message: t("cleanup.confirmPermanentBody", {
          count: plan.steps.length,
          size: formatBytes(plan.total_bytes, locale),
        }),
        okLabel: t("cleanup.deletePermanently"),
        cancelLabel: t("common.cancel"),
        tone: "danger",
        returnFocus: returnFocusTarget,
      });
      if (!confirmed) return;
    }
    executeMutation.mutate(plan);
  };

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
      <DialogShell
        title={t("runtimes.reviewTitle")}
        description={t("runtimes.reviewExplanation")}
        className="cleanup-dialog runtimes-review-dialog"
        busy={running}
        feedback={feedback}
      >
        {shownIds ? (
          <>
            <div className="dialog-body review-dialog-body runtimes-review-body">
              {planError ? (
                <ReviewError
                  message={t("runtimes.planFailed")}
                  detail={planError}
                  onRetry={() => itemIds && requestPlan(itemIds)}
                />
              ) : shownPlan ? (
                <>
                  {(() => {
                    const uniqueRuntimes = Array.from(
                      new Set(shownPlan.steps.map((step) => step.runtime)),
                    );
                    const shownRuntimes = uniqueRuntimes.slice(0, 4);
                    const extraRuntimes =
                      uniqueRuntimes.length - shownRuntimes.length;
                    const commandCount = shownPlan.steps.filter((step) =>
                      Boolean(step.command),
                    ).length;
                    const fileCount = shownPlan.steps.length - commandCount;
                    const summarySubtitle =
                      commandCount > 0 && fileCount > 0
                        ? t("runtimes.summaryMixed", {
                            commands: formatCount(commandCount, locale),
                            files: formatCount(fileCount, locale),
                          })
                        : commandCount > 0
                          ? t("runtimes.summaryCommands")
                          : t("runtimes.summaryFiles");
                    const destination = hasFileSteps
                      ? commandCount > 0 && deleteMode === "trash"
                        ? t("runtimes.summaryMixedDestination")
                        : deleteMode === "permanent"
                          ? t("cleanup.deletePermanently")
                          : t("cleanup.moveToTrash")
                      : t("runtimes.summaryToolManaged");
                    return (
                      <ReviewSummary
                        visual={
                          <div
                            className="review-summary-stack"
                            aria-hidden="true"
                          >
                            {shownRuntimes.map((runtime) => (
                              <RuntimeMark key={runtime} runtime={runtime} />
                            ))}
                            {extraRuntimes > 0 ? (
                              <span className="review-summary-stack-more">
                                +{formatCount(extraRuntimes, locale)}
                              </span>
                            ) : null}
                          </div>
                        }
                        title={t("runtimes.stepCount", {
                          count: shownPlan.steps.length,
                          formatted: formatCount(
                            shownPlan.steps.length,
                            locale,
                          ),
                        })}
                        subtitle={summarySubtitle}
                        trailingValue={formatBytes(
                          shownPlan.total_bytes,
                          locale,
                        )}
                        trailingMeta={destination}
                      />
                    );
                  })()}
                  <ReviewLedger>
                    {t("runtimes.ledger", {
                      count: shownPlan.steps.length,
                      size: formatBytes(shownPlan.total_bytes, locale),
                    })}
                  </ReviewLedger>
                  <ol
                    className="runtimes-review-list"
                    aria-label={t("runtimes.stepsLabel")}
                  >
                    {shownPlan.steps.map((step) => (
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
                                {t(
                                  deleteMode === "permanent"
                                    ? "runtimes.willDelete"
                                    : "runtimes.willTrash",
                                  {
                                    count: step.paths.length,
                                  },
                                )}
                              </span>
                              {step.paths.map((path) => (
                                <ReviewPath key={path} path={path} />
                              ))}
                            </span>
                          )}
                          {stepOutputs[step.id] ? (
                            <StepOutputDisclosure
                              label={t("runtimes.stepOutputLabel")}
                              output={stepOutputs[step.id]!}
                            />
                          ) : null}
                        </div>
                        <SizeFigure
                          className="runtimes-row-size"
                          value={formatBytes(step.bytes, locale)}
                        />
                      </li>
                    ))}
                  </ol>
                  {shownPlan.warnings.map((warning) => (
                    <ReviewWarning key={warning}>{warning}</ReviewWarning>
                  ))}
                  {hasFileSteps && !finished ? (
                    <DeleteModeField
                      value={deleteMode}
                      onChange={setDeleteMode}
                    />
                  ) : null}
                </>
              ) : (
                <InlineLoading label={t("runtimes.planProgress")} />
              )}
              {executeErrors.length > 0 ? (
                <div className="form-error" role="alert">
                  {executeErrors.map((message, index) => (
                    <p key={`${index}-${message}`}>{message}</p>
                  ))}
                </div>
              ) : null}
              <SectionFeedback anchor="runtimes-removal" />
            </div>
            <DialogActions>
              <Dialog.Close asChild>
                <Button type="button" variant="ghost" disabled={running}>
                  {finished ? t("common.close") : t("common.cancel")}
                </Button>
              </Dialog.Close>
              {!finished ? (
                <Button
                  variant={
                    hasFileSteps && deleteMode === "permanent"
                      ? "danger"
                      : "primary"
                  }
                  disabled={!plan || plan.steps.length === 0 || running}
                  loading={running}
                  onClick={() => void requestExecute()}
                >
                  {t("runtimes.execute", {
                    size: formatBytes(shownPlan?.total_bytes ?? 0, locale),
                  })}
                </Button>
              ) : null}
            </DialogActions>
          </>
        ) : null}
      </DialogShell>
    </Dialog.Root>
  );
}

export default function RuntimesPanel() {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const queryClient = useQueryClient();
  const { notifySection } = useFeedback();
  const rows = useRowFeedback<string>();
  const query = useQuery({
    queryKey: runtimesQueryKey,
    queryFn: () => api.runtimesProbe(false),
    staleTime: 60_000,
  });
  const [awaitingRefresh, setAwaitingRefresh] = useState(false);
  const refreshSnapshotRef = useRef<RuntimeGroup[] | null>(null);
  const refresh = useMutation({
    mutationFn: () => api.runtimesProbe(true),
    onSuccess: (groups) => {
      refreshSnapshotRef.current = groups;
      queryClient.setQueryData(runtimesQueryKey, groups);
      setAwaitingRefresh(groups.length > 0);
      notifySection("runtimes-refresh", {
        tone: "success",
        message: t("runtimes.refreshed"),
      });
    },
    onError: (error) => {
      setAwaitingRefresh(false);
      notifySection("runtimes-refresh", {
        tone: "error",
        title: t("runtimes.errorTitle"),
        message: errorMessage(error),
      });
    },
  });
  useEffect(() => {
    if (awaitingRefresh && query.data !== refreshSnapshotRef.current) {
      setAwaitingRefresh(false);
    }
  }, [awaitingRefresh, query.data]);
  const [selected, setSelected] = useState<Set<string>>(() => new Set());
  const [expanded, setExpanded] = useState<Set<string>>(() => new Set());
  const [sort, setSort] = useState<ModelSort>("size");
  const [search, setSearch] = useState("");
  const [safetyFilter, setSafetyFilter] = useState<"all" | SafetyLevel>("all");
  const [categoryFilter, setCategoryFilter] = useState<
    "all" | "ai" | "containers" | "sdks"
  >("all");
  const [review, setReview] = useState<string[] | null>(null);
  const [resultSummary, setResultSummary] =
    useState<CleanupResultSummary | null>(null);
  const [resultOpen, setResultOpen] = useState(false);
  const revealLabel = useRevealLabel();

  const revealLocation = (path: string, rowId: string) => {
    void api.revealPath(path).catch((error: unknown) =>
      rows.report(rowId, {
        tone: "error",
        title: t("errors.generic"),
        message: errorMessage(error),
      }),
    );
  };

  const groups = useMemo(() => query.data ?? [], [query.data]);
  const items = useMemo(() => groups.flatMap((group) => group.items), [groups]);

  useEffect(() => {
    const available = new Set(items.map((item) => item.id));
    setSelected((current) => {
      const next = new Set([...current].filter((id) => available.has(id)));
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

  const toggleGroup = (key: string) =>
    setExpanded((current) => {
      const next = new Set(current);
      if (next.has(key)) next.delete(key);
      else next.add(key);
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
  const normalizedSearch = search.trim().toLowerCase();
  const filterGroup = (group: RuntimeGroup): RuntimeGroup | null => {
    const runtimeLabel = t(`runtimes.runtime.${group.runtime}`).toLowerCase();
    const matchesGroupMeta =
      !normalizedSearch ||
      runtimeLabel.includes(normalizedSearch) ||
      (group.location?.toLowerCase().includes(normalizedSearch) ?? false);
    const filteredItems = sortModels(
      group.items.filter((item) => {
        if (safetyFilter !== "all" && item.safety !== safetyFilter) {
          return false;
        }
        if (!normalizedSearch || matchesGroupMeta) return true;
        const title = itemTitle(item, t).toLowerCase();
        return (
          title.includes(normalizedSearch) ||
          item.name.toLowerCase().includes(normalizedSearch) ||
          (item.detail?.toLowerCase().includes(normalizedSearch) ?? false) ||
          (item.path?.toLowerCase().includes(normalizedSearch) ?? false)
        );
      }),
      sort,
    );
    if (
      (normalizedSearch || safetyFilter !== "all") &&
      filteredItems.length === 0 &&
      !(matchesGroupMeta && safetyFilter === "all" && group.items.length === 0)
    ) {
      return null;
    }
    return { ...group, items: filteredItems };
  };
  const inGroups = (kinds: RuntimeKind[]) =>
    groups
      .filter((group) => kinds.includes(group.runtime))
      .map(filterGroup)
      .filter((group): group is RuntimeGroup => Boolean(group));
  const aiGroups =
    categoryFilter === "all" || categoryFilter === "ai"
      ? inGroups(aiRuntimes)
      : [];
  const aiItems = aiGroups.flatMap((group) => group.items);
  const containerGroups =
    categoryFilter === "all" || categoryFilter === "containers"
      ? inGroups(containerRuntimes)
      : [];
  const sdkGroups =
    categoryFilter === "all" || categoryFilter === "sdks"
      ? inGroups(sdkRuntimes)
      : [];
  const selectedGroups = useMemo(
    () =>
      groups.filter((group) =>
        group.items.some((item) => selected.has(item.id)),
      ),
    [groups, selected],
  );
  const totalInventoryBytes = useMemo(
    () => items.reduce((sum, item) => sum + item.bytes, 0),
    [items],
  );
  const measuring = items.some((item) => item.measuring);
  const selectedMeasuring = selectedItems.some((item) => item.measuring);
  const refreshing = refresh.isPending || awaitingRefresh;

  if (query.isPending) {
    return (
      <div className="runtimes-view">
        <section
          className="runtimes-panel"
          aria-label={t("runtimes.title")}
          aria-busy="true"
        >
          <ToolbarSkeleton
            className="runtimes-panel-head runtimes-skeleton-head"
            start={[{ flex: true, height: 32 }]}
            end={[
              { width: 220, height: 32 },
              { width: 136, height: 28 },
              { width: 96, height: 28 },
              { width: 28, height: 28, round: true },
            ]}
          />
          <div className="runtimes-scroll">
            <LoadingState
              className="runtimes-skeleton"
              rows={4}
              label={t("runtimes.probing")}
            />
          </div>
          <SelectionBar className="runtimes-footer" aria-hidden="true">
            <Skeleton width={116} height={28} />
          </SelectionBar>
        </section>
      </div>
    );
  }

  if (query.isError && !query.data) {
    return (
      <div className="runtimes-view">
        <EmptyState
          size="large"
          illustration={<BrandIllustration kind="error" />}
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
          illustration={<BrandIllustration kind="dev-runtimes" />}
          title={t("runtimes.emptyTitle")}
          body={t("runtimes.emptyBody")}
          action={{
            label: t("runtimes.refresh"),
            onClick: () => refresh.mutate(),
          }}
        />
        <SectionFeedback anchor="runtimes-refresh" />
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
    list.map((group, index) => {
      const note = emptyNote(group);
      const key = groupKey(group);
      const controlsId = `runtimes-group-${group.runtime}-${index}`;
      const open = expanded.has(key);
      const ids = group.items
        .filter((item) => !item.in_use)
        .map((item) => item.id);
      return (
        <div className={cn("runtimes-group", open && "is-open")} key={key}>
          <GroupHead
            group={group}
            controlsId={controlsId}
            open={open}
            selected={selected}
            revealLabel={revealLabel}
            feedback={rows.items.get(`group:${key}`) ?? null}
            onDismissFeedback={() => rows.clear(`group:${key}`)}
            onToggleOpen={() => toggleGroup(key)}
            onToggleItems={(on) => setMany(ids, on)}
            onReveal={(path) => revealLocation(path, `group:${key}`)}
          />
          <GroupStatus group={group} />
          {group.items.length === 0 && note ? (
            <p className="runtimes-note">{note}</p>
          ) : null}
          {group.items.length > 0 ? (
            <Collapse open={open}>
              <ul
                className="runtimes-list runtimes-group-items"
                id={controlsId}
              >
                {group.items.map((item) => (
                  <RuntimeRow
                    key={item.id}
                    item={item}
                    checked={selected.has(item.id)}
                    revealLabel={revealLabel}
                    feedback={rows.items.get(item.id) ?? null}
                    onDismissFeedback={() => rows.clear(item.id)}
                    onToggle={toggle}
                    onReveal={(path) => revealLocation(path, item.id)}
                  />
                ))}
              </ul>
            </Collapse>
          ) : null}
        </div>
      );
    });

  const sections: {
    id: string;
    title: string;
    actions?: React.ReactNode;
    content: React.ReactNode;
  }[] = [];

  const sortSelect = (
    <Select
      className="compact"
      icon={SortAscendingIcon}
      aria-label={t("apps.sortLabel")}
      value={sort}
      onValueChange={(value) => setSort(value as ModelSort)}
      options={[
        { value: "size", label: t("runtimes.sortSize") },
        { value: "recent", label: t("runtimes.sortRecent") },
      ]}
    />
  );

  const availableCategories = (
    [
      {
        value: "ai",
        label: t("runtimes.sectionAi"),
        present: groups.some((group) => aiRuntimes.includes(group.runtime)),
      },
      {
        value: "containers",
        label: t("runtimes.sectionContainers"),
        present: groups.some((group) =>
          containerRuntimes.includes(group.runtime),
        ),
      },
      {
        value: "sdks",
        label: t("runtimes.sectionSdks"),
        present: groups.some((group) => sdkRuntimes.includes(group.runtime)),
      },
    ] as const
  ).filter((entry) => entry.present);

  if (aiGroups.length > 0) {
    sections.push({
      id: "runtimes-ai",
      title: t("runtimes.sectionAi"),
      actions: bulkControl(t("runtimes.sectionAi"), aiItems),
      content: groupBlocks(aiGroups, () => t("runtimes.nothingStored")),
    });
  }

  if (containerGroups.length > 0) {
    sections.push({
      id: "runtimes-containers",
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
      title: t("runtimes.sectionSdks"),
      actions: bulkControl(
        t("runtimes.sectionSdks"),
        sdkGroups.flatMap((group) => group.items),
      ),
      content: groupBlocks(sdkGroups, () => t("runtimes.nothingStored")),
    });
  }

  const visibleItems = [...aiGroups, ...containerGroups, ...sdkGroups].flatMap(
    (group) => group.items,
  );
  const cardHeading =
    sections.length === 1
      ? {
          id: sections[0]!.id,
          title: sections[0]!.title,
          actions: sections[0]!.actions,
        }
      : sections.length > 1
        ? {
            id: "runtimes-all-heading",
            title: t("runtimes.title"),
            actions: bulkControl(t("runtimes.title"), visibleItems),
          }
        : null;

  return (
    <div className="runtimes-view">
      <section className="runtimes-panel" aria-label={t("runtimes.title")}>
        <Toolbar className="runtimes-panel-head">
          <SearchField
            containerClassName="cleanup-search"
            value={search}
            onChange={setSearch}
            label={t("runtimes.searchLabel")}
            placeholder={t("runtimes.searchPlaceholder")}
            clearLabel={t("common.clear")}
          />
          {availableCategories.length > 1 ? (
            <SegmentedControl
              className="runtimes-filters"
              label={t("runtimes.categoryFilterLabel")}
              value={categoryFilter}
              onChange={setCategoryFilter}
              options={[
                { value: "all", label: t("runtimes.categoryAll") },
                ...availableCategories.map(({ value, label }) => ({
                  value,
                  label,
                })),
              ]}
            />
          ) : null}
          <div className="runtimes-panel-controls">
            <Select
              className="compact"
              icon={ShieldCheckIcon}
              aria-label={t("runtimes.safetyFilterLabel")}
              value={safetyFilter}
              onValueChange={(value) =>
                setSafetyFilter(value as "all" | SafetyLevel)
              }
              options={[
                { value: "all", label: t("runtimes.safetyAll") },
                { value: "safe", label: t("cleanup.safetySafe") },
                { value: "review", label: t("cleanup.safetyReview") },
                { value: "risky", label: t("cleanup.safetyRisky") },
              ]}
            />
            {sortSelect}
            {panelControls}
          </div>
        </Toolbar>
        <SectionFeedback anchor="runtimes-refresh" />
        {cardHeading ? (
          <SectionHead
            className="runtimes-panel-title"
            id={cardHeading.id}
            title={cardHeading.title}
            actions={cardHeading.actions}
          />
        ) : null}
        <div className="runtimes-scroll">
          {sections.length > 0 ? (
            sections.map((section) => (
              <section
                className="runtimes-section"
                aria-labelledby={section.id}
                key={section.id}
              >
                {sections.length > 1 ? (
                  <SectionHead
                    level={3}
                    id={section.id}
                    title={section.title}
                    actions={section.actions}
                  />
                ) : null}
                {section.content}
              </section>
            ))
          ) : (
            <EmptyState
              illustration={<BrandIllustration kind="search-empty" />}
              title={t("runtimes.noMatches")}
              action={{
                label: t("apps.clearFilters"),
                onClick: () => {
                  setSearch("");
                  setSafetyFilter("all");
                  setCategoryFilter("all");
                },
              }}
            />
          )}
        </div>

        <SelectionBar
          className="runtimes-footer"
          label={
            selectedItems.length > 0
              ? undefined
              : items.length > 0
                ? t(
                    pluralize(
                      items.length,
                      "cleanup.itemCountOne",
                      "cleanup.itemCountMany",
                    ),
                    { count: formatCount(items.length, locale) },
                  )
                : undefined
          }
          value={
            selectedItems.length > 0
              ? formatBytes(selectedBytes, locale)
              : items.length > 0 && !(measuring && totalInventoryBytes === 0)
                ? formatBytes(totalInventoryBytes, locale)
                : undefined
          }
          hint={
            selectedItems.length > 0 ? (
              <SelectionSummary
                locale={locale}
                items={selectedGroups.map((group) => ({
                  id: groupKey(group),
                  name: t(`runtimes.runtime.${group.runtime}`),
                  icon: <RuntimeMark runtime={group.runtime} />,
                }))}
              />
            ) : (
              t("cleanup.selectHint")
            )
          }
        >
          {selectedItems.length > 0 ? (
            <>
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => setSelected(new Set())}
              >
                {t("common.clear")}
              </Button>
              <Tooltip
                hint={selectedMeasuring ? t("runtimes.measuring") : undefined}
              >
                <span>
                  <Button
                    size="sm"
                    variant="primary"
                    disabled={selectedMeasuring}
                    onClick={(event) => {
                      event.currentTarget.focus();
                      setReview(selectedItems.map((item) => item.id));
                    }}
                  >
                    {t("runtimes.review")}
                  </Button>
                </span>
              </Tooltip>
            </>
          ) : null}
        </SelectionBar>
      </section>

      <RuntimeReviewDialog
        itemIds={review}
        totalInventoryBytes={totalInventoryBytes}
        onClose={() => setReview(null)}
        onResult={(summary) => {
          setResultSummary(summary);
          setResultOpen(true);
        }}
      />
      <CleanupResultDialog
        open={resultOpen}
        onOpenChange={setResultOpen}
        summary={resultSummary}
      />
    </div>
  );
}
