# Assemble a layout with a replaceable process (TOA 0.3)

Run from the skill directory with its absolute bin directory first on PATH. Set WORK to a new
empty directory outside the skill. Use a POSIX shell or the skill example runner.
The five drafts live together so sealing rewrites all typed references in one pass.

## Create the library

```sh
toa new ifc -o "${WORK}/lib" --name mini
toa new ckt -o "${WORK}/lib" --name mini
toa new lay -o "${WORK}/lib" --name base
toa new lay -o "${WORK}/lib" --name pdk
toa new lay -o "${WORK}/lib" --name design
```

Declare two interface pins.

```sh
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("toa: 1\ntype: ifc\ntitle: Mini interface\nlicense: MIT\n".encode())' "${WORK}/lib/ifc_draft-mini/toa.yaml"
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("module: mini\npins:" "\n- {name: a, direction: in}\n- {name: b, direction: out}\n".encode())' "${WORK}/lib/ifc_draft-mini/ifc.yaml"
```

Connect them with a resistor.

```sh
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("toa: 1\ntype: ckt\ntitle: Mini circuit\nlicense: MIT\ndependencies:" "\n  toa: [ifc_draft-mini]\n".encode())' "${WORK}/lib/ckt_draft-mini/toa.yaml"
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("ifc: ifc_draft-mini\nsubckt: Mini\nform: ideal\nfiles:" "\n  netlist: [mini.sp]\n".encode())' "${WORK}/lib/ckt_draft-mini/ckt.yaml"
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes(".subckt Mini a b\nR1 a b 1k\n.ends Mini\n".encode())' "${WORK}/lib/ckt_draft-mini/mini.sp"
```

Define the abstract routing interface.

```sh
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("toa: 1\ntype: lay\ntitle: Mini base\nlicense: MIT\n".encode())' "${WORK}/lib/lay_draft-base/toa.yaml"
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("kind: laylark\nlanguage: laylark_0_2\nclasses:" "\n  base.lyk:Route: {tech: Route}\ntechmap:" "\n  Route: {abstract: true, source: {self: base.lyk}, bases: [BaseTech]}\n".encode())' "${WORK}/lib/lay_draft-base/lay.yaml"
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("# SPDX-License-Identifier: MIT\nfrom __future__ import laylark_0_2\n@abstract\nclass Route(BaseTech):" "\n    pass\n".encode())' "${WORK}/lib/lay_draft-base/src/base.lyk"
```

Implement two interchangeable process classes.

```sh
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("toa: 1\ntype: lay\ntitle: Mini pdk\nlicense: MIT\ndependencies:" "\n  toa: [lay_draft-base]\n".encode())' "${WORK}/lib/lay_draft-pdk/toa.yaml"
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("kind: laylark\nlanguage: laylark_0_2\nuses: {base: lay_draft-base}\nclasses:" "\n  tech.lyk:Demo: {tech: Demo}\n  tech.lyk:Alt: {tech: Alt}\ntechmap:" "\n  Route: {abstract: true, source: {object: lay_draft-base, path: base.lyk}, bases: [BaseTech]}\n  Demo: {abstract: false, source: {self: tech.lyk}, bases: [Route]}\n  Alt: {abstract: false, source: {self: tech.lyk}, bases: [Route]}\n".encode())' "${WORK}/lib/lay_draft-pdk/lay.yaml"
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("# SPDX-License-Identifier: MIT\nfrom __future__ import laylark_0_2\nload(\"@base/base.lyk\", \"Route\")\nclass Demo(Route):" "\n    dbu = nm\n    grid = 5 * nm\nclass Alt(Route):" "\n    dbu = nm\n    grid = 5 * nm\n".encode())' "${WORK}/lib/lay_draft-pdk/src/tech.lyk"
```

Draw one square and declare the logical netlist sch.

```sh
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("toa: 1\ntype: lay\ntitle: Mini design\nlicense: MIT\ndependencies:" "\n  toa: [ifc_draft-mini, ckt_draft-mini, lay_draft-base, lay_draft-pdk]\n".encode())' "${WORK}/lib/lay_draft-design/toa.yaml"
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("kind: laylark\nlanguage: laylark_0_2\nuses: {pdk: lay_draft-pdk}\ncells:" "\n  main.lyk:Mini: {tech: Demo, ifc: ifc_draft-mini, ckt: ckt_draft-mini}\nentries:" "\n  main.lyk:main: {tech: Demo, netlists: {sch: ckt_draft-mini}}\ntechmap:" "\n  Route: {abstract: true, source: {object: lay_draft-base, path: base.lyk}, bases: [BaseTech]}\n  Demo: {abstract: false, source: {object: lay_draft-pdk, path: tech.lyk}, bases: [Route]}\n".encode())' "${WORK}/lib/lay_draft-design/lay.yaml"
python3 -c 'import sys,pathlib; p=pathlib.Path(sys.argv[1]); p.parent.mkdir(parents=True,exist_ok=True); p.write_bytes("# SPDX-License-Identifier: MIT\nfrom __future__ import laylark_0_2\nload(\"@pdk/tech.lyk\", \"Demo\")\n@cell(name=\"Mini\", tech=Demo)\ndef Mini():" "\n    place(box((0, 0), (1, 1)), layer=layer(1, 0))\n@entry(tech=Demo, dbu=0.001, grid=0.005, netlists={\"sch\": \"mini.sp\"})\ndef main():" "\n    place(Mini())\n".encode())' "${WORK}/lib/lay_draft-design/src/main.lyk"
```

## Check, assemble a portable circuit and seal

```sh
toa --offline --no-workspace lay check --json "${WORK}/lib/lay_draft-design"
toa --offline --no-workspace ckt assemble --relative --json "${WORK}/lib/ckt_draft-mini" -o "${WORK}/circuit"
toa -C "${WORK}/lib" --offline --no-workspace lay assemble lay_draft-design --entry main.lyk:main --override Demo=lay_draft-pdk:tech.lyk:Alt --netlist sch=ckt_draft-mini --gds-name "lay_draft-design=*:DEMO_{name}" -o ../debug --json
python3 -c 'import json,pathlib,sys; assert json.loads(pathlib.Path(sys.argv[1]).read_bytes())["draft"] is True' "${WORK}/debug/toa-run.json"
toa --offline --no-workspace seal --json "${WORK}/lib"
```

The debug config points to drafts that sealing renames. Discard it after sealing.
The circuit tree demonstrates portable includes. The layout below resolves its own copy of the sealed circuit.

## Assemble the sealed design and inspect the handoff

Look up the new names by their source files. The commands run from the temporary
library so both the process target and logical circuit resolve by their sealed names.
Select Alt in place of Demo and prefix generated cell names with DEMO_.
Require locked inputs and confirm that every discovered source is sealed.

```sh
python3 -c 'import pathlib,subprocess,sys; d=pathlib.Path(sys.argv[1]); design=next(d.glob("lay_*/src/main.lyk")).parents[1].name; pdk=next(d.glob("lay_*/src/tech.lyk")).parents[1].name; ckt=next(d.glob("ckt_*/mini.sp")).parent.name; subprocess.run(["toa","--offline","--no-workspace","lay","assemble",design,"--require-locked-inputs","--entry","main.lyk:main","--override","Demo="+pdk+":tech.lyk:Alt","--netlist","sch="+ckt,"--gds-name",design+"=*:DEMO_{name}","-o","../run","--json"],cwd=d,check=True)' "${WORK}/lib"
python3 -c 'import pathlib,sys,json; d=pathlib.Path(sys.argv[1]); c=json.loads((d/"eval-config.json").read_bytes()); assert c["schema"]=="laylark.eval_config" and c["schema_version"]=="0.2" and c["entry_name"]=="main"; assert c["load_overrides"][0]["to_symbol"]=="Alt" and c["roots"][c["entry_root"]]["gds_names"][0]["template"]=="DEMO_{name}" and "sch" in c["netlist_map"]' "${WORK}/run"
python3 -c 'import pathlib,sys,json,hashlib; d=pathlib.Path(sys.argv[1]); r=json.loads((d/"toa-run.json").read_bytes()); assert r["kind"]=="layout" and r["draft"] is False; assert r["input_coverage"] and all(v["status"]=="sealed" for v in r["input_coverage"]); files={i["path"]:i["sha256"] for i in r["written"]}; assert "eval-config.json" in files and "toa-run.json" not in files and all(hashlib.sha256((d/p).read_bytes()).hexdigest()==h for p,h in files.items())' "${WORK}/run"
```

## Export a preview

The sample has only text inputs. Try all three delivery modes before changing
the design. Keep the mixed manifest beside the local workspace.

```sh
toa lay export "${WORK}/run" --mode mixed -o "${WORK}/local.json"
toa lay export "${WORK}/run" --mode embed --json
toa lay export "${WORK}/run" --mode web -o "${WORK}/web.json"
```

## Prepare a separate draft for disclosure review

Replace the process binding with an external slot. Inspect the resulting source,
dependencies and history before deciding what can be shared.

```sh
python3 -c 'import pathlib,subprocess,sys; d=pathlib.Path(sys.argv[1]); design=next(d.glob("lay_*/src/main.lyk")).parents[1].name; subprocess.run(["toa","--offline","--no-workspace","lay","sanitize",design,"--redact-tech","Demo","-o","../review/lay_draft-public","--json"],cwd=d,check=True)' "${WORK}/lib"
```
