<!-- translated from en/annex-d.md sha256:ca8ac34fa4a9 -->
## 附录 D（规范性）仿真器绑定

本附录写只和某个仿真器有关的写法，7.6 引用它。它随仿真器另行修订：加一个仿真器就是加一节，不改正文。工具只按本附录里有的仿真器和语言组装。

### D.1 网表的语言

- **文件名的扩展名决定语言：**

  | 扩展名 | 语言 |
  |---|---|
  | `.scs` | Spectre |
  | `.va`、`.vams` | Verilog-A |
  | `.v`、`.sv` | Verilog、SystemVerilog：`0.2` 不支持。它们不是电路网表和测试用例会出现的文件，定稿默认报错（3.5、13.3、14.3） |
  | 别的 | SPICE |

- **`models` 列的模型文件也按扩展名认语言，** 和网表文件一样。
- 测试用例的第一份网表是 Spectre 的，就用 Spectre 的写法组装（D.2）；是 SPICE 的，用 SPICE 的写法（D.3）。
- `parameters`、`options` 的字符串值、模型的 `section` 段名、`probes` 的网，不能含 Unicode White_Space 字符、`//` 或 `/*`，也不能以 `\` 结尾。 写出之前要检查（7.6）。
- 每种运行能包含哪些语言，见各节。不能包含的，工具停下。
- 同 7.6，要写进网表的路径或值以 `\` 结尾，组装停下；别处的反斜杠照写。

### D.2 Spectre

- **能包含的语言：** Spectre 和 SPICE，用 `include`；Verilog-A，用 `ahdl_include`。
- **顶层文件** 叫 `input.scs`，第一行是 `simulator lang=spectre`，没有结尾。
- **各行的写法：**

  | 行 | 写法 |
  |---|---|
  | 模型，Spectre 或 SPICE 的，不带段 | `include "<path>"` |
  | 模型，Spectre 或 SPICE 的，带段 | `include "<path>" section=<section>` |
  | 模型，Verilog-A 的 | `ahdl_include "<path>"` |
  | 网表，Spectre 或 SPICE 的 | `include "<path>"` |
  | 网表，Verilog-A 的 | `ahdl_include "<path>"` |
  | 参数 | 一条语句 `parameters <name>=<value> …` |
  | 选项 | 一条语句 `toaConditions options <name>=<value> …` |

- **Verilog-A 的模型不能带段：** `models` 里的一项是 Verilog-A 文件、又写了 `section` 的，工具停下。

- **包装子电路：**

  ```text
  subckt <socket> (p1 p2 … pN)
  toa_dut (<ports>) <subckt>
  ends <socket>
  ```

  `<ports>` 是按 7.6 接上的端口，`<subckt>` 是被测电路网表的子电路在运行里的名字。
- **层级的分隔符** 是 `.`，所以探针的完整路径形如 `I0.toa_dut.latch.LP`。
- **SPICE 写的文件（说明性）：** 本标准不规定 Spectre 包含 SPICE 写的网表或模型文件时怎样切换语言，组装照样写 `include`。例如标准单元的模型常是 SPICE 写的文件 `<cells>.spi`，测试计划把它列在 `models` 里；在 Virtuoso 的 ADE 里，Spectre 直接就能读这类文件，按 D.1 它算 SPICE，组装照样写 `include`。文件要切换的，由文件自己写，或由使用者处理。工具可以给组装留一个模式，在这类文件前后切换语言（`simulator lang=spice`、`simulator lang=spectre`），默认不打开；打开时写出的顶层文件和默认的不同；用这个模式跑出的验证记录，在 `environment.note` 里写明。
- **不导出的库里的 Verilog-A 单元（说明性）：** 例如电路网表实例化了一个 Verilog-A 写的单元 `<vacell>`，它在使用者定为不导出的库里（13.1）。电路网表在 `dependencies.file` 里列元件定义文件，例如导出工具从符号生成的空子电路，给出 `<vacell>` 的名字和端子；测试计划把它的代码 `<vacell>.va` 列在 `dependencies.file` 和 `models` 里，工作区清单的文件行把它对到本机的文件（7.6）；按 D.1 它算 Verilog-A，组装写 `ahdl_include`；`models` 里这一项不写 `section`。
- **结果的格式：** 只支持 `analyze.results` 为 `psfascii`；别的，工具停下。
- **分析语句** 是这些分析类型的语句：`dc`、`ac`、`tran`、`noise`、`xf`、`sp`、`stb`、`pz`、`sens`、`pss`、`pac`、`pnoise`、`pxf`、`psp`、`qpss`、`hb`、`envlp`，以及 `sweep`。
- **Monte Carlo：** 测试用例的第一份网表顶层必须至少有一条分析语句。每条分析语句都必须在这份网表的顶层，或者在顶层 `sweep` 的花括号里。花括号里的分析算在这条 `sweep` 里。相邻两条顶层分析语句之间只许有注释和空行。任一条件不满足，组装就停下并说明原因。在这份网表的副本里，把这些分析语句放进一条语句 `toaMonteCarlo montecarlo <parameters> { … }` 的大括号里；之前和之后的语句留在外面。这条语句写成：第一条分析语句之前紧挨着一行 `toaMonteCarlo montecarlo <parameters> {`，最后一条之后紧挨着一行 `}`；别的行照原样。参数写成 `<name>=<value>`，之间一个空格，按下表的顺序，`numbins` 紧跟在 `sampling` 之后，`dut=[…]` 放在最后，里面的实例按网表里的顺序，之间一个空格。工具判断不了分析语句在哪里时，停下。这条语句的参数：

  | `statistics` | Spectre |
  |---|---|
  | `method`：`mismatch`、`process` 或 `both` | `variations=mismatch`、`variations=process` 或 `variations=all` |
  | `sampling`：`random`、`lds` 或 `lhs` | `sampling=standard`、`sampling=lds` 或 `sampling=lhs`；用 `lhs` 时另加 `numbins=<points>` |
  | `seed` | `seed=<seed>`；Spectre 不接受的种子，工具停下 |
  | 这次仿真的样本 | `firstrun=` 后接这次仿真的第一个样本编号，`numruns=` 后接这次仿真的样本数 |
  | 总是 | `donominal=no` 和 `savefamilyplots=yes` |

  - 用 `mismatch` 或 `both` 时，这条语句还有 `dut=[<instance> …]`，列出网表里 `socket` 的各个实例：不写的话，Spectre 也会给测试用例里的器件加失配。
  - `mode: batch` 时，Spectre 把第 k 个样本的结果文件命名为 `toaMonteCarlo-<k>_<name>`，`<k>` 可能带前导零，去掉这个前缀就是 `<name>`。
  - 用 `lhs` 时，分箱数固定为计划的点数，所以单独跑第 k 个样本（`firstrun=k numruns=1`），取到的和整批里的第 k 个相同。不写 `numbins`，Spectre 按 `numruns + firstrun - 1` 分箱，取到的就是别的样本。（说明性：这一条在 Spectre `26.1` 上、`method` 为 `mismatch` 时核实过；别的版本，和 `process`、`both`，还没有核实。）

### D.3 SPICE

本节按 ngspice 的写法。别的 SPICE 仿真器写法不同的，`0.2` 不保证。（说明性：本节的写法还没有在 ngspice 上实际核实过。）

- **能包含的语言：** SPICE。Spectre 和 Verilog-A 不支持，网表和 `models` 列的模型文件都一样：工具停下。
- **顶层文件** 叫 `input.sp`。第一行是标题，写一行注释；最后一行是 `.end`。
- **各行的写法：**

  | 行 | 写法 |
  |---|---|
  | 模型，不带段 | `.include "<path>"` |
  | 模型，带段 | `.lib "<path>" <section>` |
  | 对象里的网表 | `.include "<path>"` |
  | 参数 | 一条语句 `.param <name>=<value> …` |
  | 选项 `temp` | `.temp <value>` |
  | 别的选项 | 一条语句 `.options <name>=<value> …` |

- **包装子电路：**

  ```text
  .subckt <socket> p1 p2 … pN
  Xtoa_dut <ports> <subckt>
  .ends
  ```

- **层级的分隔符** 是 `.`，探针的完整路径形如 `XI0.Xtoa_dut.XLATCH.LP`，大小写照网表里的写。用 `:` 分隔层级的仿真器，`0.2` 不支持。
- **结果的格式：** 只支持 `analyze.results` 为 `nutascii`；别的，工具停下。跑仿真的人或工具让 ngspice 把结果写成 ASCII 的 raw 文件 `<results>/results.raw`（7.6），测试用例不用为此设什么。
- **Monte Carlo：** `0.2` 没有定义 SPICE 的写法，工具停下。
