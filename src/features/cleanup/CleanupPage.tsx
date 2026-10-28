import { useQuery } from "@tanstack/react-query";
import { ArrowUpRight, Loader2, ShieldCheck, Sparkles } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api } from "@/lib/api";
import { formatBytes, formatDate } from "@/lib/format";
import Page from "@/app/Page";
import type { SnapshotMeta } from "@/lib/types";
import CleanupPanel from "./CleanupPanel";

export default function CleanupPage() {
  const { t, i18n } = useTranslation();
  const navigate = useNavigate();
  const history = useQuery({ queryKey: ["history"], queryFn: api.historyList });
  const latest: SnapshotMeta | undefined = history.data?.[0];

  return (
    <Page
      className="cleanup-page"
      header={
        <header className="page-head">
          <div>
            <p className="micro-label">{t("nav.cleanup")}</p>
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
            <button type="button" className="button subtle" onClick={() => navigate(`/scan/${latest.id}`)}>
              {t("common.open")}
              <ArrowUpRight size={15} className="rtl-flip" />
            </button>
          </section>

          <CleanupPanel scanId={latest.id} />

          <section className="cleanup-safety-note">
            <ShieldCheck size={18} />
            <p>{t("help.cleanupBody")}</p>
            <button type="button" className="text-button" onClick={() => navigate("/help#cleanup")}>
              {t("nav.help")}
            </button>
          </section>
        </>
      ) : null}
    </Page>
  );
}
