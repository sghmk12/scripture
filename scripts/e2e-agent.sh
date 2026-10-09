#!/usr/bin/env bash
# End-to-end check with a REAL agent (M3 exit): applies each pre-written spec change of
# examples/todo-service in a scratch repository, runs `scripture apply`, and reports
# whether verification passed. Requires `claude` (or set SCRIPTURE_RUNNER=command and an
# [agent.command] in the example config) and python3.
#
#   scripts/e2e-agent.sh [path/to/scripture]
set -uo pipefail
here="$(cd "$(dirname "$0")/.." && pwd)"
bin="${1:-$here/target/release/scripture}"
[ -x "$bin" ] || { echo "build first: cargo build --release -p scripture-cli" >&2; exit 2; }
results=()
pass=0
for patch in "$here"/examples/todo-service/changes/*.patch; do
  name="$(basename "$patch" .patch)"
  work="$(mktemp -d)"
  cp -R "$here/examples/todo-service/." "$work/"
  (
    cd "$work" || exit 1
    git init -q -b main && git add -A && git -c user.email=e2e@example.com -c user.name=e2e commit -qm baseline
    git apply "$patch" && git -c user.email=e2e@example.com -c user.name=e2e commit -qam "spec: $name"
    # Keep spend bounded.
    printf '\n[agent.claude]\nmax_budget_usd = 2.0\nmax_turns = 60\n' >> scripture/scripture.toml
    git -c user.email=e2e@example.com -c user.name=e2e commit -qam "e2e budget"
    "$bin" apply --yes --color never
  ) > "$work/e2e.log" 2>&1
  code=$?
  if [ $code -eq 0 ]; then pass=$((pass + 1)); results+=("PASS $name"); else results+=("FAIL($code) $name  ($work/e2e.log)"); fi
done
printf '%s\n' "${results[@]}"
echo "passed $pass of ${#results[@]}"
[ "$pass" -ge 3 ]
