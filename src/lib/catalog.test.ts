import { describe, expect, it } from "vitest";
import { topFolders } from "./catalog";
import type { ScanCatalog } from "./types";

const catalog = (dirs: ScanCatalog["dirs"]): ScanCatalog => ({
  dirs,
  files: [],
  types: [],
});

const entry = (path: string, allocated: number) => ({ path, allocated });

describe("topFolders", () => {
  it("sorts by allocated bytes and keeps only the requested count", () => {
    const scan = catalog([
      entry("/small", 10),
      entry("/large", 100),
      entry("/medium", 50),
    ]);

    expect(topFolders(scan, 2)).toEqual([
      entry("/large", 100),
      entry("/medium", 50),
    ]);
  });

  it("drops folders with no allocated bytes", () => {
    const scan = catalog([
      entry("/empty", 0),
      entry("/full", 20),
      entry("/other", 5),
    ]);

    expect(topFolders(scan, 5)).toEqual([
      entry("/full", 20),
      entry("/other", 5),
    ]);
  });

  it("handles a missing catalog and a zero count", () => {
    expect(topFolders(null, 3)).toEqual([]);
    expect(topFolders(undefined, 3)).toEqual([]);
    expect(topFolders(catalog([entry("/a", 10)]), 0)).toEqual([]);
  });

  it("returns fewer entries than asked when the catalog is short", () => {
    expect(topFolders(catalog([entry("/a", 10)]), 3)).toEqual([
      entry("/a", 10),
    ]);
  });

  it("breaks ties by path and leaves the catalog order untouched", () => {
    const dirs = [entry("/b", 10), entry("/a", 10)];
    const scan = catalog(dirs);

    expect(topFolders(scan, 2)).toEqual([entry("/a", 10), entry("/b", 10)]);
    expect(scan.dirs).toEqual(dirs);
  });
});
