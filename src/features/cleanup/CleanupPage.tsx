import { useQuery } from "@tanstack/react-query";
import { ArrowUpRight, Loader2, ScanLine, ShieldCheck, Sparkles } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { formatBytes, formatDate } from "@/lib/format";
import Page from "@/app/Page";
import type { HistoryEntry } from "@/lib/types";
import { useRescan } from "@/features/history/useRescan";
import CleanupPanel from "./CleanupPanel";

export default function CleanupPage() {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList });
  const latest: HistoryEntry | undefined = history.data?.[0];
  const rescan = useRescan();

  return (
    <Page
      className="cleanup-page"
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
        <div className="empty-panel large">
          <Sparkles size={26} />
          <h2>{t("cleanup.noScan")}</h2>
          <p>{t("cleanup.noScanBody")}</p>
          <button type="button" className="button primary" onClick={() => navigate("/")}>
            {t("wizard.start")}
          </button>
        </div>
      ) : null}

      {latest ? (
        <>
          <section className="cleanup-overview">
            <div className="cleanup-overview-icon">
              <ShieldCheck size={23} />
            </div>
            <div>
              <span className="micro-label">{t("cleanup.suggestions")}</span>
              <h2>{latest.roots.map((root) => root.display_path).join(", ")}</h2>
              <p>
                {formatBytes(latest.totals.allocated, i18n.language)} · {formatDate(latest.created_at, i18n.language)}
              </p>
            </div>
            <button
              type="button"
              className="button subtle"
              onClick={() =>
                latest.available
                  ? navigate(`/scan/${latest.id}`)
                  : rescan({
                      roots: latest.roots.map((root) => root.display_path),
                      options: latest.options,
                      tab: "cleanup",
                    })
              }
            >
              {latest.available ? t("common.open") : t("scan.rescan")}
              {latest.available ? (
                <ArrowUpRight size={15} className="rtl-flip" />
              ) : (
                <ScanLine size={15} />
              )}
            </button>
          </section>

          {latest.available ? (
            <CleanupPanel scanId={latest.id} />
          ) : (
            <div className="empty-panel large">
              <ScanLine size={26} />
              <h2>{t("cleanup.recordTitle")}</h2>
              <p>{t("cleanup.recordBody")}</p>
              <button
                type="button"
                className="button primary"
                onClick={() =>
                  rescan({
                    roots: latest.roots.map((root) => root.display_path),
                    options: latest.options,
                    tab: "cleanup",
                  })
                }
              >
                <ScanLine size={15} />
                {t("scan.rescan")}
              </button>
            </div>
          )}

          <section className="cleanup-safety-note">
            <ShieldCheck size={18} />
            <p>{t("help.cleanupBody")}</p>
          </section>
        </>
      ) : null}
    </Page>
  );
}
