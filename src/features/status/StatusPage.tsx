import { useEffect, useMemo, useState, type ReactNode } from "react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import {
  BatteryChargingIcon,
  BatteryHighIcon,
  BatteryLowIcon,
  BatteryMediumIcon,
  BatteryWarningIcon,
  CpuIcon,
  FanIcon,
  GraphicsCardIcon,
  HardDriveIcon,
  HeartbeatIcon,
  MemoryIcon,
  WarningIcon,
  WifiHighIcon,
  type Icon as PhosphorIcon,
} from "@phosphor-icons/react";
import Page from "@/app/Page";
import BrandIllustration from "@/components/BrandIllustration";
import Button from "@/components/Button";
import { ChipButton } from "@/components/Chip";
import EmptyState from "@/components/EmptyState";
import { LiveMark } from "@/components/LiveMark";
import PageHeader from "@/components/PageHeader";
import SearchField from "@/components/SearchField";
import SectionHeading from "@/components/SectionHeading";
import SegmentedControl from "@/components/SegmentedControl";
import Skeleton from "@/components/Skeleton";
import SrStatus from "@/components/SrStatus";
import TextButton from "@/components/TextButton";
import Toolbar from "@/components/Toolbar";
import Tooltip from "@/components/Tooltip";
import { isTauri } from "@/lib/api";
import { errorMessage } from "@/lib/errors";
import {
  cn,
  formatBytes,
  formatCelsius,
  formatCount,
  formatMemory,
  formatPercent,
  formatRate,
  formatUptime,
} from "@/lib/format";
import type {
  BatteryStatus,
  LiveStatus,
  ProcessEntry,
  ProcessList,
  Reading,
  StatusProblem,
  StorageStatus,
} from "@/lib/types";
import ProcessDetailDialog from "./ProcessDetailDialog";
import ProcessIcon from "./ProcessIcon";
import StatusSkeleton, { StatusProcessesSkeleton } from "./StatusSkeleton";
import {
  AreaWave,
  CoreBars,
  FanBars,
  HealthPillars,
  SegmentedBar,
  type BarSegment,
  type HealthPillar,
} from "./StatusWidgets";
import { useSystemStatus } from "./useSystemStatus";
import "./status.css";

interface DetailRow {
  label: string;
  value: string;
  ltr?: boolean;
}

interface PeakTemps {
  processor: number | null;
  graphics: number | null;
}

interface MetricHistory {
  gpu: number[];
  netDown: number[];
  netUp: number[];
  battery: number[];
}

const MAX_HISTORY = 30;
const DEFAULT_VISIBLE_APPS = 8;

function pushSample(list: number[], value: number): number[] {
  const next = list.length >= MAX_HISTORY ? list.slice(1) : list;
  return [...next, value];
}

export default function StatusPage() {
  const { t, i18n } = useTranslation();
  const { live, storage, paused, togglePaused } = useSystemStatus();
  const uptime = live.data?.uptime_seconds;

  return (
    <Page
      className="status-page"
      mode="fill"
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
          actions={
            isTauri() && live.data ? (
              <Tooltip
                hint={paused ? t("status.resumeHint") : t("status.pauseHint")}
              >
                <ChipButton
                  className="status-live-chip"
                  aria-pressed={paused}
                  onClick={togglePaused}
                >
                  <LiveMark state={paused ? "paused" : "watching"} />
                  {paused ? t("status.paused") : t("status.live")}
                </ChipButton>
              </Tooltip>
            ) : undefined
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
          onRefresh={() => void live.refetch()}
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
      ) : (
        <StatusSkeleton label={t("status.measuring")} />
      )}
    </Page>
  );
}

function StatusContent({
  live,
  storage,
  storageFailed,
  onRefresh,
}: {
  live: LiveStatus;
  storage: StorageStatus | null;
  storageFailed: boolean;
  onRefresh: () => void;
}) {
  const [recordedPeaks, setRecordedPeaks] = useState<PeakTemps>({
    processor: null,
    graphics: null,
  });
  const [history, setHistory] = useState<MetricHistory>({
    gpu: [],
    netDown: [],
    netUp: [],
    battery: [],
  });
  const cpuTemp = valueOf(live.temperature?.processor);
  const gpuTemp = valueOf(live.temperature?.graphics);
  const gpuUsage = valueOf(live.graphics);
  const netRate = valueOf(live.network);
  const batteryVal = valueOf(storage?.battery);
  const batterySample = batteryVal
    ? (batteryVal.power_watts ?? batteryVal.level * 100)
    : null;

  useEffect(() => {
    setHistory((prev) => ({
      gpu: gpuUsage !== null ? pushSample(prev.gpu, gpuUsage) : prev.gpu,
      netDown: netRate
        ? pushSample(prev.netDown, netRate.received_per_second)
        : prev.netDown,
      netUp: netRate
        ? pushSample(prev.netUp, netRate.sent_per_second)
        : prev.netUp,
      battery:
        batterySample !== null
          ? pushSample(prev.battery, batterySample)
          : prev.battery,
    }));
  }, [live, batterySample, gpuUsage, netRate]);

  useEffect(() => {
    setRecordedPeaks((prev) => {
      const nextProcessor =
        cpuTemp !== null
          ? prev.processor === null
            ? cpuTemp
            : Math.max(prev.processor, cpuTemp)
          : prev.processor;
      const nextGraphics =
        gpuTemp !== null
          ? prev.graphics === null
            ? gpuTemp
            : Math.max(prev.graphics, gpuTemp)
          : prev.graphics;
      if (nextProcessor === prev.processor && nextGraphics === prev.graphics) {
        return prev;
      }
      return { processor: nextProcessor, graphics: nextGraphics };
    });
  }, [cpuTemp, gpuTemp]);

  const peaks: PeakTemps = {
    processor:
      cpuTemp !== null
        ? recordedPeaks.processor === null
          ? cpuTemp
          : Math.max(recordedPeaks.processor, cpuTemp)
        : recordedPeaks.processor,
    graphics:
      gpuTemp !== null
        ? recordedPeaks.graphics === null
          ? gpuTemp
          : Math.max(recordedPeaks.graphics, gpuTemp)
        : recordedPeaks.graphics,
  };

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
      <ProblemAnnouncement problems={problems} />
      <StatusCards
        live={live}
        diskReading={disk}
        battery={battery && storageFailed ? failed : battery}
        problems={problems}
        peaks={peaks}
        history={history}
      />
      <TopProcesses processes={live.processes} onRefresh={onRefresh} />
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

function ProblemAnnouncement({ problems }: { problems: StatusProblem[] }) {
  const { t } = useTranslation();
  const text = useProblemText();
  const [first, ...others] = problems;
  if (!first) return null;

  const more =
    others.length > 0 ? t("status.moreProblems", { count: others.length }) : "";
  return (
    <SrStatus>{[text(first, true), more].filter(Boolean).join(" ")}</SrStatus>
  );
}

function DetailPopover({ rows }: { rows: DetailRow[] }) {
  return (
    <dl className="status-detail-list">
      {rows.map((row) => (
        <div key={row.label} className="status-detail-row">
          <dt>{row.label}</dt>
          <dd dir={row.ltr ? "ltr" : undefined}>{row.value}</dd>
        </div>
      ))}
    </dl>
  );
}

interface CardProps {
  icon: PhosphorIcon;
  title: string;
  /** `ready` cards bring their own figure; the rest say why there is none. */
  state: Reading<unknown>["state"];
  badge?: ReactNode;
  details?: DetailRow[];
  figure?: ReactNode;
  figureAside?: ReactNode;
  caption?: ReactNode;
  children?: ReactNode;
}

function StatusCard({
  icon: Icon,
  title,
  state,
  badge,
  details,
  figure,
  figureAside,
  caption,
  children,
}: CardProps) {
  const { t } = useTranslation();
  const ready = state === "ready";
  const measuring = state === "measuring";
  const hasDetails = ready && details && details.length > 0;
  const pill =
    ready && badge ? (
      hasDetails ? (
        <Tooltip content={<DetailPopover rows={details} />}>
          <span className="status-card-pill is-interactive" tabIndex={0}>
            {badge}
          </span>
        </Tooltip>
      ) : (
        <span className="status-card-pill">{badge}</span>
      )
    ) : measuring ? (
      <Skeleton width={56} height={22} />
    ) : null;

  return (
    <section
      className="status-card"
      aria-label={title}
      aria-busy={measuring || undefined}
    >
      <div className="status-card-head">
        <h2 className="status-card-title">
          <Icon size={16} weight="duotone" aria-hidden="true" />
          {title}
        </h2>
        {pill}
      </div>
      <div className="status-card-metric">
        <p className={cn("status-card-figure", !ready && "is-muted")}>
          {ready ? (
            figure
          ) : measuring ? (
            <>
              <span className="sr-only">{t("status.measuring")}</span>
              <Skeleton width={96} height={24} />
            </>
          ) : (
            t("status.unavailable")
          )}
        </p>
        {ready ? figureAside : null}
      </div>
      {ready ? (
        children
      ) : measuring ? (
        <div className="status-viz" aria-hidden="true">
          <Skeleton width="100%" height={10} />
        </div>
      ) : null}
      {ready && caption ? (
        <p className="status-card-caption">{caption}</p>
      ) : measuring ? (
        <Skeleton
          className="status-card-caption-skeleton"
          width="68%"
          height={10}
        />
      ) : null}
    </section>
  );
}

function valueOf<T>(reading: Reading<T> | null | undefined): T | null {
  return reading?.state === "ready" ? reading.value : null;
}

function batteryIconFor(battery: BatteryStatus | null): PhosphorIcon {
  if (!battery) return BatteryHighIcon;
  if (battery.state === "charging") return BatteryChargingIcon;
  if (battery.state === "discharging" && battery.level <= 0.2) {
    return BatteryWarningIcon;
  }
  if (battery.level <= 0.35) return BatteryLowIcon;
  if (battery.level <= 0.7) return BatteryMediumIcon;
  return BatteryHighIcon;
}

function formatFrequency(mhz: number, locale: string): string {
  if (mhz >= 1000) {
    const ghz = new Intl.NumberFormat(locale, {
      minimumFractionDigits: 2,
      maximumFractionDigits: 2,
    }).format(mhz / 1000);
    return `${ghz} GHz`;
  }
  return `${formatCount(mhz, locale)} MHz`;
}

function formatDecimal(value: number, locale: string, digits = 2): string {
  return new Intl.NumberFormat(locale, {
    minimumFractionDigits: digits,
    maximumFractionDigits: digits,
  }).format(value);
}

function formatMinutes(minutes: number, locale: string): string {
  return formatUptime(minutes * 60, locale);
}

function StatusCards({
  live,
  diskReading,
  battery: batteryReading,
  problems,
  peaks,
  history,
}: {
  live: LiveStatus;
  diskReading: StorageStatus["disk"];
  battery: StorageStatus["battery"];
  problems: StatusProblem[];
  peaks: PeakTemps;
  history: MetricHistory;
}) {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const locale = i18n.language;
  const percent = (share: number) => formatPercent(share, locale, 0);

  const processor = valueOf(live.processor);
  const memory = valueOf(live.memory);
  const network = valueOf(live.network);
  const disk = valueOf(diskReading);
  const battery = valueOf(batteryReading);
  const graphics = valueOf(live.graphics);
  const fans = valueOf(live.fans);
  const cpuTemp = valueOf(live.temperature?.processor);
  const gpuTemp = valueOf(live.temperature?.graphics);

  const memoryShare = memory ? memory.used_bytes / memory.total_bytes : 0;
  const diskShare = disk ? 1 - disk.available_bytes / disk.total_bytes : 0;
  const processorIsBusy = problems.some(
    (problem) => problem.kind === "busy_processor",
  );
  const memoryIsLow = problems.some((problem) => problem.kind === "low_memory");
  const diskIsLow = problems.some(
    (problem) =>
      problem.kind === "low_disk" && problem.volume_id === disk?.volume_id,
  );
  const batteryIsLow =
    battery !== null && battery.state === "discharging" && battery.level <= 0.2;

  const fastestFan = fans?.length
    ? fans.reduce((best, fan) => (fan.rpm > best.rpm ? fan : best), fans[0]!)
    : null;
  const fastest = fastestFan?.rpm ?? 0;
  const fanShare =
    fastestFan && fastestFan.max_rpm && fastestFan.max_rpm > 0
      ? fastestFan.rpm / fastestFan.max_rpm
      : null;

  const processorDetails: DetailRow[] = [];
  if (processor) {
    if (cpuTemp !== null) {
      const maxPart =
        peaks.processor !== null
          ? ` · ${t("status.detailMax", { value: formatCelsius(peaks.processor, locale) })}`
          : "";
      processorDetails.push({
        label: t("status.processorTemperature"),
        value: `${formatCelsius(cpuTemp, locale)}${maxPart}`,
      });
    }
    if (processor.frequency_mhz) {
      processorDetails.push({
        label: t("status.detailFrequency"),
        value: formatFrequency(processor.frequency_mhz, locale),
        ltr: true,
      });
    }
    if (processor.load_average) {
      processorDetails.push({
        label: t("status.detailLoadAverage"),
        value: processor.load_average
          .map((value) => formatDecimal(value, locale, 2))
          .join(" · "),
        ltr: true,
      });
    }
    processorDetails.push({
      label: t("status.detailCores"),
      value:
        processor.physical_cores && processor.physical_cores !== processor.cores
          ? t("status.detailCoreBreakdown", {
              physical: formatCount(processor.physical_cores, locale),
              logical: formatCount(processor.cores, locale),
            })
          : t("status.cores", {
              count: processor.cores,
              formatted: formatCount(processor.cores, locale),
            }),
    });
    if (processor.name) {
      processorDetails.push({
        label: t("status.detailModel"),
        value: processor.name,
      });
    }
  }

  const memoryDetails: DetailRow[] = [];
  if (memory) {
    memoryDetails.push(
      {
        label: t("status.detailUsed"),
        value: formatMemory(memory.used_bytes, locale),
      },
      {
        label: t("status.detailAvailable"),
        value: formatMemory(memory.available_bytes, locale),
      },
      {
        label: t("status.detailTotal"),
        value: formatMemory(memory.total_bytes, locale),
      },
      {
        label: t("status.detailPressure"),
        value: t(`status.pressure.${memory.pressure}`),
      },
    );
    if (memory.swap_total_bytes > 0 || memory.swap_used_bytes > 0) {
      memoryDetails.push({
        label: t("status.detailSwap"),
        value:
          memory.swap_total_bytes > 0
            ? `${formatMemory(memory.swap_used_bytes, locale)} / ${formatMemory(memory.swap_total_bytes, locale)}`
            : formatMemory(memory.swap_used_bytes, locale),
      });
    }
  }

  const diskDetails: DetailRow[] = [];
  if (disk) {
    diskDetails.push(
      { label: t("status.detailVolume"), value: disk.name },
      { label: t("status.detailMount"), value: disk.mount, ltr: true },
    );
    if (disk.file_system) {
      diskDetails.push({
        label: t("status.detailFileSystem"),
        value: disk.file_system.toUpperCase(),
        ltr: true,
      });
    }
    diskDetails.push(
      {
        label: t("status.detailUsed"),
        value: formatBytes(disk.total_bytes - disk.available_bytes, locale),
      },
      {
        label: t("status.detailAvailable"),
        value: formatBytes(disk.available_bytes, locale),
      },
      {
        label: t("status.detailTotal"),
        value: formatBytes(disk.total_bytes, locale),
      },
    );
    if (disk.purgeable_bytes && disk.purgeable_bytes > 0) {
      diskDetails.push({
        label: t("status.detailPurgeable"),
        value: formatBytes(disk.purgeable_bytes, locale),
      });
    }
  }

  const networkDetails: DetailRow[] = [];
  if (network) {
    if (network.ipv4) {
      networkDetails.push({
        label: t("status.detailIpv4"),
        value: network.ipv4,
        ltr: true,
      });
    }
    if (network.active_interface) {
      networkDetails.push({
        label: t("status.detailInterface"),
        value: network.active_interface,
        ltr: true,
      });
    }
    networkDetails.push(
      {
        label: t("status.detailProxy"),
        value: network.proxy ?? t("status.proxyDirect"),
        ltr: Boolean(network.proxy),
      },
      {
        label: t("status.detailDownload"),
        value: formatRate(network.received_per_second, locale),
      },
      {
        label: t("status.detailUpload"),
        value: formatRate(network.sent_per_second, locale),
      },
      {
        label: t("status.detailTotalReceived"),
        value: formatBytes(network.total_received_bytes, locale),
      },
      {
        label: t("status.detailTotalSent"),
        value: formatBytes(network.total_sent_bytes, locale),
      },
    );
  }

  const batteryDetails: DetailRow[] = [];
  if (battery) {
    if (battery.health !== null) {
      batteryDetails.push({
        label: t("status.detailHealth"),
        value: percent(battery.health),
      });
    }
    if (battery.cycle_count !== null) {
      batteryDetails.push({
        label: t("status.detailCycleCount"),
        value: formatCount(battery.cycle_count, locale),
      });
    }
    if (battery.full_charge_mah !== null) {
      batteryDetails.push({
        label: t("status.detailFullCharge"),
        value: `${formatCount(battery.full_charge_mah, locale)} mAh`,
        ltr: true,
      });
    }
    if (battery.design_capacity_mah !== null) {
      batteryDetails.push({
        label: t("status.detailDesignCapacity"),
        value: `${formatCount(battery.design_capacity_mah, locale)} mAh`,
        ltr: true,
      });
    }
    if (battery.temperature_c !== null) {
      batteryDetails.push({
        label: t("status.detailBatteryTemp"),
        value: formatCelsius(battery.temperature_c, locale),
      });
    }
    if (battery.power_watts !== null) {
      batteryDetails.push({
        label: t("status.detailBatteryPower"),
        value: `${formatDecimal(battery.power_watts, locale, 2)} W`,
        ltr: true,
      });
    }
    if (battery.voltage_v !== null) {
      batteryDetails.push({
        label: t("status.detailVoltage"),
        value: `${formatDecimal(battery.voltage_v, locale, 2)} V`,
        ltr: true,
      });
    }
    if (battery.amperage_a !== null) {
      batteryDetails.push({
        label: t("status.detailCurrent"),
        value: `${formatDecimal(Math.abs(battery.amperage_a), locale, 2)} A`,
        ltr: true,
      });
    }
    if (battery.adapter_watts !== null) {
      batteryDetails.push({
        label: t("status.detailAdapterPower"),
        value: `${formatCount(battery.adapter_watts, locale)} W`,
        ltr: true,
      });
    }
    if (battery.time_remaining_minutes !== null) {
      batteryDetails.push({
        label:
          battery.state === "charging"
            ? t("status.detailTimeToFull")
            : t("status.detailTimeRemaining"),
        value: formatMinutes(battery.time_remaining_minutes, locale),
      });
    }
  }

  const gpuName = live.system_info?.gpu_name ?? null;
  const gpuCores = live.system_info?.gpu_cores ?? null;
  const graphicsDetails: DetailRow[] = [];
  if (graphics !== null) {
    if (gpuTemp !== null) {
      const maxPart =
        peaks.graphics !== null
          ? ` · ${t("status.detailMax", { value: formatCelsius(peaks.graphics, locale) })}`
          : "";
      graphicsDetails.push({
        label: t("status.graphicsTemperature"),
        value: `${formatCelsius(gpuTemp, locale)}${maxPart}`,
      });
    }
    graphicsDetails.push({
      label: t("status.graphics"),
      value: percent(graphics),
    });
    if (gpuCores) {
      graphicsDetails.push({
        label: t("status.detailGpuCores"),
        value: formatCount(gpuCores, locale),
      });
    }
    if (gpuName) {
      graphicsDetails.push({
        label: t("status.detailModel"),
        value: gpuName,
      });
    }
  }

  const fanDetails: DetailRow[] = [];
  if (fans) {
    fans.forEach((fan, index) => {
      const speed = t("status.rpm", { speed: formatCount(fan.rpm, locale) });
      const value = fan.max_rpm
        ? `${speed} / ${formatCount(fan.max_rpm, locale)}`
        : speed;
      fanDetails.push({
        label: t("status.detailFanIndex", {
          index: formatCount(index + 1, locale),
        }),
        value,
      });
    });
  }

  return (
    <div className="status-grid">
      <HealthCard
        live={live}
        disk={disk}
        battery={battery}
        problems={problems}
      />

      <StatusCard
        icon={CpuIcon}
        title={t("status.processor")}
        state={live.processor.state}
        badge={
          cpuTemp !== null
            ? formatCelsius(cpuTemp, locale)
            : processor
              ? t("status.cores", {
                  count: processor.cores,
                  formatted: formatCount(processor.cores, locale),
                })
              : null
        }
        details={processorDetails}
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
          <CoreBars
            cores={processor.per_core}
            usage={processor.usage}
            label={t("status.processor")}
            tone={processorIsBusy ? "warning" : "default"}
          />
        ) : null}
      </StatusCard>

      <StatusCard
        icon={MemoryIcon}
        title={t("status.memory")}
        state={live.memory.state}
        badge={memory ? t(`status.pressure.${memory.pressure}`) : null}
        details={memoryDetails}
        figure={percent(memoryShare)}
        caption={
          memory
            ? [
                t("status.memoryUsed", {
                  used: formatMemory(memory.used_bytes, locale),
                  total: formatMemory(memory.total_bytes, locale),
                }),
                memory.swap_used_bytes > 0
                  ? t("status.memorySwap", {
                      swap: formatMemory(memory.swap_used_bytes, locale),
                    })
                  : "",
              ]
                .filter(Boolean)
                .join(" · ")
            : null
        }
      >
        {memory ? (
          <SegmentedBar
            value={memoryShare}
            label={t("status.memory")}
            tone={memoryIsLow ? "warning" : "default"}
            segments={memorySegments(memory, memoryIsLow)}
          />
        ) : null}
      </StatusCard>

      <StatusCard
        icon={HardDriveIcon}
        title={t("status.disk")}
        state={diskReading.state}
        badge={
          disk
            ? t("status.diskPercentUsed", { percent: percent(diskShare) })
            : null
        }
        details={diskDetails}
        figure={
          disk
            ? t("status.diskFree", {
                size: formatBytes(disk.available_bytes, locale),
              })
            : null
        }
        figureAside={
          diskIsLow ? (
            <Button size="sm" onClick={() => navigate("/cleanup")}>
              {t("status.openCleanup")}
            </Button>
          ) : undefined
        }
        caption={
          disk
            ? [
                disk.name,
                t("status.diskUsed", {
                  percent: percent(diskShare),
                  total: formatBytes(disk.total_bytes, locale),
                }),
              ]
                .filter(Boolean)
                .join(" · ")
            : null
        }
      >
        {disk ? (
          <SegmentedBar
            value={diskShare}
            label={t("status.disk")}
            tone={diskIsLow ? "warning" : "default"}
            segments={diskSegments(disk, diskIsLow)}
          />
        ) : null}
      </StatusCard>

      <StatusCard
        icon={WifiHighIcon}
        title={t("status.network")}
        state={live.network.state}
        badge={
          network
            ? network.connection_kind === "wifi"
              ? t("status.connectionWifi")
              : network.connection_kind === "ethernet"
                ? t("status.connectionEthernet")
                : (network.active_interface ?? t("status.details"))
            : null
        }
        details={networkDetails}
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
      >
        {network ? (
          <AreaWave
            series={
              history.netDown.length > 0
                ? history.netDown
                : [network.received_per_second]
            }
            secondary={
              history.netUp.length > 0
                ? history.netUp
                : [network.sent_per_second]
            }
            maxValue={Math.max(
              10_000,
              ...history.netDown,
              ...history.netUp,
              network.received_per_second,
              network.sent_per_second,
            )}
            label={t("status.network")}
          />
        ) : null}
      </StatusCard>

      {batteryReading ? (
        <StatusCard
          icon={batteryIconFor(battery)}
          title={t("status.battery")}
          state={batteryReading.state}
          badge={
            battery?.health !== null && battery?.health !== undefined
              ? t("status.batteryHealthBadge", {
                  percent: percent(battery.health),
                })
              : battery?.cycle_count !== null &&
                  battery?.cycle_count !== undefined
                ? t("status.cycles", {
                    count: battery.cycle_count,
                    formatted: formatCount(battery.cycle_count, locale),
                  })
                : null
          }
          details={batteryDetails}
          figure={
            battery ? (
              <>
                {percent(battery.level)}
                {battery.adapter_watts && battery.state !== "discharging" ? (
                  <span className="status-card-figure-sub" dir="ltr">
                    {`${formatCount(battery.adapter_watts, locale)} W`}
                  </span>
                ) : null}
              </>
            ) : null
          }
          caption={
            battery
              ? [
                  t(`status.batteryState.${battery.state}`),
                  battery.power_watts !== null && battery.power_watts >= 0.5
                    ? `${formatDecimal(battery.power_watts, locale, 1)} W`
                    : "",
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
            <AreaWave
              series={
                history.battery.length > 0
                  ? history.battery
                  : [battery.power_watts ?? battery.level * 100]
              }
              maxValue={
                battery.power_watts !== null
                  ? Math.max(
                      30,
                      battery.adapter_watts ?? 0,
                      ...history.battery,
                      battery.power_watts,
                    )
                  : 100
              }
              meterValue={battery.level}
              label={t("status.battery")}
              tone={
                batteryIsLow
                  ? "warning"
                  : battery.state === "discharging"
                    ? "default"
                    : "positive"
              }
            />
          ) : null}
        </StatusCard>
      ) : null}

      {live.graphics ? (
        <StatusCard
          icon={GraphicsCardIcon}
          title={t("status.graphics")}
          state={live.graphics.state}
          badge={
            gpuTemp !== null
              ? formatCelsius(gpuTemp, locale)
              : gpuCores
                ? t("status.cores", {
                    count: gpuCores,
                    formatted: formatCount(gpuCores, locale),
                  })
                : t("status.details")
          }
          details={graphicsDetails}
          figure={graphics === null ? null : percent(graphics)}
          caption={
            [
              gpuName,
              gpuCores
                ? t("status.cores", {
                    count: gpuCores,
                    formatted: formatCount(gpuCores, locale),
                  })
                : "",
            ]
              .filter(Boolean)
              .join(" · ") || null
          }
        >
          {graphics !== null ? (
            <AreaWave
              series={history.gpu.length > 0 ? history.gpu : [graphics]}
              maxValue={1}
              meterValue={graphics}
              label={t("status.graphics")}
            />
          ) : null}
        </StatusCard>
      ) : null}

      {live.fans ? (
        <StatusCard
          icon={FanIcon}
          title={t("status.fans")}
          state={live.fans.state}
          badge={
            fans
              ? t("status.fanCountBadge", {
                  count: fans.length,
                  formatted: formatCount(fans.length, locale),
                })
              : null
          }
          details={fanDetails}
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
        >
          {fans ? (
            <FanBars
              fans={fans}
              share={fanShare}
              label={t("status.fans")}
              locale={locale}
            />
          ) : null}
        </StatusCard>
      ) : null}
    </div>
  );
}

function memorySegments(
  memory: NonNullable<
    LiveStatus["memory"] extends Reading<infer T> ? T : never
  >,
  isLow: boolean,
): BarSegment[] {
  const total = memory.total_bytes || 1;
  const usedShare = Math.min(1, memory.used_bytes / total);
  const swapShare =
    memory.swap_used_bytes > 0
      ? Math.min(Math.max(0, 1 - usedShare), memory.swap_used_bytes / total)
      : 0;
  return [
    { key: "used", share: usedShare, tone: isLow ? "warning" : "accent" },
    ...(swapShare > 0
      ? [{ key: "swap", share: swapShare, tone: "secondary" as const }]
      : []),
  ];
}

function diskSegments(
  disk: NonNullable<StorageStatus["disk"] extends Reading<infer T> ? T : never>,
  isLow: boolean,
): BarSegment[] {
  const total = disk.total_bytes || 1;
  const usedBytes = Math.max(0, disk.total_bytes - disk.available_bytes);
  const purgeableBytes = Math.min(usedBytes, disk.purgeable_bytes ?? 0);
  const activeUsed = Math.max(0, usedBytes - purgeableBytes);
  return [
    {
      key: "used",
      share: activeUsed / total,
      tone: isLow ? "warning" : "accent",
    },
    ...(purgeableBytes > 0
      ? [
          {
            key: "purgeable",
            share: purgeableBytes / total,
            tone: "secondary" as const,
          },
        ]
      : []),
  ];
}

function shortChipLabel(name: string): string {
  const cleaned = name
    .replace(/^Apple\s+/i, "")
    .replace(/\s+Processor$/i, "")
    .trim();
  return cleaned.length > 18 ? `${cleaned.slice(0, 17).trim()}…` : cleaned;
}

function computeHealthScore({
  processor,
  memory,
  disk,
  battery,
  cpuTemp,
  problems,
}: {
  processor: LiveStatus["processor"] extends Reading<infer T>
    ? T | null
    : never;
  memory: LiveStatus["memory"] extends Reading<infer T> ? T | null : never;
  disk: StorageStatus["disk"] extends Reading<infer T> ? T | null : never;
  battery: BatteryStatus | null;
  cpuTemp: number | null;
  problems: StatusProblem[];
}): number {
  let score = 100;
  const hasLowDisk = problems.some((p) => p.kind === "low_disk");
  const hasLowMem = problems.some((p) => p.kind === "low_memory");
  const hasBusyCpu = problems.some((p) => p.kind === "busy_processor");

  if (hasLowDisk) score -= 20;
  else if (disk && disk.total_bytes > 0) {
    const used = 1 - disk.available_bytes / disk.total_bytes;
    if (used > 0.9) score -= 10;
    else if (used > 0.8) score -= 5;
  }

  if (hasLowMem) score -= 20;
  else if (memory) {
    if (memory.pressure === "high") score -= 15;
    else if (memory.pressure === "elevated") score -= 8;
  }

  if (hasBusyCpu) score -= 15;
  else if (processor) {
    if (processor.usage > 0.85) score -= 10;
    else if (processor.usage > 0.65) score -= 5;
  }

  if (cpuTemp !== null) {
    if (cpuTemp >= 90) score -= 10;
    else if (cpuTemp >= 80) score -= 5;
  }

  if (battery?.health !== null && battery?.health !== undefined) {
    if (battery.health < 0.8) score -= 5;
  }

  return Math.max(0, Math.min(100, score));
}

function HealthCard({
  live,
  disk,
  battery,
  problems,
}: {
  live: LiveStatus;
  disk: StorageStatus["disk"] extends Reading<infer T> ? T | null : never;
  battery: BatteryStatus | null;
  problems: StatusProblem[];
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const problemText = useProblemText();

  const processor = valueOf(live.processor);
  const memory = valueOf(live.memory);
  const cpuTemp = valueOf(live.temperature?.processor);
  const info = live.system_info;

  const score = computeHealthScore({
    processor,
    memory,
    disk,
    battery,
    cpuTemp,
    problems,
  });
  const ratingKey =
    score >= 90
      ? "excellent"
      : score >= 75
        ? "good"
        : score >= 50
          ? "fair"
          : "attention";

  const details: DetailRow[] = [];
  if (processor?.name) {
    details.push({ label: t("status.detailChip"), value: processor.name });
  }
  if (processor) {
    details.push({
      label: t("status.detailCpuCores"),
      value: formatCount(processor.cores, locale),
    });
  }
  if (info?.gpu_cores) {
    details.push({
      label: t("status.detailGpuCores"),
      value: formatCount(info.gpu_cores, locale),
    });
  }
  if (memory) {
    details.push({
      label: t("status.memory"),
      value: formatMemory(memory.total_bytes, locale),
    });
  }
  if (info?.os_version) {
    details.push({
      label: t("status.detailOs"),
      value: info.os_version,
      ltr: true,
    });
  }
  if (info?.model_identifier) {
    details.push({
      label: t("status.detailModelId"),
      value: info.model_identifier,
      ltr: true,
    });
  } else if (info?.host_name) {
    details.push({
      label: t("status.detailHost"),
      value: info.host_name,
      ltr: true,
    });
  }
  if (live.uptime_seconds) {
    details.push({
      label: t("status.detailUptime"),
      value: formatUptime(live.uptime_seconds, locale),
    });
  }

  const badge = processor?.name
    ? shortChipLabel(processor.name)
    : (info?.model_identifier ?? t("status.details"));

  const hasLowDisk = problems.some((p) => p.kind === "low_disk");
  const hasLowMem = problems.some((p) => p.kind === "low_memory");
  const hasBusyCpu = problems.some((p) => p.kind === "busy_processor");

  const diskUsedShare =
    disk && disk.total_bytes > 0
      ? 1 - disk.available_bytes / disk.total_bytes
      : null;

  const pillars: HealthPillar[] = [
    {
      key: "cpu",
      label: t("status.healthPillar.cpu"),
      tone: !processor
        ? "muted"
        : hasBusyCpu || processor.usage > 0.85
          ? "warning"
          : "positive",
    },
    {
      key: "memory",
      label: t("status.healthPillar.memory"),
      tone: !memory
        ? "muted"
        : hasLowMem ||
            memory.pressure === "high" ||
            memory.pressure === "elevated"
          ? "warning"
          : "positive",
    },
    {
      key: "disk",
      label: t("status.healthPillar.disk"),
      tone: !disk
        ? "muted"
        : hasLowDisk || (diskUsedShare !== null && diskUsedShare > 0.85)
          ? "warning"
          : "positive",
    },
    ...(cpuTemp !== null
      ? [
          {
            key: "temp",
            label: t("status.healthPillar.temp"),
            tone: (cpuTemp >= 80 ? "warning" : "positive") as
              "warning" | "positive",
          },
        ]
      : battery !== null
        ? [
            {
              key: "battery",
              label: t("status.healthPillar.battery"),
              tone: ((battery.health !== null && battery.health < 0.8) ||
              (battery.state === "discharging" && battery.level <= 0.2)
                ? "warning"
                : "positive") as "warning" | "positive",
            },
          ]
        : []),
  ];

  const firstProblem = problems[0];
  const caption = firstProblem
    ? problemText(firstProblem)
    : live.uptime_seconds
      ? t("status.uptime", {
          duration: formatUptime(live.uptime_seconds, locale),
        })
      : t("status.healthNormal");

  return (
    <StatusCard
      icon={HeartbeatIcon}
      title={t("status.health")}
      state="ready"
      badge={badge}
      details={details}
      figure={
        <>
          {formatCount(score, locale)}
          <span className="status-card-figure-sub">
            {t(`status.healthRating.${ratingKey}`)}
          </span>
        </>
      }
      caption={caption}
    >
      <HealthPillars
        score={score}
        label={t("status.health")}
        pillars={pillars}
      />
    </StatusCard>
  );
}

type ProcessSort = "processor" | "memory" | "power";

function TopProcesses({
  processes,
  onRefresh,
}: {
  processes: Reading<ProcessList>;
  onRefresh: () => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.language;
  const [sortBy, setSortBy] = useState<ProcessSort>("processor");
  const [query, setQuery] = useState("");
  const [expanded, setExpanded] = useState(false);
  const [selected, setSelected] = useState<ProcessEntry | null>(null);
  const list = valueOf(processes);

  const rankedRows = useMemo(() => {
    if (!list) return [];
    if (sortBy === "memory") return list.by_memory ?? list.entries;
    if (sortBy === "power") return list.by_power ?? list.entries;
    return list.entries;
  }, [list, sortBy]);

  const trimmed = query.trim().toLowerCase();
  const filteredRows = useMemo(() => {
    if (!trimmed) return rankedRows;
    return rankedRows.filter(
      (entry) =>
        entry.name.toLowerCase().includes(trimmed) ||
        String(entry.pid).includes(trimmed),
    );
  }, [rankedRows, trimmed]);

  const visibleRows =
    trimmed || expanded
      ? filteredRows
      : filteredRows.slice(0, DEFAULT_VISIBLE_APPS);

  const activeEntry = useMemo(() => {
    if (!selected) return null;
    return (
      list?.entries.find((e) => e.name === selected.name) ??
      list?.by_memory?.find((e) => e.name === selected.name) ??
      list?.by_power?.find((e) => e.name === selected.name) ??
      selected
    );
  }, [list, selected]);

  const formatPower = (score: number) =>
    new Intl.NumberFormat(locale, {
      maximumFractionDigits: 1,
      minimumFractionDigits: score >= 10 || score === 0 ? 0 : 1,
    }).format(score);

  const openDetails = (entry: ProcessEntry) => {
    setSelected(entry);
  };

  return (
    <section className="status-processes">
      <SectionHeading
        title={t("status.topApps")}
        id="status-top-apps"
        count={
          list && list.total_apps > 0
            ? formatCount(list.total_apps, locale)
            : undefined
        }
        compact
      />

      <div className="status-process-panel">
        {list ? (
          <>
            <Toolbar variant="inline" className="status-process-toolbar">
              <SearchField
                value={query}
                onChange={setQuery}
                label={t("status.searchApps")}
                clearLabel={t("common.clear")}
                placeholder={t("status.searchApps")}
                containerClassName="status-process-search"
              />
              <SegmentedControl
                label={t("status.sortApps")}
                value={sortBy}
                onChange={setSortBy}
                options={[
                  { value: "processor", label: t("status.processor") },
                  { value: "memory", label: t("status.memory") },
                  { value: "power", label: t("status.columnPower") },
                ]}
              />
            </Toolbar>

            {visibleRows.length > 0 ? (
              <div
                className="status-process-grid"
                role="table"
                aria-labelledby="status-top-apps"
              >
                <div className="status-process-head" role="rowgroup">
                  <div className="status-process-row" role="row">
                    <span role="columnheader">{t("status.columnName")}</span>
                    <span role="columnheader">{t("status.columnPid")}</span>
                    <span
                      role="columnheader"
                      className={cn(sortBy === "processor" && "is-sorted")}
                      aria-sort={
                        sortBy === "processor" ? "descending" : undefined
                      }
                    >
                      {t("status.processor")}
                    </span>
                    <span
                      role="columnheader"
                      className={cn(sortBy === "memory" && "is-sorted")}
                      aria-sort={sortBy === "memory" ? "descending" : undefined}
                    >
                      {t("status.memory")}
                    </span>
                    <span
                      role="columnheader"
                      className={cn(sortBy === "power" && "is-sorted")}
                      aria-sort={sortBy === "power" ? "descending" : undefined}
                    >
                      {t("status.columnPower")}
                    </span>
                  </div>
                </div>
                <div className="status-process-scroll" role="rowgroup">
                  {visibleRows.map((entry) => (
                    <div
                      key={entry.name}
                      className="status-process-row is-clickable"
                      role="row"
                      onClick={() => openDetails(entry)}
                    >
                      <span
                        role="rowheader"
                        className="status-process-cell-name"
                      >
                        <button
                          type="button"
                          className="status-process-trigger"
                          onClick={(event) => {
                            event.stopPropagation();
                            openDetails(entry);
                          }}
                        >
                          <ProcessIcon
                            path={entry.app_path}
                            name={entry.name}
                          />
                          <span className="status-process-name">
                            <bdi>{entry.name}</bdi>
                            {entry.process_count > 1 ? (
                              <span className="status-process-count">
                                {t("status.processCount", {
                                  count: entry.process_count,
                                  formatted: formatCount(
                                    entry.process_count,
                                    locale,
                                  ),
                                })}
                              </span>
                            ) : null}
                          </span>
                        </button>
                      </span>
                      <span role="cell" className="status-process-pid">
                        {entry.pid}
                      </span>
                      <span
                        role="cell"
                        className={cn(sortBy === "processor" && "is-sorted")}
                      >
                        {formatPercent(entry.usage, locale)}
                      </span>
                      <span
                        role="cell"
                        className={cn(sortBy === "memory" && "is-sorted")}
                      >
                        {formatMemory(entry.memory_bytes, locale)}
                      </span>
                      <span
                        role="cell"
                        className={cn(sortBy === "power" && "is-sorted")}
                      >
                        {formatPower(entry.power_impact)}
                      </span>
                    </div>
                  ))}
                </div>
              </div>
            ) : (
              <p className="status-card-caption status-process-empty">
                {trimmed ? t("status.noMatchingApps") : t("status.noApps")}
              </p>
            )}

            <div className="status-process-footer">
              {!trimmed && filteredRows.length > DEFAULT_VISIBLE_APPS ? (
                <TextButton onClick={() => setExpanded((prev) => !prev)}>
                  {expanded
                    ? t("status.showFewerApps")
                    : t("status.showAllApps", {
                        count: filteredRows.length,
                        formatted: formatCount(filteredRows.length, locale),
                      })}
                </TextButton>
              ) : null}
              {list.partial ? (
                <p className="status-card-caption status-process-note">
                  {t("status.partial")}
                </p>
              ) : null}
            </div>
          </>
        ) : processes.state === "measuring" ? (
          <StatusProcessesSkeleton label={t("status.measuring")} />
        ) : (
          <p className="status-card-caption status-process-empty">
            {t("status.unavailable")}
          </p>
        )}
      </div>

      <ProcessDetailDialog
        entry={activeEntry}
        open={selected !== null}
        onOpenChange={(open) => {
          if (!open) setSelected(null);
        }}
        onTerminated={onRefresh}
      />
    </section>
  );
}
