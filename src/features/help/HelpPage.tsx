import { useMemo, useState } from "react";
import { useQuery } from "@tanstack/react-query";
import {
  BookOpenText,
  Command,
  Database,
  HardDriveDownload,
  Radar,
  Search,
  ShieldCheck,
  Sparkles,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { api } from "@/lib/api";
import { useAppStore } from "@/lib/store";
import Page from "@/app/Page";
import "./help.css";

interface Topic {
  id: string;
  title: string;
  body: string;
  icon: typeof BookOpenText;
  group: "start" | "search" | "cleanup" | "system";
}

export default function HelpPage() {
  const { t } = useTranslation();
  const info = useQuery({ queryKey: ["appInfo"], queryFn: api.appInfo });
  const setShortcutsOpen = useAppStore((state) => state.setShortcutsOpen);
  const [query, setQuery] = useState("");

  const topics: Topic[] = useMemo(
    () => [
      {
        id: "getting-started",
        title: t("help.gettingStarted"),
        body: t("help.gettingStartedBody"),
        icon: Sparkles,
        group: "start",
      },
      {
        id: "charts",
        title: t("help.readingCharts"),
        body: t("help.readingChartsBody"),
        icon: Radar,
        group: "start",
      },
      {
        id: "live",
        title: t("help.liveUpdates"),
        body: t("help.liveUpdatesBody"),
        icon: HardDriveDownload,
        group: "start",
      },
      {
        id: "search",
        title: t("help.search"),
        body: t("help.searchBody"),
        icon: Search,
        group: "search",
      },
      {
        id: "cleanup",
        title: t("help.cleanup"),
        body: t("help.cleanupBody"),
        icon: ShieldCheck,
        group: "cleanup",
      },
      {
        id: "coverage",
        title: t("help.coverage"),
        body: t("help.coverageBody"),
        icon: BookOpenText,
        group: "cleanup",
      },
      {
        id: "updates",
        title: t("help.updates"),
        body: t("help.updatesBody"),
        icon: HardDriveDownload,
        group: "system",
      },
      {
        id: "cli",
        title: t("help.cli"),
        body: t("help.cliBody"),
        icon: Command,
        group: "system",
      },
      {
        id: "privacy",
        title: t("help.privacy"),
        body: t("help.privacyBody"),
        icon: Database,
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
    { key: "start", label: t("help.gettingStarted") },
    { key: "search", label: t("help.search") },
    { key: "cleanup", label: t("help.cleanup") },
    { key: "system", label: t("help.privacy") },
  ] as const;

  return (
    <Page
      className="help-page"
      header={
        <header className="page-head">
          <div>
            <p className="micro-label">{t("nav.help")}</p>
            <h1 className="display-title">{t("help.title")}</h1>
            <p className="page-subtitle">{t("help.subtitle")}</p>
          </div>
          <div className="help-version">
            <span>{t("settings.version")}</span>
            <strong>{info.data?.version ?? "0.1.0"}</strong>
          </div>
        </header>
      }
    >
      <div className="help-layout">
        <aside className="help-side">
          <label className="help-search">
            <Search size={15} />
            <input
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              placeholder={t("common.search")}
              aria-label={t("common.search")}
            />
          </label>
          <nav aria-label={t("help.title")}>
            {groups.map((group) => (
              <div className="help-nav-group" key={group.key}>
                <span>{group.label}</span>
                {topics
                  .filter((topic) => topic.group === group.key)
                  .map((topic) => (
                    <a key={topic.id} href={`#${topic.id}`}>
                      {topic.title}
                    </a>
                  ))}
              </div>
            ))}
          </nav>
          <button type="button" className="button subtle small" onClick={() => setShortcutsOpen(true)}>
            <Command size={14} />
            {t("help.shortcutsTitle")}
          </button>
        </aside>

        <div className="help-content">
          {filtered.length === 0 ? (
            <div className="empty-panel">
              <BookOpenText size={24} />
              <h3>{t("common.noData")}</h3>
              <p>{t("help.subtitle")}</p>
            </div>
          ) : null}
          {groups.map((group) => {
            const items = filtered.filter((topic) => topic.group === group.key);
            if (items.length === 0) return null;
            return (
              <section className="help-group" key={group.key}>
                <h2>{group.label}</h2>
                <div className="help-topic-grid">
                  {items.map((topic) => {
                    const Icon = topic.icon;
                    return (
                      <article className="help-topic" id={topic.id} key={topic.id}>
                        <span className="help-topic-icon">
                          <Icon size={18} />
                        </span>
                        <div>
                          <h3>{topic.title}</h3>
                          <p>{topic.body}</p>
                          {topic.id === "cli" ? (
                            <pre dir="ltr" className="code-block">
                              <code>dustbunny scan ~/Projects{"\n"}dustbunny history{"\n"}dustbunny coverage latest</code>
                            </pre>
                          ) : null}
                        </div>
                      </article>
                    );
                  })}
                </div>
              </section>
            );
          })}

          <section className="help-group">
            <h2>{t("help.troubleshooting")}</h2>
            <div className="help-topic-grid">
              <article className="help-topic">
                <span className="help-topic-icon">
                  <ShieldCheck size={18} />
                </span>
                <div>
                  <h3>{t("help.fda")}</h3>
                  <p>{t("help.fdaBody")}</p>
                </div>
              </article>
              <article className="help-topic">
                <span className="help-topic-icon">
                  <Radar size={18} />
                </span>
                <div>
                  <h3>{t("help.watcher")}</h3>
                  <p>{t("help.watcherBody")}</p>
                </div>
              </article>
              <article className="help-topic">
                <span className="help-topic-icon">
                  <HardDriveDownload size={18} />
                </span>
                <div>
                  <h3>{t("help.updateFailed")}</h3>
                  <p>{t("help.updateFailedBody")}</p>
                </div>
              </article>
            </div>
          </section>
        </div>
      </div>
    </Page>
  );
}
