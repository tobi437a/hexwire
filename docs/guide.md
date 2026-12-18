# Using Hexwire

[Project overview](../README.md) · [Benchmark methods and results](../verification/README.md)

## Load a structure

The repository includes gzip-compressed [Java structure files](https://minecraft.wiki/w/Structure_file).

| File | Size (X × Y × Z) | Outputs |
| --- | --- | --- |
| [sort.nbt](../examples/sort.nbt) | 4 × 2 × 6 | smaller input, larger input |
| [min.nbt](../examples/min.nbt) | 4 × 2 × 3 | smaller input |
| [max.nbt](../examples/max.nbt) | 5 × 2 × 1 | larger input |
| [abs.nbt](../examples/abs.nbt) | 4 × 2 × 4 | absolute difference |
| [sat_add.nbt](../examples/sat_add.nbt) | 3 × 2 × 5 | saturated sum |
| [carry.nbt](../examples/carry.nbt) | 4 × 2 × 3 | 15 if A + B ≥ 16, else 0 |
| [overflow.nbt](../examples/overflow.nbt) | 3 × 2 × 5 | carry, max(0, A + B − 16) |
| [adder.nbt](../examples/adder.nbt) | 7 × 2 × 5 | wrapped sum, carry |
| [split_add.nbt](../examples/split_add.nbt) | 6 × 2 × 4 | saturated sum, excess over 15 |

1. In a Java 26.4.1 test world, put the file under `generated/hexwire/structure/` in the world folder. Java 1.21.1 uses `generated/hexwire/structures/`. Load the file by name, for example `hexwire:sort` or `hexwire:adder`, with a [structure block](https://minecraft.wiki/w/Structure_Block) in Load mode. Use an empty area with clearance on every side. Unoccupied cells in the template leave existing blocks in place.
2. Set **A** on blue concrete and **B** on orange concrete. Empty barrels give 0 and full barrels give 15. Leave all barrels named **15** full.
3. After the circuit settles, inspect the dust on gold blocks. Without rotation, read pads from north to south, breaking ties from west to east. This is the order in the table. For the two adders below, the northern output is the sum. Try 9 + 7 to see the difference.

| Inputs | Half adder (sum, carry) | Split adder (capped, excess) |
| --- | --- | --- |
| 9 + 6 | 15, 0 | 15, 0 |
| 9 + 7 | 0, 15 | 15, 1 |
| 15 + 15 | 14, 15 | 15, 15 |

## Design a physical circuit

Use stable Rust and Cargo. From the repository root, try the following commands.

```sh
cargo run --release -- design min max --svg sort.svg --nbt sort.nbt
cargo run --release -- design max --size 3x2
cargo run --release -- design sat-add excess
cargo run --release -- design carry --table examples/over16.hex --max 4
```

Choose one or two [targets](#search-targets). Either can be a custom `--table FILE` with 256 hexadecimal digits, one for each pair of input strengths. The first 16 digits are the outputs for A = 0 and B = 0 through 15. Whitespace is ignored. For example, replacing `min max` with `--table examples/min.hex --table examples/max.hex` gives the same sorter. [Test a custom export in Minecraft](../verification/README.md#check-a-custom-build).

- `--max N` limits the total number of comparators and repeaters, including readers. The range is 1–6, default 6.
- `--size WxL` limits width along X and length along Z. The search tries rotations. A 36-cell area cap always applies. For example, the default `max` fits in a row of five blocks. With `--size 3x2` a powered stone turns one signal into the output dust.
- `--svg PATH` draws a [printable top view](../examples/sort.svg). `--nbt PATH` saves the same layout for Minecraft. Both are optional. The terminal prints the operations and block positions even without files.
- In the plan, arrows point out of devices. Set repeaters to minimum delay. Place A and B on blue and orange concrete, output dust on gold, and other parts on smooth stone. A cell marked 1 is a composter at level 1. Leave empty cells clear. O1 and O2 follow the order of the requested functions.

### How the search works

The [device search](../src/design.rs) tries increasing numbers of physical devices. A comparator can read a barrel at its rear, including through a solid block. A side input needs a driven signal. This distinction means the search pays for readers when it needs them. A repeater turns any positive driven strength into 15.

For each output, the search considers a direct signal, a pair of signals combined by dust, or a straight dust run that loses strength. For a merge, neither driver may ever exceed the target. Hexwire records where each driver falls short in a 256-bit mask. Two masks with no overlapping bits mean at least one driver gives the right value on every row. For example, combining A − B and B − A, each clamped at zero, gives the absolute difference. For a dust run, one nonzero row determines a candidate length. All 256 rows must agree.

The [placer](../src/fabric.rs) turns each matching network into a graph of devices, shared input barrels, junctions and pads. It places connected neighbors in either direction, trying side ports, through-block reads and turns. It closes loops in the placement constraints early so a collision can rule out many routes at once. Both output pads must be on the perimeter. A [separate check](../src/settled.rs) computes settled values from block positions and directions.

The search prefers fewer devices, then a smaller rectangle, lower device depth and fewer occupied cells. Depth is the longest chain of devices, including readers. It does not predict exact game ticks. The search is limited to connected planar layouts, short internal routes, up to two readers per input plus direct rear reads, and distinct output drivers. It prunes repeated computed signals. Dust merges and deliberate loss are available at the outputs. A failed search or a winning layout makes no claim of global optimality.

### Two examples of sharing

**Sorting.** The sorter computes B − max(0, B − A) for the smaller output. It also compares B against A and combines the result with A on the larger output's dust. One reader of A feeds both the subtraction and the comparison. A second reader of the same barrel drives the merge without feeding its power back into the other branch.

**Overflow.** The [custom table](../examples/over16.hex) asks for max(0, A + B − 16). Paired with `carry`, the solver finds a shared signal E = max(0, A + B − 15). A repeater turns E into carry and one extra dust step gives max(0, E − 1). For 9 + 9 the outputs are 15 and 2. For 9 + 6 both are zero. Use the half adder below if you also need the sum when there is no overflow.

## Search for a logical circuit

`solve` minimizes the number of logical comparators, then depth. Its older [single-output router](../src/layout.rs) can copy branches and input barrels and insert buffers. It requires a comparator output. It can replace an isolated strength-15 source with a redstone block and a three-comparator positive test with a repeater.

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
| `abs` | absolute difference | 5 | 4 |
| `carry` | 15 if A + B ≥ 16, else 0 | 5 | 5 |
| `wrap` | (A + B) mod 16 | >6 | unknown |

These bounds apply to a single-output, acyclic network with two-input comparators, free fan-out, lossless edges and sources A, B, 0, 1 and 15. They exclude dust merges, wire decay and physical routing costs. Depth counts comparator stages along the longest path.

The default budget is four gates. Use `--max N` for 0 through 6. A budget miss returns a nonzero exit code. For a custom function, supply 256 hexadecimal digits, ordered by A then B. Each row in [min.hex](../examples/min.hex) fixes A and sweeps B from 0 to 15. Whitespace is ignored.

### Addition with carry output

`adder` synthesizes a sequence of intermediate truth tables. Each search can reuse all earlier signals. The stages compute the saturated sum, excess over 15, carry, excess over 16, then the wrapped sum. This yields **10 logical comparators at depth 7**. The decomposition is hand-selected, so global minimality remains open.

For example, 9 + 7 produces sum 0 and carry 15. With 15 + 15 the sum is 14 and carry is 15. Carry uses full signal strength for true.

This is a hexadecimal half adder. It has no carry input. The exported [7 × 5 build](../examples/adder.nbt) needs **one barrel for A and one for B**. The printed comparator network is a logic model. For export, a separate [layout search](../src/joint.rs) targets the same two truth tables with dust and repeaters available.

The top layer looks like this with north at the top. Arrows point toward the output of each device.

```text
15  S>  ##  S>  ##  ..  --
--  C^  ##  ..  15  S>  SUM
--  ##  C^  --  15  OUT ##
--  A   ##  C>  Sv  R^  C^
--  --  B   ##  S>  ..  ..
```

`S` means subtract, `C` compare, `R` one-tick repeater, `15` full barrel, `##` smooth stone, `..` dust and `--` air. SUM and OUT are dust on gold blocks for the wrapped sum and carry respectively. A is on blue concrete and B on orange. Use smooth stone under the remaining components.

**Connecting carry.** OUT is surrounded. To take carry east, replace the floor block immediately east of its gold support with a repeater pointing east at minimum delay. Keep the stone above it. Place dust one block farther east at the same height as the repeater. Support both from below. This tested connection extends the build by one column and needs an extra support layer. The [previous 6 × 6 version](../verification/before/v3_adder.nbt) has an exposed carry pad if you need both signals on the top layer.

The hand-designed output stage uses one repeater to drive OUT and suppress the low branch on overflow. A two-piece dust path reduces the excess by one. The solver pairs branches by matching barrel coordinates. Two comparators read different barrels through the same stone at right angles. Strongly powered blocks let the signals turn without extra comparators. The half-adder search limits the rectangle to 36 cells, ranks by comparator plus repeater count, then footprint and occupied cells, and checks all 256 inputs before export.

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

- [Search](../src/search.rs) packs 256 rows into four bit planes. A bitwise borrow chain computes subtraction and comparison. Iterative deepening uses fixed-size stack storage. It skips duplicate functions, interchangeable gate orderings and prefixes with too many disconnected outputs to finish.
- [Verification](../src/specs.rs) evaluates each result with scalar arithmetic on all 256 pairs. The physical checks use the same inputs. Measure timing and update behavior with the [vanilla tests](../verification/README.md).
- [Tests](../tests/cli.rs) cover CLI failures, custom input and decompressed structure fixtures. Unit tests cross-check the search against unpruned enumeration through two gates.

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```
