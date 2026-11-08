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
import type { SearchHit } from "@/lib/types";
import SearchOverlay from "./SearchOverlay";

const apiMock = vi.hoisted(() => ({
  indexStatus: vi.fn(),
  settingsGet: vi.fn(),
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

function renderOverlay() {
  const client = new QueryClient({
    defaultOptions: { queries: { retry: false } },
  });
  render(
    <QueryClientProvider client={client}>
      <MemoryRouter>
        <SearchOverlay />
      </MemoryRouter>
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
    progress: null,
    error: null,
  });
  apiMock.settingsGet.mockResolvedValue({ index_content: false });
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

  it("applies a seeded folder as a scope without putting it in the field", async () => {
    useAppStore.setState({
      searchSeed: "",
      searchSourceHint: "scan",
      searchFolder: "/fixture/projects",
    });
    renderOverlay();

    expect(await screen.findByRole("combobox")).toHaveValue("");
    await waitFor(() =>
      expect(apiMock.searchScan).toHaveBeenCalledWith(
        "scan-1",
        'in:"/fixture/projects"',
        80,
      ),
    );
    expect(useAppStore.getState().searchFolder).toBeNull();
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
});
