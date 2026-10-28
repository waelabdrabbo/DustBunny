import { useLayoutEffect, useRef } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import { useTranslation } from "react-i18next";
import {
  CircleHelp,
  History,
  PanelLeftClose,
  PanelLeftOpen,
  ScanSearch,
  Search,
  Settings,
  Sparkles,
} from "lucide-react";
import { cn } from "@/lib/format";
import { modifierLabel } from "@/lib/platform";
import { useAppStore } from "@/lib/store";
import ScanWizard from "@/features/scan/ScanWizard";
import SearchOverlay from "@/features/search/SearchOverlay";
import ShortcutSheet from "@/features/help/ShortcutSheet";
import ToastViewport from "@/components/ToastViewport";
import WindowDragStrip from "@/components/WindowDragStrip";
import DropOverlay from "@/components/DropOverlay";
import { useDragDrop } from "@/lib/useDragDrop";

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
  const platform = useAppStore((state) => state.platform);
  const collapsed = useAppStore((state) => state.railCollapsed);
  const setRailCollapsed = useAppStore((state) => state.setRailCollapsed);
  const dragging = useDragDrop();
  const mainRef = useRef<HTMLElement>(null);

  useLayoutEffect(() => {
    mainRef.current?.scrollTo({ top: 0, left: 0 });
  }, [location.pathname]);

  return (
    <div className="app-shell">
      <WindowDragStrip />
      <aside className={cn("rail", collapsed && "is-collapsed")}>
        <div className="rail-brand">
          <img src="/app-icon.png" alt="" className="rail-mark" />
          <div className="rail-wordmark">
            <span className="rail-name">{t("app.name")}</span>
            <span className="rail-sub">disk keeper</span>
          </div>
        </div>
        <nav className="rail-nav" aria-label={t("nav.primary")}>
          {items.map(({ to, key, icon: Icon, end }) => (
            <NavLink
              key={to}
              to={to}
              end={end}
              title={t(key)}
              className={({ isActive }) => cn("rail-link", isActive && "is-active")}
            >
              <Icon size={18} strokeWidth={1.8} aria-hidden="true" />
              <span>{t(key)}</span>
            </NavLink>
          ))}
        </nav>
        <button
          type="button"
          className="rail-search"
          title={t("common.search")}
          onClick={() => useAppStore.getState().setSearchOpen(true)}
        >
          <Search size={16} />
          <span>{t("common.search")}</span>
          <span className="kbd">{modifierLabel(platform)} K</span>
        </button>
        <div className="rail-footer">
          <span className="rail-version">v0.1.0</span>
          <button
            type="button"
            className="rail-shortcuts"
            onClick={() => useAppStore.getState().setShortcutsOpen(true)}
          >
            <span className="kbd">?</span>
            {t("help.shortcutsTitle")}
          </button>
          <button
            type="button"
            className="rail-collapse"
            aria-expanded={!collapsed}
            title={t(collapsed ? "nav.expandRail" : "nav.collapseRail")}
            onClick={() => setRailCollapsed(!collapsed)}
          >
            {collapsed ? <PanelLeftOpen size={14} /> : <PanelLeftClose size={14} />}
            <span>{t(collapsed ? "nav.expandRail" : "nav.collapseRail")}</span>
          </button>
        </div>
      </aside>
      <main className="app-main" ref={mainRef}>
        <Outlet />
      </main>
      <ScanWizard />
      <SearchOverlay />
      <ShortcutSheet />
      <DropOverlay active={dragging} />
      <ToastViewport />
    </div>
  );
}
