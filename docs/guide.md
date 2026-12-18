# Using Hexwire

[Project overview](../README.md) · [Benchmark methods and results](../verification/README.md)

## Load a structure

The repository includes gzip-compressed [Java structure files](https://minecraft.wiki/w/Structure_file).

| File | Size (X × Y × Z) | Outputs |
| --- | --- | --- |
| [sort.nbt](../examples/sort.nbt) | 5 × 2 × 4 | smaller input, larger input |
| [min.nbt](../examples/min.nbt) | 4 × 2 × 3 | smaller input |
| [max.nbt](../examples/max.nbt) | 5 × 2 × 1 | larger input |
| [abs.nbt](../examples/abs.nbt) | 5 × 2 × 5 | absolute difference |
| [sat_add.nbt](../examples/sat_add.nbt) | 3 × 2 × 5 | saturated sum |
| [carry.nbt](../examples/carry.nbt) | 4 × 2 × 3 | 15 if A + B ≥ 16, else 0 |
| [overflow.nbt](../examples/overflow.nbt) | 3 × 2 × 5 | carry, max(0, A + B − 16) |
| [split_add.nbt](../examples/split_add.nbt) | 6 × 2 × 4 | saturated sum, excess over 15 |
| [subtractor.nbt](../examples/subtractor.nbt) | 6 × 2 × 4 | wrapped difference, borrow |
| [shallow_subtractor.nbt](../examples/shallow_subtractor.nbt) | 7 × 2 × 4 | wrapped difference, borrow (depth 4) |
| [compact_subtractor.nbt](../examples/compact_subtractor.nbt) | 5 × 2 × 4 | wrapped difference, interior borrow |
| [adder.nbt](../examples/adder.nbt) | 6 × 2 × 6 | wrapped sum, carry |
| [compact_adder.nbt](../examples/compact_adder.nbt) | 5 × 2 × 7 | wrapped sum, interior carry |

1. In a Java 26.4.1 test world, put the file under `generated/hexwire/structure/` in the world folder. Java 1.21.1 uses `generated/hexwire/structures/`. Load the file by name, for example `hexwire:sort` or `hexwire:adder`, with a [structure block](https://minecraft.wiki/w/Structure_Block) in Load mode. Use an empty area with clearance on every side. Unoccupied cells in the template leave existing blocks in place.
2. Set **A** on blue concrete and **B** on orange concrete. Empty barrels give 0 and full barrels give 15. Leave all barrels named **15** full.
3. After the circuit settles, inspect the dust on gold blocks. Without rotation, read pads from north to south, breaking ties from west to east. This is the order in the table. For `adder` and `split_add`, the northern output is the sum; for `shallow_subtractor`, the western output is the wrapped difference and the eastern output is borrow.

| Inputs | Half adder (sum, carry) | Split adder (capped, excess) | Half subtractor (diff, borrow) |
| --- | --- | --- | --- |
| 9, 6 | 15, 0 | 15, 0 | 3, 0 |
| 9, 7 | 0, 15 | 15, 1 | 2, 0 |
| 5, 9 | 14, 0 | 14, 0 | 12, 15 |
| 15, 15 | 14, 15 | 15, 15 | 0, 0 |

## Design a physical circuit

Use stable Rust and Cargo. From the repository root, try the following commands.

```sh
cargo run --release -- design min max --svg sort.svg --nbt sort.nbt
cargo run --release -- design max --size 3x2
cargo run --release -- design sat-add excess
cargo run --release -- design wrap carry --svg adder.svg --nbt adder.nbt
cargo run --release -- design wrap-sub borrow --depth 4 --svg shallow_subtractor.svg --nbt shallow_subtractor.nbt
cargo run --release -- design carry --table examples/over16.hex --max 4
cargo run --release -- design --table examples/borrow.hex --table examples/tolerance.hex --max 6 --depth 3 --size 4x7
```

Choose one or two [targets](#search-targets). Either can be a custom `--table FILE` with 256 hexadecimal digits, one for each pair of input strengths. The first 16 digits are the outputs for A = 0 and B = 0 through 15. Whitespace is ignored. For example, replacing `min max` with `--table examples/min.hex --table examples/max.hex` gives the same sorter, and passing `--table examples/wrap_sub.hex --table examples/borrow.hex --internal-flag --max 7` reproduces the 7-device subtractor. [Test a custom export in Minecraft](../verification/README.md#check-a-custom-build).

- `--max N` limits the total number of comparators and repeaters, including readers. The range is 1–11 (default 11). The flat search runs up to 6 devices; if no flat layout fits, two-output requests with a binary (0 or 15) output fall through to the staged search up to `--max`.
- `--depth N` limits the longest chain of devices including readers (1–11). Lowering `--depth` can trade a slightly larger footprint for faster settling, as in `design wrap-sub borrow --depth 4`.
- `--size WxL` limits width along X and length along Z. The search tries rotations. A 36-cell area cap always applies. For example, `design abs` finds a 5-comparator 5 × 5 layout, while `design abs --size 4x4` keeps the 6-comparator 4 × 4 build.
- `--internal-flag` allows the binary flag pad (such as carry or borrow) to sit inside the rectangle in staged designs. This can save a repeater and floor cells when you do not need edge access to the flag pad.
- `--svg PATH` draws a [printable top view](../examples/sort.svg). `--nbt PATH` saves the same layout for Minecraft. Both are optional. The terminal prints the operations and block positions even without files.
- In the plan, arrows point out of devices. Set repeaters to minimum delay. Place A and B on blue and orange concrete, output dust on gold, and other parts on smooth stone. A cell marked 1 is a composter at level 1. Leave empty cells clear. O1 and O2 follow the order of the requested functions.

### How the search works

The [device search](../src/design.rs) tries increasing numbers of physical devices. A comparator can read a barrel at its rear, including through a solid block. A side input needs a driven signal. This distinction means the search pays for readers when it needs them. A repeater turns any positive driven strength into 15.

For each output, the flat search considers a direct signal, a pair of signals combined by dust, or a straight dust run that loses strength. For a merge, neither driver may ever exceed the target. Hexwire records where each driver falls short in a 256-bit mask. Two masks with no overlapping bits mean at least one driver gives the right value on every row. For example, combining A − B and B − A, each clamped at zero, gives the absolute difference. For a dust run, one nonzero row determines a candidate length. All 256 rows must agree.

When two targets include a binary 0/15 flag and the flat search (up to 6 devices) does not find a layout, the [staged search](../src/stages.rs) splits the value table into two disjoint tables: rows where the flag is 0 and rows where the flag is 15. It searches up to 4 devices per branch:

- The **flag-on branch** looks for a signal whose boosted value equals the flag and whose attenuated tail (subtracting 1–14 via an internal straight dust run, optionally inverted from the flag) equals the flag-on rows. One shared wire fork feeds both the flag repeater and the attenuated buffer comparator.
- The **flag-off branch** looks for a signal matching the flag-off rows directly, after subtracting the flag, or by feeding both the branch signal and the flag into the two side ports of one final comparator.
- When an internal gate consumes the flag repeater, the combiner also tries duplicating that repeater so a second copy can reach the perimeter without adding an underfloor tap.

The [placer](../src/fabric.rs) turns each matching network into a graph of devices, shared input barrels, strongly powered forks, junctions and pads. It places connected neighbors in either direction, trying side ports, through-block reads, strongly powered turns and two-block stone-and-dust turns. When a device drives both a merged output pad and an internal consumer, a strongly powered smooth stone forks the signal onto two separate dust cells so the merged pad cannot feed back into the internal branch. Both output pads must sit on the perimeter unless `--internal-flag` is passed for a staged flag. A [separate check](../src/settled.rs) computes settled values and device depth directly from block positions and directions, rejecting feedback loops and accidental cross-coupling.

The search prefers fewer devices, then a smaller rectangle, lower device depth and fewer occupied cells. Depth is the longest chain of devices, including readers. It does not predict exact game ticks. The search is limited to connected planar layouts, short internal routes, up to two readers per input plus direct rear reads, and distinct output drivers. A failed search or a winning layout makes no claim of global optimality.

### Examples of sharing and staging

**Sorting.** The 5-comparator [sorter](../examples/sort.svg) computes B − max(0, B − A) for `min` and merges B with A on the `max` pad. One reader of B points into a smooth stone that strongly powers both the merged `max` pad and a separate dust cell feeding the `min` subtraction. Because redstone dust only weakly powers stone, the `max` merge cannot backfeed the `min` branch. That trims the sorter from 6 comparators and 24 cells down to 5 comparators and 20 cells.

**Overflow.** The [custom table](../examples/over16.hex) asks for max(0, A + B − 16). Paired with `carry`, the solver finds a shared signal E = max(0, A + B − 15). A repeater turns E into carry and one extra dust step gives max(0, E − 1). For 9 + 9 the outputs are 15 and 2. For 9 + 6 both are zero.

**Custom staged tolerance.** Pairing [borrow.hex](../examples/borrow.hex) with [tolerance.hex](../examples/tolerance.hex) (`A − B` when `A ≥ B`, else `max(0, B − A − 2)`) exercises staged synthesis with a two-step internal dust loss and the flag as the first output. Hexwire infers the `- 2 via dust` buffer automatically in a 6-device, 4 × 7 layout.

## Search for a logical circuit

`solve` minimizes the number of logical comparators, then depth. Its [single-output router](../src/layout.rs) can copy branches and input barrels and insert buffers. It requires a comparator output. It can replace an isolated strength-15 source with a redstone block and a three-comparator positive test with a repeater.

```sh
cargo run --release -- solve sat-add
cargo run --release -- solve --table examples/min.hex
cargo run --release -- solve carry --max 5
cargo run --release -- adder --nbt adder.nbt
cargo run --release -- split-add --nbt split_add.nbt
```

For saturating addition, the search finds the following circuit.

```text
g1 = sub(15, A)
g2 = sub(g1, B)
g3 = sub(15, g2)
```

Here `sub(r, s)` returns `max(0, r - s)`. The middle gate computes the distance from the sum to 15, clamped to zero, so the final gate returns `min(A + B, 15)`. The other primitive, `cmp(r, s)`, passes through the rear strength when it is at least the side strength and returns zero otherwise. See [comparator behavior and block states](https://minecraft.wiki/w/Redstone_Comparator).

### Search targets

| Target | Output | Minimum logical gates | Depth |
| --- | --- | ---: | ---: |
| `sub` | A minus B, clamped at zero | 1 | 1 |
| `cmp` | A if A ≥ B, else 0 | 1 | 1 |
| `complement` | 15 − A | 1 | 1 |
| `min` | smaller input | 2 | 2 |
| `excess` | max(0, A + B − 15) | 2 | 2 |
| `sat-add` | min(15, A + B) | 3 | 3 |
| `max` | larger input | 4 | 3 |
| `borrow` | 15 if A < B, else 0 | 4 | 4 |
| `abs` | absolute difference | 5 | 4 |
| `carry` | 15 if A + B ≥ 16, else 0 | 5 | 5 |
| `wrap` | (A + B) mod 16 | >6 | unknown |
| `wrap-sub` | (A − B) mod 16 | >6 | unknown |

These bounds apply to a single-output, acyclic network with two-input comparators, free fan-out, lossless edges and sources A, B, 0, 1 and 15. They exclude dust merges, wire decay and physical routing costs. Depth counts comparator stages along the longest path.

The default budget is four gates. Use `--max N` for 0 through 6. A budget miss returns a nonzero exit code. For a custom function, supply 256 hexadecimal digits, ordered by A then B. Each row in [min.hex](../examples/min.hex) fixes A and sweeps B from 0 to 15. Whitespace is ignored.

### Addition with carry output

`adder` prints a staged 10-comparator, depth-7 logical model, while its `--nbt` export uses the same general physical solver as `design wrap carry`. There is no longer a hand-coded adder router.

This is a hexadecimal half adder with no carry input. The exported [6 × 6 build](../examples/adder.nbt) ([floor plan](../examples/adder.svg)) uses **one barrel for A and one for B** and puts **both O1 (sum) and O2 (carry) on the perimeter**:

```text
-- O1 C< .. -- --
.. S^ R< .. R> O2
## 15 -- S^ S< 15
S^ C< ##  B .. --
S^ C<  A C> ## --
15 -- -- -- -- --
```

`S` means subtract, `C` compare, `R` one-tick repeater, `15` full barrel, `##` smooth stone, `..` dust and `--` air. O1 and O2 are dust on gold blocks for the wrapped sum and carry respectively. A is on blue concrete and B on orange. Use smooth stone under the remaining components.

Two repeaters read the same `excess` dust fork: one suppresses the low sum branch via the dual-side subtractor, and the second drives the exposed carry pad on the east edge. If you prefer 10 devices and 35 floor cells with an interior carry pad (matching the old 7 × 5 build), run:

```sh
cargo run --release -- design wrap carry --internal-flag --max 10 --nbt compact_adder.nbt
```

### Subtraction with borrow output

Running `design wrap-sub borrow` synthesizes a hexadecimal half subtractor (`(A − B) mod 16` and `borrow = 15 if A < B else 0`) with the exact same staged solver:

- **Default (`design wrap-sub borrow`):** [6 × 4 build](../examples/subtractor.nbt) ([plan](../examples/subtractor.svg)), 8 devices (7 comparators, 1 repeater), depth 5, both outputs on the perimeter, mean 6.957 game ticks.
- **Depth-limited (`design wrap-sub borrow --depth 4`):** [7 × 4 build](../examples/shallow_subtractor.nbt) ([plan](../examples/shallow_subtractor.svg)), 8 devices (6 comparators, 2 repeaters), depth 4, both outputs on the perimeter, mean 5.113 game ticks.
- **Interior borrow (`design wrap-sub borrow --internal-flag --max 7`):** [5 × 4 build](../examples/compact_subtractor.nbt), 7 devices (6 comparators, 1 repeater), depth 4, interior borrow pad, mean 5.113 game ticks.

Top layer of the depth-4 exposed-borrow subtractor ([shallow_subtractor.svg](../examples/shallow_subtractor.svg)):

```text
-- -- .. C< .. -- --
O1 ## S< R< .. R> O2
S^ C<  B S> ## -- --
 A C> ## .. -- -- --
```

### Splitting a total across two signals

`split-add` provides two strengths that add up to the exact total. The first stops at 15 and the second carries the remaining amount. Both output pads are on the perimeter. The four-comparator logic model and the [six-comparator build](../examples/split_add.nbt) include different costs. The latter counts both input readers. Running `split-add --nbt split.nbt` and `design sat-add excess --nbt split.nbt` uses the same general physical search.

```text
--  --  O1  S<  15  --
--  --  --  S^  ..  ##
--  15  S>  ..  Sv  C^
 A  C>  ..  --  O2   B
```

Two dust junctions carry B and 15 − A. The two central subtractors compute their differences in opposite orders, clamped at zero. Inverting the shortfall gives O1. The excess goes straight to O2. The search discovered these positions from the output tables without a fixed central square.

## Implementation and checks

- [Search](../src/search.rs) packs 256 rows into four bit planes. A bitwise borrow chain computes subtraction, comparison and side-input maximum. Iterative deepening uses fixed-size stack storage. It skips duplicate functions, interchangeable gate orderings and prefixes with too many disconnected outputs to finish.
- [Verification](../src/specs.rs) evaluates each result with scalar arithmetic on all 256 pairs. The physical checks in [settled.rs](../src/settled.rs) independently simulate block-level power propagation and device depth. Measure timing and update behavior with the [vanilla tests](../verification/README.md).
- [Tests](../tests/cli.rs) cover CLI failures, custom tables, staged depth/flag constraints and decompressed structure fixtures. Unit tests cross-check the search against unpruned enumeration through two gates and check physical feedback and multi-driver stone rules.

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```
