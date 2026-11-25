import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { TooltipProvider } from "@/components/Tooltip";
import { useAppStore } from "@/lib/store";
import HelpDialog, { resolveActiveTopicId } from "./HelpDialog";
import ShortcutSheet from "./ShortcutSheet";

const scrollIntoView = vi.fn();
const writeText = vi.fn();

beforeEach(async () => {
  await i18n.changeLanguage("en");
  scrollIntoView.mockReset();
  writeText.mockReset().mockResolvedValue(undefined);
  Element.prototype.scrollIntoView = scrollIntoView;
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
    toasts: [],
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
  it("scrolls to a topic without taking over the route hash", async () => {
    renderPage();
    const hash = window.location.hash;

    screen.getByRole("link", { name: "Reading the charts" }).click();

    await vi.waitFor(() => expect(scrollIntoView).toHaveBeenCalled());
    expect(scrollIntoView).toHaveBeenCalledWith(
      expect.objectContaining({ block: "start" }),
    );
    expect(window.location.hash).toBe(hash);
    expect(document.getElementById("charts")).not.toBeNull();
  });

  it("clears the search so a filtered topic can be reached", async () => {
    renderPage();
    const input = screen.getByLabelText("Filter help topics");

    fireEvent.change(input, { target: { value: "sunburst" } });
    expect(document.getElementById("cleanup")).toBeNull();

    screen.getByRole("link", { name: "Cleaning safely" }).click();

    await vi.waitFor(() =>
      expect(document.getElementById("cleanup")).not.toBeNull(),
    );
    expect((input as HTMLInputElement).value).toBe("");
    expect(scrollIntoView).toHaveBeenCalled();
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

  it("copies CLI examples when clicking the copy button", async () => {
    renderPage();
    fireEvent.click(screen.getByRole("button", { name: "Copy commands" }));

    await vi.waitFor(() => expect(writeText).toHaveBeenCalledTimes(1));
    expect(writeText).toHaveBeenCalledWith(
      "dustbunny scan ~/Projects\ndustbunny history\ndustbunny coverage latest",
    );
  });

  it("combines shortcut sheet triggers onto one row without duplicate keys", () => {
    useAppStore.setState({ shortcutsOpen: true });
    renderPage();

    expect(screen.getAllByText("Show keyboard shortcuts")).toHaveLength(1);
    expect(screen.getAllByText("Close current dialog or panel")).toHaveLength(
      1,
    );
  });

  it("glides through bottom topics in order and activates the last topic at scroll end", () => {
    const itemsAt = (scrollTop: number) =>
      [
        { id: "privacy", docTop: 1200 },
        { id: "fda", docTop: 1420 },
        { id: "watcher", docTop: 1580 },
        { id: "update-failed", docTop: 1720 },
      ].map(({ id, docTop }) => ({ id, top: docTop - scrollTop }));

    const clientHeight = 700;
    const scrollHeight = 1900;
    const maxScroll = scrollHeight - clientHeight;

    const visited: string[] = [];
    for (
      let scrollTop = maxScroll - 420;
      scrollTop <= maxScroll;
      scrollTop += 20
    ) {
      const active = resolveActiveTopicId(
        itemsAt(scrollTop),
        scrollTop,
        clientHeight,
        scrollHeight,
      );
      if (active && visited[visited.length - 1] !== active) {
        visited.push(active);
      }
    }

    expect(visited).toEqual(["privacy", "fda", "watcher", "update-failed"]);
    expect(
      resolveActiveTopicId(
        itemsAt(maxScroll),
        maxScroll,
        clientHeight,
        scrollHeight,
      ),
    ).toBe("update-failed");
  });

  it("keeps a clicked bottom TOC item active until the user scrolls", async () => {
    renderPage();

    const link = screen.getByRole("link", { name: "Live updates stopped" });
    fireEvent.click(link);

    expect(link).toHaveAttribute("aria-current", "location");

    const scroller = document.querySelector(".help-scroll")!;
    fireEvent.scroll(scroller);
    await vi.waitFor(() =>
      expect(link).toHaveAttribute("aria-current", "location"),
    );
  });

  it("opens as a dialog with the topic list beside the scrolling topics", async () => {
    renderPage();

    const dialog = screen.getByRole("dialog", { name: "Help" });
    const nav = screen.getByRole("navigation");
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
