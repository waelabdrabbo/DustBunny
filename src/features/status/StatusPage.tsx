import type { ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import {
  BatteryHighIcon,
  CpuIcon,
  FanIcon,
  GraphicsCardIcon,
  HardDriveIcon,
  MemoryIcon,
  ThermometerSimpleIcon,
  WarningIcon,
  WifiHighIcon,
  type Icon as PhosphorIcon,
} from "@phosphor-icons/react";
import Page from "@/app/Page";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import EmptyState from "@/components/EmptyState";
import Meter from "@/components/Meter";
import Notice from "@/components/Notice";
import PageHeader from "@/components/PageHeader";
import SectionHeading from "@/components/SectionHeading";
import SrStatus from "@/components/SrStatus";
import { isTauri } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import {
  cn,
  formatCelsius,
  formatCount,
  formatBytes,
  formatMemory,
  formatPercent,
  formatRate,
  formatUptime,
} from "@/lib/format";
import type {
  LiveStatus,
  ProcessList,
  Reading,
  StatusProblem,
  StorageStatus,
} from "@/lib/types";
import { useSystemStatus } from "./useSystemStatus";
import "./status.css";

export default function StatusPage() {
  const { t, i18n } = useTranslation();
  const { live, storage } = useSystemStatus();
  const uptime = live.data?.uptime_seconds;

  return (
    <Page
      className="status-page"
      header={
        <PageHeader
          title={t("status.title")}
          meta={
            uptime
              ? t("status.uptime", {
                  duration: formatUptime(uptime, i18n.language),
                })
              : undefined
          }
        />
      }
    >
      {!isTauri() ? (
        <EmptyState
          size="large"
          illustration={<BrandIllustration kind="desktop-only" />}
          title={t("errors.notTauri")}
          body={t("errors.notTauriBody")}
        />
      ) : live.data ? (
        <StatusContent
          live={live.data}
          storage={storage.data ?? null}
          storageFailed={storage.isError}
        />
      ) : live.isError ? (
        <EmptyState
          icon={WarningIcon}
          title={t("status.failed")}
          detail={errorMessage(live.error)}
          role="alert"
          action={{
            label: t("common.retry"),
            onClick: () => void live.refetch(),
          }}
        />
      ) : null}
    </Page>
  );
}

function StatusContent({
  live,
  storage,
  storageFailed,
}: {
  live: LiveStatus;
  storage: StorageStatus | null;
  storageFailed: boolean;
}) {
  const failed = { state: "unavailable" } as const;
  const disk: StorageStatus["disk"] = storageFailed
    ? failed
    : (storage?.disk ?? { state: "measuring" });
  const battery = storage?.battery ?? null;
  const problems = [
    ...(storageFailed ? [] : (storage?.problems ?? [])),
    ...live.problems,
  ];
  return (
    <div className="status-content">
      <ProblemLine
        problems={problems}
        checked={
          storage !== null &&
          !storageFailed &&
          live.processor.state !== "measuring"
        }
      />
      <StatusCards
        live={live}
        diskReading={disk}
        battery={battery && storageFailed ? failed : battery}
        problems={problems}
      />
      <TopProcesses processes={live.processes} />
    </div>
  );
}

function useProblemText() {
  const { t, i18n } = useTranslation();
  return (problem: StatusProblem, spoken = false): string => {
    switch (problem.kind) {
      case "low_disk":
        return spoken
          ? t("status.problemDiskSpoken", { name: problem.name })
          : t("status.problemDisk", {
              size: formatBytes(problem.available_bytes, i18n.language),
              name: problem.name,
            });
      case "low_memory":
        return t("status.problemMemory");
      case "busy_processor":
        return t("status.problemProcessor");
    }
  };
}

/** The most serious problem in one sentence, with the page that can help. */
function ProblemLine({
  problems,
  checked,
}: {
  problems: StatusProblem[];
  checked: boolean;
}) {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const text = useProblemText();
  const [first, ...others] = problems;
  if (!first && !checked) return null;

  const sentence = first ? text(first) : t("status.noProblems");
  const more =
    others.length > 0 ? t("status.moreProblems", { count: others.length }) : "";
  return (
    <>
      <Notice
        className="status-summary"
        variant="inline"
        tone={first ? "warning" : "neutral"}
        icon={first ? WarningIcon : undefined}
        actions={
          first?.kind === "low_disk" ? (
            <Button size="sm" onClick={() => navigate("/cleanup")}>
              {t("status.openCleanup")}
            </Button>
          ) : undefined
        }
      >
        {more ? `${sentence} ${more}` : sentence}
      </Notice>
      {/* Figures move with every sample; without them the problem is heard once. */}
      <SrStatus>
        {first ? [text(first, true), more].filter(Boolean).join(" ") : ""}
      </SrStatus>
    </>
  );
}

interface CardProps {
  icon: PhosphorIcon;
  title: string;
  /** `ready` cards bring their own figure; the rest say why there is none. */
  state: Reading<unknown>["state"];
  figure?: ReactNode;
  caption?: ReactNode;
  children?: ReactNode;
}

function StatusCard({
  icon: Icon,
  title,
  state,
  figure,
  caption,
  children,
}: CardProps) {
  const { t } = useTranslation();
  const ready = state === "ready";
  return (
    <section className="status-card" aria-label={title}>
      <h2 className="status-card-title">
        <Icon size={16} weight="duotone" aria-hidden="true" />
        {title}
      </h2>
      <p className={cn("status-card-figure", !ready && "is-muted")}>
        {ready
          ? figure
          : state === "measuring"
            ? t("status.measuring")
            : t("status.unavailable")}
      </p>
      {ready ? children : null}
      {ready && caption ? (
        <p className="status-card-caption">{caption}</p>
      ) : null}
    </section>
  );
}

function valueOf<T>(reading: Reading<T> | null | undefined): T | null {
  return reading?.state === "ready" ? reading.value : null;
}

function StatusCards({
  live,
  diskReading,
  battery: batteryReading,
  problems,
}: {
  live: LiveStatus;
  diskReading: StorageStatus["disk"];
  battery: StorageStatus["battery"];
  problems: StatusProblem[];
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const percent = (share: number) => formatPercent(share, locale, 0);

  const processor = valueOf(live.processor);
  const memory = valueOf(live.memory);
  const network = valueOf(live.network);
  const disk = valueOf(diskReading);
  const battery = valueOf(batteryReading);
  const graphics = valueOf(live.graphics);
  const fans = valueOf(live.fans);

  const memoryShare = memory ? memory.used_bytes / memory.total_bytes : 0;
  const diskShare = disk ? 1 - disk.available_bytes / disk.total_bytes : 0;
  const diskIsLow = problems.some(
    (problem) =>
      problem.kind === "low_disk" && problem.volume_id === disk?.volume_id,
  );
  const fastest = fans?.length ? Math.max(...fans.map((fan) => fan.rpm)) : 0;

  return (
    <div className="status-grid">
      <StatusCard
        icon={CpuIcon}
        title={t("status.processor")}
        state={live.processor.state}
        figure={processor ? percent(processor.usage) : null}
        caption={
          processor
            ? [
                processor.name,
                t("status.cores", {
                  count: processor.cores,
                  formatted: formatCount(processor.cores, locale),
                }),
              ]
                .filter(Boolean)
                .join(" · ")
            : null
        }
      >
        {processor ? (
          <Meter value={processor.usage} label={t("status.processor")} />
        ) : null}
      </StatusCard>

      <StatusCard
        icon={MemoryIcon}
        title={t("status.memory")}
        state={live.memory.state}
        figure={percent(memoryShare)}
        caption={
          memory
            ? t("status.memoryUsed", {
                used: formatMemory(memory.used_bytes, locale),
                total: formatMemory(memory.total_bytes, locale),
              })
            : null
        }
      >
        <Meter value={memoryShare} label={t("status.memory")} />
      </StatusCard>

      <StatusCard
        icon={HardDriveIcon}
        title={t("status.disk")}
        state={diskReading.state}
        figure={
          disk
            ? t("status.diskFree", {
                size: formatBytes(disk.available_bytes, locale),
              })
            : null
        }
        caption={
          disk
            ? t("status.diskUsed", {
                percent: percent(diskShare),
                total: formatBytes(disk.total_bytes, locale),
              })
            : null
        }
      >
        <Meter
          value={diskShare}
          label={t("status.disk")}
          tone={diskIsLow ? "warning" : "default"}
        />
      </StatusCard>

      <StatusCard
        icon={WifiHighIcon}
        title={t("status.network")}
        state={live.network.state}
        figure={
          network ? formatRate(network.received_per_second, locale) : null
        }
        caption={
          network
            ? t("status.networkCaption", {
                rate: formatRate(network.sent_per_second, locale),
              })
            : null
        }
      />

      {batteryReading ? (
        <StatusCard
          icon={BatteryHighIcon}
          title={t("status.battery")}
          state={batteryReading.state}
          figure={battery ? percent(battery.level) : null}
          caption={
            battery
              ? [
                  t(`status.batteryState.${battery.state}`),
                  battery.cycle_count === null
                    ? ""
                    : t("status.cycles", {
                        count: battery.cycle_count,
                        formatted: formatCount(battery.cycle_count, locale),
                      }),
                ]
                  .filter(Boolean)
                  .join(" · ")
              : null
          }
        >
          {battery ? (
            <Meter value={battery.level} label={t("status.battery")} />
          ) : null}
        </StatusCard>
      ) : null}

      {live.graphics ? (
        <StatusCard
          icon={GraphicsCardIcon}
          title={t("status.graphics")}
          state={live.graphics.state}
          figure={graphics === null ? null : percent(graphics)}
        >
          <Meter value={graphics ?? 0} label={t("status.graphics")} />
        </StatusCard>
      ) : null}

      {live.temperature ? (
        <TemperatureCard temperature={live.temperature} />
      ) : null}

      {live.fans ? (
        <StatusCard
          icon={FanIcon}
          title={t("status.fans")}
          state={live.fans.state}
          figure={t("status.rpm", { speed: formatCount(fastest, locale) })}
          caption={
            fans
              ? fastest === 0
                ? t("status.fansStopped", {
                    count: fans.length,
                    formatted: formatCount(fans.length, locale),
                  })
                : t("status.fansFastest", {
                    count: fans.length,
                    formatted: formatCount(fans.length, locale),
                  })
              : null
          }
        />
      ) : null}
    </div>
  );
}

/** The processor leads; graphics takes its place where only it is known. */
function TemperatureCard({
  temperature,
}: {
  temperature: NonNullable<LiveStatus["temperature"]>;
}) {
  const { t, i18n } = useTranslation();
  const lead = temperature.processor ?? temperature.graphics;
  if (!lead) return null;
  const leadValue = valueOf(lead);
  const graphics = temperature.processor ? valueOf(temperature.graphics) : null;
  return (
    <StatusCard
      icon={ThermometerSimpleIcon}
      title={
        temperature.processor
          ? t("status.processorTemperature")
          : t("status.graphicsTemperature")
      }
      state={lead.state}
      figure={
        leadValue === null ? null : formatCelsius(leadValue, i18n.language)
      }
      caption={
        graphics === null
          ? null
          : t("status.graphicsAt", {
              temperature: formatCelsius(graphics, i18n.language),
            })
      }
    />
  );
}

function TopProcesses({ processes }: { processes: Reading<ProcessList> }) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const list = valueOf(processes);
  return (
    <section className="status-processes">
      <SectionHeading title={t("status.topApps")} id="status-top-apps" />
      {list ? (
        <>
          <table
            className="status-process-table"
            aria-labelledby="status-top-apps"
          >
            <thead>
              <tr>
                <th scope="col">{t("status.columnName")}</th>
                <th scope="col">{t("status.processor")}</th>
                <th scope="col">{t("status.memory")}</th>
              </tr>
            </thead>
            <tbody>
              {list.entries.map((entry) => (
                <tr key={entry.name}>
                  <th scope="row">
                    <bdi>{entry.name}</bdi>
                    {entry.process_count > 1 ? (
                      <span className="status-process-count">
                        {t("status.processCount", {
                          count: entry.process_count,
                          formatted: formatCount(entry.process_count, locale),
                        })}
                      </span>
                    ) : null}
                  </th>
                  <td>{formatPercent(entry.usage, locale)}</td>
                  <td>{formatMemory(entry.memory_bytes, locale)}</td>
                </tr>
              ))}
            </tbody>
          </table>
          {list.partial ? (
            <p className="status-card-caption status-process-note">
              {t("status.partial")}
            </p>
          ) : null}
        </>
      ) : (
        <p className="status-card-caption">
          {processes.state === "measuring"
            ? t("status.measuring")
            : t("status.unavailable")}
        </p>
      )}
    </section>
  );
}
