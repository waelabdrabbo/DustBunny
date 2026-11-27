import type { ChartLens, FileType, LayoutNode } from "@/lib/types";
import { chartBase, familyFill, neutralFill } from "./colors";

export type AgeBucket = "fresh" | "recent" | "aging" | "dusty" | "ancient";

const DAY_SECONDS = 86_400;

const AGE_PALETTE: Record<"dark" | "light", Record<AgeBucket, string>> = {
  dark: {
    fresh: "#1bc8dc",
    recent: "#4ba6d6",
    aging: "#8a99b4",
    dusty: "#e39b56",
    ancient: "#fe8343",
  },
  light: {
    fresh: "#087d8f",
    recent: "#2a699e",
    aging: "#5d6a7e",
    dusty: "#b35b20",
    ancient: "#c94b12",
  },
};

const FILE_TYPE_PALETTE: Record<
  "dark" | "light",
  Record<FileType | "dir", string>
> = {
  dark: {
    video: "#9a7cf0",
    image: "#24c1d4",
    audio: "#5fd3ae",
    code: "#66a6f5",
    document: "#5bb5a2",
    archive: "#e89c52",
    binary: "#e07b89",
    other: "#8492a6",
    dir: "#4d89bd",
  },
  light: {
    video: "#6247b8",
    image: "#087d8f",
    audio: "#0e7a5a",
    code: "#285fa8",
    document: "#197367",
    archive: "#b35c16",
    binary: "#a83d4f",
    other: "#5a6678",
    dir: "#2b6494",
  },
};

const RECLAIMABLE_PALETTE = {
  dark: {
    direct: "#fe8343",
    contains: "#1bc8dc",
    clean: "#36404e",
  },
  light: {
    direct: "#c94b12",
    contains: "#087d8f",
    clean: "#9aa5b5",
  },
} as const;

const EXTENSION_MAP: Record<string, FileType> = {
  jpg: "image",
  jpeg: "image",
  png: "image",
  gif: "image",
  bmp: "image",
  tif: "image",
  tiff: "image",
  heic: "image",
  heif: "image",
  webp: "image",
  avif: "image",
  svg: "image",
  ico: "image",
  raw: "image",
  dng: "image",
  cr2: "image",
  cr3: "image",
  nef: "image",
  arw: "image",
  raf: "image",
  orf: "image",
  rw2: "image",
  srw: "image",
  pef: "image",
  psd: "image",
  ai: "image",
  sketch: "image",
  mp4: "video",
  m4v: "video",
  mov: "video",
  avi: "video",
  mkv: "video",
  webm: "video",
  wmv: "video",
  flv: "video",
  mpg: "video",
  mpeg: "video",
  m2ts: "video",
  mts: "video",
  "3gp": "video",
  ogv: "video",
  mp3: "audio",
  wav: "audio",
  m4a: "audio",
  m4b: "audio",
  aac: "audio",
  flac: "audio",
  ogg: "audio",
  opus: "audio",
  aiff: "audio",
  aif: "audio",
  wma: "audio",
  alac: "audio",
  mid: "audio",
  midi: "audio",
  pdf: "document",
  doc: "document",
  docx: "document",
  xls: "document",
  xlsx: "document",
  ppt: "document",
  pptx: "document",
  txt: "document",
  md: "document",
  rtf: "document",
  csv: "document",
  tsv: "document",
  pages: "document",
  numbers: "document",
  key: "document",
  epub: "document",
  mobi: "document",
  odt: "document",
  ods: "document",
  odp: "document",
  zip: "archive",
  rar: "archive",
  "7z": "archive",
  tar: "archive",
  gz: "archive",
  bz2: "archive",
  xz: "archive",
  zst: "archive",
  tgz: "archive",
  tbz: "archive",
  txz: "archive",
  dmg: "archive",
  iso: "archive",
  pkg: "archive",
  deb: "archive",
  rpm: "archive",
  cab: "archive",
  js: "code",
  mjs: "code",
  cjs: "code",
  jsx: "code",
  ts: "code",
  tsx: "code",
  py: "code",
  pyc: "code",
  rs: "code",
  go: "code",
  java: "code",
  kt: "code",
  kts: "code",
  c: "code",
  cc: "code",
  cpp: "code",
  cxx: "code",
  h: "code",
  hpp: "code",
  rb: "code",
  php: "code",
  cs: "code",
  csx: "code",
  swift: "code",
  sql: "code",
  json: "code",
  json5: "code",
  yaml: "code",
  yml: "code",
  toml: "code",
  xml: "code",
  html: "code",
  htm: "code",
  css: "code",
  scss: "code",
  sass: "code",
  less: "code",
  sh: "code",
  bash: "code",
  zsh: "code",
  fish: "code",
  ps1: "code",
  bat: "code",
  lua: "code",
  pl: "code",
  jl: "code",
  dart: "code",
  vue: "code",
  svelte: "code",
  ipynb: "code",
  lock: "code",
  gradle: "code",
  exe: "binary",
  dll: "binary",
  so: "binary",
  dylib: "binary",
  a: "binary",
  lib: "binary",
  o: "binary",
  obj: "binary",
  bin: "binary",
  wasm: "binary",
  jar: "binary",
  class: "binary",
  appx: "binary",
  msi: "binary",
  apk: "binary",
  app: "binary",
  rlib: "binary",
  node: "binary",
};

export function inferFileType(name: string, isDir: boolean): FileType | "dir" {
  if (isDir) return "dir";
  const dot = name.lastIndexOf(".");
  if (dot <= 0 || dot === name.length - 1) return "other";
  const ext = name.slice(dot + 1).toLowerCase();
  return EXTENSION_MAP[ext] ?? "other";
}

export function ageBucket(
  mtime: number,
  nowSec = Math.floor(Date.now() / 1000),
): AgeBucket {
  if (!mtime || mtime <= 0) return "aging";
  const ageDays = Math.max(0, (nowSec - mtime) / DAY_SECONDS);
  if (ageDays < 30) return "fresh";
  if (ageDays < 180) return "recent";
  if (ageDays < 365) return "aging";
  if (ageDays < 730) return "dusty";
  return "ancient";
}

export function ageColor(bucket: AgeBucket, theme: string): string {
  return theme === "light"
    ? AGE_PALETTE.light[bucket]
    : AGE_PALETTE.dark[bucket];
}

export function fileTypeColor(
  fileType: FileType | "dir",
  theme: string,
): string {
  return theme === "light"
    ? FILE_TYPE_PALETTE.light[fileType]
    : FILE_TYPE_PALETTE.dark[fileType];
}

const FILE_TYPES: readonly FileType[] = [
  "video",
  "image",
  "audio",
  "code",
  "document",
  "archive",
  "binary",
  "other",
];

const FILE_TYPE_INDEX: Record<FileType, number> = {
  video: 0,
  image: 1,
  audio: 2,
  code: 3,
  document: 4,
  archive: 5,
  binary: 6,
  other: 7,
};

export type DominantTypeIndex = WeakMap<LayoutNode, FileType | "dir">;

export function buildDominantTypeIndex(
  focus: LayoutNode | undefined,
): DominantTypeIndex {
  const index: DominantTypeIndex = new WeakMap();
  if (!focus) return index;

  const walk = (node: LayoutNode): Float64Array | null => {
    if (!node.is_dir) {
      const kind = inferFileType(node.name, false);
      index.set(node, kind);
      if (kind === "dir") return null;
      const weights = new Float64Array(FILE_TYPES.length);
      weights[FILE_TYPE_INDEX[kind]] = Math.max(1, node.allocated);
      return weights;
    }
    if (!node.children || node.children.length === 0) {
      index.set(node, "dir");
      return null;
    }
    const weights = new Float64Array(FILE_TYPES.length);
    for (const child of node.children) {
      if (child.is_other || child.id < 0) continue;
      if (child.is_dir && (!child.children || child.children.length === 0)) {
        index.set(child, "dir");
        continue;
      }
      const childWeights = walk(child);
      if (!childWeights) continue;
      for (let i = 0; i < FILE_TYPES.length; i++) {
        weights[i] = (weights[i] ?? 0) + (childWeights[i] ?? 0);
      }
    }
    let best: FileType | "dir" = "dir";
    let bestBytes = 0;
    for (let i = 0; i < FILE_TYPES.length; i++) {
      const bytes = weights[i]!;
      if (bytes > bestBytes) {
        bestBytes = bytes;
        best = FILE_TYPES[i]!;
      }
    }
    index.set(node, best);
    return bestBytes > 0 ? weights : null;
  };

  walk(focus);
  return index;
}

export function dominantFileType(node: LayoutNode): FileType | "dir" {
  if (!node.is_dir) return inferFileType(node.name, false);
  if (!node.children || node.children.length === 0) return "dir";
  const weights = new Map<FileType, number>();
  const stack: LayoutNode[] = [...node.children];
  while (stack.length > 0) {
    const current = stack.pop()!;
    if (current.is_other || current.id < 0) continue;
    if (current.is_dir && current.children && current.children.length > 0) {
      for (const child of current.children) stack.push(child);
      continue;
    }
    const kind = inferFileType(current.name, current.is_dir);
    if (kind === "dir") continue;
    weights.set(
      kind,
      (weights.get(kind) ?? 0) + Math.max(1, current.allocated),
    );
  }
  let best: FileType | "dir" = "dir";
  let bestBytes = 0;
  for (const [kind, bytes] of weights) {
    if (bytes > bestBytes) {
      best = kind;
      bestBytes = bytes;
    }
  }
  return best;
}

export interface ReclaimableIndex {
  direct: Set<number>;
  contains: Set<number>;
}

export function buildReclaimableIndex(
  focus: LayoutNode | undefined,
  reclaimableIds: ReadonlySet<number>,
): ReclaimableIndex {
  const direct = new Set<number>();
  const contains = new Set<number>();
  if (!focus || reclaimableIds.size === 0) return { direct, contains };

  const walk = (node: LayoutNode): boolean => {
    const isDirect = reclaimableIds.has(node.id);
    if (isDirect) direct.add(node.id);
    let childHit = false;
    for (const child of node.children ?? []) {
      if (walk(child)) childHit = true;
    }
    if (!isDirect && childHit) contains.add(node.id);
    return isDirect || childHit;
  };
  walk(focus);
  return { direct, contains };
}

export function lensFill(
  node: LayoutNode,
  lens: ChartLens,
  branch: number,
  level: number,
  palette: readonly string[],
  theme: string,
  reclaimable: ReclaimableIndex,
  nowSec: number,
  dominantTypes?: DominantTypeIndex,
): string {
  if (node.id < 0 && !node.is_other) return neutralFill(theme, "hidden");
  if (node.is_other || branch < 0) return neutralFill(theme, "other");

  if (lens === "structure") {
    const base = chartBase(node, branch, palette, theme);
    return familyFill(base, level, theme);
  }

  if (lens === "age") {
    return ageColor(ageBucket(node.mtime, nowSec), theme);
  }

  if (lens === "type") {
    const kind = dominantTypes?.get(node) ?? dominantFileType(node);
    return fileTypeColor(kind, theme);
  }

  const tones =
    theme === "light" ? RECLAIMABLE_PALETTE.light : RECLAIMABLE_PALETTE.dark;
  if (reclaimable.direct.has(node.id)) return tones.direct;
  if (reclaimable.contains.has(node.id)) return tones.contains;
  return tones.clean;
}

export interface LensLegendItem {
  id: string;
  labelKey: string;
  color: string;
  hatched?: boolean;
}

export function lensLegend(
  lens: ChartLens,
  theme: string,
): readonly LensLegendItem[] {
  if (lens === "age") {
    return [
      {
        id: "fresh",
        labelKey: "chart.ageFresh",
        color: ageColor("fresh", theme),
      },
      {
        id: "recent",
        labelKey: "chart.ageRecent",
        color: ageColor("recent", theme),
      },
      {
        id: "aging",
        labelKey: "chart.ageAging",
        color: ageColor("aging", theme),
      },
      {
        id: "dusty",
        labelKey: "chart.ageDusty",
        color: ageColor("dusty", theme),
      },
      {
        id: "ancient",
        labelKey: "chart.ageAncient",
        color: ageColor("ancient", theme),
      },
    ];
  }
  if (lens === "type") {
    const types: FileType[] = [
      "video",
      "image",
      "audio",
      "code",
      "document",
      "archive",
      "binary",
      "other",
    ];
    return types.map((kind) => ({
      id: kind,
      labelKey: `types.${kind}`,
      color: fileTypeColor(kind, theme),
    }));
  }
  if (lens === "reclaimable") {
    const tones =
      theme === "light" ? RECLAIMABLE_PALETTE.light : RECLAIMABLE_PALETTE.dark;
    return [
      {
        id: "direct",
        labelKey: "chart.reclaimableMatch",
        color: tones.direct,
        hatched: true,
      },
      {
        id: "contains",
        labelKey: "chart.reclaimableFolder",
        color: tones.contains,
      },
      {
        id: "clean",
        labelKey: "chart.reclaimableKeep",
        color: tones.clean,
      },
    ];
  }
  return [];
}
