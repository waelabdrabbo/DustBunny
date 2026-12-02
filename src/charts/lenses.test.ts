import { describe, expect, it } from "vitest";
import type { LayoutNode } from "@/lib/types";
import { chartSurface, contrastRatio } from "./colors";
import {
  ageBucket,
  ageColor,
  buildReclaimableIndex,
  dominantFileType,
  fileTypeColor,
  inferFileType,
  lensFill,
  lensLegend,
} from "./lenses";

function node(overrides: Partial<LayoutNode> = {}): LayoutNode {
  return {
    id: 1,
    name: "root",
    kind: "dir",
    size: 100,
    allocated: 100,
    mtime: 0,
    file_count: 1,
    dir_count: 0,
    flags: 0,
    is_dir: true,
    is_other: false,
    other_count: 0,
    children: [],
    ...overrides,
  };
}

describe("chart lenses", () => {
  it("classifies file extensions consistently", () => {
    expect(inferFileType("movie.mp4", false)).toBe("video");
    expect(inferFileType("photo.HEIC", false)).toBe("image");
    expect(inferFileType("main.tsx", false)).toBe("code");
    expect(inferFileType("backup.tar.gz", false)).toBe("archive");
    expect(inferFileType("folder.mp4", true)).toBe("dir");
    expect(inferFileType("README", false)).toBe("other");
  });

  it("buckets file age from fresh to ancient", () => {
    const now = 1_800_000_000;
    const day = 86_400;
    expect(ageBucket(now - 5 * day, now)).toBe("fresh");
    expect(ageBucket(now - 90 * day, now)).toBe("recent");
    expect(ageBucket(now - 240 * day, now)).toBe("aging");
    expect(ageBucket(now - 500 * day, now)).toBe("dusty");
    expect(ageBucket(now - 900 * day, now)).toBe("ancient");
  });

  it("infers dominant file type for nested folders", () => {
    const folder = node({
      id: 10,
      name: "media",
      is_dir: true,
      children: [
        node({
          id: 11,
          name: "clip.mp4",
          is_dir: false,
          kind: "file",
          allocated: 800,
        }),
        node({
          id: 12,
          name: "thumb.png",
          is_dir: false,
          kind: "file",
          allocated: 100,
        }),
      ],
    });
    expect(dominantFileType(folder)).toBe("video");
  });

  it("propagates reclaimable status up to ancestor folders", () => {
    const tree = node({
      id: 1,
      children: [
        node({
          id: 2,
          name: "project",
          children: [node({ id: 3, name: "target", allocated: 500 })],
        }),
        node({ id: 4, name: "docs", allocated: 200 }),
      ],
    });
    const index = buildReclaimableIndex(tree, new Set([3]));
    expect(index.direct.has(3)).toBe(true);
    expect(index.contains.has(2)).toBe(true);
    expect(index.contains.has(4)).toBe(false);
  });

  it.each(["dark", "light"] as const)(
    "keeps %s lens colours visibly separated from the chart surface",
    (theme) => {
      const surface = chartSurface(theme);
      for (const item of [
        ...lensLegend("age", theme),
        ...lensLegend("type", theme),
      ]) {
        expect(
          contrastRatio(item.color, surface),
          item.id,
        ).toBeGreaterThanOrEqual(2.8);
      }
      expect(ageColor("ancient", theme)).not.toBe(ageColor("fresh", theme));
      expect(fileTypeColor("video", theme)).not.toBe(
        fileTypeColor("code", theme),
      );
    },
  );

  it("returns distinct fills per lens for a regular file node", () => {
    const now = 1_800_000_000;
    const item = node({
      id: 9,
      name: "old-archive.zip",
      is_dir: false,
      kind: "file",
      mtime: now - 900 * 86_400,
    });
    const reclaimable = buildReclaimableIndex(item, new Set([9]));
    expect(
      lensFill(item, "age", 0, 0, ["#0bb8cd"], "dark", reclaimable, now),
    ).toBe(ageColor("ancient", "dark"));
    expect(
      lensFill(item, "type", 0, 0, ["#0bb8cd"], "dark", reclaimable, now),
    ).toBe(fileTypeColor("archive", "dark"));
    expect(
      lensFill(
        item,
        "reclaimable",
        0,
        0,
        ["#007aff"],
        "dark",
        reclaimable,
        now,
      ),
    ).toBe("#ff9500");
  });
});
