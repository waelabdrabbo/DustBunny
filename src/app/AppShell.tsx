import { Suspense, useEffect, useRef } from "react";
import { NavLink, Outlet, useLocation } from "react-router-dom";
import { useTranslation } from "react-i18next";
import {
  BracketsAngleIcon,
  BroomIcon,
  GearSixIcon,
  KeyboardIcon,
  PackageIcon,
  PulseIcon,
  QuestionIcon,
  ScanIcon,
  SidebarSimpleIcon,
  SlidersHorizontalIcon,
} from "@phosphor-icons/react";
import { cn, formatPercent } from "@/lib/format";
import { useAppStore } from "@/lib/store";
import { updateShare, useUpdateStore } from "@/lib/updates";
import SearchLauncher from "@/features/search/SearchLauncher";
import SearchOverlay from "@/features/search/SearchOverlay";
import HelpDialog from "@/features/help/HelpDialog";
import ShortcutSheet from "@/features/help/ShortcutSheet";
import SettingsDialog from "@/features/settings/SettingsDialog";
import RemoteReconnectDialog from "@/features/connections/RemoteReconnectDialog";
import IconButton from "@/components/IconButton";
import Tooltip from "@/components/Tooltip";
import WindowCaptionButtons from "@/components/WindowCaptionButtons";
import WindowDragStrip from "@/components/WindowDragStrip";
import DropOverlay from "@/components/DropOverlay";
import ConfirmDialog from "@/components/ConfirmDialog";
import { useDragDrop } from "@/lib/useDragDrop";
import { useStartScan } from "@/features/scan/useStartScan";
import { preloadRoute } from "@/lib/routeChunks";

const items = [
  { to: "/", key: "nav.scan", icon: ScanIcon, end: true },
  { to: "/status", key: "nav.status", icon: PulseIcon },
  { to: "/cleanup", key: "nav.cleanup", icon: BroomIcon },
  { to: "/apps", key: "nav.apps", icon: PackageIcon },
  { to: "/runtimes", key: "nav.runtimes", icon: BracketsAngleIcon },
  { to: "/debloat", key: "nav.debloat", icon: SlidersHorizontalIcon },
];

interface Props {
  version: string;
}

export default function AppShell({ version }: Props) {
  const { t, i18n } = useTranslation();
  const collapsed = useAppStore((state) => state.railCollapsed);
  const setRailCollapsed = useAppStore((state) => state.setRailCollapsed);
  const { scan } = useStartScan();
  const dragging = useDragDrop(scan);
  const railLabel = t(collapsed ? "nav.expandRail" : "nav.collapseRail");
  const settingsOpen = useAppStore((state) => state.settingsSection !== null);
  const openSettings = useAppStore((state) => state.openSettings);
  const availableUpdate = useAppStore((state) => state.availableUpdate);
  const updateStatus = useUpdateStore((state) => state.status);
  const updateVersion = useUpdateStore((state) => state.version);
  const updateFraction = useUpdateStore((state) => updateShare(state.progress));
  const updateHint =
    updateStatus === "downloading"
      ? {
          label: t("settings.downloading"),
          value:
            updateFraction === null
              ? `DustBunny ${updateVersion ?? ""}`.trim()
              : formatPercent(updateFraction, i18n.language, 0),
        }
      : updateStatus === "installed"
        ? {
            label: t("settings.restartToUpdate"),
            value: `DustBunny ${updateVersion ?? ""}`.trim(),
          }
        : availableUpdate
          ? {
              label: t("settings.updateAvailable"),
              value: `DustBunny ${availableUpdate}`,
            }
          : null;
  const gearMarksUpdate = collapsed && updateHint !== null;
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
          <img src="/app-mark-circle.png" alt="" className="rail-mark" />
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
                  onPointerEnter={() => preloadRoute(to)}
                  onFocus={() => preloadRoute(to)}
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
            {updateHint ? (
              <Tooltip label={updateHint.label} value={updateHint.value}>
                <button
                  type="button"
                  className="rail-version has-update"
                  aria-label={`v${version} · ${updateHint.label}`}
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
      <WindowCaptionButtons />
    </div>
  );
}
