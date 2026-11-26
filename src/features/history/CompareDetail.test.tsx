import { fireEvent, render, screen, within } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import i18n from "@/i18n";
import type { ScanCatalog } from "@/lib/types";
import { GB, historyComparison, historyEntry } from "@/test/historyFixtures";
import CompareDetail from "./CompareDetail";

const downloads = (
  id: string,
  created_at: string,
  allocated: number,
  catalog: ScanCatalog | null,
) =>
  historyEntry({
    id,
    created_at,
    roots: ["/Users/me/Downloads"],
    allocated,
    catalog,
  });

const plain = (element: HTMLElement) =>
  (element.textContent ?? "").replace(/[\u2066\u2069]/g, "");

const renderComparison = (
  base: Parameters<typeof historyComparison>[0],
  target: Parameters<typeof historyComparison>[1],
) =>
  render(<CompareDetail data={historyComparison(base, target)} locale="en" />);

const earlier = downloads("run-1", "2026-10-28T12:00:00+00:00", 3 * GB, {
  dirs: [
    { path: "/Users/me/Downloads/Renders", allocated: 2 * GB },
    { path: "/Users/me/Downloads/Invoices", allocated: GB },
  ],
  files: [{ path: "/Users/me/Downloads/Renders/final.mov", allocated: 2 * GB }],
  types: [
    { file_type: "video", bytes: 2 * GB, files: 1 },
    { file_type: "document", bytes: GB, files: 1 },
  ],
});

const later = downloads("run-2", "2026-10-29T12:00:00+00:00", 4 * GB, {
  dirs: [
    { path: "/Users/me/Downloads/Archive", allocated: 2.5 * GB },
    { path: "/Users/me/Downloads/Renders", allocated: 0.5 * GB },
    { path: "/Users/me/Downloads/Invoices", allocated: GB },
  ],
  files: [
    { path: "/Users/me/Downloads/Archive/export.zip", allocated: 2.5 * GB },
    { path: "/Users/me/Downloads/Renders/final.mov", allocated: 0.5 * GB },
  ],
  types: [
    { file_type: "archive", bytes: 2.5 * GB, files: 1 },
    { file_type: "document", bytes: GB, files: 1 },
    { file_type: "video", bytes: 0.5 * GB, files: 1 },
  ],
});

describe("CompareDetail", () => {
  beforeEach(async () => {
    await i18n.changeLanguage("en");
  });

  it("sums the change up in one band of figures", () => {
    const { container } = renderComparison(earlier, later);

    const band = container.querySelector<HTMLElement>(".compare-summary");
    expect(band).not.toBeNull();
    const figure = (label: string) => {
      const term = within(band!)
        .getAllByRole("term")
        .find((item) => item.textContent === label);
      return term?.parentElement ?? null;
    };
    expect(
      within(band!)
        .getAllByRole("term")
        .map((term) => term.textContent),
    ).toEqual([
      "On disk",
      "Logical size",
      "Files",
      "Folders",
      "Scope completeness",
      "Coverage issues",
    ]);
    expect(plain(figure("On disk")!)).toContain("+1 GB");
    expect(plain(figure("On disk")!)).toContain("3 GB → 4 GB");
    expect(plain(figure("Logical size")!)).toContain("+1 GB");
    const folders = figure("Folders")!.querySelector("dd");
    expect(folders).toHaveTextContent("—");
    expect(folders).toHaveClass("is-muted");
    expect(figure("Coverage issues")!.querySelector("dd")).toHaveClass(
      "is-muted",
    );
    expect(screen.queryByText("Duration")).not.toBeInTheDocument();
  });

  it("names the folders and files whose bytes moved, biggest change first", () => {
    renderComparison(earlier, later);

    fireEvent.click(screen.getByRole("button", { name: /^Folders/ }));
    const folders = screen.getByRole("region", {
      name: "Folders that changed",
    });
    const folderRows = within(folders).getAllByRole("listitem");
    // Invoices kept its size, so it is not a row.
    expect(folderRows).toHaveLength(2);
    expect(plain(folderRows[0]!)).toContain("Archive");
    expect(plain(folderRows[0]!)).toContain("+2.5 GB");
    expect(plain(folderRows[0]!)).toContain("0 B → 2.5 GB");
    expect(plain(folderRows[1]!)).toContain("Renders");
    expect(plain(folderRows[1]!)).toContain("−1.5 GB");
    expect(plain(folderRows[1]!)).toContain("2 GB → 500 MB");

    fireEvent.click(screen.getByRole("button", { name: /^Files/ }));
    const files = screen.getByRole("region", { name: "Files that changed" });
    const fileRows = within(files).getAllByRole("listitem");
    expect(fileRows).toHaveLength(2);
    expect(plain(fileRows[0]!)).toContain("export.zip");
    expect(plain(fileRows[1]!)).toContain("final.mov");
  });

  it("groups the delta by file type", () => {
    renderComparison(earlier, later);

    fireEvent.click(screen.getByRole("button", { name: /^Types/ }));
    const types = screen.getByRole("region", { name: "By file type" });
    expect(plain(types)).toContain("Archives");
    expect(plain(types)).toContain("+2.5 GB");
    expect(plain(types)).toContain("Video");
    expect(plain(types)).toContain("−1.5 GB");
    // The type that did not move stays out of the ledger.
    expect(plain(types)).not.toContain("Documents");
  });

  it("shows the largest rows and counts the rest", () => {
    const many = downloads("run-2", "2026-10-29T12:00:00+00:00", 8 * GB, {
      dirs: Array.from({ length: 8 }, (_, index) => ({
        path: `/Users/me/Downloads/Item${index}`,
        allocated: (index + 1) * GB,
      })),
      files: [],
      types: [],
    });
    const empty = downloads("run-1", "2026-10-28T12:00:00+00:00", 0, {
      dirs: [],
      files: [],
      types: [],
    });
    renderComparison(empty, many);

    const folders = screen.getByRole("region", {
      name: "Folders that changed",
    });
    expect(within(folders).getAllByRole("listitem")).toHaveLength(6);

    fireEvent.click(
      within(folders).getByRole("button", { name: "Show 2 more" }),
    );
    expect(within(folders).getAllByRole("listitem")).toHaveLength(8);
    expect(
      within(folders).queryByRole("button", { name: "Show 2 more" }),
    ).not.toBeInTheDocument();
  });

  it("says why a run with no catalog has no detail", () => {
    renderComparison(
      downloads("run-1", "2026-10-28T12:00:00+00:00", 3 * GB, null),
      later,
    );

    expect(screen.getByText(/Only totals were recorded/)).toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "Folders that changed" }),
    ).not.toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "Files that changed" }),
    ).not.toBeInTheDocument();
  });

  it("does not call a run unchanged when only the types moved", () => {
    const before = downloads("run-1", "2026-10-28T12:00:00+00:00", GB, {
      dirs: [],
      files: [],
      types: [{ file_type: "video", bytes: GB, files: 1 }],
    });
    const after = downloads("run-2", "2026-10-29T12:00:00+00:00", GB, {
      dirs: [],
      files: [],
      types: [{ file_type: "image", bytes: GB, files: 1 }],
    });
    renderComparison(before, after);

    expect(
      screen.queryByText(/No changes found between these scans/),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("region", { name: "By file type" }),
    ).toBeInTheDocument();
  });

  it("opens on the first list with rows and offers only lists that have rows", () => {
    renderComparison(earlier, later);

    const group = screen.getByRole("group", { name: "Changes" });
    const tabs = within(group).getAllByRole("button");
    expect(tabs.map((tab) => plain(tab))).toEqual([
      "Files 2",
      "Folders 2",
      "Types 2",
    ]);
    expect(tabs[0]).toHaveAttribute("aria-pressed", "true");
    expect(
      screen.getByRole("region", { name: "Files that changed" }),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("region", { name: "Folders that changed" }),
    ).not.toBeInTheDocument();
  });

  it("skips the switch when one list has rows", () => {
    const before = downloads("run-1", "2026-10-28T12:00:00+00:00", GB, {
      dirs: [],
      files: [],
      types: [{ file_type: "video", bytes: GB, files: 1 }],
    });
    const after = downloads("run-2", "2026-10-29T12:00:00+00:00", GB, {
      dirs: [],
      files: [],
      types: [{ file_type: "image", bytes: GB, files: 1 }],
    });
    renderComparison(before, after);

    expect(
      screen.queryByRole("group", { name: "Changes" }),
    ).not.toBeInTheDocument();
    expect(
      screen.getByRole("region", { name: "By file type" }),
    ).toBeInTheDocument();
  });

  it("says so once when no list has rows", () => {
    const catalog = {
      dirs: [{ path: "/Users/me/Downloads/Renders", allocated: GB }],
      files: [],
      types: [{ file_type: "video" as const, bytes: GB, files: 1 }],
    };
    const { container } = renderComparison(
      downloads("run-1", "2026-10-28T12:00:00+00:00", GB, catalog),
      downloads("run-2", "2026-10-29T12:00:00+00:00", 2 * GB, catalog),
    );

    expect(
      screen.getByText("No folder, file, or type sizes changed."),
    ).toBeInTheDocument();
    expect(
      screen.queryByRole("group", { name: "Changes" }),
    ).not.toBeInTheDocument();
    expect(container.querySelector(".compare-changes")).toBeNull();
  });

  it("starts each list collapsed when switching", () => {
    const entries = Array.from({ length: 8 }, (_, index) => ({
      path: `/Users/me/Downloads/Item${index}`,
      allocated: (index + 1) * GB,
    }));
    renderComparison(
      downloads("run-1", "2026-10-28T12:00:00+00:00", 0, {
        dirs: [],
        files: [],
        types: [],
      }),
      downloads("run-2", "2026-10-29T12:00:00+00:00", 36 * GB, {
        dirs: entries,
        files: entries,
        types: [],
      }),
    );

    const files = screen.getByRole("region", { name: "Files that changed" });
    fireEvent.click(within(files).getByRole("button", { name: "Show 2 more" }));
    expect(within(files).getAllByRole("listitem")).toHaveLength(8);

    fireEvent.click(screen.getByRole("button", { name: /^Folders/ }));
    const folders = screen.getByRole("region", {
      name: "Folders that changed",
    });
    expect(within(folders).getAllByRole("listitem")).toHaveLength(6);
  });

  it("keeps a mismatch warning when nothing is listed", () => {
    const catalog = { dirs: [], files: [], types: [] };
    render(
      <CompareDetail
        data={{
          ...historyComparison(
            downloads("run-1", "2026-10-28T12:00:00+00:00", GB, catalog),
            downloads("run-2", "2026-10-29T12:00:00+00:00", 2 * GB, catalog),
          ),
          scope_mismatch: true,
        }}
        locale="en"
      />,
    );

    expect(
      screen.getByText("These scans measured different roots."),
    ).toBeInTheDocument();
  });

  it("opens a newly picked comparison on its own first list", () => {
    const typesOnly = historyComparison(
      downloads("run-3", "2026-10-30T12:00:00+00:00", GB, {
        dirs: [],
        files: [],
        types: [{ file_type: "video", bytes: GB, files: 1 }],
      }),
      downloads("run-4", "2026-10-31T12:00:00+00:00", GB, {
        dirs: [],
        files: [],
        types: [{ file_type: "image", bytes: GB, files: 1 }],
      }),
    );
    const { rerender } = render(<CompareDetail data={typesOnly} locale="en" />);
    rerender(
      <CompareDetail data={historyComparison(earlier, later)} locale="en" />,
    );
    fireEvent.click(screen.getByRole("button", { name: /^Types/ }));

    rerender(
      <CompareDetail
        data={{ ...historyComparison(earlier, later), target_id: "run-9" }}
        locale="en"
      />,
    );

    expect(screen.getByRole("button", { name: /^Files/ })).toHaveAttribute(
      "aria-pressed",
      "true",
    );
  });

  it("shows a rise in scope completeness as an improvement", () => {
    const comparison = historyComparison(earlier, later);
    const { container } = render(
      <CompareDetail
        data={{
          ...comparison,
          base_coverage: {
            ...comparison.base_coverage,
            scope_completeness: 0.8,
          },
        }}
        locale="en"
      />,
    );

    const term = within(
      container.querySelector<HTMLElement>(".compare-summary")!,
    )
      .getAllByRole("term")
      .find((item) => item.textContent === "Scope completeness");
    const value = term!.parentElement!.querySelector("dd span");
    expect(value).toHaveClass("shrink");
    expect(value).not.toHaveClass("growth");
  });

  it("keeps a mismatch warning when only totals were recorded", () => {
    render(
      <CompareDetail
        data={{
          ...historyComparison(
            downloads("run-1", "2026-10-28T12:00:00+00:00", GB, null),
            downloads("run-2", "2026-10-29T12:00:00+00:00", 2 * GB, null),
          ),
          scope_mismatch: true,
        }}
        locale="en"
      />,
    );

    expect(
      screen.getByText("These scans measured different roots."),
    ).toBeInTheDocument();
    expect(screen.getByText(/Only totals were recorded/)).toBeInTheDocument();
  });
});
