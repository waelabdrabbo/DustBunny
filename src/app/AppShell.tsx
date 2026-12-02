import { Suspense, useEffect, useRef } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import { useTranslation } from "react-i18next";
import {
  BracketsAngleIcon,
  BroomIcon,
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
import SearchLauncher from "@/features/search/SearchLauncher";
import SearchOverlay from "@/features/search/SearchOverlay";
import HelpDialog from "@/features/help/HelpDialog";
import ShortcutSheet from "@/features/help/ShortcutSheet";
import SettingsDialog from "@/features/settings/SettingsDialog";
import RemoteReconnectDialog from "@/features/connections/RemoteReconnectDialog";
import IconButton from "@/components/IconButton";
import Tooltip from "@/components/Tooltip";
import WindowDragStrip from "@/components/WindowDragStrip";
import DropOverlay from "@/components/DropOverlay";
import ConfirmDialog from "@/components/ConfirmDialog";
import { useDragDrop } from "@/lib/useDragDrop";
import { useStartScan } from "@/features/scan/useStartScan";
import { useResolvedTheme } from "@/lib/useResolvedTheme";

const routePrefetchers: Record<string, () => Promise<unknown>> = {
  "/cleanup": () => import("@/features/cleanup/CleanupPage"),
  "/apps": () => import("@/features/apps/AppsPage"),
  "/runtimes": () => import("@/features/runtimes/RuntimesPage"),
  "/debloat": () => import("@/features/debloat/DebloatPage"),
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
  { to: "/runtimes", key: "nav.runtimes", icon: BracketsAngleIcon },
  { to: "/debloat", key: "nav.debloat", icon: SlidersHorizontalIcon },
];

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
  const availableUpdate = useAppStore((state) => state.availableUpdate);
  const gearMarksUpdate = collapsed && availableUpdate !== null;
  const helpOpen = useAppStore((state) => state.helpOpen);
  const openHelp = useAppStore((state) => state.openHelp);
  const shortcutsOpen = useAppStore((state) => state.shortcutsOpen);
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
              theme === "light" ? "/app-mark-light.png" : "/app-mark-dark.png"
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
          {items.map(({ to, key, icon: Icon, end }) => {
            const isActive = end
              ? pathname === to
              : pathname === to || pathname.startsWith(`${to}/`);
            return (
              <Tooltip
                key={to}
                label={collapsed ? t(key) : undefined}
                side="right"
              >
                <NavLink
                  to={to}
                  end={end}
                  onPointerEnter={() => prefetchRoute(to)}
                  onFocus={() => prefetchRoute(to)}
                  className={cn("rail-link", isActive && "is-active")}
                >
                  <Icon
                    size={18}
                    weight={isActive ? "fill" : "duotone"}
                    aria-hidden="true"
                  />
                  <span>{t(key)}</span>
                </NavLink>
              </Tooltip>
            );
          })}
        </nav>
        <div className="rail-nav rail-utility">
          <Tooltip label={collapsed ? t("nav.help") : undefined} side="right">
            <button
              type="button"
              className={cn("rail-link", helpOpen && "is-active")}
              aria-haspopup="dialog"
              aria-expanded={helpOpen}
              onClick={openHelp}
            >
              <QuestionIcon size={18} weight="duotone" aria-hidden="true" />
              <span>{t("nav.help")}</span>
            </button>
          </Tooltip>
          <Tooltip
            label={
              collapsed
                ? gearMarksUpdate
                  ? `${t("nav.settings")} · ${t("settings.updateAvailable")}`
                  : t("nav.settings")
                : undefined
            }
            side="right"
          >
            <button
              type="button"
              className={cn(
                "rail-link",
                settingsOpen && "is-active",
                gearMarksUpdate && "has-update",
              )}
              aria-label={
                gearMarksUpdate
                  ? `${t("nav.settings")} · ${t("settings.updateAvailable")}`
                  : undefined
              }
              aria-haspopup="dialog"
              aria-expanded={settingsOpen}
              onClick={() =>
                openSettings(gearMarksUpdate ? "about" : undefined)
              }
            >
              <GearSixIcon size={18} weight="duotone" aria-hidden="true" />
              <span>{t("nav.settings")}</span>
            </button>
          </Tooltip>
          <div className="rail-utility-row">
            <Tooltip
              label={collapsed ? t("help.shortcutsTitle") : undefined}
              side="right"
            >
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
            </Tooltip>
            {availableUpdate ? (
              <Tooltip
                label={t("settings.updateAvailable")}
                value={`DustBunny ${availableUpdate}`}
              >
                <button
                  type="button"
                  className="rail-version has-update"
                  aria-label={`v${version} · ${t("settings.updateAvailable")}`}
                  tabIndex={collapsed ? -1 : undefined}
                  aria-hidden={collapsed || undefined}
                  onClick={() => openSettings("about")}
                >
                  v{version}
                  <span className="rail-update-dot" aria-hidden="true" />
                </button>
              </Tooltip>
            ) : (
              <span className="rail-version">v{version}</span>
            )}
          </div>
        </div>
      </aside>
      <main className="app-main">
        <Suspense fallback={null}>
          <Outlet />
        </Suspense>
      </main>
      <SearchOverlay />
      <ShortcutSheet />
      <RemoteReconnectDialog />
      <ConfirmDialog />
      <HelpDialog />
      <SettingsDialog />
      <DropOverlay active={dragging} />
    </div>
  );
}
