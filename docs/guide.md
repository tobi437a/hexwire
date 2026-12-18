# Using Hexwire

[Project overview](../README.md) · [Benchmarks and verification](../verification/README.md)

## Load a structure

Hexwire exports gzip Java structure files (DataVersion 3955, tested in Java **26.4.1**). Copy any `.nbt` from [`examples/`](../examples/) into `generated/hexwire/structure/` in a 26.4.1 test world (1.21.1 uses `structures/`), then load it with a [structure block](https://minecraft.wiki/w/Structure_Block) in an empty area.

- **Barrel inputs (default):** Set **A** (blue concrete), **B** (orange concrete), and optional binary **C** (lime concrete, `0` or `15`). Leave **15** barrels full and **1** composters at level 1.
- **Wire inputs (`--inputs wire`):** Drive perimeter smooth-stone blocks on blue (**A**), orange (**B**), or lime (**C**) concrete with an external comparator pointing into each stone.
- **Outputs:** Read redstone dust on gold blocks after settling. Without rotation, pads are ordered north-to-south, breaking ties west-to-east (`O1`, then `O2`).

| Inputs `(A, B, C)` | Full adder `(sum, carry)` | Full subtractor `(diff, borrow)` | Split add `(sat, excess)` |
| --- | --- | --- | --- |
| `(9, 6, 0)` | `(15, 0)` | `(3, 0)` | `(15, 0)` |
| `(9, 6, 15)` | `(0, 15)` | `(2, 0)` | `—` |
| `(5, 5, 15)` | `(11, 0)` | `(15, 15)` | `—` |
| `(15, 15, 15)` | `(15, 15)` | `(15, 15)` | `(15, 15)` |

## Design CLI

```sh
cargo run --release -- design min max --svg sort.svg --nbt sort.nbt
cargo run --release -- design wrap carry --fast --svg fast_adder.svg --nbt fast_adder.nbt
cargo run --release -- design wrap-sub borrow --compact --svg subtractor.svg --nbt subtractor.nbt
cargo run --release -- design sat-add --inputs wire --flow --svg wire_sat_add.svg --nbt wire_sat_add.nbt
cargo run --release -- design full-sum full-carry --svg full_adder.svg --nbt full_adder.nbt
cargo run --release -- design full-diff full-borrow --svg full_subtractor.svg --nbt full_subtractor.nbt
cargo run --release -- design --table examples/borrow.hex --table examples/tolerance.hex --max 6 --depth 3 --size 4x7
```

### Flags

- `--max N` (1–24): Cap total comparators and repeaters. Flat search runs up to 6 devices (fewer for wire/3-input); staged and two-stage search scale up to `--max`.
- `--depth N` (1–24): Cap longest device chain (including readers).
- `--size WxL`: Constrain floor bounding box (rotations tried; up to 48 × 48).
- **Ranking modes:** Default minimizes devices, then simulated game ticks (peak → mean), then area. `--compact` prioritizes smallest floor area after devices. `--fast` prioritizes lowest game ticks even if it adds a device (cannot combine with `--compact`).
- `--inputs barrel|wire`: `barrel` uses one shared barrel per input; `wire` exposes strongly powered perimeter input stones for bus-driven circuits.
- `--flow`: Pin all inputs to the West edge and all outputs to the East edge.
- `--internal-flag`: Allow a staged binary flag pad inside the rectangle to save a repeater and floor cells.
- `--table FILE`: Supply a custom 256-digit (2-input, `A` then `B`) or 512-digit (3-input, `C=0` block then `C=15` block) hex truth table. Whitespace is ignored.
- `--svg PATH` / `--nbt PATH`: Write a top-down floor plan or Minecraft structure.

### Built-in targets

| Target | Meaning | Target | Meaning |
| --- | --- | --- | --- |
| `sub` | `max(0, A − B)` | `wrap` | `(A + B) mod 16` |
| `cmp` | `A` if `A ≥ B`, else `0` | `wrap-sub` | `(A − B) mod 16` |
| `complement` | `15 − A` | `full-carry` | `15` if `A + B + cin ≥ 16` |
| `min` / `max` | smaller / larger of `A, B` | `full-borrow` | `15` if `A < B + bin` |
| `abs` | `|A − B|` | `full-sum` | `(A + B + cin) mod 16` |
| `sat-add` / `excess` | `min(15, A+B)` / `max(0, A+B−15)` | `full-diff` | `(A − B − bin) mod 16` |
| `carry` / `borrow` | `15` if `A+B ≥ 16` / `A < B` | `solve <t>` | Logical comparator DAG (0–6 gates) |

`adder --nbt` and `split-add --nbt` route through the same general physical solver as `design wrap carry` and `design sat-add excess`.

## How synthesis and verification work

1. **Bit-parallel search ([`search.rs`](../src/search.rs), [`design.rs`](../src/design.rs)):** Packs 256 rows (4 words) or 512 rows (8 words) into four bit planes. Evaluates subtraction, comparison, repeaters, dual-side masking, internal straight-dust attenuation, and dust merges in parallel.
2. **Staged & two-stage synthesis ([`stages.rs`](../src/stages.rs), [`compose.rs`](../src/compose.rs)):** Two-output problems with a binary `0/15` flag split into flag-off/flag-on branches (up to 4 devices each) with common-subexpression sharing. Single-output 3-input flags (`full-carry`, `full-borrow`) synthesize disjoint half-masks merged onto one pad. Carry/borrow-in arithmetic (`full-sum full-carry`, `full-diff full-borrow`) decomposes into a 2-input half stage coupled into a 5 × 5 decrement stage (complementing `15 − S1` for addition) with a perimeter one-way flag OR bridge.
3. **Planar routing & tick simulation ([`fabric.rs`](../src/fabric.rs), [`settled.rs`](../src/settled.rs)):** Places shared inputs, strongly powered stone forks (preventing merge backfeed), and turns on an `O(1)` grid. Independently verifies all 256/512 settled states, rejects feedback loops and multi-driver conflicts, and runs a bit-parallel 512-transition tick simulator modeling same-tick diode cascades.

### Limits

- All layouts are single-layer 2D and carry no global optimality proof.
- With `--inputs wire`, forcing all inputs and outputs onto the outer perimeter is impossible in flat 2D for circuits whose dependency graph contains a `K_{2,3}` across `{A, B, O1}` (such as `abs`, `wrap-sub borrow`, `full-carry`, and `full-borrow`). Planar bus circuits (`max`, `min`, `sat-add`, `carry`, `min max`, `sat-add excess`) route cleanly.
- The tick simulator approximates vanilla `LevelTicks` closely but does not model every block-update tie-break; always verify timing in Minecraft.

## Tests

```sh
cargo fmt --check
cargo test --locked -j 2
cargo clippy --locked -j 2 --all-targets -- -D warnings
```
