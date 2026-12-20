import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import {
  fireEvent,
  render,
  screen,
  waitFor,
  within,
} from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { beforeEach, describe, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { readRecentSearches } from "@/lib/recentSearches";
import { useAppStore } from "@/lib/store";
import type { HistoryEntry, SearchHit } from "@/lib/types";
import SearchOverlay from "./SearchOverlay";
import { SearchHostContext, type SearchHost } from "./searchHost";

const apiMock = vi.hoisted(() => ({
  indexStatus: vi.fn(),
  historyList: vi.fn(),
  searchScan: vi.fn(),
  indexSearch: vi.fn(),
  indexBuild: vi.fn(),
  openPath: vi.fn(),
  revealPath: vi.fn(),
}));

vi.mock("@/lib/api", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/lib/api")>();
  return {
    ...actual,
    api: { ...actual.api, ...apiMock },
  };
});

const emptyResult = {
  query: "",
  hits: [],
  total_matched: 0,
  took_ms: 1,
  truncated: false,
};

const scanEntry = (id: string, available: boolean) =>
  ({
    id,
    available,
    roots: [{ display_path: `/fixture/${id}` }],
  }) as unknown as HistoryEntry;

const hit: SearchHit = {
  node_id: 7,
  parent_id: 1,
  name: "photo.jpg",
  path: "/fixture/photo.jpg",
  kind: "file",
  size: 1024,
  allocated: 1024,
  mtime: 1_700_000_000,
  is_dir: false,
  score: 1,
};

function renderOverlay(host?: SearchHost) {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  const overlay = host ? (
    <SearchHostContext.Provider value={host}>
      <SearchOverlay />
    </SearchHostContext.Provider>
  ) : (
    <SearchOverlay />
  );
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>{overlay}</MemoryRouter>
    </QueryClientProvider>,
  );
}

beforeEach(async () => {
  await i18n.changeLanguage("en");
  localStorage.clear();
  vi.clearAllMocks();
  apiMock.indexStatus.mockResolvedValue({
    state: "ready",
    totals: { files: 3 },
    built_at: null,
    roots: [],
    progress: null,
    error: null,
  });
  apiMock.historyList.mockResolvedValue([]);
  apiMock.searchScan.mockResolvedValue(emptyResult);
  apiMock.indexSearch.mockResolvedValue(emptyResult);
  apiMock.indexBuild.mockResolvedValue({ state: "building" });
  apiMock.openPath.mockResolvedValue(undefined);
  apiMock.revealPath.mockResolvedValue(undefined);
  useAppStore.setState({
    searchOpen: true,
    activeScanId: "scan-1",
    searchSeed: "",
    searchSourceHint: null,
    searchFolder: null,
  });
});

describe("SearchOverlay", () => {
  it("lists recent searches and reuses one", async () => {
    localStorage.setItem(
      "dustbunny.recentSearches",
      JSON.stringify([
        { query: "report ext:pdf", source: "scan" },
        { query: "photo", source: "scan" },
      ]),
    );
    renderOverlay();

    const recent = await screen.findByRole("region", {
      name: "Recent searches",
    });
    fireEvent.click(
      within(recent).getByRole("button", { name: "report ext:pdf" }),
    );

    expect(screen.getByRole("combobox")).toHaveValue("report ext:pdf");
  });

  it("clears the recent list", async () => {
    localStorage.setItem(
      "dustbunny.recentSearches",
      JSON.stringify([{ query: "photo", source: "scan" }]),
    );
    renderOverlay();

    expect(await screen.findByText("Recent searches")).toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Clear" }));

    expect(screen.queryByText("Recent searches")).not.toBeInTheDocument();
    expect(readRecentSearches()).toEqual([]);
  });

  it("does not offer content search anywhere in the panel", async () => {
    renderOverlay();

    await screen.findByRole("combobox");
    expect(screen.queryByText("Contents")).not.toBeInTheDocument();
    expect(screen.queryByText(/content search/i)).not.toBeInTheDocument();
    expect(
      screen.queryByRole("link", { name: /settings/i }),
    ).not.toBeInTheDocument();
    expect(screen.getByRole("button", { name: /All indexed files/ }));
  });

  it("offers the indexed source when a scan search has no hits", async () => {
    renderOverlay();

    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "zzz" },
    });

    expect(
      await screen.findByText("No files match that search."),
    ).toBeInTheDocument();
    fireEvent.click(
      screen.getByRole("button", { name: "Search all indexed files instead" }),
    );

    await waitFor(() => expect(apiMock.indexSearch).toHaveBeenCalled());
    expect(
      screen.getByRole("button", { name: "All indexed files" }),
    ).toHaveClass("is-active");
  });

  it("warns that an aged index may miss new files and refreshes it", async () => {
    const built = new Date(Date.now() - 8 * 24 * 60 * 60 * 1000).toISOString();
    apiMock.indexStatus.mockResolvedValue({
      state: "ready",
      totals: { files: 3 },
      built_at: built,
      roots: [{ display_path: "/Users/me/Documents" }],
      progress: null,
      error: null,
    });
    apiMock.indexBuild.mockResolvedValue({ state: "building" });
    useAppStore.setState({
      searchOpen: true,
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: null,
      searchFolder: null,
    });
    renderOverlay();

    expect(
      await screen.findByText(
        "The index was built 8 days ago. New files may be missing.",
      ),
    ).toBeInTheDocument();
    expect(
      screen.queryByText(/built 8 days ago/i, {
        selector: ".search-index-note *",
      }),
    ).not.toBeInTheDocument();
    fireEvent.click(screen.getByRole("button", { name: "Refresh index" }));
    await waitFor(() =>
      expect(apiMock.indexBuild).toHaveBeenCalledWith(["/Users/me/Documents"]),
    );
  });

  it("keeps a fresh index quiet", async () => {
    apiMock.indexStatus.mockResolvedValue({
      state: "ready",
      totals: { files: 3 },
      built_at: new Date(Date.now() - 2 * 24 * 60 * 60 * 1000).toISOString(),
      roots: [{ display_path: "/Users/me/Documents" }],
      progress: null,
      error: null,
    });
    useAppStore.setState({
      searchOpen: true,
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: null,
      searchFolder: null,
    });
    renderOverlay();

    await screen.findByText(/All indexed files/);
    await waitFor(() =>
      expect(
        screen.queryByText(/New files may be missing/),
      ).not.toBeInTheDocument(),
    );
  });

  it("disables the refresh while the build runs", async () => {
    apiMock.indexStatus.mockResolvedValue({
      state: "ready",
      totals: { files: 3 },
      built_at: new Date(Date.now() - 8 * 24 * 60 * 60 * 1000).toISOString(),
      roots: [],
      progress: null,
      error: null,
    });
    let finish: (value: unknown) => void = () => {};
    apiMock.indexBuild.mockReturnValue(
      new Promise((resolve) => {
        finish = resolve;
      }),
    );
    useAppStore.setState({
      searchOpen: true,
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: null,
      searchFolder: null,
    });
    renderOverlay();

    fireEvent.click(
      await screen.findByRole("button", { name: "Refresh index" }),
    );
    await waitFor(() =>
      expect(
        screen.getByRole("button", { name: "Refresh index" }),
      ).toBeDisabled(),
    );
    finish({ state: "building" });
  });

  it("shows Live and suppresses the age warning while watching", async () => {
    apiMock.indexStatus.mockResolvedValue({
      state: "ready",
      totals: { files: 3 },
      built_at: new Date(Date.now() - 12 * 24 * 60 * 60 * 1000).toISOString(),
      live_state: "watching",
      roots: [{ display_path: "/Users/me/Documents" }],
      progress: null,
      error: null,
    });
    useAppStore.setState({
      searchOpen: true,
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: null,
      searchFolder: null,
    });
    renderOverlay();

    expect(await screen.findByText("Live")).toBeInTheDocument();
    expect(
      screen.queryByText(/New files may be missing/),
    ).not.toBeInTheDocument();
  });

  it("hides the index summary while typing", async () => {
    apiMock.indexStatus.mockResolvedValue({
      state: "ready",
      totals: { files: 3 },
      built_at: new Date().toISOString(),
      live_state: "watching",
      roots: [],
      progress: null,
      error: null,
    });
    useAppStore.setState({
      searchOpen: true,
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: "index",
      searchFolder: null,
    });
    renderOverlay();

    expect(
      await screen.findByText(/3\u2069? files indexed/),
    ).toBeInTheDocument();
    expect(
      screen.getByRole("button", {
        name: /^Manage the index \(.*3.* files indexed · Live\)$/,
      }),
    ).toBeInTheDocument();

    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "p" },
    });

    expect(
      screen.queryByText(/3\u2069? files indexed/),
    ).not.toBeInTheDocument();
    expect(screen.queryByText("Live")).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /^Manage the index/ }),
    ).not.toBeInTheDocument();
  });

  it("warns when live sync falls behind", async () => {
    apiMock.indexStatus.mockResolvedValue({
      state: "ready",
      totals: { files: 3 },
      built_at: new Date().toISOString(),
      live_state: "out_of_sync",
      roots: [{ display_path: "/Users/me/Documents" }],
      progress: null,
      error: null,
    });
    useAppStore.setState({
      searchOpen: true,
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: null,
      searchFolder: null,
    });
    renderOverlay();

    expect(
      await screen.findByText(
        "Live sync fell behind. Refresh the index to catch up.",
      ),
    ).toBeInTheDocument();
  });

  it("renders a single clear button in the search bar and closes from the footer", async () => {
    renderOverlay();

    const input = screen.getByRole("combobox");
    fireEvent.change(input, { target: { value: "notes" } });

    const barButtons = document.querySelectorAll(".search-bar button");
    expect(barButtons).toHaveLength(1);
    expect(barButtons[0]).toHaveAccessibleName("Clear");

    fireEvent.click(screen.getByRole("button", { name: /Close/ }));
    await waitFor(() => expect(useAppStore.getState().searchOpen).toBe(false));
  });

  it("remembers a query when a result is opened", async () => {
    apiMock.searchScan.mockResolvedValue({
      query: "photo",
      hits: [hit],
      total_matched: 1,
      took_ms: 1,
      truncated: false,
    });
    renderOverlay();

    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "photo" },
    });
    fireEvent.click(await screen.findByText("photo.jpg"));

    await waitFor(() =>
      expect(readRecentSearches()).toEqual([
        { query: "photo", source: "scan" },
      ]),
    );
  });

  it("applies a seeded query with its source hint", async () => {
    useAppStore.setState({
      searchSeed: "photo",
      searchSourceHint: "index",
    });
    renderOverlay();

    expect(await screen.findByRole("combobox")).toHaveValue("photo");
    expect(
      screen.getByRole("button", { name: "All indexed files" }),
    ).toHaveClass("is-active");
  });

  it("opens a folder scope without searching until a query is typed", async () => {
    useAppStore.setState({
      searchSeed: "",
      searchSourceHint: "scan",
      searchFolder: "/fixture/projects",
    });
    renderOverlay();

    const input = await screen.findByRole("combobox");
    expect(input).toHaveValue("");
    expect(await screen.findByText("In folder")).toBeInTheDocument();
    expect(screen.getByText("projects")).toBeInTheDocument();
    expect(apiMock.searchScan).not.toHaveBeenCalled();

    fireEvent.change(input, { target: { value: "photo" } });
    await waitFor(() =>
      expect(apiMock.searchScan).toHaveBeenCalledWith(
        "scan-1",
        'in:"/fixture/projects" photo',
        80,
      ),
    );
    expect(useAppStore.getState().searchFolder).toBeNull();
  });

  it("searches the newest loaded scan when no scan page is open", async () => {
    useAppStore.setState({
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: null,
      searchFolder: null,
    });
    apiMock.historyList.mockResolvedValue([
      scanEntry("scan-new", false),
      scanEntry("scan-old", true),
    ]);
    renderOverlay();

    fireEvent.click(await screen.findByRole("button", { name: "Latest scan" }));
    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "photo" },
    });

    await waitFor(() =>
      expect(apiMock.searchScan).toHaveBeenCalledWith("scan-old", "photo", 80),
    );
  });

  it("keeps the no-scan state when no run is still loaded", async () => {
    useAppStore.setState({
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: null,
      searchFolder: null,
    });
    apiMock.historyList.mockResolvedValue([scanEntry("scan-old", false)]);
    renderOverlay();

    fireEvent.click(await screen.findByRole("button", { name: "This scan" }));
    expect(await screen.findByText("No scan is open")).toBeInTheDocument();
  });

  it("clears the folder scope from the panel", async () => {
    useAppStore.setState({
      searchSeed: "",
      searchSourceHint: "scan",
      searchFolder: "/fixture/projects",
    });
    renderOverlay();

    fireEvent.click(
      await screen.findByRole("button", { name: "Search the whole scan" }),
    );
    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "photo" },
    });

    await waitFor(() =>
      expect(apiMock.searchScan).toHaveBeenCalledWith("scan-1", "photo", 80),
    );
  });

  it("waits for two characters before searching", async () => {
    renderOverlay();

    const input = await screen.findByRole("combobox");
    expect(apiMock.searchScan).not.toHaveBeenCalled();

    fireEvent.change(input, { target: { value: "p" } });
    expect(
      await screen.findByText("Type at least two characters."),
    ).toBeInTheDocument();
    expect(apiMock.searchScan).not.toHaveBeenCalled();

    fireEvent.change(input, { target: { value: "ph" } });
    await waitFor(() =>
      expect(apiMock.searchScan).toHaveBeenCalledWith("scan-1", "ph", 80),
    );
  });

  it("drops the folder scope when switching to the global index", async () => {
    useAppStore.setState({
      searchSeed: "",
      searchSourceHint: "scan",
      searchFolder: "/fixture/projects",
    });
    renderOverlay();

    const input = await screen.findByRole("combobox");
    fireEvent.change(input, { target: { value: "photo" } });
    await waitFor(() =>
      expect(apiMock.searchScan).toHaveBeenCalledWith(
        "scan-1",
        'in:"/fixture/projects" photo',
        80,
      ),
    );

    fireEvent.click(screen.getByRole("button", { name: "All indexed files" }));
    await waitFor(() =>
      expect(apiMock.indexSearch).toHaveBeenCalledWith("photo", 80),
    );
  });

  it("reports a failed index refresh in the index area", async () => {
    apiMock.indexStatus.mockResolvedValue({
      state: "ready",
      totals: { files: 3 },
      built_at: new Date(Date.now() - 8 * 24 * 60 * 60 * 1000).toISOString(),
      roots: [{ display_path: "/Users/me/Documents" }],
      progress: null,
      error: null,
    });
    apiMock.indexBuild.mockRejectedValue(new Error("index busy"));
    useAppStore.setState({
      searchOpen: true,
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: null,
      searchFolder: null,
    });
    renderOverlay();

    fireEvent.click(
      await screen.findByRole("button", { name: "Refresh index" }),
    );

    const alert = await screen.findByRole("alert");
    expect(alert).toHaveTextContent("Something went wrong.");
    expect(alert).toHaveTextContent("index busy");
  });

  it("reports a failed open on the result's own line", async () => {
    useAppStore.setState({
      searchOpen: true,
      activeScanId: null,
      searchSeed: "",
      searchSourceHint: "index",
      searchFolder: null,
    });
    apiMock.indexSearch.mockResolvedValue({
      query: "photo",
      hits: [hit],
      total_matched: 1,
      took_ms: 1,
      truncated: false,
    });
    apiMock.openPath.mockRejectedValue(new Error("no app"));
    renderOverlay();

    fireEvent.change(await screen.findByRole("combobox"), {
      target: { value: "photo" },
    });
    fireEvent.click(await screen.findByText("photo.jpg"));

    const feedback = (await screen.findByRole("alert")).closest(
      ".row-feedback",
    );
    expect(feedback).not.toBeNull();
    expect(feedback).toHaveTextContent("That path no longer exists.");
    expect(feedback).toHaveTextContent("no app");
    expect(feedback?.previousElementSibling).toHaveClass("search-result");
  });

  it("navigates and executes command mode (>) items with Arrow keys and Enter", async () => {
    renderOverlay();

    const input = await screen.findByRole("combobox");
    fireEvent.change(input, { target: { value: ">" } });

    const options = await screen.findAllByRole("option");
    expect(options.length).toBeGreaterThan(1);
    expect(options[0]).toHaveAttribute("aria-selected", "true");
    expect(options[1]).toHaveAttribute("aria-selected", "false");

    fireEvent.keyDown(input, { key: "ArrowDown" });
    expect(options[0]).toHaveAttribute("aria-selected", "false");
    expect(options[1]).toHaveAttribute("aria-selected", "true");
    expect(input).toHaveAttribute("aria-activedescendant", options[1]!.id);

    fireEvent.keyDown(input, { key: "Enter" });
    expect(useAppStore.getState().searchOpen).toBe(false);
  });
});

describe("SearchOverlay in the quick search panel", () => {
  const indexHits = {
    query: "photo",
    hits: [hit],
    total_matched: 1,
    took_ms: 1,
    truncated: false,
  };

  beforeEach(() => {
    useAppStore.setState({ activeScanId: null, searchSourceHint: "index" });
    apiMock.indexSearch.mockResolvedValue(indexHits);
  });

  it("searches only the Dust Index", async () => {
    localStorage.setItem(
      "dustbunny.recentSearches",
      JSON.stringify([{ query: "photo", source: "scan" }]),
    );
    apiMock.historyList.mockResolvedValue([scanEntry("scan-9", true)]);
    renderOverlay({ panel: true, handoff: vi.fn() });

    fireEvent.click(await screen.findByRole("button", { name: "photo" }));

    expect(await screen.findByText("photo.jpg")).toBeInTheDocument();
    expect(apiMock.indexSearch).toHaveBeenCalled();
    expect(apiMock.searchScan).not.toHaveBeenCalled();
    expect(apiMock.historyList).not.toHaveBeenCalled();
    expect(screen.queryByRole("group")).not.toBeInTheDocument();
  });

  it("leaves out the quick action chips", async () => {
    renderOverlay({ panel: true, handoff: vi.fn() });

    expect(await screen.findByRole("combobox")).toBeInTheDocument();
    expect(
      screen.queryByRole("heading", { name: "Quick actions" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: "Cleanup" }),
    ).not.toBeInTheDocument();

    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "cleanup" },
    });
    expect(await screen.findByText("photo.jpg")).toBeInTheDocument();
    expect(
      screen.queryByRole("button", { name: /Cleanup/ }),
    ).not.toBeInTheDocument();
  });

  it("hands commands to the main window", async () => {
    const handoff = vi.fn();
    renderOverlay({ panel: true, handoff });

    fireEvent.change(await screen.findByRole("combobox"), {
      target: { value: ">cleanup" },
    });
    fireEvent.click(await screen.findByRole("option", { name: /Cleanup/ }));

    expect(handoff).toHaveBeenCalledWith({ kind: "navigate", to: "/cleanup" });
  });

  it("hands the index settings to the main window", async () => {
    const handoff = vi.fn();
    renderOverlay({ panel: true, handoff });

    fireEvent.click(
      await screen.findByRole("button", { name: /^Manage the index/ }),
    );

    expect(handoff).toHaveBeenCalledWith({
      kind: "settings",
      section: "index",
    });
  });

  it("opens an indexed file in place and closes", async () => {
    const handoff = vi.fn();
    renderOverlay({ panel: true, handoff });

    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "photo" },
    });
    fireEvent.click(await screen.findByText("photo.jpg"));

    await waitFor(() =>
      expect(apiMock.openPath).toHaveBeenCalledWith("/fixture/photo.jpg"),
    );
    await waitFor(() => expect(useAppStore.getState().searchOpen).toBe(false));
    expect(handoff).not.toHaveBeenCalled();
  });

  it("does not flash the no-index state while index status is still loading", async () => {
    let resolveStatus!: (value: unknown) => void;
    apiMock.indexStatus.mockReturnValue(
      new Promise((resolve) => {
        resolveStatus = resolve;
      }),
    );
    renderOverlay({ panel: true, handoff: vi.fn() });

    const input = await screen.findByRole("combobox");
    expect(input).toHaveAttribute(
      "placeholder",
      i18n.t("search.placeholderIndex"),
    );
    expect(screen.queryByText("Build index")).not.toBeInTheDocument();
    expect(
      screen.queryByText("Search beyond the current scan"),
    ).not.toBeInTheDocument();

    resolveStatus({
      state: "empty",
      totals: null,
      built_at: null,
      roots: [],
      progress: null,
      error: null,
    });

    expect(
      await screen.findByRole("button", { name: "Build index" }),
    ).toBeInTheDocument();
    expect(input).toHaveAttribute(
      "placeholder",
      i18n.t("search.placeholderNoIndex"),
    );
  });

  it("unmounts immediately when hidden so reopening never flashes previous results", async () => {
    const handoff = vi.fn();
    renderOverlay({ panel: true, handoff });

    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "photo" },
    });
    expect(await screen.findByText("photo.jpg")).toBeInTheDocument();

    fireEvent.click(screen.getByText("photo.jpg"));
    await waitFor(() => expect(useAppStore.getState().searchOpen).toBe(false));
    expect(screen.queryByText("photo.jpg")).not.toBeInTheDocument();
    expect(screen.queryByRole("combobox")).not.toBeInTheDocument();
  });

  it("ignores superseded search rejections when typing and backspacing", async () => {
    let rejectFirst!: (reason: unknown) => void;
    let calls = 0;
    apiMock.indexSearch.mockImplementation((query: string) => {
      calls += 1;
      if (calls === 1) {
        return new Promise((_resolve, reject) => {
          rejectFirst = reject;
        });
      }
      return Promise.resolve({
        query,
        hits: [{ ...hit, name: `${query}.txt` }],
        total_matched: 1,
        took_ms: 2,
        truncated: false,
      });
    });

    renderOverlay({ panel: true, handoff: vi.fn() });
    const input = await screen.findByRole("combobox");

    fireEvent.change(input, { target: { value: "wae" } });
    await waitFor(() =>
      expect(apiMock.indexSearch).toHaveBeenCalledWith("wae", 80),
    );

    fireEvent.change(input, { target: { value: "wael" } });
    await waitFor(() =>
      expect(apiMock.indexSearch).toHaveBeenCalledWith("wael", 80),
    );
    rejectFirst({
      code: "superseded",
      message: "a newer request replaced this one",
    });

    expect(await screen.findByText("wael.txt")).toBeInTheDocument();
    expect(
      screen.queryByText("a newer request replaced this one"),
    ).not.toBeInTheDocument();

    fireEvent.change(input, { target: { value: "wae" } });
    expect(await screen.findByText("wae.txt")).toBeInTheDocument();
    expect(
      screen.queryByText("a newer request replaced this one"),
    ).not.toBeInTheDocument();
  });

  it("keeps the main window's overlay open after opening a file", async () => {
    renderOverlay();
    expect(await screen.findByRole("group")).toBeInTheDocument();

    fireEvent.change(screen.getByRole("combobox"), {
      target: { value: "photo" },
    });
    fireEvent.click(await screen.findByText("photo.jpg"));

    await waitFor(() => expect(apiMock.openPath).toHaveBeenCalled());
    expect(useAppStore.getState().searchOpen).toBe(true);
  });
});
