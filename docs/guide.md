# Using Hexwire

[Project overview](../README.md) · [Benchmarks and verification](../verification/README.md) · [Carry-cancel adders](cca.md)

## Load a structure

Hexwire exports gzip Java structure files (DataVersion 3955, tested in Java **26.4.1**). Copy any `.nbt` from [`examples/`](../examples/) or [the benchmark fixtures](../verification/fixtures/) into `generated/hexwire/structure/` in a 26.4.1 test world (1.21.1 uses `structures/`), then load it with a [structure block](https://minecraft.wiki/w/Structure_Block) in an empty area.

- **Barrel inputs (default):** Set **A** (blue concrete), **B** (orange concrete), and optional binary **C** (lime concrete, `0` or `15`). Leave **15** barrels full and **1** composters at level 1.
- **Wire inputs (`--inputs wire`):** Drive perimeter smooth-stone blocks on blue (**A**), orange (**B**), or lime (**C**) concrete with an external comparator pointing into each stone.
- **Outputs:** Read redstone dust on gold blocks after settling. Without rotation, scan pads from bottom to top, then north to south, then west to east (`O1`, then `O2`).

| Inputs `(A, B, C)` | Full adder `(sum, carry)` | Full subtractor `(diff, borrow)` | Split add `(sat, excess)` |
| --- | --- | --- | --- |
| `(9, 6, 0)` | `(15, 0)` | `(3, 0)` | `(15, 0)` |
| `(9, 6, 15)` | `(0, 15)` | `(2, 0)` | `—` |
| `(5, 5, 15)` | `(11, 0)` | `(15, 15)` | `—` |
| `(15, 15, 15)` | `(15, 15)` | `(15, 15)` | `(15, 15)` |

## Design CLI
```sh
cargo run --release -- design --table examples/tables/torch_le.hex --3d --torches --inputs wire --flow --max 2 --nbt torch_le.nbt
cargo run --release -- design --table examples/tables/slab_loss4.hex --height 6 --size 3x1 --max 1 --nbt slab_loss4.nbt
cargo run --release -- design min max --svg sort.svg --nbt sort.nbt
cargo run --release -- cca --slices 4 --svg cca4.svg --nbt cca4.nbt
cargo run --release -- design full-sum full-carry --3d --glitch-free --nbt low_stack_full_adder.nbt
cargo run --release -- design abs --height 3 --inputs wire --max 4 --flow --size 4x3
cargo run --release -- design full-carry --inputs wire --max 7 --nbt wire_full_carry.nbt
cargo run --release -- design wrap carry --2d --fast --svg fast_adder.svg --nbt fast_adder.nbt
cargo run --release -- design wrap-sub borrow --2d --compact --svg subtractor.svg --nbt subtractor.nbt
cargo run --release -- design sat-add --inputs wire --flow --svg auto_wire_sat_add.svg --nbt auto_wire_sat_add.nbt
cargo run --release -- design full-sum full-carry --inputs wire --flow --svg flow_full_adder.svg --nbt flow_full_adder.nbt
cargo run --release -- design full-diff full-borrow --svg stack_full_subtractor.svg --nbt stack_full_subtractor.nbt
cargo run --release -- design carry --3d --inputs wire --tile z:3 --max 3 --slices 2 --svg tile_carry.svg --nbt tiled2_carry.nbt
cargo run --release -- design full-sum full-carry --inputs wire --tile y:4 --slices 4 --svg tile_full_adder.svg --nbt tiled4_full_adder.nbt
cargo run --release -- design --table examples/tables/borrow.hex --table examples/tables/tolerance.hex --max 6 --depth 3 --size 4x7
```

### Flags
- `--max N` (1–24) caps the total number of comparators, repeaters and torches. Flat search runs up to 6 devices (fewer for wire/3-input). Staged and two-stage searches scale up to `--max`.
- `--depth N` (1–24): Cap longest device chain (including readers).
- `--size WxL`: Constrain floor bounding box (rotations tried; up to 48 × 48).
- By default, `design` runs both searches in sequence and picks the better verified build. The spatial search allows four blocks of height including supports. If only one search succeeds, its result wins. Exact ties keep the planar result.
- In four alternating AB/BA release pairs after warm-up, exporting wire minimum with flow, absolute difference, capped sum and full borrow took a median 2.12 seconds together versus 0.21 seconds with the old planar default (9.0 to 10.5 times as long per pair). These local timings vary with hardware and targets.
- Use `--2d` for the original planar search or `--3d` for the spatial search alone. Both can return flat layouts. `--height H` selects spatial search with a limit of 2–48 blocks including supports. Vertical tiling selects spatial search and defaults to the pitch limit. These spatial options conflict with `--2d`.
- Choose one ranking mode. Default minimizes devices, then peak and mean game ticks. `--compact` favors floor area at minimum devices. `--fast` favors speed across device counts. [`--glitch-free`](glitches.md) minimizes trials with extra output changes, then total extra changes, before the default criteria. It may add delay buffers within `--max` and `--depth`. Check the reported count before connecting a latch.
- `--inputs barrel|wire`: `barrel` uses one shared barrel per input; `wire` exposes strongly powered perimeter input stones for bus-driven circuits.
- `--flow`: Pin all inputs to the West edge and all outputs to the East edge.
- `--tile z:P|y:P`: Enforce fixed-pitch tileable/stackable layouts along Z (`z:1..24`, side-by-side) or Y (`y:2..24`, stacked vertically; implies `--3d` with body height `<= P`). Implies `--flow`, guarantees zero cross-slice redstone interference by exact per-slice physical isomorphism on tiled copies, and for 3-input carry/borrow circuits (`--inputs wire`) aligns `A`/`B` on West, `Sum`/`Diff` on East, and `Cout` directly onto the next slice's `Cin` port (verified by 512-state 2-slice chained simulation).
- `--slices N` (1–16, requires `--tile`): Assemble and export `N` tiled copies directly into `--nbt` (automatically replacing interior `Cout` pads with the next slice's strongly powered `Cin` smooth stone on carry-chained builds).
- `--internal-flag`: Allow a staged binary flag pad inside the rectangle to save a repeater and floor cells.
- `--table FILE`: Supply a custom 256-digit (2-input, `A` then `B`) or 512-digit (3-input, `C=0` block then `C=15` block) hex truth table. Whitespace is ignored.
- Use `--svg PATH` for a floor plan (single slice when combined with `--slices N`) and `--nbt PATH` for a Minecraft structure. Stacks have one panel per Y layer starting at the bottom, with hatched supports.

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
| `generate` / `cancel` | `15` if `A+B > 15` / `A+B < 15` | `propagate` | `15` if `A+B = 15` |

`adder --nbt` and `split-add --nbt` route through the same general physical solver as `design wrap carry` and `design sat-add excess`.

## How synthesis and verification work
1. **Bit-parallel search ([`search.rs`](../src/search.rs), [`design.rs`](../src/design.rs)):** Packs 256 rows (4 words) or 512 rows (8 words) into four bit planes. Evaluates subtraction, comparison, repeaters, torches, dual-side masking, internal straight-dust attenuation, and dust merges in parallel.
2. **Staged & two-stage synthesis ([`stages.rs`](../src/stages.rs), [`compose.rs`](../src/compose.rs)):** Two-output problems with a binary `0/15` flag split into flag-off/flag-on branches (up to 4 devices each) with common-subexpression sharing. Single-output 3-input flags (`full-carry`, `full-borrow`) synthesize disjoint half-masks merged onto one pad. Carry/borrow-in arithmetic (`full-sum full-carry`, `full-diff full-borrow`) decomposes into a 2-input half stage coupled into a decrement stage (in 3D, Stage 1 synthesizes `15 − S1` directly for addition to skip the intermediate inverter) plus a 2D or 3D one-way flag OR bridge, optional wire `C` bus, and `--flow` West→East port routing.
3. **Planar routing, 3D placement & tileability ([`fabric.rs`](../src/fabric.rs), [`fabric3d.rs`](../src/fabric3d.rs), [`tile.rs`](../src/tile.rs), [`settled.rs`](../src/settled.rs)):** Places shared inputs, strongly powered stone forks (preventing merge backfeed), and turns on an `O(1)` grid. Under `--tile`, checks exact per-slice physical isomorphism on 2–3 tiled copies (rejecting any cross-slice dust, strong/weak power, arm reshaping, or diode coupling) and runs 512-state 2-slice chained simulation for carry/borrow builds. Independently verifies all 256/512 settled states, rejects feedback loops and multi-driver conflicts, and runs a bit-parallel 512-transition tick simulator modeling same-tick diode cascades.

### 3D layouts
The [3D placer](../src/fabric3d.rs) tries top slabs automatically. Use the first two [CLI commands](#design-cli) for the torch and slab examples. For [barrel absolute difference](../verification/fixtures/stack_abs.svg) try `design abs --3d --max 5`. For [wire absolute difference](../verification/fixtures/wire_abs.svg) try `design abs --3d --inputs wire --max 4`.
- `--torches` allows standing torches (`T`) in spatial search. Each reads its support and outputs 15 for zero power or 0 otherwise after two game ticks. It powers nearby dust and rear inputs, and strongly powers a conducting block above. A torch on a top slab supplies a constant 15. The [A ≤ B example](../examples/torch_le.nbt) tests whether subtracting B from A gives zero. Rapid switching can burn out a torch. The simulator assumes settled inputs between trials and omits burnout.
- The search starts with adjacent diodes, then same-layer dust and stone. Separate passes try one to four connections that change height. Strong power can feed dust above or below stone, dust supports can feed lower rear ports, and lossy wires can climb or descend.
- A fixed root facing and a single choice of the first off-axis direction eliminate horizontal rotations and reflections. At completion the placer selects an orientation for `--size`, `--flow` and pad order. Up and down remain distinct.
- Default ranking uses devices, peak ticks, total ticks over 512 transitions, volume, footprint, then block count. `--compact` puts footprint and volume just after devices. `--fast` puts the two timing measures first. Dimensions are X × Y × Z, including supports.
- Each partial layout bounds the final box and the earliest possible delay of changing outputs. Branch-and-bound cuts off a partial build when its best possible score cannot improve the current result. During physical simulation, the last incorrect tick seen for each transition gives a tighter lower bound. This accounts for glitches and same-tick cascades.

Run `cargo run --locked -- probes-3d target/probes` to export the 18 fixed and two synthesized structures in [probes.rs](../src/probes.rs). Load them into empty space. Run the [GameTest comparison](../verification/README.md#3d-signal-traces) after changing a layout or the simulation.

- `Pos(x, y, z)` uses positive Y for up. Rotating or reflecting a board preserves height. A comparator or repeater always faces its horizontal rear input.
- [Grid](../src/grid.rs) materializes missing supports and shares existing supports with the [NBT writer](../src/nbt.rs). Stone, glass and top slabs may hang over air in a stack. Use stone under marked ports so the exporter can color it. The limit is 48 × 48 × 48 including supports.
- The [physical verifier](../src/physical.rs) compiles directed paths from each dust position back to its drivers. The shortest path from each driver sets its loss. A device update refreshes only the dust it can reach. For timing, each transition has its own queue. Inputs arrive in A, B, C order. Devices with equal priority fire in the order they were scheduled. A brief change can schedule a comparator even if its inputs change back before the tick ends. The model approximates dust notification order without absolute world coordinates.
- Conductive steps pass dust power both ways with one strength lost per hop. Glass and dry smooth stone top slabs (`TS`) only pass power upward. The lower dust shows a side arm at a slab and an upward arm at glass. The [slab example](../examples/slab_loss4.nbt) folds four hops into a 3 × 6 × 1 stack for `max(0, A − 4)`. A conducting block over the lower dust cuts a step. See [redstone dust](https://minecraft.wiki/w/Redstone_Dust) and [redstone mechanics](https://minecraft.wiki/w/Redstone_mechanics).
- Strong power feeds dust above, below and beside a block. Dust weakly powers its support and blocks in the direction of its arms. Weak power feeds rear ports but cannot refresh dust. Dust turns toward comparator sides. Repeaters connect along their axis. A [comparator](https://minecraft.wiki/w/Redstone_comparator) can read a container through one conducting block unless rear power reaches 15.

### Limits
- Spatial placement tries a limited set of routes with a bounded search budget. A failed search does not prove impossibility. For wire-input full adders and subtractors, use `--3d` to skip a potentially long planar search. The automatic and spatial searches produced the same [wire full adder with flow](../verification/fixtures/flow_full_adder.svg).
- Wire input stones and external output pads must sit on the horizontal perimeter. Stacking enables wire `abs`, `full-carry`, `full-borrow`, and 3D wire/flow full adders and subtractors (e.g. [flow full adder](../verification/fixtures/flow_full_adder.svg), [wire half subtractor](../verification/fixtures/wire_subtractor.svg)). The physical verifier covers feed-forward circuits and rejects active feedback and repeater locking.
- Glitch estimates cover 512 transitions on a single slice. The simulator can miss same-tick effects and vanilla update order can differ. Even a zero count needs in-game testing, especially after tiling.

## Tests
```sh
cargo fmt --check
cargo test --locked -j 2
cargo clippy --locked -j 2 --all-targets -- -D warnings
```
