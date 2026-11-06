import { NavLink, Outlet } from "react-router-dom";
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
import SearchOverlay from "@/features/search/SearchOverlay";
import ShortcutSheet from "@/features/help/ShortcutSheet";
import ToastViewport from "@/components/ToastViewport";
import WindowDragStrip from "@/components/WindowDragStrip";
import DropOverlay from "@/components/DropOverlay";
import ConfirmDialog from "@/components/ConfirmDialog";
import { useDragDrop } from "@/lib/useDragDrop";
import { useStartScan } from "@/features/scan/useStartScan";
import { useResolvedTheme } from "@/lib/useResolvedTheme";

const items = [
  { to: "/", key: "nav.scan", icon: ScanSearch, end: true },
  { to: "/cleanup", key: "nav.cleanup", icon: Sparkles },
  { to: "/history", key: "nav.history", icon: History },
  { to: "/help", key: "nav.help", icon: CircleHelp },
  { to: "/settings", key: "nav.settings", icon: Settings },
];

interface Props {
  version: string;
}

export default function AppShell({ version }: Props) {
  const { t } = useTranslation();
  const platform = useAppStore((state) => state.platform);
  const collapsed = useAppStore((state) => state.railCollapsed);
  const setRailCollapsed = useAppStore((state) => state.setRailCollapsed);
  const { scan } = useStartScan();
  const dragging = useDragDrop(scan);
  const theme = useResolvedTheme();
  const railLabel = t(collapsed ? "nav.expandRail" : "nav.collapseRail");

  return (
    <div className={cn("app-shell", collapsed && "rail-collapsed")}>
      <WindowDragStrip />
      <button
        type="button"
        className="rail-toggle"
        aria-expanded={!collapsed}
        aria-controls="app-rail"
        aria-label={railLabel}
        title={railLabel}
        onClick={() => setRailCollapsed(!collapsed)}
      >
        {collapsed ? <PanelLeftOpen size={16} /> : <PanelLeftClose size={16} />}
      </button>
      <aside className={cn("rail", collapsed && "is-collapsed")} id="app-rail">
        <div className="rail-brand">
          <img
            src={theme === "light" ? "/app-mark-light.png" : "/app-mark-dark.png"}
            alt=""
            className="rail-mark"
          />
          <div className="rail-wordmark">
            <span className="rail-name">{t("app.name")}</span>
            <span className="rail-sub">{t("app.railSub")}</span>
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
          <span className="rail-version">v{version}</span>
          <button
            type="button"
            className="rail-shortcuts"
            onClick={() => useAppStore.getState().setShortcutsOpen(true)}
          >
            <span className="kbd">?</span>
            {t("help.shortcutsTitle")}
          </button>
        </div>
      </aside>
      <main className="app-main">
        <Outlet />
      </main>
      <SearchOverlay />
      <ShortcutSheet />
      <ConfirmDialog />
      <DropOverlay active={dragging} />
      <ToastViewport />
    </div>
  );
}
