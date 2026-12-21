# Using Hexwire

[Project overview](../README.md) · [Offline 3D studio](studio.md) · [Expression language](language.md) · [Benchmarks and verification](../verification/README.md) · [Carry-cancel adders](cca.md) · [Routing into an existing machine](routing.md)

## Load a structure

Copy [sort.nbt](../examples/sort.nbt) to `generated/hexwire/structure/` inside a Java **26.4.1** test world. In an empty area, set a [structure block](https://minecraft.wiki/w/Structure_Block) to Load, enter `hexwire:sort`, preview the outline and load it. For another file, replace `sort` with its filename without `.nbt`. The [examples](../examples/) and [benchmark fixtures](../verification/fixtures/) use Java structure format 3955. Testing covers the 26.4.1 runtime.

- For **barrel inputs**, set A on blue concrete and B on orange. If present, set C on lime to 0 or 15. Leave numbered barrels and composters at their supplied strengths.
- For **wire inputs**, point an external comparator into each smooth stone on blue (A), orange (B), lime (C) or magenta (D).
- Read the **outputs** from dust on gold after settling. The plan labels them in the order you requested. Without rotation, scan from bottom to top, then north to south, then west to east.

Try A = 9 and B = 7 on the [half adder](../examples/spatial_adder.svg). The sum wraps to 0 and the carry goes to 15. On the [split adder](../verification/fixtures/split_add.nbt), the same inputs produce 15 and 1. The second pad gives the excess above 15.

## Design CLI

Use stable Rust from the repository root. To work from a schematic, [analyze the existing ports and optimize a copy](import.md). Start with `cargo run --release --locked -- design min max` for a text plan or [`compile FILE.hw`](language.md) for your own expressions. Add `--svg sort.svg --nbt sort.nbt --litematic sort.litematic --schem sort.schem` to save all four formats. Exports and builds above 24 devices print a short report by default. Add `--verbose` for the text plan and available gate equations. Use [`route SITE`](routing.md) for fixed ports, obstacles and deadlines.

| To build | Use after `cargo run --release --locked --` |
| --- | --- |
| Half adder with a carry output | `design wrap carry` |
| Capped sum and the amount above 15 | `design sat-add excess` |
| Switch between capped subtraction and addition | `design --table examples/tables/select_sat.hex --inputs wire --3d --max 4` |
| [Four-operation ALU](alu.md) | `design alu4 --inputs wire --3d --glitch-free` |
| Half subtractor with a borrow output | `design wrap-sub borrow` |
| Full adder on a west-to-east bus | `design full-sum full-carry --3d --inputs wire --flow` |
| Two stacked full adders with ripple carry | `design full-sum full-carry --inputs wire --tile y:4 --slices 2 --nbt ripple.nbt` |
| [16-bit carry-cancel adder](cca.md) | `cca --slices 4 --svg cca4.svg --nbt cca4.nbt` |
| [Torch comparison](../examples/torch_le.svg) | `design --table examples/tables/torch_le.hex --3d --torches --inputs wire --flow --max 2` |
| [Slab attenuator](../examples/slab_loss4.svg) | `design --table examples/tables/slab_loss4.hex --height 6 --size 3x1 --max 1` |

For a custom output, write 16 rows of 16 hex digits. **A selects the row and B the column**, starting at zero. For example, [min.hex](../examples/tables/min.hex) has `0123333333333333` on the A = 3 row. For binary C, append a second table for C = 15 after the C = 0 table. Use `--table FILE` once per custom output, in pad order. Whitespace is ignored.

For [two selectable operations](selectors.md), give both halves in one file and choose `--inputs wire`. C is the mode input. The first half runs at C = 0 and the second at C = 15. Use `--3d` for the larger composed examples. The solver checks the complete layout on all 512 states.

For [four operations](alu.md), use `alu4` or one 1,024-digit table with `--inputs wire`. Supply four grids in (C, D) order (0, 0), (15, 0), (0, 15), (15, 15). The built-in modes are clamped A−B, zero, capped A+B and B. Four-mode designs have one result and do not support tiling.

### Flags

- **Default search** tries compact planar and spatial layouts up to four blocks high including supports. If those searches fail, [composition and lookup](synthesis.md) can use up to 48 layers. Explicit limits still apply. It prefers fewer devices, then lower peak and mean game ticks. Exact ties keep the planar design.
- Choose `--fast` for timing first or `--compact` for the smallest floor at minimum device count. [`--glitch-free`](glitches.md) favors fewer transitions with glitches, then fewer extra changes. It may add delay buffers. Check the residual count before connecting a latch.
- Use `--size WxL` for a floor up to 48 × 48, `--max N` for devices and `--depth N` for the longest chain including readers (positive integers). A device is a comparator, repeater or torch. Flat logic search tries up to six devices. Small networks use up to 24 cells. Larger limits allow expanded layouts.
- Use `--2d` for a quicker planar search or `--3d` for spatial search alone. `--height H` selects spatial search with 2–48 layers including supports. Spatial search can return a flat winner. Add `--torches` to allow standing torches. [Material profiles](primitives.md) add wall torches, constant options and repeater tuning.
- Choose `--inputs barrel` (default) or `--inputs wire`. Use `--flow` for west inputs and east outputs. `--internal-flag` allows a staged binary output inside the footprint.
- Use `--tile z:P` side by side (pitch 1–24) or `--tile y:P` vertically (pitch 2–24, spatial search). Both imply `--flow`. Vertical pitch also sets the default height limit. Chained carry or borrow needs wire inputs.
- With `--tile`, `--slices N` assembles 1–16 copies and checks the structure size even during preview. The NBT includes the whole assembly. The SVG and timing cover one slice. For `cca`, all exports cover the whole adder.

### Built-in targets
| Target | Meaning | Target | Meaning |
| --- | --- | --- | --- |
| `sub` | `max(0, A − B)` | `wrap` | `(A + B) mod 16` |
| `cmp` | `A` if `A ≥ B`, else `0` | `wrap-sub` | `(A − B) mod 16` |
| `complement` | `15 − A` | `full-carry` | `15` if `A + B + cin ≥ 16` |
| `min` / `max` | smaller / larger of `A, B` | `full-borrow` | `15` if `A < B + bin` |
| `abs` | absolute difference | `full-sum` | `(A + B + cin) mod 16` |
| `sat-add` / `excess` | `min(15, A+B)` / `max(0, A+B−15)` | `full-diff` | `(A − B − bin) mod 16` |
| `carry` | `15` if `A+B ≥ 16` | `borrow` | `15` if `A < B` |
| `generate` / `cancel` | `15` if `A+B > 15` / `A+B < 15` | `propagate` | `15` if `A+B = 15` |

See [additional targets](synthesis.md#targets) for comparisons, multiplication, division, bit operations, signal remapping and `alu-mix`. Use `--rom` to go straight to lookup synthesis for one or two 256-row tables.

For full arithmetic, `cin` or `bin` counts as one when C is 15. Use `design --help` for all options and [export commands](../verification/exports.txt) to reproduce a particular layout.

### Optimization and logic experiments
Use [`--optimize` or `--pareto`](optimization.md) on untiled designs. Try `design carry --2d --pareto --pick 2 --nbt carry.nbt`. The shortcuts `adder` and `split-add` run `design wrap carry` and `design sat-add excess` respectively.
`solve min --max 4` enumerates logical networks with lossless connections and free fan-out. Add `--sat` for count proofs through six gates or `--beam` for heuristic search through 12 gates. Use `design` for physical exports.

## Reading a plan

- North is up on each panel. Arrows point toward the output. Use compare mode for `C`, subtract mode for `S` and minimum delay for plain `R`. Numbers on repeaters give their setting in redstone ticks. `Ci` marks C, the carry, borrow or mode input.
- Floor plans show the active layer. Put smooth stone underneath except where the plan calls for concrete or gold. Stacks show all layers, starting at Y = 0. Dimensions are X × Y × Z including supports. The structure limit is 48 × 48 × 48.
- Keep dust runs the same length. Each hop loses one strength. The [slab example](../examples/slab_loss4.svg) folds four hops into a 3 × 6 × 1 stack to compute `max(0, A − 4)`.
- Treat timings as estimates in **game ticks**. One redstone tick is two game ticks. A correct final output can change several times while settling. Check [glitch counts](glitches.md) before connecting a latch.

### 3D layouts

Glass and dry smooth stone top slabs (`TS`) pass dust power upward. Conducting steps can pass power both ways. A conducting block over the lower dust cuts a step. Replacing a support can change the circuit. See [dust](https://minecraft.wiki/w/Redstone_Dust) and [power transmission](https://minecraft.wiki/w/Redstone_mechanics).

A standing torch (`T`) reads its support. In the [A ≤ B circuit](../examples/torch_le.svg), the torch lights when subtracting B from A gives zero. A torch on a top slab supplies a constant 15. Rapid switching can burn out a torch. Hexwire assumes settled inputs between trials and omits burnout.

### Limits

- Search uses a bounded set of routes. It can miss a workable layout or a better design. If a tight floor fails, relax `--size` or allow another layer. For wire-input full adders and subtractors, try `--3d` to skip a long planar search.
- For storage and pulses, use [standalone components](primitives.md#standalone-components). The truth-table verifier rejects feedback and repeater locking. It checks all 256, 512 or 1,024 **settled input states** per slice. Timing for `design` covers 512 **transitions**, or 1,024 for four modes. Dust update order can depend on position. Test the final assembly where you plan to use it.
- Wire input stones need perimeter space. Full lookup tables put the pads on the roof. When stacking, leave room for the external comparators. For a multi-digit sum see the [carry-cancel wiring guide](cca.md#connecting-a-computer). See [instant links](instant.md) for three-way fan-out with `instant bus --span 12 --min 4` or a faster flag with `instant borrow --raw`. Read the raw flag directly because its strength can fall to 1.

## How synthesis and verification work

1. The [logic search](../src/search.rs) and [physical search](../src/design.rs) evaluate many input combinations at once using four bit planes. The physical search can merge signals with dust, attenuate them over distance or drive both sides of a comparator.
2. [Staged search](../src/stages.rs) can split a two-output problem on a binary flag and share gates between branches. The [composer](../src/compose.rs) connects a half adder or subtractor to a carry or borrow adjustment stage. A one-way bridge combines the flags.
3. The [planar](../src/fabric.rs) and [spatial](../src/fabric3d.rs) placers share the [grid](../src/grid.rs) with the [NBT writer](../src/nbt.rs). The spatial search tries up to four connections that change height. It prunes partial layouts that cannot beat the current best score.
4. The [physical verifier](../src/physical.rs) uses the shortest directed dust path from each driver to compute loss. The [timing simulator](../src/settled.rs) queues input changes in A, B, C, D order. Equal-priority devices fire in scheduling order. Brief changes can schedule a comparator even when the input changes back within the tick.
5. [Tiling checks](../src/tile.rs) compare neighboring copies for unwanted coupling and run a 512-state, two-slice simulation for chained carry or borrow. [Headless Minecraft tests](../verification/README.md#reproduce) check the exported structures separately.

## Tests
```sh
cargo fmt --check
cargo test --release --locked -j 2 -- --test-threads=2
cargo clippy --locked -j 2 --all-targets -- -D warnings
```
