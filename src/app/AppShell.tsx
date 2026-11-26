import { lazy, Suspense, useEffect, useRef, useState } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import { useTranslation } from "react-i18next";
import {
  BroomIcon,
  ClockCounterClockwiseIcon,
  CodeIcon,
  GearSixIcon,
  KeyboardIcon,
  PackageIcon,
  QuestionIcon,
  ScanIcon,
  SidebarSimpleIcon,
  SlidersHorizontalIcon,
} from "@phosphor-icons/react";
import { cn } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import SearchOverlay from "@/features/search/SearchOverlay";
import SearchLauncher from "@/features/search/SearchLauncher";
import ShortcutSheet from "@/features/help/ShortcutSheet";
import ToastViewport from "@/components/ToastViewport";
import IconButton from "@/components/IconButton";
import WindowDragStrip from "@/components/WindowDragStrip";
import DropOverlay from "@/components/DropOverlay";
import ConfirmDialog from "@/components/ConfirmDialog";
import { useDragDrop } from "@/lib/useDragDrop";
import { useStartScan } from "@/features/scan/useStartScan";
import { useResolvedTheme } from "@/lib/useResolvedTheme";
import RemoteReconnectDialog from "@/features/connections/RemoteReconnectDialog";

const routePrefetchers: Record<string, () => Promise<unknown>> = {
  "/cleanup": () => import("@/features/cleanup/CleanupPage"),
  "/apps": () => import("@/features/apps/AppsPage"),
  "/runtimes": () => import("@/features/runtimes/RuntimesPage"),
  "/debloat": () => import("@/features/debloat/DebloatPage"),
  "/history": () => import("@/features/history/HistoryPage"),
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
  { to: "/", key: "nav.scan", icon: ScanIcon, end: true },
  { to: "/cleanup", key: "nav.cleanup", icon: BroomIcon },
  { to: "/apps", key: "nav.apps", icon: PackageIcon },
  { to: "/runtimes", key: "nav.runtimes", icon: CodeIcon },
  { to: "/debloat", key: "nav.debloat", icon: SlidersHorizontalIcon },
  { to: "/history", key: "nav.history", icon: ClockCounterClockwiseIcon },
];

const SettingsDialog = lazy(() => import("@/features/settings/SettingsDialog"));

const HelpDialog = lazy(() => import("@/features/help/HelpDialog"));

function prefetchSettings() {
  void import("@/features/settings/SettingsDialog");
}

function prefetchHelp() {
  void import("@/features/help/HelpDialog");
}

interface Props {
  version: string;
}

export default function AppShell({ version }: Props) {
  const { t } = useTranslation();
  const collapsed = useAppStore((state) => state.railCollapsed);
  const setRailCollapsed = useAppStore((state) => state.setRailCollapsed);
  const { scan } = useStartScan();
  const dragging = useDragDrop(scan);
  const theme = useResolvedTheme();
  const railLabel = t(collapsed ? "nav.expandRail" : "nav.collapseRail");
  const settingsOpen = useAppStore((state) => state.settingsSection !== null);
  const openSettings = useAppStore((state) => state.openSettings);
  const helpOpen = useAppStore((state) => state.helpOpen);
  const openHelp = useAppStore((state) => state.openHelp);
  const shortcutsOpen = useAppStore((state) => state.shortcutsOpen);
  const [settingsLoaded, setSettingsLoaded] = useState(false);
  if (settingsOpen && !settingsLoaded) setSettingsLoaded(true);
  const [helpLoaded, setHelpLoaded] = useState(false);
  if (helpOpen && !helpLoaded) setHelpLoaded(true);
  const { pathname } = useLocation();
  const previousPath = useRef(pathname);

  useEffect(() => {
    const from = previousPath.current;
    previousPath.current = pathname;
    if (from !== pathname && from !== "/settings" && from !== "/help") {
      useAppStore.getState().closeSettings();
      useAppStore.getState().closeHelp();
    }
  }, [pathname]);

  return (
    <div className={cn("app-shell", collapsed && "rail-collapsed")}>
      <WindowDragStrip />
      <IconButton
        type="button"
        className="rail-toggle borderless"
        size="sm"
        side="right"
        aria-expanded={!collapsed}
        aria-controls="app-rail"
        label={railLabel}
        onClick={() => setRailCollapsed(!collapsed)}
      >
        <SidebarSimpleIcon size={16} />
      </IconButton>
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
              {({ isActive }) => (
                <>
                  <Icon
                    size={18}
                    weight={isActive ? "fill" : "duotone"}
                    aria-hidden="true"
                  />
                  <span>{t(key)}</span>
                </>
              )}
            </NavLink>
          ))}
        </nav>
        <div className="rail-nav rail-utility">
          <button
            type="button"
            className={cn("rail-link", helpOpen && "is-active")}
            aria-haspopup="dialog"
            aria-expanded={helpOpen}
            onPointerEnter={prefetchHelp}
            onFocus={prefetchHelp}
            onClick={openHelp}
          >
            <QuestionIcon size={18} weight="duotone" aria-hidden="true" />
            <span>{t("nav.help")}</span>
          </button>
          <button
            type="button"
            className={cn("rail-link", settingsOpen && "is-active")}
            aria-haspopup="dialog"
            aria-expanded={settingsOpen}
            onPointerEnter={prefetchSettings}
            onFocus={prefetchSettings}
            onClick={() => openSettings()}
          >
            <GearSixIcon size={18} weight="duotone" aria-hidden="true" />
            <span>{t("nav.settings")}</span>
          </button>
          <div className="rail-utility-row">
            <button
              type="button"
              className={cn("rail-link", shortcutsOpen && "is-active")}
              aria-haspopup="dialog"
              aria-expanded={shortcutsOpen}
              onClick={() => useAppStore.getState().setShortcutsOpen(true)}
            >
              <KeyboardIcon size={18} weight="duotone" aria-hidden="true" />
              <span>{t("help.shortcutsTitle")}</span>
            </button>
            <span className="rail-version">v{version}</span>
          </div>
        </div>
      </aside>
      <main className="app-main">
        <Outlet />
      </main>
      <SearchOverlay />
      <ShortcutSheet />
      <ConfirmDialog />
      <RemoteReconnectDialog />
      {helpLoaded ? (
        <Suspense fallback={null}>
          <HelpDialog />
        </Suspense>
      ) : null}
      {settingsLoaded ? (
        <Suspense fallback={null}>
          <SettingsDialog />
        </Suspense>
      ) : null}
      <DropOverlay active={dragging} />
      <ToastViewport />
    </div>
  );
}
