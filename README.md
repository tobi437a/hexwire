# Hexwire

Hexwire searches for small analog redstone circuits in Rust. Each wire carries a number from 0 to 15. Give it a two-input truth table and it searches comparator networks in order of gate count, breaking ties by depth. It can also build a two-output 4-bit adder and export structures for Minecraft Java Edition 1.21.1.

## Try it

Use stable Rust with Cargo and run these commands from the repository root.

```sh
cargo run --release -- solve sat-add
cargo run --release -- solve --table examples/min.hex
cargo run --release -- solve carry --max 5
cargo run --release -- adder --nbt adder.nbt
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

The default budget is four gates. Use `--max N` for 0 through 6. A budget miss returns a nonzero exit code. For a custom function, supply 256 hexadecimal digits, ordered by A then B. Each row in [min.hex](examples/min.hex) fixes A and sweeps B from 0 to 15. Whitespace is ignored.

### Full adder

`adder` synthesizes a sequence of intermediate truth tables. Each search can reuse all earlier signals. The stages compute the saturated sum, excess over 15, carry, excess over 16, then the wrapped sum. This yields **10 logical comparators at depth 7**. The decomposition is hand-selected, so global minimality remains open.

For example, 9 + 7 produces sum 0 and carry 15. With 15 + 15 the sum is 14 and carry is 15. Carry uses full signal strength for true.

## Load a structure

The repository includes two gzip-compressed [Java structure files](https://minecraft.wiki/w/Structure_file). Their block layouts have passed model checks. Vanilla behavior and transient timing still need in-game verification.

| File | Size (X × Y × Z) | Physical comparators | Outputs |
| --- | --- | ---: | --- |
| [sat_add.nbt](examples/sat_add.nbt) | 4 × 2 × 5 | 6 | saturated sum |
| [adder.nbt](examples/adder.nbt) | 9 × 2 × 16 | 28 | wrapped sum, carry |

1. In a Java 1.21.1 test world, put the chosen file under `generated/hexwire/structures/` in the world folder. Load `hexwire:adder` or `hexwire:sat_add` with a [structure block](https://minecraft.wiki/w/Structure_Block) in Load mode. Use an empty area with clearance on every side. Unoccupied cells in the template leave existing blocks in place.
2. Set each barrel named **A** on blue concrete to the same fill level. Do the same for **B** on orange concrete. Empty barrels give 0 and full barrels give 15. Leave the composter at level 1.
3. After the circuit settles, inspect the power of the dust on gold blocks. With no rotation the northern output is sum and the southern one is carry. As a smoke test, fill every A and B barrel completely and expect 14 and 15 on the full adder.

The planar router works backward from each output. It tries either side port and inserts straight buffers to resolve collisions. It copies shared branches, including input barrels, to avoid analog signal loss. That accounts for the higher physical comparator count. The router can fail within its search budget and requires a comparator at the output. It does not yet route shared inputs, model dust attenuation or optimize 3D placement.

## Implementation and checks

- [Search](src/search.rs) packs 256 rows into four bit planes. A bitwise borrow chain computes subtraction and comparison. Iterative deepening uses fixed-size stack storage. It skips duplicate functions, interchangeable gate orderings and prefixes with too many disconnected outputs to finish.
- [Verification](src/specs.rs) evaluates each result with scalar arithmetic on all 256 pairs. Before export, [the layout checker](src/layout.rs) follows the placed blocks and their directions to evaluate the same input space again.
- [Tests](tests/cli.rs) cover CLI failures, custom input and decompressed structure fixtures. Unit tests cross-check the search against unpruned enumeration through two gates.

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

Next steps are differential tests against vanilla, shared wiring with explicit signal-loss budgets and distance-aware 3D placement. For performance experiments on a busy machine, build both variants first, warm up, interleave paired runs in alternating AB/BA order on identical inputs and report paired ratios with dispersion. Recheck outputs and search counts before interpreting timing differences.
