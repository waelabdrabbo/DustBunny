import { useState } from "react";
import { useTranslation } from "react-i18next";
import Page from "@/app/Page";
import { isTauri } from "@/lib/api";
import BrandIllustration from "@/components/BrandIllustration";
import EmptyState from "@/components/EmptyState";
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
          illustration={<BrandIllustration kind="desktop-only" />}
          title={t("errors.notTauri")}
          body={t("errors.notTauriBody")}
        />
      )}
    </Page>
  );
}
