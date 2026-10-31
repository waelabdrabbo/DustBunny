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

  it("names the folders and files whose bytes moved, biggest change first", () => {
    renderComparison(earlier, later);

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
    expect(plain(folderRows[1]!)).toContain("2 GB → 512 MB");

    const files = screen.getByRole("region", { name: "Files that changed" });
    const fileRows = within(files).getAllByRole("listitem");
    expect(fileRows).toHaveLength(2);
    expect(plain(fileRows[0]!)).toContain("export.zip");
    expect(plain(fileRows[1]!)).toContain("final.mov");
  });

  it("groups the delta by file type", () => {
    renderComparison(earlier, later);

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
});
