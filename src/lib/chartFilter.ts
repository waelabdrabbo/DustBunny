import type { ChartMetric, LayoutNode, ScanFilterClause } from "./types";

export interface FilterClause {
  negated: boolean;
  kind: "glob" | "size" | "age";
  pattern?: RegExp;
  /** The glob as typed, without its negation prefix. */
  source?: string;
  op?: ">" | ">=" | "<" | "<=";
  value?: number;
}

export interface ParsedChartFilter {
  raw: string;
  clauses: FilterClause[];
}

export interface FilteredLayoutResult {
  node: LayoutNode;
  matchedCount: number;
  active: boolean;
}

/** How long typing pauses before a filter walks the folder again. */
export const FILTER_SETTLE_MS = 180;

const SIZE_RE =
  /^([<>]=?)(\d+(?:\.\d+)?)\s*(b|kb|kib|k|mb|mib|m|gb|gib|g|tb|tib|t)?$/i;
const AGE_RE = /^([<>]=?)(\d+(?:\.\d+)?)\s*(m|min|h|hr|d|w|mo|y)$/i;

const SIZE_MULTIPLIERS: Record<string, number> = {
  b: 1,
  k: 1024,
  kb: 1024,
  kib: 1024,
  m: 1024 ** 2,
  mb: 1024 ** 2,
  mib: 1024 ** 2,
  g: 1024 ** 3,
  gb: 1024 ** 3,
  gib: 1024 ** 3,
  t: 1024 ** 4,
  tb: 1024 ** 4,
  tib: 1024 ** 4,
};

const AGE_SECONDS: Record<string, number> = {
  m: 60,
  min: 60,
  h: 3600,
  hr: 3600,
  d: 86_400,
  w: 86_400 * 7,
  mo: 86_400 * 30,
  y: 86_400 * 365,
};

function globToRegExp(glob: string): RegExp {
  const hasWildcard = glob.includes("*") || glob.includes("?");
  const escaped = glob.replace(/[.+^${}()|[\]\\]/g, "\\$&");
  const source = escaped.replace(/\*/g, ".*").replace(/\?/g, ".");
  return new RegExp(hasWildcard ? `^${source}$` : source, "i");
}

function compareNumber(
  actual: number,
  op: ">" | ">=" | "<" | "<=",
  target: number,
): boolean {
  switch (op) {
    case ">":
      return actual > target;
    case ">=":
      return actual >= target;
    case "<":
      return actual < target;
    case "<=":
      return actual <= target;
  }
}

export function parseChartFilter(expression: string): ParsedChartFilter {
  const tokens = expression.trim().split(/\s+/).filter(Boolean);
  const clauses: FilterClause[] = [];

  for (const rawToken of tokens) {
    let negated = false;
    let token = rawToken;
    if ((token.startsWith("!") || token.startsWith("-")) && token.length > 1) {
      negated = true;
      token = token.slice(1);
    }

    const ageMatch = AGE_RE.exec(token);
    if (ageMatch) {
      const op = ageMatch[1] as ">" | ">=" | "<" | "<=";
      const amount = Number(ageMatch[2]);
      const unit = ageMatch[3]!.toLowerCase();
      const mult = AGE_SECONDS[unit];
      if (Number.isFinite(amount) && mult !== undefined) {
        clauses.push({
          negated,
          kind: "age",
          op,
          value: amount * mult,
        });
        continue;
      }
    }

    const sizeMatch = SIZE_RE.exec(token);
    if (
      sizeMatch &&
      (sizeMatch[3] !== undefined || Number(sizeMatch[2]) >= 0)
    ) {
      const op = sizeMatch[1] as ">" | ">=" | "<" | "<=";
      const amount = Number(sizeMatch[2]);
      const unit = (sizeMatch[3] ?? "b").toLowerCase();
      const mult = SIZE_MULTIPLIERS[unit];
      if (Number.isFinite(amount) && mult !== undefined) {
        clauses.push({
          negated,
          kind: "size",
          op,
          value: amount * mult,
        });
        continue;
      }
    }

    clauses.push({
      negated,
      kind: "glob",
      pattern: globToRegExp(token),
      source: token,
    });
  }

  return { raw: expression, clauses };
}

function matchesClause(
  node: LayoutNode,
  clause: FilterClause,
  metric: ChartMetric,
  nowSec: number,
): boolean {
  let matched = false;
  switch (clause.kind) {
    case "glob":
      matched = clause.pattern ? clause.pattern.test(node.name) : true;
      break;
    case "size": {
      const bytes = metric === "logical" ? node.size : node.allocated;
      matched =
        clause.op !== undefined && clause.value !== undefined
          ? compareNumber(bytes, clause.op, clause.value)
          : true;
      break;
    }
    case "age": {
      if (node.mtime <= 0) {
        matched = false;
      } else {
        const ageSec = Math.max(0, nowSec - node.mtime);
        matched =
          clause.op !== undefined && clause.value !== undefined
            ? compareNumber(ageSec, clause.op, clause.value)
            : true;
      }
      break;
    }
  }
  return clause.negated ? !matched : matched;
}

function matchesAllClauses(
  node: LayoutNode,
  clauses: FilterClause[],
  metric: ChartMetric,
  nowSec: number,
): boolean {
  return clauses.every((clause) => matchesClause(node, clause, metric, nowSec));
}

function isNegatedDirExcluded(
  node: LayoutNode,
  clauses: FilterClause[],
): boolean {
  return clauses.some(
    (clause) =>
      clause.negated &&
      clause.kind === "glob" &&
      clause.pattern !== undefined &&
      clause.pattern.test(node.name),
  );
}

export function filterLayoutTree(
  root: LayoutNode,
  expression: string,
  metric: ChartMetric,
  nowSec = Math.floor(Date.now() / 1000),
): FilteredLayoutResult {
  const parsed = parseChartFilter(expression);
  if (parsed.clauses.length === 0) {
    return { node: root, matchedCount: 0, active: false };
  }

  let matchedCount = 0;

  function visit(node: LayoutNode, isRoot: boolean): LayoutNode | null {
    if (!isRoot && node.is_other) {
      return null;
    }
    if (!isRoot && node.is_dir && isNegatedDirExcluded(node, parsed.clauses)) {
      return null;
    }

    if (node.is_dir && node.children.length > 0) {
      const keptChildren: LayoutNode[] = [];
      let allocated = 0;
      let size = 0;
      let fileCount = 0;
      let dirCount = 0;
      for (const child of node.children) {
        const filtered = visit(child, false);
        if (filtered) {
          keptChildren.push(filtered);
          allocated += filtered.allocated;
          size += filtered.size;
          fileCount += filtered.is_dir ? filtered.file_count : 1;
          dirCount += filtered.is_dir ? filtered.dir_count + 1 : 0;
        }
      }
      if (keptChildren.length > 0) {
        return {
          ...node,
          allocated,
          size,
          file_count: fileCount,
          dir_count: dirCount,
          children: keptChildren,
        };
      }
      if (!isRoot && matchesAllClauses(node, parsed.clauses, metric, nowSec)) {
        matchedCount += 1;
        return { ...node, children: [] };
      }
      return isRoot
        ? {
            ...node,
            allocated: 0,
            size: 0,
            file_count: 0,
            dir_count: 0,
            children: [],
          }
        : null;
    }

    if (isRoot) {
      return node;
    }
    if (matchesAllClauses(node, parsed.clauses, metric, nowSec)) {
      matchedCount += 1;
      return node;
    }
    return null;
  }

  const filteredRoot = visit(root, true) ?? {
    ...root,
    allocated: 0,
    size: 0,
    file_count: 0,
    dir_count: 0,
    children: [],
  };

  return {
    node: filteredRoot,
    matchedCount,
    active: true,
  };
}

/** The parsed filter in the form the backend's subtree filter takes. */
export function toScanFilterClauses(expression: string): ScanFilterClause[] {
  return parseChartFilter(expression).clauses.flatMap(
    (clause): ScanFilterClause[] => {
      if (clause.kind === "glob") {
        return clause.source
          ? [{ kind: "glob", negated: clause.negated, pattern: clause.source }]
          : [];
      }
      if (clause.op === undefined || clause.value === undefined) return [];
      return clause.kind === "size"
        ? [
            {
              kind: "size",
              negated: clause.negated,
              op: clause.op,
              bytes: Math.round(clause.value),
            },
          ]
        : [
            {
              kind: "age",
              negated: clause.negated,
              op: clause.op,
              seconds: Math.round(clause.value),
            },
          ];
    },
  );
}
