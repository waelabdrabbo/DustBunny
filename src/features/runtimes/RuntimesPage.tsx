import { LaptopIcon, ShieldCheckIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import Page from "@/app/Page";
import { isTauri } from "@/lib/api";
import EmptyState from "@/components/EmptyState";
import PageFooter from "@/components/PageFooter";
import PageHeader from "@/components/PageHeader";
import RuntimesPanel from "./RuntimesPanel";

export default function RuntimesPage() {
  const { t } = useTranslation();
  const desktop = isTauri();
  return (
    <Page
      className="runtimes-page"
      mode="fill"
      header={
        <PageHeader
          title={t("runtimes.title")}
          subtitle={t("runtimes.subtitle")}
        />
      }
    >
      {desktop ? (
        <RuntimesPanel />
      ) : (
        <EmptyState
          size="large"
          icon={LaptopIcon}
          title={t("errors.notTauri")}
          body={t("errors.notTauriBody")}
        />
      )}
      {desktop ? (
        <PageFooter icon={ShieldCheckIcon} note={t("runtimes.safetyShort")} />
      ) : null}
    </Page>
  );
}
