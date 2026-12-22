# Hexwire

**Analog (base-16) redstone compiler and optimizer for Minecraft Java Edition.**

Most redstone compilers lower logic into binary torch-and-repeater gates. Hexwire uses Minecraft's native signal strengths (`0–15`) directly—synthesizing compact 2D and 3D comparator circuits from expressions, truth tables, or existing schematics, verifying every settled input state, and exporting `.nbt`, `.litematic`, `.schem`, and SVG build plans.

> [!TIP]
> **No Rust or terminal needed:** [**Download Hexwire Studio**](https://github.com/tobi437a/hexwire/releases/latest/download/Hexwire.html) and open the saved HTML file in your browser. It runs completely offline with **69 verified builds**, live 3D tick-by-tick signal replay, layer-by-layer build instructions, custom `.hw` compilation, **import and improvement of your own builds**, and `.nbt` / `.litematic` / `.schem` export. ([Studio guide](docs/studio.md))

![Sorter floor plan](examples/sort.svg)

*The [5 × 4 sorter](examples/sort.nbt) uses five comparators. Set blue `A = 9` and orange `B = 3`; after settling, gold `O1` reads `3` (`min`) and `O2` reads `9` (`max`).*

## Example Circuits

All timings below are **mean / peak game ticks** measured in vanilla Java Edition 26.4.1 (512 trials; wire inputs exclude the external driver comparator; the [4-digit adder](docs/cca.md#verification) uses a 16-bit transition suite).

| Circuit | Function | Size (X × Y × Z) | Devices | Plan | Vanilla ticks |
| --- | --- | --- | ---: | --- | ---: |
| [Sorter](examples/sort.nbt) | `min(A, B)` and `max(A, B)` | 5 × 2 × 4 | 5 | [SVG](examples/sort.svg) | 3.918 / 6 |
| [Half adder](examples/spatial_adder.nbt) | `(A + B) mod 16` + carry | 6 × 2 × 7 | 9 | [SVG](examples/spatial_adder.svg) | 6.945 / 10 |
| [Selectable arithmetic](verification/fixtures/select_sat_free.nbt) | `C=0`: clamped `A−B`, `C=15`: capped `A+B` | 4 × 3 × 4 | 4 | — | 2.660 / 6 |
| [Torch comparison](examples/torch_le.nbt) | `15` when `A ≤ B`, else `0` | 3 × 4 × 2 | 2 | [SVG](examples/torch_le.svg) | 2.039 / 4 |
| [Slab attenuator](examples/slab_loss4.nbt) | `max(0, A − 4)` via vertical dust fold | 3 × 6 × 1 | 1 | [SVG](examples/slab_loss4.svg) | 1.727 / 2 |
| [16-bit carry-cancel adder](examples/cca4.nbt) | 4 hex digits + carry-in | 16 × 17 × 7 | 110 | [SVG](examples/cca4.svg) | 17.023 / 18 |

## Quick Start (CLI)

Requires [stable Rust](https://rustup.rs/). Run from the repository root:

```sh
# 1. Design from built-in targets (outputs .nbt, .litematic, .schem, or .svg)
cargo run --release --locked -- design min max --nbt sort.nbt --svg sort.svg
cargo run --release --locked -- design alu4 --inputs wire --3d --glitch-free --litematic alu.litematic

# 2. Compile a Hexwire expression file (e.g. `output enabled = abs(A - B) <= 2`)
cargo run --release --locked -- compile examples/programs/near.hw --inputs wire --3d --torches --nbt near.nbt

# 3. Build a 16-bit carry-cancel adder
cargo run --release --locked -- cca --slices 4 --schem adder16.schem

# 4. Route modules between exact ports, obstacles, and tick deadlines
cargo run --release --locked -- route verification/routes/difference.site --nbt diff.nbt

# 5. Analyze or optimize an existing feed-forward .nbt / .litematic / .schem build in place
cargo run --release --locked -- analyze examples/spatial_adder.nbt
cargo run --release --locked -- optimize adder.litematic --fast --output faster.litematic
```

Run `cargo run --release --locked -- --help` (or `design --help`) for all commands, targets, and flags.

## What Hexwire Does

- **High-level expressions & truth tables:** Write readable [`.hw` programs](docs/language.md) (arithmetic, comparisons, 4-way `match` ALUs, 8-bit `+`/`*`) or pass custom [hex tables](examples/tables/). When compact search misses, [decomposition and lookup synthesis](docs/synthesis.md) provide a verified fallback.
- **Coupled logic + 3D physical optimization:** Routes dust attenuation, glass/top-slab steps, and torches together. Prioritize device count, speed (`--fast`), floor area (`--compact`), or [fewer glitches (`--glitch-free`)](docs/glitches.md), compare [Pareto trade-offs (`--pareto`)](docs/optimization.md), or rewrite larger circuits in place (`--optimize`).
- **Built for real machines:** Route into [fixed sockets and obstacles](docs/routing.md), choose [material profiles](docs/primitives.md) (`survival`, `creative`, `computational`, `silent`, `pistonless`, `torchless`), stack tileable slices (`--tile`), export standalone components (`primitive`), or test experimental [zero-tick links](docs/instant.md) (`instant`).
- **Schematic import & verification:** Import your own builds in Studio or the CLI, recover what they compute (`analyze`) and shrink or speed them up while keeping port positions and pad arms fixed (`optimize`). Every single-slice build is checked across all 256, 512, or 1,024 settled states and timed in a discrete-tick simulator.

## Hexwire vs. Human Builds

All Hexwire builds below passed headless vanilla Java 26.4.1 GameTest verification ([full results](verification/README.md)), compared against mechanically verified human designs on [RedstoneDB](https://redstonedb.com/leaderboards) (`1 redstone tick = 2 game ticks`; RedstoneDB excludes outer I/O layers and pure output-repeater delay, while Hexwire includes support floors and I/O pads).

| Category | Hexwire (vanilla 26.4.1) | Top human builds (RedstoneDB) | Takeaway |
| --- | --- | --- | --- |
| 4-bit hex half adder | **8 devices**, 54 blocks (84 vol), **8 gt** peak, or 9 devices tileable (`y:3`) | **6 gt** synced (139 blocks, 260 vol) or **8 gt** synced (40 blocks, 48 vol) | Hexwire matches 4 rt speed with fewer comparators; humans are smaller and synced |
| 4-bit hex full adder | 21–23 devices, 126–164 blocks, **18 gt** peak, unsynced | **6–8 gt** synced (153–308 blocks) or **12 gt** 2-high stackable (70–75 blocks) | Humans are 2–3× faster, tighter, and glitch-free using torches and targets |
| Multi-digit adders | 16-bit [CCA](docs/cca.md): 110 devices, 644 blocks (1,904 vol), **18 gt** | 8-bit binary CCA: **6 gt** synced (630 vol); 32-bit hex: **10 gt** synced (1,080 vol) | Hexwire CCA beats ripple (46 → 18 gt) but trails hand-tuned human CCAs |
| Small ops & 4-op ALU | [4-op hex ALU](docs/alu.md): **5–6 cmp**, 36–39 blocks, **6 gt**; `max`/`mux`/`range`: 1–5 cmp, **2–6 gt** | 8-bit binary ALUs: 92+ devices, 931+ vol, **6 gt** synced (`ADD`/`AND`/`XOR`/`NAND`) | Hexwire shines on compact analog ops, filters, and saturating 4-op ALUs |
| Multipliers & XOR | [8-bit multiplier](docs/language.md#two-8-bit-inputs): 90,732 blocks, **1,478 gt**; [4-bit XOR](docs/synthesis.md#vanilla-java-2641): 58 devices, 294 blocks, **36 gt** | 8×8→16 multipliers: **1,556–1,834 blocks**, **44–50 gt** synced | Multiplication still falls back to a ROM and loses badly (~50× larger, ~30× slower); storage/decoders also missing |

## Documentation

| Guide | Covers |
| --- | --- |
| [Hexwire Studio](docs/studio.md) | Offline 3D app, library, playback, and schematic exports |
| [Builder guide](docs/guide.md) | Loading `.nbt` structures, CLI flags, targets, and reading plans |
| [Expression language](docs/language.md) | Writing `.hw` programs and 8-bit arithmetic |
| [Import & optimize](docs/import.md) | Running `analyze` and `optimize` on existing schematics |
| [Fixed-port routing](docs/routing.md) | `.site` files, obstacles, kept blocks, deadlines, and stacking |
| [Selectors & ALUs](docs/selectors.md) · [4-op ALUs](docs/alu.md) | Two- and four-mode analog circuits |
| [Components & profiles](docs/primitives.md) · [Instant wire](docs/instant.md) | Material profiles, memory/edge parts, and experimental zero-tick links |
| [Synthesis](docs/synthesis.md) · [Optimization](docs/optimization.md) · [Glitches](docs/glitches.md) | Decomposition, ROM fallback, Pareto search, and glitch reduction |
| [Carry-cancel adders](docs/cca.md) · [Benchmarks](verification/README.md) | Multi-digit adders and vanilla GameTest reproduction |

## License

Licensed under the [MIT License](LICENSE).
