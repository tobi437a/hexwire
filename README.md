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

### Addition with carry output

`adder` synthesizes a sequence of intermediate truth tables. Each search can reuse all earlier signals. The stages compute the saturated sum, excess over 15, carry, excess over 16, then the wrapped sum. This yields **10 logical comparators at depth 7**. The decomposition is hand-selected, so global minimality remains open.

For example, 9 + 7 produces sum 0 and carry 15. With 15 + 15 the sum is 14 and carry is 15. Carry uses full signal strength for true.

This is a hexadecimal half adder. It has no carry input. Each of A and B still needs four matching barrels because the router duplicates shared branches. A practical next goal is one physical port per input.

## Headless Minecraft results

The examples use the Java 1.21.1 structure format (DataVersion 3955). The game tested here was **Java Edition 26.4.1**, which loaded those files directly through its template manager. Compatibility with the 1.21.1 game itself remains untested.

I reconstructed the [three-subtractor method published by ReddinX](https://www.minecraftforum.net/forums/minecraft-java-edition/redstone-discussion-and/redstone-creations/2577457-3x3-4-bit-analog-adder) with two barrel readers and one dust output to match the capped adder's interface. Footprints include those connections. The reconstruction uses filled end portal frames for constant signals. The dimensions below describe the measured reconstruction, not the original author's advertised core.

| Build | Footprint | Comparators | Repeaters | Mean game ticks | Longest observed | Errors |
| --- | --- | ---: | ---: | ---: | ---: | ---: |
| Capped, hand-built reference | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Capped, original Hexwire | 4 × 5 | 6 | 0 | 5.941 | 10 | 0/512 |
| Capped, current Hexwire | 4 × 4 | 5 | 0 | 4.535 | 8 | 0/512 |
| Sum and carry, original Hexwire | 9 × 16 | 28 | 0 | 14.180 | 18 | 0/512 |
| Sum and carry, current Hexwire | 7 × 14 | 18 | 2 | 10.297 | 12 | 0/512 |

The capped adder tied the reconstruction on all 512 trials. The sum-and-carry build settled sooner than [its original version](verification/before) on 502 trials and tied on 10. There is no human baseline here for sum and carry.

To reproduce, install vanilla Java Edition 26.4.1 through the launcher, JDK 25 and Python 3.11+. Run `python verification/run.py` from the repository. Use `--minecraft PATH` and `--jdk PATH` for custom installation roots. The script runs the installed game code locally in a temporary world under `target`. The console log is written to `target/gametest.log`. No Minecraft binaries are distributed.

The [probe](verification/Probe.java) places all five builds in the same GameTest world, allows 40 ticks to settle and applies the same input pair to all builds within each tick, reversing build order on alternate trials. It verifies barrel levels and reads actual dust power every game tick. Delay is the first tick from which all outputs stay correct for the remainder of a 36-tick window. An unchanged correct output can score zero. The test visits every input pair in two shuffled orders. This samples transitions and does not guarantee glitch-free operation, a worst-case bound across every transition or a sustainable clock rate.

## Load a structure

The repository includes two gzip-compressed [Java structure files](https://minecraft.wiki/w/Structure_file).

| File | Size (X × Y × Z) | Outputs |
| --- | --- | --- |
| [sat_add.nbt](examples/sat_add.nbt) | 4 × 2 × 4 | saturated sum |
| [adder.nbt](examples/adder.nbt) | 7 × 2 × 14 | wrapped sum, carry |

1. In a Java 26.4.1 test world, put the file under `generated/hexwire/structure/` in the world folder. Java 1.21.1 uses `generated/hexwire/structures/`. Load `hexwire:adder` or `hexwire:sat_add` with a [structure block](https://minecraft.wiki/w/Structure_Block) in Load mode. Use an empty area with clearance on every side. Unoccupied cells in the template leave existing blocks in place.
2. Set each barrel named **A** on blue concrete to the same fill level. Do the same for **B** on orange concrete. Empty barrels give 0 and full barrels give 15. Leave the barrel named **15** full and the composter at level 1.
3. After the circuit settles, inspect the power of the dust on gold blocks. With no rotation the northern output is sum and the southern one is carry. As a smoke test, fill every A and B barrel completely and expect 14 and 15 on the two-output adder.

The exporter substitutes a full barrel where a redstone block would power an adjacent comparator by accident. It also recognizes a three-comparator chain that converts any positive power to 15 and replaces it with a single repeater when fed by another gate.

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

Next steps are shared wiring with explicit signal-loss budgets and distance-aware 3D placement. For performance experiments on a busy machine, build both variants first, warm up, interleave paired runs in alternating AB/BA order on identical inputs and report paired ratios with dispersion. Recheck outputs and search counts before interpreting timing differences.
