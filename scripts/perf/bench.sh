#!/usr/bin/env bash
# End-to-end timing for the paths the performance audit measured: scan with and
# without a saved tree, broad and narrow search, index build and index search.
#
#   scripts/perf/bench.sh                     # run and print the table
#   scripts/perf/bench.sh --save-baseline     # record scripts/perf/baseline.json
#   scripts/perf/bench.sh --compare           # diff against that baseline
#   scripts/perf/bench.sh --files 144020 --dirs 1322
#
# Each case records wall time, user and system CPU, and peak RSS. The CLI is a
# release build because the audit's numbers are release-profile.

set -euo pipefail

ROOT=$(cd "$(dirname "$0")/../.." && pwd)
cd "$ROOT"

FILES=20000
DIRS=400
TOLERANCE=10
MODE="print"
KEEP=""
BASELINE="$ROOT/scripts/perf/baseline.json"
OUT="$ROOT/scripts/perf/results/$(date -u +%Y%m%dT%H%M%SZ).json"

while [[ $# -gt 0 ]]; do
  case "$1" in
    --files) FILES="$2"; shift 2 ;;
    --dirs) DIRS="$2"; shift 2 ;;
    --tolerance) TOLERANCE="$2"; shift 2 ;;
    --compare) MODE="compare"; shift ;;
    --save-baseline) MODE="save"; shift ;;
    --baseline) BASELINE="$2"; shift 2 ;;
    --out) OUT="$2"; shift 2 ;;
    --keep) KEEP=1; shift ;;
    --no-build) NO_BUILD=1; shift ;;
    -h|--help) sed -n '2,13p' "$0"; exit 0 ;;
    *) echo "unknown argument: $1" >&2; exit 2 ;;
  esac
done

export CARGO_HOME="${CARGO_HOME:-$ROOT/.cargo-home}"
export PATH="$HOME/.cargo/bin:$PATH"

DATA_DIR=$(mktemp -d /tmp/dustbunny-perf-data.XXXXXX)
FIXTURE=$(mktemp -d /tmp/dustbunny-perf-fixture.XXXXXX)
RAW_DIR=$(mktemp -d /tmp/dustbunny-perf-raw.XXXXXX)
cleanup() {
  rm -rf "$RAW_DIR"
  [[ -n "$KEEP" ]] || rm -rf "$FIXTURE"
  rm -rf "$DATA_DIR"
}
trap cleanup EXIT

echo "fixture: $FILES files in $DIRS directories" >&2
python3 - "$FIXTURE" "$FILES" "$DIRS" <<'PY'
import os, random, sys

root, files, dirs = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
random.seed(7)
words = ["report", "archive", "project", "framework", "photo", "video", "dataset", "backup", "cache", "notes"]
exts = ["pdf", "jpg", "rs", "zip", "txt", "mkv", "log", "png"]
per_dir = max(1, files // dirs)
made = 0
for d in range(dirs):
    path = os.path.join(root, f"group-{d:04d}", f"sub-{d % 37:02d}")
    os.makedirs(path, exist_ok=True)
    for f in range(per_dir):
        name = f"{words[(d + f) % len(words)]}-{d:04d}-{f:05d}.{exts[(d * 7 + f) % len(exts)]}"
        size = random.randrange(0, 64 * 1024)
        with open(os.path.join(path, name), "wb") as handle:
            handle.write(os.urandom(size))
        made += 1
print(f"wrote {made} files", file=sys.stderr)
PY

if [[ -z "${NO_BUILD:-}" ]]; then
  echo "building release CLI" >&2
  cargo build --release -p dustbunny-cli
fi
CLI="$ROOT/target/release/dustbunny-cli"
[[ -x "$CLI" ]] || { echo "missing $CLI (pass --no-build only after a release build)" >&2; exit 1; }

measure() {
  local name="$1"
  shift
  local stderr_file="$RAW_DIR/$name.err"
  set +e
  DUSTBUNNY_DATA_DIR="$DATA_DIR" /usr/bin/time -l "$@" >/dev/null 2>"$stderr_file"
  local status=$?
  set -e
  if [[ $status -ne 0 ]]; then
    echo "case $name failed with exit $status" >&2
    tail -5 "$stderr_file" >&2
    exit 1
  fi
}

echo "measuring" >&2
measure scan-save "$CLI" scan "$FIXTURE" --no-progress --top 0 --json
measure scan-warm "$CLI" scan "$FIXTURE" --no-progress --top 0 --json
measure search-broad "$CLI" search a --source scan --scan latest --limit 20 --json
measure search-narrow "$CLI" search framework --source scan --scan latest --limit 20 --json
measure index-build "$CLI" index build "$FIXTURE" --no-progress --json
measure index-search "$CLI" search a --source index --limit 20 --json
measure index-search-warm "$CLI" search a --source index --limit 20 --json

mkdir -p "$(dirname "$OUT")" "$(dirname "$BASELINE")"
python3 - "$RAW_DIR" "$OUT" <<'PY'
import json, os, re, sys

raw_dir, out = sys.argv[1], sys.argv[2]
time_re = re.compile(r"([\d.]+)\s+real\s+([\d.]+)\s+user\s+([\d.]+)\s+sys")
rss_re = re.compile(r"(\d+)\s+maximum resident set size")
cases = {}
for name in sorted(os.listdir(raw_dir)):
    if not name.endswith(".err"):
        continue
    text = open(os.path.join(raw_dir, name), errors="replace").read()
    timing = time_re.search(text)
    rss = rss_re.search(text)
    if not timing or not rss:
        continue
    cases[name[:-4]] = {
        "wall_ms": round(float(timing.group(1)) * 1000, 1),
        "user_ms": round(float(timing.group(2)) * 1000, 1),
        "sys_ms": round(float(timing.group(3)) * 1000, 1),
        "peak_rss_mb": round(int(rss.group(1)) / (1024 * 1024), 1),
    }
with open(out, "w") as handle:
    json.dump(cases, handle, indent=2, sort_keys=True)
    handle.write("\n")
print(f"wrote {out}")
for name, case in cases.items():
    print(f"  {name:<20} {case['wall_ms']:>9.1f} ms  {case['peak_rss_mb']:>7.1f} MB")
PY

if [[ "$MODE" == "save" ]]; then
  cp "$OUT" "$BASELINE"
  echo "baseline updated: $BASELINE" >&2
elif [[ "$MODE" == "compare" ]]; then
  python3 - "$BASELINE" "$OUT" "$TOLERANCE" <<'PY'
import json, sys

baseline_path, current_path, tolerance = sys.argv[1], sys.argv[2], float(sys.argv[3])
baseline = json.load(open(baseline_path))
current = json.load(open(current_path))
failed = False
for name, now in sorted(current.items()):
    before = baseline.get(name)
    if not before:
        print(f"  {name:<20} new")
        continue
    for metric in ("wall_ms", "peak_rss_mb"):
        limit = before[metric] * (1 + tolerance / 100)
        flag = "FAIL" if now[metric] > limit else "ok"
        if flag == "FAIL":
            failed = True
        print(
            f"  {name:<20} {metric:<10} {before[metric]:>9.1f} -> {now[metric]:>9.1f}"
            f"  ({tolerance:.0f}% guard) {flag}"
        )
sys.exit(1 if failed else 0)
PY
fi
