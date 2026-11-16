import { useMemo, useState } from "react";
import { BookOpenText, Command } from "lucide-react";
import { useTranslation } from "react-i18next";
import { useAppStore } from "@/lib/store";
import { useReducedMotion } from "@/lib/useReducedMotion";
import Page from "@/app/Page";
import EmptyState from "@/components/EmptyState";
import SearchField from "@/components/SearchField";
import "./help.css";

import Button from "@/components/Button";
import PageHeader from "@/components/PageHeader";
interface Topic {
  id: string;
  title: string;
  body: string;
  group: "start" | "search" | "cleanup" | "system";
}

export default function HelpPage() {
  const { t } = useTranslation();
  const setShortcutsOpen = useAppStore((state) => state.setShortcutsOpen);
  const [query, setQuery] = useState("");
  const reducedMotion = useReducedMotion();

  const topics: Topic[] = useMemo(
    () => [
      {
        id: "getting-started",
        title: t("help.gettingStarted"),
        body: t("help.gettingStartedBody"),
        group: "start",
      },
      {
        id: "charts",
        title: t("help.readingCharts"),
        body: t("help.readingChartsBody"),
        group: "start",
      },
      {
        id: "live",
        title: t("help.liveUpdates"),
        body: t("help.liveUpdatesBody"),
        group: "start",
      },
      {
        id: "remote",
        title: t("help.remote"),
        body: t("help.remoteBody"),
        group: "start",
      },
      {
        id: "search",
        title: t("help.search"),
        body: t("help.searchBody"),
        group: "search",
      },
      {
        id: "cleanup",
        title: t("help.cleanup"),
        body: t("help.cleanupBody"),
        group: "cleanup",
      },
      {
        id: "coverage",
        title: t("help.coverage"),
        body: t("help.coverageBody"),
        group: "cleanup",
      },
      {
        id: "updates",
        title: t("help.updates"),
        body: t("help.updatesBody"),
        group: "system",
      },
      {
        id: "cli",
        title: t("help.cli"),
        body: t("help.cliBody"),
        group: "system",
      },
      {
        id: "privacy",
        title: t("help.privacy"),
        body: t("help.privacyBody"),
        group: "system",
      },
    ],
    [t],
  );

  const filtered = topics.filter((topic) => {
    const needle = query.trim().toLowerCase();
    if (!needle) return true;
    return `${topic.title} ${topic.body}`.toLowerCase().includes(needle);
  });

  const groups = [
    { key: "start", label: t("help.groupBasics") },
    { key: "search", label: t("help.search") },
    { key: "cleanup", label: t("help.groupCleanup") },
    { key: "system", label: t("help.groupSystem") },
  ] as const;

  const jumpTo = (id: string) => {
    setQuery("");
    requestAnimationFrame(() => {
      document.getElementById(id)?.scrollIntoView({
        block: "start",
        behavior: reducedMotion ? "auto" : "smooth",
      });
    });
  };

  return (
    <Page
      className="help-page"
      header={
        <PageHeader
          title={t("help.title")}
          subtitle={t("help.subtitle")}
          actions={
            <Button
              type="button"
              onClick={() => setShortcutsOpen(true)}
              variant="ghost"
            >
              <Command size={14} />
              {t("help.shortcutsTitle")}
            </Button>
          }
        />
      }
    >
      <div className="help-layout">
        <aside className="help-side">
          <SearchField
            containerClassName="help-search"
            value={query}
            onChange={setQuery}
            placeholder={t("common.search")}
            label={t("common.search")}
            clearLabel={t("common.clear")}
          />
          <nav aria-label={t("help.title")}>
            {groups.map((group) => {
              const items = topics.filter((topic) => topic.group === group.key);
              return (
                <div className="help-nav-group" key={group.key}>
                  {items.length > 1 ? <span>{group.label}</span> : null}
                  {items.map((topic) => (
                    <a
                      key={topic.id}
                      href={`#${topic.id}`}
                      onClick={(event) => {
                        event.preventDefault();
                        jumpTo(topic.id);
                      }}
                    >
                      {topic.title}
                    </a>
                  ))}
                </div>
              );
            })}
          </nav>
        </aside>

        <div className="help-content">
          {filtered.length === 0 ? (
            <EmptyState
              icon={BookOpenText}
              title={t("common.noData")}
              body={t("help.subtitle")}
            />
          ) : null}
          {groups.map((group) => {
            const items = filtered.filter((topic) => topic.group === group.key);
            if (items.length === 0) return null;
            return (
              <section className="help-group" key={group.key}>
                {items.length > 1 ? <h2>{group.label}</h2> : null}
                <div className="help-topic-grid">
                  {items.map((topic) => (
                    <article
                      className="help-topic"
                      id={topic.id}
                      key={topic.id}
                    >
                      <h3>{topic.title}</h3>
                      <p>{topic.body}</p>
                      {topic.id === "cli" ? (
                        <pre dir="ltr" className="code-block">
                          <code>
                            dustbunny scan ~/Projects{"\n"}dustbunny history
                            {"\n"}dustbunny coverage latest
                          </code>
                        </pre>
                      ) : null}
                    </article>
                  ))}
                </div>
              </section>
            );
          })}

          <section className="help-group">
            <h2>{t("help.troubleshooting")}</h2>
            <div className="help-topic-grid">
              <article className="help-topic">
                <h3>{t("help.fda")}</h3>
                <p>{t("help.fdaBody")}</p>
              </article>
              <article className="help-topic">
                <h3>{t("help.watcher")}</h3>
                <p>{t("help.watcherBody")}</p>
              </article>
              <article className="help-topic">
                <h3>{t("help.updateFailed")}</h3>
                <p>{t("help.updateFailedBody")}</p>
              </article>
            </div>
          </section>
        </div>
      </div>
    </Page>
  );
}
