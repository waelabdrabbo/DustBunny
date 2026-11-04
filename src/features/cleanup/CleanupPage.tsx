import { useQuery } from "@tanstack/react-query";
import { ArrowUpRight, Loader2, ScanLine, ShieldCheck } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api, isTauri } from "@/lib/api";
import { formatBytes, formatDate } from "@/lib/format";
import { volumeName } from "@/lib/volumes";
import { useAppStore } from "@/lib/store";
import Page from "@/app/Page";
import type { HistoryEntry } from "@/lib/types";
import { useRescan } from "@/features/history/useRescan";
import CleanupPanel from "./CleanupPanel";

export default function CleanupPage() {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList });
  const volumes = useQuery({ queryKey: ["volumes"], queryFn: api.volumes, enabled: isTauri() });
  const latest: HistoryEntry | undefined = history.data?.[0];
  const rescan = useRescan();
  const openWizard = useAppStore((state) => state.openWizard);

  return (
    <Page
      className="cleanup-page"
      mode={latest?.available ? "fill" : "scroll"}
      header={
        <header className="page-head">
          <div>
            <h1 className="display-title">{t("cleanup.title")}</h1>
            <p className="page-subtitle">{t("cleanup.subtitle")}</p>
          </div>
        </header>
      }
    >
      {history.isLoading ? (
        <div className="inline-loading">
          <Loader2 size={18} className="spin" />
          {t("common.loading")}
        </div>
      ) : null}

      {!latest && !history.isLoading ? (
        <CleanupStart
          title={t("cleanup.noScan")}
          body={t("cleanup.noScanBody")}
          onStart={() => openWizard()}
        />
      ) : null}

      {latest ? (
        <>
          <section className="cleanup-overview">
            <div>
              <h2
                dir="auto"
                title={latest.roots.map((root) => root.display_path).join(", ")}
              >
                {latest.roots
                  .map((root) => volumeName(volumes.data, root.display_path) ?? root.display_path)
                  .join(", ")}
              </h2>
              <p>
                {formatBytes(latest.totals.allocated, i18n.language)} ·{" "}
                {formatDate(latest.created_at, i18n.language)}
              </p>
            </div>
            {latest.available ? (
              <button
                type="button"
                className="button subtle"
                onClick={() => navigate(`/scan/${latest.id}`)}
              >
                {t("common.open")}
                <ArrowUpRight size={15} className="rtl-flip" />
              </button>
            ) : null}
          </section>

          {latest.available ? (
            <CleanupPanel scanId={latest.id} />
          ) : (
            <CleanupStart
              title={t("cleanup.recordTitle")}
              body={t("cleanup.recordBody")}
              startLabel={t("scan.rescan")}
              onStart={() =>
                rescan({
                  roots: latest.roots.map((root) => root.display_path),
                  options: latest.options,
                  tab: "cleanup",
                })
              }
            />
          )}
        </>
      ) : null}

      {latest ? (
        <section className="cleanup-safety-note">
          <ShieldCheck size={18} />
          <p>{t("cleanup.safetyShort")}</p>
        </section>
      ) : null}
    </Page>
  );
}

function CleanupStart({
  title,
  body,
  startLabel,
  onStart,
}: {
  title: string;
  body: string;
  startLabel?: string;
  onStart: () => void;
}) {
  const { t } = useTranslation();
  return (
    <section className="cleanup-start">
      <div className="cleanup-start-head">
        <div>
          <h2>{title}</h2>
          <p>{body}</p>
        </div>
        <button type="button" className="button primary" onClick={onStart}>
          <ScanLine size={15} />
          {startLabel ?? t("home.scanFolder")}
        </button>
      </div>
      <ul className="cleanup-definitions">
        <li>
          <strong>{t("cleanup.catDeveloperArtifacts")}</strong>
          <span>{t("cleanup.defDeveloper")}</span>
        </li>
        <li>
          <strong>{t("cleanup.catCaches")}</strong>
          <span>{t("cleanup.defCaches")}</span>
        </li>
        <li>
          <strong>{t("cleanup.catOldDownloads")}</strong>
          <span>{t("cleanup.defDownloads")}</span>
        </li>
        <li>
          <strong>{t("cleanup.catOldFiles")}</strong>
          <span>{t("cleanup.defOldFiles")}</span>
        </li>
        <li>
          <strong>{t("cleanup.catDuplicates")}</strong>
          <span>{t("cleanup.defDuplicates")}</span>
        </li>
      </ul>
    </section>
  );
}
