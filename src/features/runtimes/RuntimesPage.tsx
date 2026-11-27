import { useState } from "react";
import { LaptopIcon } from "@phosphor-icons/react";
import { useTranslation } from "react-i18next";
import Page from "@/app/Page";
import { isTauri } from "@/lib/api";
import EmptyState from "@/components/EmptyState";
import PageFooter from "@/components/PageFooter";
import PageHeader from "@/components/PageHeader";
import SegmentedControl from "@/components/SegmentedControl";
import RuntimesPanel from "./RuntimesPanel";
import ProjectArtifactsPanel from "./ProjectArtifactsPanel";

type RuntimesTab = "runtimes" | "projects";

export default function RuntimesPage() {
  const { t } = useTranslation();
  const desktop = isTauri();
  const [tab, setTab] = useState<RuntimesTab>("runtimes");
  return (
    <Page
      className="runtimes-page"
      mode="fill"
      header={
        <PageHeader
          title={t("runtimes.title")}
          subtitle={t("runtimes.subtitle")}
          actions={
            desktop ? (
              <SegmentedControl
                label={t("runtimes.viewSwitcherLabel")}
                value={tab}
                onChange={setTab}
                options={[
                  { value: "runtimes", label: t("runtimes.tabRuntimes") },
                  { value: "projects", label: t("runtimes.tabProjects") },
                ]}
              />
            ) : null
          }
        />
      }
      footer={
        desktop ? <PageFooter note={t("runtimes.safetyShort")} /> : undefined
      }
    >
      {desktop ? (
        tab === "runtimes" ? (
          <RuntimesPanel />
        ) : (
          <ProjectArtifactsPanel />
        )
      ) : (
        <EmptyState
          size="large"
          icon={LaptopIcon}
          title={t("errors.notTauri")}
          body={t("errors.notTauriBody")}
        />
      )}
    </Page>
  );
}
