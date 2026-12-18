# Using Hexwire

[Project overview](../README.md) · [Benchmark methods and results](../verification/README.md)

## Load a structure

The repository includes three gzip-compressed [Java structure files](https://minecraft.wiki/w/Structure_file).

| File | Size (X × Y × Z) | Outputs |
| --- | --- | --- |
| [sat_add.nbt](../examples/sat_add.nbt) | 4 × 2 × 4 | saturated sum |
| [adder.nbt](../examples/adder.nbt) | 7 × 2 × 5 | wrapped sum, carry |
| [split_add.nbt](../examples/split_add.nbt) | 7 × 2 × 4 | saturated sum, excess over 15 |

1. In a Java 26.4.1 test world, put the file under `generated/hexwire/structure/` in the world folder. Java 1.21.1 uses `generated/hexwire/structures/`. Load `hexwire:adder`, `hexwire:split_add` or `hexwire:sat_add` with a [structure block](https://minecraft.wiki/w/Structure_Block) in Load mode. Use an empty area with clearance on every side. Unoccupied cells in the template leave existing blocks in place.
2. Set **A** on blue concrete and **B** on orange concrete. Empty barrels give 0 and full barrels give 15. Leave all barrels named **15** full.
3. After the circuit settles, inspect the dust on gold blocks. With no rotation the northern output is the sum. The southern output is carry for `adder` or excess for `split-add`. Try 9 + 7 to see the difference.

| Inputs | Half adder (sum, carry) | Split adder (capped, excess) |
| --- | --- | --- |
| 9 + 6 | 15, 0 | 15, 0 |
| 9 + 7 | 0, 15 | 15, 1 |
| 15 + 15 | 14, 15 | 15, 15 |

The exporter substitutes a full barrel where a redstone block would power an adjacent comparator by accident. It also recognizes a three-comparator chain that converts any positive power to 15 and replaces it with a single repeater when fed by another gate.

The general single-output router works backward from its output. It tries either side port and inserts straight buffers to resolve collisions. It can copy shared branches, including input barrels, to avoid signal loss. The router can fail within its search budget and requires a logical comparator at the output. Both two-output adders share their input barrels. The half adder also uses deliberate dust attenuation.

## Search for a circuit

Use stable Rust with Cargo and run these commands from the repository root.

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

The hand-designed output stage uses one repeater to drive OUT and suppress the low branch on overflow. A two-piece dust path reduces the excess by one. The solver pairs branches by matching barrel coordinates. Two comparators read different barrels through the same stone at right angles. Strongly powered blocks let the signals turn without extra comparators. Both layout searches limit the rectangle to 36 cells, rank by comparator plus repeater count, then footprint and occupied cells, and check all 256 inputs before export.

### Splitting a total across two signals

`split-add` provides two strengths that add up to the exact total. The first stops at 15 and the second carries the remaining amount. Both output pads are on the perimeter. The four logical comparators become six in the [physical build](../examples/split_add.nbt), including the two input readers.

```text
--  --  15  S>  SUM --  --
B   C>  ..  S^  --  --  --
--  --  Sv  ..  S<  15  --
--  --  OUT --  ..  C<  A
```

In the central 2 × 2 square, the two dust pieces carry B and 15 − A. The other two corners subtract those strengths in opposite orders. Inverting the shortfall gives SUM. The excess goes straight to OUT. The solver tries different routes for the two inputs around this fixed square.

## Implementation and checks

- [Search](../src/search.rs) packs 256 rows into four bit planes. A bitwise borrow chain computes subtraction and comparison. Iterative deepening uses fixed-size stack storage. It skips duplicate functions, interchangeable gate orderings and prefixes with too many disconnected outputs to finish.
- [Verification](../src/specs.rs) evaluates each result with scalar arithmetic on all 256 pairs. Before export, the [single-output router](../src/layout.rs) or [two-output search](../src/joint.rs) checks the placed blocks over the same inputs.
- [Tests](../tests/cli.rs) cover CLI failures, custom input and decompressed structure fixtures. Unit tests cross-check the search against unpruned enumeration through two gates.

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```
