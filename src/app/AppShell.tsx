import { lazy, Suspense } from "react";
import { NavLink, Outlet } from "react-router-dom";
import { useTranslation } from "react-i18next";
import {
  CircleHelp,
  Eraser,
  History,
  PanelLeftClose,
  PanelLeftOpen,
  ScanSearch,
  Settings,
  SlidersHorizontal,
} from "lucide-react";
import { cn } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import SearchLauncher from "@/features/search/SearchLauncher";
import ToastViewport from "@/components/ToastViewport";
import Tooltip from "@/components/Tooltip";
import IconButton from "@/components/IconButton";
import TextButton from "@/components/TextButton";
import WindowDragStrip from "@/components/WindowDragStrip";
import DropOverlay from "@/components/DropOverlay";
import ConfirmDialog from "@/components/ConfirmDialog";
import { useDragDrop } from "@/lib/useDragDrop";
import { useStartScan } from "@/features/scan/useStartScan";
import { useResolvedTheme } from "@/lib/useResolvedTheme";

const SearchOverlay = lazy(() => import("@/features/search/SearchOverlay"));
const ShortcutSheet = lazy(() => import("@/features/help/ShortcutSheet"));
const RemoteReconnectDialog = lazy(
  () => import("@/features/connections/RemoteReconnectDialog"),
);

const routePrefetchers: Record<string, () => Promise<unknown>> = {
  "/cleanup": () => import("@/features/cleanup/CleanupPage"),
  "/debloat": () => import("@/features/debloat/DebloatPage"),
  "/history": () => import("@/features/history/HistoryPage"),
  "/help": () => import("@/features/help/HelpPage"),
  "/settings": () => import("@/features/settings/SettingsPage"),
};

const prefetchedRoutes = new Set<string>();

function prefetchRoute(to: string) {
  if (prefetchedRoutes.has(to)) return;
  const loader = routePrefetchers[to];
  if (!loader) return;
  prefetchedRoutes.add(to);
  void loader();
}

const items = [
  { to: "/", key: "nav.scan", icon: ScanSearch, end: true },
  { to: "/cleanup", key: "nav.cleanup", icon: Eraser },
  { to: "/debloat", key: "nav.debloat", icon: SlidersHorizontal },
  { to: "/history", key: "nav.history", icon: History },
  { to: "/help", key: "nav.help", icon: CircleHelp },
  { to: "/settings", key: "nav.settings", icon: Settings },
];

interface Props {
  version: string;
}

export default function AppShell({ version }: Props) {
  const { t } = useTranslation();
  const collapsed = useAppStore((state) => state.railCollapsed);
  const setRailCollapsed = useAppStore((state) => state.setRailCollapsed);
  const searchOpen = useAppStore((state) => state.searchOpen);
  const shortcutsOpen = useAppStore((state) => state.shortcutsOpen);
  const reconnectOpen = useAppStore((state) => state.reconnectOrigin !== null);
  const { scan } = useStartScan();
  const dragging = useDragDrop(scan);
  const theme = useResolvedTheme();
  const railLabel = t(collapsed ? "nav.expandRail" : "nav.collapseRail");

  return (
    <div className={cn("app-shell", collapsed && "rail-collapsed")}>
      <WindowDragStrip />
      <Tooltip hint={railLabel} side="right">
        <IconButton
          type="button"
          className="rail-toggle borderless"
          size="sm"
          aria-expanded={!collapsed}
          aria-controls="app-rail"
          label={railLabel}
          onClick={() => setRailCollapsed(!collapsed)}
        >
          {collapsed ? (
            <PanelLeftOpen size={16} />
          ) : (
            <PanelLeftClose size={16} />
          )}
        </IconButton>
      </Tooltip>
      <aside className={cn("rail", collapsed && "is-collapsed")} id="app-rail">
        <div className="rail-brand">
          <img
            src={
              theme === "light" ? "/app-mark-light.svg" : "/app-mark-dark.svg"
            }
            alt=""
            className="rail-mark"
          />
          <div className="rail-wordmark">
            <span className="rail-name">{t("app.name")}</span>
          </div>
        </div>
        <SearchLauncher />
        <nav className="rail-nav" aria-label={t("nav.primary")}>
          {items.map(({ to, key, icon: Icon, end }) => (
            <NavLink
              key={to}
              to={to}
              end={end}
              onPointerEnter={() => prefetchRoute(to)}
              onFocus={() => prefetchRoute(to)}
              className={({ isActive }) =>
                cn("rail-link", isActive && "is-active")
              }
            >
              <Icon size={18} strokeWidth={1.8} aria-hidden="true" />
              <span>{t(key)}</span>
            </NavLink>
          ))}
        </nav>
        <div className="rail-footer">
          <span className="rail-version">v{version}</span>
          <TextButton
            type="button"
            className="rail-shortcuts"
            onClick={() => useAppStore.getState().setShortcutsOpen(true)}
          >
            <span className="kbd">?</span>
            {t("help.shortcutsTitle")}
          </TextButton>
        </div>
      </aside>
      <main className="app-main">
        <Outlet />
      </main>
      <Suspense fallback={null}>
        {searchOpen ? <SearchOverlay /> : null}
        {shortcutsOpen ? <ShortcutSheet /> : null}
        {reconnectOpen ? <RemoteReconnectDialog /> : null}
      </Suspense>
      <ConfirmDialog />
      <DropOverlay active={dragging} />
      <ToastViewport />
    </div>
  );
}
