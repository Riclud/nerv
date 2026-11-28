#!/usr/bin/env bash
# Startup time of "hello world": nerv against bun, node and qjs, whichever are installed.
# The runs are interleaved (one of each in turn, 200 rounds), so slow moments of the machine
# hit every runtime alike. hyperfine runs one command at a time and cannot do that, which is
# why it is not used. Needs bash 5 for EPOCHREALTIME: no process is started to read the clock.
set -euo pipefail

cd "$(dirname "$0")/.."

runs=${RUNS:-200}
tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

cargo build --release --quiet

labels=()
declare -A command_of

want() { # label, program, command line
  local label=$1 program=$2 line=$3

  if ! command -v "$program" >/dev/null 2>&1; then
    echo "skipping $label: $program is not installed" >&2

    return
  fi

  labels+=("$label")
  command_of[$label]=$line
}

want "nerv run hello.js" target/release/nerv "target/release/nerv run bench/hello.js"
want "nerv run hello.ts" target/release/nerv "target/release/nerv run bench/hello.ts"
want "bun hello.ts" bun "bun bench/hello.ts"
want "node hello.js" node "node bench/hello.js"
want "qjs hello.js" qjs "qjs bench/hello.js"

for label in "${labels[@]}"; do
  ${command_of[$label]} >/dev/null
done

for ((round = 0; round < runs; round++)); do
  for index in "${!labels[@]}"; do
    start=${EPOCHREALTIME/[.,]/}
    ${command_of[${labels[$index]}]} >/dev/null
    echo $((${EPOCHREALTIME/[.,]/} - start)) >>"$tmp/$index"
  done
done

printf '%-20s %10s %10s\n' command "median ms" "p10 ms"

for index in "${!labels[@]}"; do
  sort -n "$tmp/$index" | awk -v label="${labels[$index]}" '
    { us[NR] = $1 }
    END {
      median = NR % 2 ? us[(NR + 1) / 2] : (us[NR / 2] + us[NR / 2 + 1]) / 2
      p10 = us[int((NR - 1) * 0.1) + 1]
      printf "%-20s %10.2f %10.2f\n", label, median / 1000, p10 / 1000
    }'
done
