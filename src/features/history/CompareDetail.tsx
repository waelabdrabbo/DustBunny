import { ShieldWarningIcon } from "@phosphor-icons/react";
import { useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import {
  cn,
  formatBytes,
  formatCount,
  formatPercent,
  signedText,
} from "@/lib/format";
import type { CatalogChange, HistoryComparison, TypeChange } from "@/lib/types";

import BrandIllustration from "@/components/BrandIllustration";
import EmptyState from "@/components/EmptyState";
import TextButton from "@/components/TextButton";
import SectionHeading from "@/components/SectionHeading";
import SegmentedControl from "@/components/SegmentedControl";
import StatList, { type Stat } from "@/components/StatList";
import VisualTreeDiff from "./VisualTreeDiff";
/** Rows shown per list; a run records far more than a pane can show. */
const VISIBLE_ROWS = 6;

type ChangeTab = "files" | "folders" | "types";

const tabLabelKey: Record<ChangeTab, string> = {
  files: "history.tabFiles",
  folders: "history.tabFolders",
  types: "history.tabTypes",
};

/** The comparison itself, without page chrome: hero, warnings and totals. */
export default function CompareDetail({
  data,
  locale,
}: {
  data: HistoryComparison;
  locale: string;
}) {
  const { t } = useTranslation();
  const pair = `${data.base_id}:${data.target_id}`;
  const [choice, setChoice] = useState<{
    pair: string;
    tab: ChangeTab;
  } | null>(null);
  const [visualTree, setVisualTree] = useState(false);
  const picked = choice?.pair === pair ? choice.tab : null;
  const treeCount = data.folder_changes.length + data.file_changes.length;
  const tabs = (
    [
      { id: "files", count: data.file_changes.length },
      { id: "folders", count: data.folder_changes.length },
      { id: "types", count: data.type_changes.length },
    ] as const
  ).filter((tab) => tab.count > 0);
  const active: ChangeTab =
    tabs.find((tab) => tab.id === picked)?.id ?? tabs[0]?.id ?? "files";
  const net = data.net_allocated;
  const coverageDelta =
    data.target_coverage.scope_completeness -
    data.base_coverage.scope_completeness;
  const issueDelta =
    data.target_coverage.issue_count - data.base_coverage.issue_count;

  // Numbers that differ while the files do not are scan noise, not content.
  // A recorded catalog can still have moved bytes between folders or types.
  const unchanged =
    net === 0 &&
    data.net_logical === 0 &&
    data.file_delta === 0 &&
    data.dir_delta === 0 &&
    data.folder_changes.length === 0 &&
    data.file_changes.length === 0 &&
    data.type_changes.length === 0;
  const trustworthy =
    !data.scope_mismatch && !data.options_mismatch && !data.coverage_mismatch;

  if (unchanged && trustworthy) {
    return (
      <EmptyState
        className="pane-empty"
        illustration={<BrandIllustration kind="no-changes" />}
        title={t("history.noChanges")}
      />
    );
  }

  return (
    <>
      <StatList
        className="compare-summary"
        variant="figures"
        items={[
          figure(
            t("chart.allocated"),
            net,
            signedBytes(net, locale),
            `${formatBytes(data.base_totals.allocated, locale)} → ${formatBytes(data.target_totals.allocated, locale)}`,
          ),
          figure(
            t("inspector.logical"),
            data.net_logical,
            signedBytes(data.net_logical, locale),
            `${formatBytes(data.base_totals.logical, locale)} → ${formatBytes(data.target_totals.logical, locale)}`,
          ),
          figure(
            t("history.files"),
            data.file_delta,
            signedCount(data.file_delta, locale),
            `${formatCount(data.base_totals.files, locale)} → ${formatCount(data.target_totals.files, locale)}`,
          ),
          figure(
            t("history.folders"),
            data.dir_delta,
            signedCount(data.dir_delta, locale),
            `${formatCount(data.base_totals.dirs, locale)} → ${formatCount(data.target_totals.dirs, locale)}`,
          ),
          figure(
            t("coverage.scopeCompleteness"),
            Math.abs(coverageDelta) < 0.0005 ? 0 : coverageDelta,
            signedPercent(coverageDelta, locale),
            `${formatPercent(data.base_coverage.scope_completeness, locale)} → ${formatPercent(data.target_coverage.scope_completeness, locale)}`,
            true,
          ),
          figure(
            t("coverage.issues"),
            issueDelta,
            signedCount(issueDelta, locale),
            `${formatCount(data.base_coverage.issue_count, locale)} → ${formatCount(data.target_coverage.issue_count, locale)}`,
          ),
        ]}
      />

      {data.scope_mismatch ||
      data.options_mismatch ||
      data.coverage_mismatch ? (
        <>
          {data.scope_mismatch ? (
            <Warning text={t("history.scopeMismatch")} />
          ) : null}
          {data.options_mismatch ? (
            <Warning text={t("history.optionsMismatch")} />
          ) : null}
          {data.coverage_mismatch ? (
            <Warning text={t("history.coverageMismatch")} />
          ) : null}
        </>
      ) : null}

      {data.detail_recorded ? (
        <>
          {tabs.length === 0 ? (
            <p className="compare-note">{t("history.noCatalogChanges")}</p>
          ) : (
            <>
              {tabs.length > 1 || treeCount > 0 ? (
                <div className="compare-controls-row">
                  {tabs.length > 1 ? (
                    <SegmentedControl
                      className="compare-tabs"
                      label={t("history.changes")}
                      value={active}
                      onChange={(tab) => {
                        setVisualTree(false);
                        setChoice({ pair, tab });
                      }}
                      options={tabs.map((tab) => ({
                        value: tab.id,
                        label: t(tabLabelKey[tab.id], {
                          formatted: formatCount(tab.count, locale),
                        }),
                      }))}
                    />
                  ) : null}
                  {treeCount > 0 ? (
                    <TextButton
                      type="button"
                      onClick={() => setVisualTree((prev) => !prev)}
                    >
                      {visualTree
                        ? t("history.changes")
                        : t("history.tabTree", {
                            formatted: formatCount(treeCount, locale),
                          })}
                    </TextButton>
                  ) : null}
                </div>
              ) : null}
              <div className="compare-scroll">
                {visualTree && treeCount > 0 ? (
                  <VisualTreeDiff
                    folders={data.folder_changes}
                    files={data.file_changes}
                    locale={locale}
                  />
                ) : active === "types" ? (
                  <TypeSection
                    rows={data.type_changes}
                    locale={locale}
                    heading={tabs.length === 1}
                  />
                ) : (
                  <LedgerSection
                    key={`${pair}:${active}`}
                    title={t(
                      active === "files"
                        ? "history.filesChanged"
                        : "history.foldersChanged",
                    )}
                    rows={
                      active === "files"
                        ? data.file_changes
                        : data.folder_changes
                    }
                    heading={tabs.length === 1}
                    locale={locale}
                  />
                )}
                <p className="compare-note">{t("history.catalogNote")}</p>
              </div>
            </>
          )}
        </>
      ) : (
        <p className="compare-note">{t("history.detailMissing")}</p>
      )}
    </>
  );
}

function figure(
  label: string,
  delta: number,
  value: string,
  caption: string,
  risingIsGood = false,
): Stat {
  return {
    label,
    value: <span className={tone(risingIsGood ? -delta : delta)}>{value}</span>,
    muted: delta === 0,
    caption,
  };
}

function Warning({ text }: { text: string }) {
  return (
    <section className="compare-warning">
      <ShieldWarningIcon size={18} />
      <p>{text}</p>
    </section>
  );
}

/** One recorded list — folders or files — ordered by the size of its change. */
function LedgerSection({
  title,
  rows,
  heading,
  locale,
}: {
  title: string;
  rows: CatalogChange[];
  heading: boolean;
  locale: string;
}) {
  const { t } = useTranslation();
  const [expanded, setExpanded] = useState(false);
  const visible = expanded ? rows : rows.slice(0, VISIBLE_ROWS);
  const hidden = rows.length - visible.length;
  const largestDelta = useMemo(() => {
    let max = 1;
    for (const row of visible) {
      const abs = Math.abs(row.delta);
      if (abs > max) max = abs;
    }
    return max;
  }, [visible]);
  return (
    <section className="compare-changes" aria-label={title}>
      {heading ? (
        <SectionHeading title={title} count={rows.length} compact />
      ) : null}
      <ul className="change-list">
        {visible.map((row) => {
          const pct = Math.max(
            4,
            Math.round((Math.abs(row.delta) / largestDelta) * 100),
          );
          const direction = row.delta > 0 ? "growth" : "shrink";
          return (
            <li className="change-row" key={row.path}>
              <div className="change-copy">
                <span className="change-name" dir="auto">
                  {nameOf(row.path)}
                </span>
                <span className="change-path">{row.path}</span>
              </div>
              <div className="butterfly-track" aria-hidden="true">
                <span className="butterfly-half is-shrink">
                  {direction === "shrink" ? (
                    <i style={{ inlineSize: `${pct}%` }} />
                  ) : null}
                </span>
                <span className="butterfly-axis" />
                <span className="butterfly-half is-growth">
                  {direction === "growth" ? (
                    <i style={{ inlineSize: `${pct}%` }} />
                  ) : null}
                </span>
              </div>
              <span className="change-figures">
                <strong className={cn("change-delta", tone(row.delta))}>
                  {signedBytes(row.delta, locale)}
                </strong>
                <small>
                  {formatBytes(row.base_allocated, locale)} →{" "}
                  {formatBytes(row.target_allocated, locale)}
                </small>
              </span>
            </li>
          );
        })}
      </ul>
      {hidden > 0 ? (
        <TextButton
          type="button"
          onClick={() => setExpanded(true)}
          className="change-more"
        >
          {t("history.showMore", { count: hidden })}
        </TextButton>
      ) : null}
    </section>
  );
}

function TypeSection({
  rows,
  heading,
  locale,
}: {
  rows: TypeChange[];
  heading: boolean;
  locale: string;
}) {
  const { t } = useTranslation();
  const largest = useMemo(() => {
    let max = 1;
    for (const row of rows) {
      const abs = Math.abs(row.delta);
      if (abs > max) max = abs;
    }
    return max;
  }, [rows]);
  return (
    <section className="compare-changes" aria-label={t("history.byType")}>
      {heading ? <SectionHeading title={t("history.byType")} compact /> : null}
      <div className="compare-bars">
        {rows.map((row) => {
          const pct = Math.max(
            4,
            Math.round((Math.abs(row.delta) / largest) * 100),
          );
          return (
            <div className="compare-bar-row" key={row.file_type}>
              <span>{t(`types.${row.file_type}`)}</span>
              <div className="butterfly-track" aria-hidden="true">
                <span className="butterfly-half is-shrink">
                  {row.delta < 0 ? (
                    <i style={{ inlineSize: `${pct}%` }} />
                  ) : null}
                </span>
                <span className="butterfly-axis" />
                <span className="butterfly-half is-growth">
                  {row.delta > 0 ? (
                    <i style={{ inlineSize: `${pct}%` }} />
                  ) : null}
                </span>
              </div>
              <strong className={tone(row.delta)}>
                {signedBytes(row.delta, locale)}
              </strong>
            </div>
          );
        })}
      </div>
    </section>
  );
}

function tone(delta: number): "growth" | "shrink" | "" {
  if (delta > 0) return "growth";
  if (delta < 0) return "shrink";
  return "";
}

function signedBytes(delta: number, locale: string): string {
  if (delta === 0) return "—";
  return signedText(
    delta > 0 ? "+" : "−",
    formatBytes(Math.abs(delta), locale),
  );
}

function signedCount(delta: number, locale: string): string {
  if (delta === 0) return "—";
  return signedText(
    delta > 0 ? "+" : "−",
    formatCount(Math.abs(delta), locale),
  );
}

function signedPercent(delta: number, locale: string): string {
  if (Math.abs(delta) < 0.0005) return "—";
  return signedText(
    delta > 0 ? "+" : "−",
    formatPercent(Math.abs(delta), locale),
  );
}

/** The last component of a recorded path, on either separator. */
function nameOf(path: string): string {
  const trimmed = path.replace(/[\\/]+$/, "");
  const cut = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  return cut >= 0 ? trimmed.slice(cut + 1) : trimmed;
}
