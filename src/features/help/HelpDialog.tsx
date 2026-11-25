import { useEffect, useMemo, useRef, useState } from "react";
import * as Dialog from "@radix-ui/react-dialog";
import {
  ArrowRight,
  BookOpenText,
  Check,
  ChevronDown,
  Command,
  Copy,
  ExternalLink,
  Search,
} from "lucide-react";
import { useTranslation } from "react-i18next";
import { useNavigate } from "react-router-dom";
import { api, isTauri } from "@/lib/api";
import { copyText } from "@/lib/clipboard";
import { errorMessage } from "@/lib/errors";
import { cn } from "@/lib/format";
import { useAppStore, type SettingsSection } from "@/lib/store";
import { useModifierLabel } from "@/lib/useNativeLabels";
import { useReturnFocus } from "@/lib/useReturnFocus";
import { useReducedMotion } from "@/lib/useReducedMotion";
import { useAccessStatus } from "@/features/access/useAccessStatus";
import Button from "@/components/Button";
import Collapse from "@/components/Collapse";
import EmptyState from "@/components/EmptyState";
import IconButton from "@/components/IconButton";
import DialogCloseButton from "@/components/DialogCloseButton";
import SearchField from "@/components/SearchField";
import Tag from "@/components/Tag";
import TextButton from "@/components/TextButton";
import Tooltip from "@/components/Tooltip";
import { buildShortcutGroups, ShortcutChords } from "./ShortcutSheet";
import "./help.css";

type TopicGroupKey = "start" | "cleanup" | "system" | "troubleshooting";

type TopicAction =
  { label: string; to: string } | { label: string; settings: SettingsSection };

interface Topic {
  id: string;
  title: string;
  body: string;
  group: TopicGroupKey;
  keywords?: string;
  platformTag?: string;
  action?: TopicAction;
}

const CLI_EXAMPLES = [
  "dustbunny scan ~/Projects",
  "dustbunny history",
  "dustbunny coverage latest",
].join("\n");

const SEARCH_EXAMPLES = [
  "ext:dmg",
  "type:dir",
  "size:>500MB",
  "mtime:<7d",
  "in:Downloads",
];

const CHART_KEY_HINTS = [
  { key: "S", labelKey: "shortcuts.sunburst" },
  { key: "T", labelKey: "shortcuts.treemap" },
  { key: "L", labelKey: "shortcuts.live" },
  { key: "Backspace", labelKey: "shortcuts.zoomOut" },
];

const TOP_ANCHOR_PX = 48;

export interface TopicOffset {
  id: string;
  top: number;
}

export function resolveActiveTopicId(
  items: TopicOffset[],
  scrollTop: number,
  clientHeight: number,
  scrollHeight: number,
): string | null {
  const first = items[0];
  const last = items[items.length - 1];
  if (!first || !last) return null;
  const maxScroll = Math.max(0, scrollHeight - clientHeight);
  if (maxScroll <= 0) return first.id;

  const remaining = Math.max(0, maxScroll - scrollTop);
  const glideDistance = Math.min(clientHeight * 0.6, maxScroll);
  const progress =
    glideDistance > 0 && remaining < glideDistance
      ? 1 - remaining / glideDistance
      : 0;

  const endLine = Math.max(TOP_ANCHOR_PX, last.top + 2);
  const readingLine = TOP_ANCHOR_PX + (endLine - TOP_ANCHOR_PX) * progress;

  let active = first.id;
  for (const item of items) {
    if (item.top <= readingLine) active = item.id;
    else break;
  }
  return active;
}

export default function HelpDialog() {
  const open = useAppStore((state) => state.helpOpen);
  const closeHelp = useAppStore((state) => state.closeHelp);
  const returnFocus = useReturnFocus();

  return (
    <Dialog.Root
      open={open}
      onOpenChange={(next) => {
        if (!next) closeHelp();
      }}
    >
      <Dialog.Portal>
        <Dialog.Overlay className="dialog-overlay" />
        <Dialog.Content
          className="dialog-content help-dialog"
          aria-describedby={undefined}
          {...returnFocus}
        >
          {open ? <HelpBody /> : null}
        </Dialog.Content>
      </Dialog.Portal>
    </Dialog.Root>
  );
}

function HelpBody() {
  const { t } = useTranslation();
  const navigate = useNavigate();
  const setShortcutsOpen = useAppStore((state) => state.setShortcutsOpen);
  const setSearchSeed = useAppStore((state) => state.setSearchSeed);
  const setSearchOpen = useAppStore((state) => state.setSearchOpen);
  const platform = useAppStore((state) => state.platform);
  const toast = useAppStore((state) => state.toast);
  const openSettings = useAppStore((state) => state.openSettings);
  const closeHelp = useAppStore((state) => state.closeHelp);
  const scrollRef = useRef<HTMLDivElement>(null);
  const runAction = (action: TopicAction) => {
    if ("settings" in action) {
      openSettings(action.settings);
      return;
    }
    closeHelp();
    navigate(action.to);
  };
  const reducedMotion = useReducedMotion();
  const mod = useModifierLabel();
  const accessStatus = useAccessStatus();
  const fdaState = accessStatus.data?.full_disk_access;

  const [query, setQuery] = useState("");
  const [activeId, setActiveId] = useState("getting-started");
  const [copiedCli, setCopiedCli] = useState(false);
  const copyTimerRef = useRef<number | null>(null);
  const clickLockedRef = useRef(false);
  const [openTrouble, setOpenTrouble] = useState<Record<string, boolean>>(
    () => ({
      [platform === "macos" ? "fda" : "watcher"]: true,
    }),
  );

  useEffect(() => {
    if (fdaState === false) {
      setOpenTrouble((current) =>
        current.fda ? current : { ...current, fda: true },
      );
    }
  }, [fdaState]);

  useEffect(
    () => () => {
      if (copyTimerRef.current !== null) {
        window.clearTimeout(copyTimerRef.current);
      }
    },
    [],
  );

  const topics: Topic[] = useMemo(() => {
    const fdaTopic: Topic = {
      id: "fda",
      title: t("help.fda"),
      body: t("help.fdaBody"),
      group: "troubleshooting",
      keywords: "macos full disk access privacy security permission denied",
      platformTag: platform === "macos" ? undefined : "macOS",
    };
    const watcherTopic: Topic = {
      id: "watcher",
      title: t("help.watcher"),
      body: t("help.watcherBody"),
      group: "troubleshooting",
      keywords: "live updates watcher fsevents inotify network volume",
    };
    const hiddenSpaceTopic: Topic = {
      id: "hidden-space",
      title: t("help.hiddenSpace"),
      body: t("help.hiddenSpaceBody"),
      group: "troubleshooting",
      keywords:
        "hidden purgeable snapshots system reserve vss hiberfil pagefile apfs time machine disk space",
    };
    const updateFailedTopic: Topic = {
      id: "update-failed",
      title: t("help.updateFailed"),
      body: t("help.updateFailedBody"),
      group: "troubleshooting",
      keywords: "update install signed deb rpm permissions",
      action: { label: t("help.openUpdates"), settings: "about" },
    };

    const troubleshooting =
      platform === "macos"
        ? [fdaTopic, watcherTopic, hiddenSpaceTopic, updateFailedTopic]
        : [watcherTopic, hiddenSpaceTopic, updateFailedTopic, fdaTopic];

    return [
      {
        id: "getting-started",
        title: t("help.gettingStarted"),
        body: t("help.gettingStartedBody"),
        group: "start",
        action: { label: t("help.openScan"), to: "/" },
      },
      {
        id: "charts",
        title: t("help.readingCharts"),
        body: t("help.readingChartsBody"),
        group: "start",
        keywords: "sunburst treemap zoom breadcrumb backspace",
      },
      {
        id: "live",
        title: t("help.liveUpdates"),
        body: t("help.liveUpdatesBody"),
        group: "start",
      },
      {
        id: "search",
        title: t("help.search"),
        body: t("help.searchBody"),
        group: "start",
        keywords: "ext type size mtime in dust index filter",
        action: { label: t("help.openIndexSettings"), settings: "index" },
      },
      {
        id: "remote",
        title: t("help.remote"),
        body: t("help.remoteBody"),
        group: "start",
        keywords: "ssh sftp rclone cloud drive server",
      },
      {
        id: "cleanup",
        title: t("help.cleanup"),
        body: t("help.cleanupBody"),
        group: "cleanup",
        action: { label: t("help.openCleanup"), to: "/cleanup" },
      },
      {
        id: "debloat",
        title: t("help.debloat"),
        body: t("help.debloatBody"),
        group: "cleanup",
        keywords: "debloat tweaks optimize presets baseline restore",
        action: { label: t("help.openDebloat"), to: "/debloat" },
      },
      {
        id: "history",
        title: t("help.history"),
        body: t("help.historyBody"),
        group: "cleanup",
        keywords: "history compare diff sparkline snapshots trend",
        action: { label: t("help.openHistory"), to: "/history" },
      },
      {
        id: "coverage",
        title: t("help.coverage"),
        body: t("help.coverageBody"),
        group: "cleanup",
      },
      {
        id: "cli",
        title: t("help.cli"),
        body: t("help.cliBody"),
        group: "system",
        keywords: "terminal shell command line dustbunny scan history coverage",
      },
      {
        id: "updates",
        title: t("help.updates"),
        body: t("help.updatesBody"),
        group: "system",
        action: { label: t("help.openUpdates"), settings: "about" },
      },
      {
        id: "privacy",
        title: t("help.privacy"),
        body: t("help.privacyBody"),
        group: "system",
        action: { label: t("help.openDataFolder"), settings: "about" },
      },
      ...troubleshooting,
    ];
  }, [platform, t]);

  const groups = useMemo(
    () =>
      [
        { key: "start", label: t("help.groupBasics") },
        { key: "cleanup", label: t("help.groupCleanup") },
        { key: "system", label: t("help.groupSystem") },
        { key: "troubleshooting", label: t("help.troubleshooting") },
      ] as const,
    [t],
  );

  const needle = query.trim().toLowerCase();

  const filtered = useMemo(() => {
    if (!needle) return topics;
    return topics.filter((topic) =>
      `${topic.title} ${topic.body} ${topic.keywords ?? ""}`
        .toLowerCase()
        .includes(needle),
    );
  }, [needle, topics]);

  const filteredIds = useMemo(
    () => new Set(filtered.map((topic) => topic.id)),
    [filtered],
  );

  const matchedShortcuts = useMemo(() => {
    if (!needle) return [];
    const shortcutGroups = buildShortcutGroups(mod);
    const hits: {
      key: string;
      label: string;
      group: string;
      chords: string[][];
    }[] = [];
    for (const group of shortcutGroups) {
      const groupLabel = t(group.titleKey);
      for (const item of group.items) {
        const label = t(item.key);
        const chordText = item.chords.flat().join(" ");
        if (
          `${label} ${groupLabel} ${chordText} shortcut`
            .toLowerCase()
            .includes(needle)
        ) {
          hits.push({
            key: `${group.titleKey}:${item.key}`,
            label,
            group: groupLabel,
            chords: item.chords,
          });
        }
      }
    }
    return hits;
  }, [mod, needle, t]);

  useEffect(() => {
    const scroller = scrollRef.current;
    if (!scroller || filtered.length === 0) return;

    let frame = 0;

    const updateActive = () => {
      frame = 0;
      if (clickLockedRef.current) return;
      const scrollerTop = scroller.getBoundingClientRect().top;
      const offsets: TopicOffset[] = [];
      for (const topic of filtered) {
        const element = document.getElementById(topic.id);
        if (!element) continue;
        offsets.push({
          id: topic.id,
          top: element.getBoundingClientRect().top - scrollerTop,
        });
      }
      const next = resolveActiveTopicId(
        offsets,
        scroller.scrollTop,
        scroller.clientHeight,
        scroller.scrollHeight,
      );
      if (next) setActiveId((current) => (current === next ? current : next));
    };

    const scheduleUpdate = () => {
      if (frame !== 0) return;
      frame = requestAnimationFrame(updateActive);
    };

    const unlock = () => {
      if (!clickLockedRef.current) return;
      clickLockedRef.current = false;
      scheduleUpdate();
    };

    const onPointerDown = (event: PointerEvent) => {
      if (event.target === scroller) unlock();
    };

    const onKeyDown = (event: KeyboardEvent) => {
      if (
        event.key === "ArrowDown" ||
        event.key === "ArrowUp" ||
        event.key === "PageDown" ||
        event.key === "PageUp" ||
        event.key === "Home" ||
        event.key === "End" ||
        event.key === " "
      ) {
        unlock();
      }
    };

    scroller.addEventListener("scroll", scheduleUpdate, { passive: true });
    scroller.addEventListener("wheel", unlock, { passive: true });
    scroller.addEventListener("touchstart", unlock, { passive: true });
    scroller.addEventListener("pointerdown", onPointerDown);
    window.addEventListener("resize", scheduleUpdate, { passive: true });
    window.addEventListener("keydown", onKeyDown);

    scheduleUpdate();

    return () => {
      if (frame !== 0) cancelAnimationFrame(frame);
      scroller.removeEventListener("scroll", scheduleUpdate);
      scroller.removeEventListener("wheel", unlock);
      scroller.removeEventListener("touchstart", unlock);
      scroller.removeEventListener("pointerdown", onPointerDown);
      window.removeEventListener("resize", scheduleUpdate);
      window.removeEventListener("keydown", onKeyDown);
    };
  }, [filtered, openTrouble]);

  const jumpTo = (topic: Topic) => {
    setQuery("");
    clickLockedRef.current = true;
    setActiveId(topic.id);
    if (topic.group === "troubleshooting") {
      setOpenTrouble((current) =>
        current[topic.id] ? current : { ...current, [topic.id]: true },
      );
    }
    requestAnimationFrame(() => {
      document.getElementById(topic.id)?.scrollIntoView({
        block: "start",
        behavior: reducedMotion ? "auto" : "smooth",
      });
    });
  };

  const toggleTrouble = (id: string) => {
    setOpenTrouble((current) => ({ ...current, [id]: !current[id] }));
  };

  const handleCopyCli = async () => {
    const ok = await copyText(CLI_EXAMPLES);
    if (!ok) return;
    setCopiedCli(true);
    toast({ title: t("help.commandsCopied"), tone: "success" });
    if (copyTimerRef.current !== null) {
      window.clearTimeout(copyTimerRef.current);
    }
    copyTimerRef.current = window.setTimeout(() => {
      copyTimerRef.current = null;
      setCopiedCli(false);
    }, 1800);
  };

  const trySearchExample = (example: string) => {
    setSearchSeed(example);
    setSearchOpen(true, "pointer");
  };

  const openPrivacySettings = () => {
    if (!isTauri()) {
      openSettings("scanning");
      return;
    }
    void api.openPrivacySettings().catch((error) =>
      toast({
        title: t("access.openError"),
        message: errorMessage(error),
        tone: "danger",
      }),
    );
  };

  const hasResults = filtered.length > 0 || matchedShortcuts.length > 0;

  return (
    <div className="help-layout">
      <aside className="help-side">
        <Dialog.Title className="help-dialog-title">
          {t("help.title")}
        </Dialog.Title>
        <nav aria-label={t("help.onThisPage")}>
          {groups.map((group) => {
            const items = topics.filter((topic) => topic.group === group.key);
            return (
              <div className="help-nav-group" key={group.key}>
                <span>{group.label}</span>
                {items.map((topic) => {
                  const isActive = activeId === topic.id;
                  const isDimmed =
                    Boolean(needle) && !filteredIds.has(topic.id);
                  return (
                    <a
                      key={topic.id}
                      href={`#${topic.id}`}
                      className={cn(
                        isActive && "is-active",
                        isDimmed && "is-dimmed",
                      )}
                      aria-current={isActive ? "location" : undefined}
                      onClick={(event) => {
                        event.preventDefault();
                        jumpTo(topic);
                      }}
                    >
                      {topic.title}
                    </a>
                  );
                })}
              </div>
            );
          })}
        </nav>
      </aside>

      <div className="help-main">
        <div className="help-main-head">
          <SearchField
            containerClassName="help-search"
            value={query}
            onChange={setQuery}
            placeholder={t("help.filterPlaceholder")}
            label={t("help.filterLabel")}
            clearLabel={t("common.clear")}
          />
          {needle ? (
            <p className="help-filter-status" role="status" aria-live="polite">
              {t("help.matchCount", {
                shown: filtered.length,
                total: topics.length,
              })}
            </p>
          ) : null}
          <Button
            type="button"
            className="help-shortcuts-button"
            onClick={() => setShortcutsOpen(true)}
            variant="ghost"
          >
            <Command size={14} aria-hidden="true" />
            {t("help.shortcutsTitle")}
            <kbd className="kbd">?</kbd>
          </Button>
          <DialogCloseButton />
        </div>

        <div className="help-scroll" ref={scrollRef}>
          <div className="help-content selectable">
            {!hasResults ? (
              <EmptyState
                icon={BookOpenText}
                title={t("help.noMatchesTitle")}
                body={t("help.noMatchesBody", { query: query.trim() })}
                action={{
                  label: t("help.clearFilter"),
                  onClick: () => setQuery(""),
                }}
              />
            ) : null}

            {groups.map((group) => {
              const items = filtered.filter(
                (topic) => topic.group === group.key,
              );
              if (items.length === 0) return null;
              const isTroubleshooting = group.key === "troubleshooting";

              return (
                <section className="help-group" key={group.key}>
                  <h3>{group.label}</h3>
                  <div className="help-topic-grid">
                    {items.map((topic) => {
                      if (isTroubleshooting) {
                        const isOpen =
                          Boolean(needle) || Boolean(openTrouble[topic.id]);
                        const isFda = topic.id === "fda";
                        return (
                          <article
                            className={cn(
                              "help-topic help-trouble",
                              isOpen && "is-open",
                            )}
                            id={topic.id}
                            key={topic.id}
                          >
                            <h4 className="help-trouble-heading">
                              <button
                                type="button"
                                className="help-trouble-trigger"
                                aria-expanded={isOpen}
                                aria-controls={`help-panel-${topic.id}`}
                                onClick={() => toggleTrouble(topic.id)}
                              >
                                <span className="help-trouble-title">
                                  <span>{topic.title}</span>
                                  {topic.platformTag ? (
                                    <Tag tone="quiet">{topic.platformTag}</Tag>
                                  ) : null}
                                  {isFda &&
                                  platform === "macos" &&
                                  fdaState === true ? (
                                    <Tag tone="live">
                                      {t("access.statusGranted")}
                                    </Tag>
                                  ) : null}
                                  {isFda &&
                                  platform === "macos" &&
                                  fdaState === false ? (
                                    <Tag tone="warning">
                                      {t("access.statusDenied")}
                                    </Tag>
                                  ) : null}
                                </span>
                                <ChevronDown
                                  size={15}
                                  className="help-trouble-chevron"
                                  aria-hidden="true"
                                />
                              </button>
                            </h4>
                            <Collapse open={isOpen}>
                              <div
                                id={`help-panel-${topic.id}`}
                                className="help-trouble-body"
                              >
                                <p>{topic.body}</p>
                                {isFda && platform === "macos" ? (
                                  <div className="help-topic-actions">
                                    <Button
                                      type="button"
                                      size="sm"
                                      variant={
                                        fdaState === false
                                          ? "primary"
                                          : "subtle"
                                      }
                                      onClick={openPrivacySettings}
                                    >
                                      <ExternalLink
                                        size={13}
                                        aria-hidden="true"
                                      />
                                      {t("access.openSettings")}
                                    </Button>
                                    <TextButton
                                      type="button"
                                      onClick={() => openSettings("scanning")}
                                    >
                                      {t("help.openScanningSettings")}
                                      <ArrowRight
                                        size={13}
                                        className="rtl-flip"
                                        aria-hidden="true"
                                      />
                                    </TextButton>
                                  </div>
                                ) : topic.action ? (
                                  <div className="help-topic-actions">
                                    <TextButton
                                      type="button"
                                      onClick={() => runAction(topic.action!)}
                                    >
                                      {topic.action.label}
                                      <ArrowRight
                                        size={13}
                                        className="rtl-flip"
                                        aria-hidden="true"
                                      />
                                    </TextButton>
                                  </div>
                                ) : null}
                              </div>
                            </Collapse>
                          </article>
                        );
                      }

                      return (
                        <article
                          className="help-topic"
                          id={topic.id}
                          key={topic.id}
                        >
                          <h4>{topic.title}</h4>
                          <p>{topic.body}</p>

                          {topic.id === "charts" ? (
                            <div className="help-inline-hints">
                              {CHART_KEY_HINTS.map((hint) => (
                                <span className="help-key-hint" key={hint.key}>
                                  <kbd className="kbd">{hint.key}</kbd>
                                  <span>{t(hint.labelKey)}</span>
                                </span>
                              ))}
                            </div>
                          ) : null}

                          {topic.id === "search" ? (
                            <div className="help-operator-row">
                              {SEARCH_EXAMPLES.map((example) => (
                                <Tooltip
                                  key={example}
                                  hint={t("help.trySearch", { example })}
                                >
                                  <button
                                    type="button"
                                    dir="ltr"
                                    className="help-operator-chip"
                                    onClick={() => trySearchExample(example)}
                                  >
                                    <Search size={11} aria-hidden="true" />
                                    <code>{example}</code>
                                  </button>
                                </Tooltip>
                              ))}
                            </div>
                          ) : null}

                          {topic.id === "cli" ? (
                            <div className="help-code" dir="ltr">
                              <pre className="code-block selectable">
                                <code>{CLI_EXAMPLES}</code>
                              </pre>
                              <Tooltip
                                hint={
                                  copiedCli
                                    ? t("help.commandsCopied")
                                    : t("help.copyCommands")
                                }
                              >
                                <IconButton
                                  type="button"
                                  size="sm"
                                  className="help-code-copy"
                                  label={t("help.copyCommands")}
                                  onClick={() => void handleCopyCli()}
                                >
                                  {copiedCli ? (
                                    <Check size={13} aria-hidden="true" />
                                  ) : (
                                    <Copy size={13} aria-hidden="true" />
                                  )}
                                </IconButton>
                              </Tooltip>
                            </div>
                          ) : null}

                          {topic.action ? (
                            <div className="help-topic-actions">
                              <TextButton
                                type="button"
                                onClick={() => runAction(topic.action!)}
                              >
                                {topic.action.label}
                                <ArrowRight
                                  size={13}
                                  className="rtl-flip"
                                  aria-hidden="true"
                                />
                              </TextButton>
                            </div>
                          ) : null}
                        </article>
                      );
                    })}
                  </div>
                </section>
              );
            })}

            {matchedShortcuts.length > 0 ? (
              <section className="help-group help-shortcut-matches">
                <div className="help-group-head">
                  <h3>{t("help.matchingShortcuts")}</h3>
                  <TextButton
                    type="button"
                    onClick={() => setShortcutsOpen(true)}
                  >
                    {t("help.allShortcuts")}
                    <ArrowRight
                      size={13}
                      className="rtl-flip"
                      aria-hidden="true"
                    />
                  </TextButton>
                </div>
                <div className="help-topic-grid">
                  {matchedShortcuts.map((item) => (
                    <div className="shortcut-row" key={item.key}>
                      <span className="help-shortcut-label">
                        <span>{item.label}</span>
                        <small>{item.group}</small>
                      </span>
                      <ShortcutChords chords={item.chords} />
                    </div>
                  ))}
                </div>
              </section>
            ) : null}
          </div>
        </div>
      </div>
    </div>
  );
}
