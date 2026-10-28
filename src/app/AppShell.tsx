import { useLayoutEffect, useRef } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import { useTranslation } from "react-i18next";
import {
  CircleHelp,
  History,
  ScanSearch,
  Search,
  Settings,
  Sparkles,
} from "lucide-react";
import { cn } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import ScanWizard from "@/features/scan/ScanWizard";
import SearchOverlay from "@/features/search/SearchOverlay";
import ShortcutSheet from "@/features/help/ShortcutSheet";
import ToastViewport from "@/components/ToastViewport";

const items = [
  { to: "/", key: "nav.scan", icon: ScanSearch, end: true },
  { to: "/cleanup", key: "nav.cleanup", icon: Sparkles },
  { to: "/history", key: "nav.history", icon: History },
  { to: "/help", key: "nav.help", icon: CircleHelp },
  { to: "/settings", key: "nav.settings", icon: Settings },
];

export default function AppShell() {
  const { t } = useTranslation();
  const location = useLocation();
  const mainRef = useRef<HTMLElement>(null);

  useLayoutEffect(() => {
    mainRef.current?.scrollTo({ top: 0, left: 0 });
  }, [location.pathname]);

  return (
    <div className="app-shell">
      <aside className="rail">
        <div className="rail-brand">
          <img src="/app-icon.png" alt="" className="rail-mark" />
          <div className="rail-wordmark">
            <span className="rail-name">{t("app.name")}</span>
            <span className="rail-sub">disk keeper</span>
          </div>
        </div>
        <nav className="rail-nav" aria-label="Primary">
          {items.map(({ to, key, icon: Icon, end }) => (
            <NavLink
              key={to}
              to={to}
              end={end}
              className={({ isActive }) => cn("rail-link", isActive && "is-active")}
            >
              <Icon size={19} strokeWidth={1.8} aria-hidden="true" />
              <span>{t(key)}</span>
            </NavLink>
          ))}
        </nav>
        <button
          type="button"
          className="rail-search"
          onClick={() => useAppStore.getState().setSearchOpen(true)}
        >
          <Search size={16} />
          <span>{t("common.search")}</span>
          <span className="kbd">{navigator.platform.includes("Mac") ? "⌘" : "Ctrl"} K</span>
        </button>
        <div className="rail-footer">
          <span className="rail-version">v0.1.0</span>
          <button
            type="button"
            className="rail-shortcuts"
            onClick={() => useAppStore.getState().setShortcutsOpen(true)}
          >
            <span className="kbd">?</span>
            {t("shortcuts.shortcutSheet")}
          </button>
        </div>
      </aside>
      <main className="app-main" ref={mainRef}>
        <Outlet />
      </main>
      <ScanWizard />
      <SearchOverlay />
      <ShortcutSheet />
      <ToastViewport />
    </div>
  );
}
