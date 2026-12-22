# Building from truth tables

Start with `cargo run --release --locked -- design within:2 --inputs wire --3d --torches`. With A = 9 and B = 7 the output is 15. Move B to 6 and it falls to zero. The [structure](../verification/fixtures/within_two.nbt) computes both positive differences, merges them, loses two levels over dust, then uses a torch to test for zero.

## Targets

| Target | Output |
| --- | --- |
| `eq`, `ne` | 15 for equal or unequal inputs respectively, otherwise 0 |
| `within:N` | 15 when the absolute difference is at most N |
| `range:L:H` | 15 when L ≤ A ≤ H, otherwise 0. For a threshold use `range:L:15` |
| `mul-lo mul-hi` | Both digits of A × B. Read the product as O1 + 16 × O2 |
| `div`, `mod` | Integer quotient or remainder of A divided by B, both defined as zero at B = 0 |
| `avg`, `inc`, `dec` | Floor of (A+B)/2, capped A+1 or clamped A−1 |
| `and`, `or`, `xor`, `complement` | Four-bit operations. Complement inverts A |
| `shl`, `shr` | Shift A by B places, zero fill, keep four bits |
| `bit`, `set-bit` | Read bit B of A as 0 or 15, or set it. Bit 0 is least significant. Past bit 3, read 0 or leave A unchanged |
| `priority`, `signed-min` | First nonzero of A and B, or smaller signed four-bit value in two's complement |
| [`alu-mix`](alu.md#combining-arithmetic-and-comparisons) | Capped sum, clamped difference, minimum, maximum. Use wire inputs |

Bounds must be integers from 0 to 15. Use [custom tables](guide.md#design-cli) for other encodings or scaling. All names compile to tables before synthesis.

```sh
cargo run --release --locked -- design abs eq --inputs wire --3d --torches --nbt target/pair.nbt
cargo run --release --locked -- design alu-mix --inputs wire --3d --flow --nbt target/mix.nbt
cargo run --release --locked -- design mul-lo mul-hi --inputs wire --nbt target/product.nbt
cargo run --release --locked -- design --table examples/tables/remap.hex --inputs wire --nbt target/map.nbt
```

## Choosing a circuit

1. Hexwire starts with its bounded flat and staged searches. The [decomposition pass](../src/synthesis/dag.rs) runs when these miss. It indexes candidate signals by every row of their truth tables, including swapped and complemented operands. Equivalent expressions share a node. A lower expression cost replaces the definition for all consumers. This estimate counts expression steps and can differ from the final device count.
2. The compiler tests whether a predicate is an interval of a discovered signal. It can also split a table on C or D recursively, or choose a binary intermediate whose two branches match available expressions on the active rows. The circuit cache is local to the compilation. Physical placement may need separate readers on a shared input.
3. For two or four modes, [stacking](../src/synthesis/modes.rs) can join small planar circuits at a common input pitch. They share input buses and a result. Each operation has its own layer. This search is bounded. An arbitrary 512- or 1,024-row table can still fail.
4. When each output bit depends only on the same bit of A and B, the [bitwise builder](../src/synthesis/bitwise.rs) peels off one bit at a time with a repeated four-block section. This covers AND, OR, XOR, their complements and versions with inverted inputs.
5. For one or two 256-row outputs, the [ROM](../src/synthesis/rom.rs) fallback first looks for a single four-bit address that determines every output. A 16-entry remap suffices when such an address can be routed. Otherwise it builds a full 16 × 16 table with one input per operand. Use `--rom` to skip straight to lookup. The command prints a warning when a design ends in a table this large.

A full ROM stacks 16 rows at a three-block pitch. Each row decodes B with adjacent thresholds. Only the matching column passes its numbered barrel strength. Either positive difference between A and the row index disables that row. An isolated output column carries the selected value to dust on gold on the roof. A second output mirrors the data bank across the same address bus.

**Set limits for a small build.** Try `--max 10 --depth 5`. Without explicit limits the expanded fallback can use the full 48-block height even with `--3d`. A full ROM needs 24 × 48 × 48 for one output or 43 × 48 × 48 for two. It cannot satisfy `--2d`, `--flow` or tiling. The ROM has fixed routing. Ranking options apply where the solver compares candidates. Add `--verbose` to print large plans.

Leave numbered barrels as loaded. For a manual build use empty barrels for 0, one unstackable item for 1, twice the desired strength minus two unstackable items for 2–14, and all 27 slots for 15. The plan labels fixed strengths 0–14 as B0 through B14. Only barrels on colored input markers should change.

## Vanilla Java 26.4.1

| Output | Devices | X × Y × Z | Standard mean / peak | Stress mean / peak | Glitch trials in stress |
| --- | ---: | --- | ---: | ---: | ---: |
| [Equality](../verification/fixtures/equal.nbt) | 5 | 5 × 3 × 4 | 1.449 / 6 | 1.974 / 6 | 138 |
| [Inequality](../verification/fixtures/unequal.nbt) | 5 | 5 × 4 × 4 | 0.848 / 6 | 1.816 / 6 | 79 |
| [Within two](../verification/fixtures/within_two.nbt) | 6 | 8 × 4 × 3 | 2.613 / 6 | 1.226 / 6 | 0 |
| [Range 3–9](../verification/fixtures/in_range.nbt) | 5 | 5 × 3 × 4 | 1.859 / 4 | 1.516 / 4 | 0 |
| [Distance and equality](../verification/fixtures/abs_equal.nbt) | 5 | 5 × 3 × 4 | 3.691 / 6 | 3.836 / 6 | 774 |
| [Signal remap](../verification/fixtures/rom_remap.nbt) | 165 | 9 × 2 × 48 | 65.777 / 72 | 58.911 / 72 | 0 |
| [Bitwise AND](../verification/fixtures/bit_and.nbt) | 54 | 19 × 4 × 12 | 22.934 / 36 | 20.140 / 36 | 735 |
| [Bitwise OR](../verification/fixtures/bit_or.nbt) | 55 | 21 × 4 × 12 | 24.504 / 38 | 19.108 / 38 | 714 |
| [Bitwise XOR](../verification/fixtures/bit_xor.nbt) | 58 | 19 × 4 × 12 | 26.613 / 36 | 23.143 / 36 | 942 |
| [XOR by lookup](../verification/fixtures/rom_xor.nbt) (`--rom`) | 3,366 | 24 × 48 × 48 | 222.953 / 228 | 214.494 / 228 | 1,352 |
| [Product](../verification/fixtures/rom_product.nbt) | 6,002 | 43 × 48 × 48 | 217.891 / 228 | 208.682 / 228 | 1,198 |

Measurements use game ticks and include supports in dimensions. Both XOR builds use barrel inputs. The other builds use wire inputs with two ticks deducted for the external comparator. Standard covers 512 trials and stress covers 2,016 including standard. The first five builds use 36-tick windows. Bitwise and lookup tests use 240 ticks and a longer initial settling period. Zero sampled glitches cannot guarantee safe asynchronous use. The simulator omits torch burnout.

All ten anonymous-table cases passed `python verification/coverage.py`, including a random function. This checks NBT generation and physical simulation. In a separate vanilla run, two random 256-row outputs on one barrel-input ROM passed 512 trials and peaked at 230 game ticks. Run [GameTest](../verification/README.md#reproduce) separately for in-game results. The ROM provides coverage at high cost. Neither these results nor bounded failures establish optimality.
