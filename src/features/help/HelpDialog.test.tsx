import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { TooltipProvider } from "@/components/Tooltip";
import { useAppStore } from "@/lib/store";
import HelpDialog from "./HelpDialog";
import ShortcutSheet from "./ShortcutSheet";

const writeText = vi.fn();

beforeEach(async () => {
  await i18n.changeLanguage("en");
  writeText.mockReset().mockResolvedValue(undefined);
  Element.prototype.scrollTo = vi.fn();
  Object.defineProperty(navigator, "clipboard", {
    configurable: true,
    value: { writeText },
  });
  useAppStore.setState({
    platform: "macos",
    searchOpen: false,
    searchSeed: "",
    shortcutsOpen: false,
    helpOpen: true,
    settingsSection: null,
  });
});

function renderPage() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <TooltipProvider>
        <MemoryRouter initialEntries={["/help"]}>
          <HelpDialog />
          <ShortcutSheet />
        </MemoryRouter>
      </TooltipProvider>
    </QueryClientProvider>,
  );
}

describe("HelpDialog", () => {
  it("lists only the topic groups, like Settings, with no shortcuts button", () => {
    renderPage();

    const tabs = screen.getAllByRole("tab").map((tab) => tab.textContent);
    expect(tabs).toEqual(["Basics", "Cleanup", "System", "Troubleshooting"]);
    expect(screen.queryByRole("link")).toBeNull();
    expect(screen.queryByRole("button", { name: /^Shortcuts/ })).toBeNull();
  });

  it("opens on the dialog itself, not the topic filter", () => {
    renderPage();

    expect(screen.getByRole("dialog")).toHaveFocus();
    expect(screen.getByLabelText("Filter help topics")).not.toHaveFocus();
  });

  it("shows one group at a time and switches from the side list", () => {
    renderPage();
    expect(screen.getByRole("tab", { name: "Basics" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(document.getElementById("charts")).not.toBeNull();
    expect(document.getElementById("cleanup")).toBeNull();

    fireEvent.click(screen.getByRole("tab", { name: "Cleanup" }));

    expect(screen.getByRole("tab", { name: "Cleanup" })).toHaveAttribute(
      "aria-selected",
      "true",
    );
    expect(document.getElementById("cleanup")).not.toBeNull();
    expect(document.getElementById("charts")).toBeNull();
  });

  it("clears the search when a group is chosen", () => {
    renderPage();
    const input = screen.getByLabelText("Filter help topics");

    fireEvent.change(input, { target: { value: "sunburst" } });
    expect(document.getElementById("cleanup")).toBeNull();

    fireEvent.click(screen.getByRole("tab", { name: "Cleanup" }));

    expect((input as HTMLInputElement).value).toBe("");
    expect(document.getElementById("cleanup")).not.toBeNull();
  });

  it("indexes troubleshooting in search and hides it when nothing matches", () => {
    renderPage();
    const input = screen.getByLabelText("Filter help topics");

    fireEvent.change(input, { target: { value: "Full Disk Access" } });
    expect(document.getElementById("fda")).not.toBeNull();
    expect(document.getElementById("getting-started")).toBeNull();

    fireEvent.change(input, { target: { value: "zzzz-no-match" } });
    expect(document.getElementById("fda")).toBeNull();
    expect(screen.getByText("No matching topics")).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Clear filter" }));
    expect((input as HTMLInputElement).value).toBe("");
    expect(document.getElementById("getting-started")).not.toBeNull();
  });

  it("includes System Optimization, History, and searchable shortcuts", () => {
    renderPage();
    fireEvent.click(screen.getByRole("tab", { name: "Cleanup" }));
    expect(document.getElementById("debloat")).not.toBeNull();
    expect(document.getElementById("history")).not.toBeNull();

    const input = screen.getByLabelText("Filter help topics");
    fireEvent.change(input, { target: { value: "Move the focused row" } });
    expect(screen.getByText("Matching shortcuts")).toBeInTheDocument();
    expect(
      screen.getByText("Move the focused row to Trash"),
    ).toBeInTheDocument();
  });

  it("seeds and opens global search when clicking a search operator chip", () => {
    renderPage();
    fireEvent.click(screen.getByRole("button", { name: "ext:dmg" }));

    expect(useAppStore.getState().searchSeed).toBe("ext:dmg");
    expect(useAppStore.getState().searchOpen).toBe(true);
  });

  it("copies CLI examples and confirms it in place", async () => {
    renderPage();
    fireEvent.click(screen.getByRole("tab", { name: "System" }));
    fireEvent.click(screen.getByRole("button", { name: "Copy commands" }));

    await vi.waitFor(() => expect(writeText).toHaveBeenCalledTimes(1));
    expect(writeText).toHaveBeenCalledWith(
      "dustbunny scan ~/Projects\ndustbunny history\ndustbunny coverage latest",
    );
    expect(await screen.findByText("Commands copied")).toBeInTheDocument();
  });

  it("combines shortcut sheet triggers onto one row without duplicate keys", () => {
    useAppStore.setState({ shortcutsOpen: true });
    renderPage();

    expect(screen.getAllByText("Show keyboard shortcuts")).toHaveLength(1);
    expect(screen.getAllByText("Close current dialog or panel")).toHaveLength(
      1,
    );
  });

  it("opens as a dialog with the topic list beside the scrolling topics", async () => {
    renderPage();

    const dialog = screen.getByRole("dialog", { name: "Help" });
    const nav = screen.getByRole("tablist", { name: "Help" });
    const scroller = document.querySelector(".help-scroll")!;
    expect(dialog.contains(nav)).toBe(true);
    expect(scroller.contains(nav)).toBe(false);
    expect(scroller.contains(document.getElementById("charts"))).toBe(true);

    fireEvent.click(screen.getByRole("button", { name: "Close" }));
    expect(useAppStore.getState().helpOpen).toBe(false);
    await vi.waitFor(() =>
      expect(screen.queryByRole("dialog", { name: "Help" })).toBeNull(),
    );
  });

  it("closes Help when a topic opens Settings", () => {
    renderPage();

    fireEvent.click(
      screen.getAllByRole("button", { name: "Search index settings" })[0]!,
    );
    expect(useAppStore.getState().helpOpen).toBe(false);
    expect(useAppStore.getState().settingsSection).toBe("index");
  });
});
