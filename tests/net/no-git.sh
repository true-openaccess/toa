#!/usr/bin/env bash
# toa on a machine without git (docs/lines/tools.md 9.5): the built-in git stands in.
# Usage: no-git.sh PATH-TO-TOA LIBRARIES-DIR, where LIBRARIES-DIR holds the example libraries
# built with git beforehand (TOA_EXAMPLES_OUT). Run it after git has been made unavailable.
set -euo pipefail

TOA=$(cd "$(dirname "$1")" && pwd)/$(basename "$1")
LIBS=$2
fail() { echo "FAIL: $*" >&2; exit 1; }

if command -v git >/dev/null; then fail "git is still installed: $(command -v git)"; fi

# reading libraries reads no git: the check of each, and the index
for l in official lee alice official-chen; do
  (cd "$LIBS/$l" && "$TOA" check .) || fail "toa check in $l"
done
(cd "$LIBS" && "$TOA" index --offline -o "$LIBS/index-no-git") || fail "toa index"
grep -q '"valid": 12' "$LIBS/index-no-git/index.json" || fail "the index does not have 12 valid objects"

# --git says which git downloads (docs/toa-commands.md 2.1): what downloads nothing, as the index
# offline, needs no git whatever it says; a download asked of the system git is not made, exit 1
(cd "$LIBS" && "$TOA" --git=system index --offline -o "$LIBS/index-system") || fail "toa --git=system index --offline"
N=doc_0123456789abcdef0123456789abcdef01234567
printf '{"toa": "source/2"}\n{"object": "%s", "sources": [{"git": "https://127.0.0.1:9/none.git", "path": "doc/%s"}]}\n' \
  "$N" "$N" > "$LIBS/system.source.jsonl"
set +e
(cd "$LIBS" && "$TOA" --git=system fetch "$N" --workspace "$LIBS/system.source.jsonl" --out "$LIBS/out-system" 2>"$LIBS/fetch.err")
code=$?
set -e
[ $code = 1 ] || { cat "$LIBS/fetch.err"; fail "a download with --git=system without git gave exit code $code, not 1"; }
grep -q "git is not installed" "$LIBS/fetch.err" || { cat "$LIBS/fetch.err"; fail "a download with --git=system did not say git is not installed"; }

# sealing in a repository needs the installed git for the second computation (7.1 step 3.4):
# it stops; outside a repository the files are hashed, and the second computation is said not made
mkdir -p "$LIBS/official/doc/n/doc_draft-n"
printf 'toa: 1\ntype: doc\ntitle: \"N\"\nlicense: CC0-1.0\n' > "$LIBS/official/doc/n/doc_draft-n/toa.yaml"
printf 'hello\n' > "$LIBS/official/doc/n/doc_draft-n/README.md"
set +e
(cd "$LIBS/official" && "$TOA" --json seal doc/n >"$LIBS/seal.out" 2>/dev/null)
code=$?
set -e
[ $code = 1 ] && grep -q E_SEAL_NO_GIT "$LIBS/seal.out" || { cat "$LIBS/seal.out"; fail "sealing in a repository without git did not stop"; }
OUT=$(mktemp -d)
cleanup() {
  if (( $? == 0 )); then
    rm -rf -- "$OUT"
  else
    printf 'Test scratch retained at %s\n' "$OUT" >&2
  fi
}
trap cleanup EXIT
cp -r "$LIBS/official/doc/n/doc_draft-n" "$OUT/"
(cd "$OUT" && "$TOA" --json seal ./ >"$LIBS/seal.out") || { cat "$LIBS/seal.out"; fail "toa seal outside a repository"; }
grep -q "second computation" "$LIBS/seal.out" || fail "sealing did not say the second computation was not made"

# copying a draft out needs no git: from the directory, and by name as toa fetch finds it
D=$(cd "$OUT" && ls -d doc_* | grep -v '\.' | grep -v _draft-)
(cd "$OUT" && "$TOA" draft "$D" -o n2) || fail "toa draft from a directory"
grep -qx "base: $D" "$OUT/n2/doc_draft-n-${D:4:8}/toa.yaml" || fail "the draft of the next generation has no base"
(cd "$OUT" && "$TOA" draft "$D" --name by-name -o n3) || fail "toa draft by name"
[ -f "$OUT/n3/doc_draft-by-name/README.md" ] || fail "toa draft by name wrote no draft"
echo "ok: without git"
