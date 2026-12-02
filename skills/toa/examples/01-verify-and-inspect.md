# Example 1: Verify objects, inspect dependencies, and build an index

Run from the skill folder with `bin/` first on `PATH` and `WORK` set to a temporary output
directory. Every command operates offline against the bundled `examples/official/` sample library
and `examples/workspace.source.jsonl`.

## Verify the runtime and sample objects

```sh
toa --version --json
toa --json verify --types examples/official/ifc_525dcfcb6929c1ed61bc8a7763dd8632eed740eb
toa --json verify --types examples/official/ckt_2aed8d24c82b6fba5ae70c1569b84b42f3bc342e
toa --json verify --types examples/official
```

## Run directory-side library checks

```sh
toa --json check examples/official --types
```

## Resolve object and file dependencies

`examples/workspace.source.jsonl` includes `examples/official/library.source.jsonl` and maps the
placeholder external files `devices.cdl` and `models.lib` under `examples/local/`.

```sh
toa --json -w examples/workspace.source.jsonl --no-workspace --offline source -drc tpl_312329eab288c57963c86e7cf8804f581730f2e5
```

## Expand a test plan and inspect type-tool labels

```sh
toa --json -w examples/workspace.source.jsonl --no-workspace --offline tpl tests tpl_312329eab288c57963c86e7cf8804f581730f2e5
toa --json -w examples/workspace.source.jsonl --no-workspace --offline ckt label ckt_2aed8d24c82b6fba5ae70c1569b84b42f3bc342e
```

## Build a local workspace index

```sh
toa --json -w examples/workspace.source.jsonl --no-workspace --offline index -o "$WORK/index"
```
