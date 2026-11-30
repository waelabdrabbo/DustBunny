import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import "@/i18n";
import { TooltipProvider } from "@/components/Tooltip";
import { useAppStore } from "@/lib/store";
import AppShell from "./AppShell";

vi.mock("@/features/search/SearchOverlay", () => ({ default: () => null }));
vi.mock("@/features/search/SearchLauncher", () => ({ default: () => null }));
vi.mock("@/features/help/HelpDialog", () => ({ default: () => null }));
vi.mock("@/features/help/ShortcutSheet", () => ({ default: () => null }));
vi.mock("@/features/settings/SettingsDialog", () => ({ default: () => null }));
vi.mock("@/features/connections/RemoteReconnectDialog", () => ({
  default: () => null,
}));
vi.mock("@/components/ConfirmDialog", () => ({ default: () => null }));

function renderShell() {
  return render(
    <MemoryRouter>
      <TooltipProvider>
        <AppShell version="1.2.0" />
      </TooltipProvider>
    </MemoryRouter>,
  );
}

afterEach(() => {
  useAppStore.setState({
    availableUpdate: null,
    settingsSection: null,
    railCollapsed: false,
  });
});

describe("AppShell rail version", () => {
  it("shows the plain version when no update is known", () => {
    renderShell();
    expect(screen.getByText("v1.2.0")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /update available/i }),
    ).toBeNull();
  });

  it("marks the version and opens the update section when one is found", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ availableUpdate: "1.3.0" });
    renderShell();

    const version = screen.getByRole("button", {
      name: "v1.2.0 · Update available",
    });
    await user.click(version);
    expect(useAppStore.getState().settingsSection).toBe("about");
  });

  it("moves the mark to the Settings gear when the rail is collapsed", async () => {
    const user = userEvent.setup();
    useAppStore.setState({ availableUpdate: "1.3.0", railCollapsed: true });
    renderShell();

    expect(
      screen.queryByRole("button", { name: "v1.2.0 · Update available" }),
    ).toBeNull();
    const gear = screen.getByRole("button", {
      name: "Settings · Update available",
    });
    expect(gear).toHaveClass("has-update");
    await user.click(gear);
    expect(useAppStore.getState().settingsSection).toBe("about");
  });

  it("keeps the gear plain when the rail is expanded", () => {
    useAppStore.setState({ availableUpdate: "1.3.0" });
    renderShell();
    expect(screen.getByRole("button", { name: "Settings" })).not.toHaveClass(
      "has-update",
    );
  });
});
