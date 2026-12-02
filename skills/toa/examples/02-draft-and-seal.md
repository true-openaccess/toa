# Example 2: Draft, edit, freeze, and seal objects

Run from the skill folder with `bin/` first on `PATH` and `WORK` set to an empty temporary
directory outside the skill folder. Sealed objects are never modified in place.

## Unchanged draft round-trip

Copy an existing sealed circuit into a draft, dry-run sealing, and seal it without changes. Because
nothing changed, `toa seal` resolves the draft back to its `base` object (`"how":"unchanged"`).

```sh
toa --json -w examples/workspace.source.jsonl --no-workspace --offline draft ckt_2aed8d24c82b6fba5ae70c1569b84b42f3bc342e -o "$WORK/unchanged"
toa --json -w examples/workspace.source.jsonl --no-workspace --offline seal -n "$WORK/unchanged"
toa --json -w examples/workspace.source.jsonl --no-workspace --offline seal "$WORK/unchanged"
```

## Creating a new draft and catching `TOA-FILL-IN`

`toa new` writes required fields as `TOA-FILL-IN`. Attempting to seal before filling them fails
with `E_FILL_IN`:

```sh
toa --json new doc -o "$WORK/new-doc" --name notes
```

```sh error
toa --json seal -n "$WORK/new-doc"
```

## Filling, freezing (`-k`), and sealing a new object

Fill `title` in `toa.yaml`, add a `README.md`, freeze a copy while keeping the draft (`seal -k`),
and finally seal the draft into a content-addressed `doc_<hash>` object.

```sh
python3 -c "from pathlib import Path; d = Path('$WORK/new-doc/doc_draft-notes'); (d / 'toa.yaml').write_bytes(b'toa: 1\ntype: doc\ntitle: Comparator design note\nlicense: CC0-1.0\n'); (d / 'README.md').write_bytes(b'# Design note\n\nSummary of the StrongARM comparator example.\n')"
toa --json doc check "$WORK/new-doc/doc_draft-notes"
toa --json seal -k "$WORK/new-doc"
toa --json seal "$WORK/new-doc"
toa --json verify --types "$WORK/new-doc"
```
