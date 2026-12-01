#!/usr/bin/env bash
# The CI of a library, as docs/toa-commands.md 7 item 11 gives it: run in a clone of the library
# with its whole history (not shallow), BASE the head of the publication branch now, HEAD the
# commit to be merged. TOA is the core toa; RULES, when set, a rules table (6). An example: a
# platform changes it to its own CI. On Linux in production; the tests of toa run it on Windows too,
# where file modes and links are read from git's listing anyway.
#
# Every commit the move of the branch adds is checked against the one before it along first
# parents, and the new head once more against the base (standard 1.6, 6.4). When the publication
# branch is pushed for the first time, BASE is empty or all zeros, as a push event gives it: the
# previous head of the first commit is then the empty tree, and everything in it is new (6.4).
# A missing standard type tool or required rnl makes the check fail. A missing custom type tool
# remains unchecked. TOOL_TIMEOUT optionally supplies the per-tool timeout in seconds.
set -euo pipefail
export LC_ALL=C GIT_LFS_SKIP_SMUDGE=1
# git 2.25 or later, by what this script asks of it: rev-parse --show-object-format came with
# 2.25 (the rest is older); an older one would stop with an error of its own, which does not say
# why. toa itself needs 2.25 for this check too (its MIN_OBJECT_FORMAT)
GV=$(git --version | sed -n 's/^git version \([0-9][0-9]*\)\.\([0-9][0-9]*\).*/\1 \2/p')
read -r GMAJ GMIN <<<"${GV:-0 0}"
if [ "$GMAJ" -lt 2 ] || { [ "$GMAJ" -eq 2 ] && [ "$GMIN" -lt 25 ]; }; then
  echo "git $(git --version | sed 's/^git version //') is too old: this script needs git 2.25 or later" >&2
  exit 1
fi
: "${BASE?}" "${HEAD:?}"
TOA=${TOA:-toa}
PYTHON=${PYTHON:-python3}
if ! "$PYTHON" -c "import json" >/dev/null 2>&1; then
  PYTHON=python
fi
tool_options=()
if [ -n "${TOOL_TIMEOUT:-}" ]; then
  tool_options+=(--tool-timeout "$TOOL_TIMEOUT")
fi
case $BASE in
  '' | *[!0]*) ;;
  *) BASE= ;;   # all zeros: the first push
esac
HEAD=$(git rev-parse --verify "$HEAD^{commit}")
test "$(git rev-parse --show-object-format)" = sha1   # the repository is SHA-1 (item 1)
if [ -n "$BASE" ]; then
  BASE=$(git rev-parse --verify "$BASE^{commit}")
  # the base is on the chain of first parents of the new head, not only an ancestor (item 1)
  CHAIN=$(git rev-list --first-parent "$HEAD")
  case $'\n'"$CHAIN"$'\n' in
    *$'\n'"$BASE"$'\n'*) ;;
    *) echo "BASE is not on the first-parent chain of HEAD" >&2; exit 1 ;;
  esac
fi
W=$(mktemp -d)
cleanup() {
  git worktree remove --force "$W/base" 2>/dev/null || true
  git worktree remove --force "$W/head" 2>/dev/null || true
  rm -rf "$W"
  git worktree prune 2>/dev/null || true
}
# also when the CI stops the job: a signal ends the script through its exit, which cleans up
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

# check commit $2 against commit $1, the previous head; against the empty tree when $1 is empty
# (6.4)
check() {
  # the listing before any checkout: files only 100644; no executables, links or submodules (item 1)
  git -c core.quotePath=false ls-tree -r "$2" |
    awk '$1 != "100644" { print "mode " $1 ": " $0; bad = 1 } END { exit bad }' >&2
  # the tree git stores for each object directory is the hash in its name; names by 2.1 (item 2)
  git -c core.quotePath=false ls-tree -r -d "$2" | awk -F '\t' '
    { id = substr($1, length($1) - 39); n = $2; sub(/.*\//, "", n)
      i = index(n, "_"); p = substr(n, 1, i - 1); h = substr(n, i + 1) }
    i >= 3 && i <= 9 && p ~ /^[a-z][a-z0-9]*$/ && length(h) == 40 && h ~ /^[0-9a-f]+$/ && h != id {
      print "tree differs from its name: " $2; bad = 1 }
    END { exit bad }' >&2
  if [ -n "$1" ]; then
    git -c core.autocrlf=false worktree add -q --detach "$W/base" "$1"
  else
    mkdir "$W/base"
  fi
  git -c core.autocrlf=false worktree add -q --detach "$W/head" "$2"
  local code=0
  "$TOA" ${tool_options[@]+"${tool_options[@]}"} --json check "$W/head" --base "$W/base" --types ${RULES:+--rules "$RULES"} >"$W/check.jsonl" || code=$?
  cat "$W/check.jsonl"
  if [ "$code" -ne 0 ]; then
    exit "$code"
  fi
  tail -n 1 "$W/check.jsonl" | "$PYTHON" -c '
import json, sys
result = json.load(sys.stdin)
if result.get("kind") != "result" or result.get("status") != "done" or not isinstance(result.get("missing_tools"), list):
    sys.exit("the check did not produce a complete result")
if result["missing_tools"]:
    sys.exit("the check is not whole: missing " + ", ".join(result["missing_tools"]))
'
  if [ -n "$1" ]; then
    git worktree remove --force "$W/base"
  else
    rm -rf "$W/base"
  fi
  git worktree remove --force "$W/head"
}

P=$BASE
N=0
for C in $(git rev-list --first-parent --reverse ${BASE:+"$BASE.."}"$HEAD"); do
  check "$P" "$C"
  P=$C
  N=$((N + 1))
done
# the new head once more against the base: an object removed in one commit and added back in
# another cannot change what was published (items 7 and 8)
if [ "$N" -gt 1 ]; then
  check "$BASE" "$HEAD"
fi
