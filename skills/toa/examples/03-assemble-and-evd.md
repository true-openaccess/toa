# Example 3: Assemble circuits, simulation handoffs, and evidence drafts

Run from the skill folder with `bin/` first on `PATH` and `WORK` set to an empty temporary
directory. Assembly writes renamed netlists and `toa-run.json` (`"toa":"run/1"`) without running
any simulator or analysis script.

## Assemble a circuit netlist tree (`kind: circuit`)

```sh
toa --json -w examples/workspace.source.jsonl --no-workspace --offline ckt assemble ckt_2aed8d24c82b6fba5ae70c1569b84b42f3bc342e -o "$WORK/ckt-out"
```

## Dry-run and assemble an official test run (`kind: run`)

```sh
toa --json -w examples/workspace.source.jsonl --no-workspace --offline tpl assemble tpl_312329eab288c57963c86e7cf8804f581730f2e5 -t offset/tt/cold -n
toa --json -w examples/workspace.source.jsonl --no-workspace --offline tpl assemble tpl_312329eab288c57963c86e7cf8804f581730f2e5 -t offset/tt/cold -o "$WORK/run-out"
```

## Create an evidence record draft from the official run

`toa evd new` verifies every input object and every SHA-256 listed in `$WORK/run-out/toa-run.json`
before writing a draft with pre-populated inputs and `TOA-FILL-IN` placeholders for simulator
version, command, metrics, and evidence files.

```sh
toa --json -w examples/workspace.source.jsonl --no-workspace --offline evd new "$WORK/run-out" -o "$WORK/evd-out"
toa --json -w examples/workspace.source.jsonl --no-workspace --offline verify "$WORK/evd-out"
```
