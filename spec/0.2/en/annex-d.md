## Annex D (normative) Simulator bindings

This annex gives what depends on one simulator only; 7.6 refers to it. It is revised separately, as simulators require: adding a simulator adds a section, and does not change the text. A tool assembles only for the simulators and languages in this annex.

### D.1 Languages of netlists

- **The extension of a file name decides its language:**

  | Extension | Language |
  |---|---|
  | `.scs` | Spectre |
  | `.va`, `.vams` | Verilog-A |
  | `.v`, `.sv` | Verilog, SystemVerilog: not supported in `0.2`. They are not files that circuits and testbenches have, and sealing with them is an error by default (3.5, 13.3, 14.3) |
  | others | SPICE |

- **The model files listed in `models` take their language from their extension too,** as netlist files do.
- When the first netlist of the testbench is in Spectre, the run is assembled in the Spectre way (D.2); when it is in SPICE, in the SPICE way (D.3).
- The string values of `parameters` and `options`, model `section` names, and `probes` nets may contain no Unicode White_Space character, nor the sequences `//` or `/*`, and may not end with `\`. Check these values before writing (7.6).
- Which languages each kind of run can include is given in its section. When a file cannot be included, the tool stops.
- As in 7.6, assembly stops if a path or value to be written into a netlist ends with `\`. A backslash elsewhere is written unchanged.

### D.2 Spectre

- **Languages it can include:** Spectre and SPICE, by `include`; Verilog-A, by `ahdl_include`.
- **The entry file** is named `input.scs`; its first line is `simulator lang=spectre`, and it has no closing line.
- **How the lines are written:**

  | Line | Form |
  |---|---|
  | a model in Spectre or SPICE, without a section | `include "<path>"` |
  | a model in Spectre or SPICE, with a section | `include "<path>" section=<section>` |
  | a model in Verilog-A | `ahdl_include "<path>"` |
  | a netlist, in Spectre or SPICE | `include "<path>"` |
  | a netlist, in Verilog-A | `ahdl_include "<path>"` |
  | the parameters | one statement `parameters <name>=<value> …` |
  | the options | one statement `toaConditions options <name>=<value> …` |

- **A model in Verilog-A has no section:** when an item of `models` is a Verilog-A file and has a `section`, the tool stops.

- **The wrapper subcircuit:**

  ```text
  subckt <socket> (p1 p2 … pN)
  toa_dut (<ports>) <subckt>
  ends <socket>
  ```

  `<ports>` are the ports connected by 7.6, and `<subckt>` is the name in the run of the subcircuit of the circuit tested.
- **The hierarchy separator** is `.`, so the full path of a probe looks like `I0.toa_dut.latch.LP`.
- **Files written in SPICE (informative):** this standard does not say how Spectre switches language when it includes a netlist or model file written in SPICE; assembling writes `include` all the same. For example, the models of standard cells are often a file written in SPICE, `<cells>.spi`, which a test plan lists in `models`; in ADE of Virtuoso, Spectre reads such a file as it is; by D.1 it counts as SPICE, and assembling writes `include` all the same. A file that needs the switch makes it itself, or the user deals with it. A tool may offer a mode of assembling that switches language before and after such files (`simulator lang=spice`, `simulator lang=spectre`), off by default; with it on, the entry file written differs from the default one; an evidence record run in this mode says so in `environment.note`.
- **Verilog-A cells of a library left out of export (informative):** say a circuit instantiates a cell `<vacell>` written in Verilog-A, from a library that the user leaves out of export (13.1). The circuit lists a device definition file in `dependencies.file`, such as the empty subcircuits that an export tool writes from the symbols, which gives the name and terminals of `<vacell>`; a test plan lists its code, `<vacell>.va`, in `dependencies.file` and in `models`, and a file line of the workspace list matches it to the local file (7.6); by D.1 it counts as Verilog-A, and assembling writes `ahdl_include`; this item of `models` has no `section`.
- **The format of results:** only `psfascii` is supported for `analyze.results`; for any other, the tool stops.
- **Analysis statements** are the statements of these types of analysis: `dc`, `ac`, `tran`, `noise`, `xf`, `sp`, `stb`, `pz`, `sens`, `pss`, `pac`, `pnoise`, `pxf`, `psp`, `qpss`, `hb`, `envlp`, and `sweep`.
- **Monte Carlo:** At least one analysis statement must be at the top level of the testbench's first netlist. Every analysis statement must be at the top level of that netlist or inside the braces of a top-level `sweep`. An analysis inside those braces counts as part of that `sweep`. Between successive top-level analysis statements only comments and blank lines may appear. If a condition fails, assembly stops and reports the reason. In the copy of that netlist, the analysis statements are put inside the braces of one statement `toaMonteCarlo montecarlo <parameters> { … }`; the statements before and after them stay outside. The statement is written as a line `toaMonteCarlo montecarlo <parameters> {` right before the first analysis statement, and a line `}` right after the last; the other lines stay as they are. Its parameters are written as `<name>=<value>`, one space between them, in the order of the table below, `numbins` right after `sampling`, and `dut=[…]` last, its instances in the order of the netlist with one space between them. When the tool cannot tell where the analysis statements are, it stops. The parameters of this statement:

  | `statistics` | Spectre |
  |---|---|
  | `method`: `mismatch`, `process` or `both` | `variations=mismatch`, `variations=process` or `variations=all` |
  | `sampling`: `random`, `lds` or `lhs` | `sampling=standard`, `sampling=lds` or `sampling=lhs`; with `lhs`, also `numbins=<points>` |
  | `seed` | `seed=<seed>`; when Spectre does not accept the seed, the tool stops |
  | the samples of this simulation | `firstrun=` followed by the first sample number, and `numruns=` followed by the number of samples |
  | always | `donominal=no` and `savefamilyplots=yes` |

  - With `mismatch` or `both`, the statement also has `dut=[<instance> …]`, listing the instances of `socket` in the netlist: without it, Spectre would apply mismatch to the devices of the testbench as well.
  - With `mode: batch`, Spectre names the result files of sample k `toaMonteCarlo-<k>_<name>`, `<k>` perhaps with leading zeros; without that prefix, the name is `<name>`.
  - With `lhs`, the number of bins is fixed at the number of points of the plan, so running sample k alone (`firstrun=k numruns=1`) gives the same sample as the k-th of the whole batch. Without `numbins`, Spectre makes `numruns + firstrun - 1` bins, and gives other samples. (Informative: this has been confirmed on Spectre `26.1` with `method` set to `mismatch`; other versions, and `process` and `both`, have not been confirmed yet.)

### D.3 SPICE

This section follows the forms of ngspice. Where other SPICE simulators write things differently, `0.2` gives no guarantee. (Informative: the forms of this section have not yet been confirmed in practice on ngspice.)

- **Languages it can include:** SPICE. Spectre and Verilog-A are not supported, for netlists and for the model files listed in `models` alike: the tool stops.
- **The entry file** is named `input.sp`. Its first line is the title, written as a comment; its last line is `.end`.
- **How the lines are written:**

  | Line | Form |
  |---|---|
  | a model, without a section | `.include "<path>"` |
  | a model, with a section | `.lib "<path>" <section>` |
  | a netlist of an object | `.include "<path>"` |
  | the parameters | one statement `.param <name>=<value> …` |
  | the option `temp` | `.temp <value>` |
  | the other options | one statement `.options <name>=<value> …` |

- **The wrapper subcircuit:**

  ```text
  .subckt <socket> p1 p2 … pN
  Xtoa_dut <ports> <subckt>
  .ends
  ```

- **The hierarchy separator** is `.`; the full path of a probe looks like `XI0.Xtoa_dut.XLATCH.LP`, with letter case as written in the netlist. Simulators that separate hierarchy with `:` are not supported in `0.2`.
- **The format of results:** only `nutascii` is supported for `analyze.results`; for any other, the tool stops. The person or tool running the simulation has ngspice write the results as an ASCII raw file `<results>/results.raw` (7.6); the testbench need set nothing for this.
- **Monte Carlo:** `0.2` defines no form for SPICE; the tool stops.
