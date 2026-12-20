# Hexwire

Hexwire synthesizes planar and 3D analog redstone circuits for Minecraft Java Edition. Give it one or two truth tables over signal strengths `A`, `B`, and optional binary carry/borrow-in `C` (`0` or `15`). It searches for the logic, places and routes the blocks, simulates discrete game-tick latency, verifies all 256 or 512 input states, and exports an SVG plan and Java `.nbt` structure.

**`design` tries both planar and 3D layouts by default**, up to four blocks high including supports. Running both searches takes longer. Use `--2d` for the original planar search, `--3d` for the spatial search alone, or `--height H` to set its height limit. Vertical tiling uses the pitch as its default limit.

```sh
cargo run --release -- design min max --svg sort.svg --nbt sort.nbt
cargo run --release -- design wrap carry --svg spatial_adder.svg --nbt spatial_adder.nbt
cargo run --release -- design --table examples/tables/torch_le.hex --3d --torches --inputs wire --flow --max 2
cargo run --release -- cca --slices 4 --svg cca4.svg --nbt cca4.nbt
```

## Try a circuit

[Load a structure](docs/guide.md#load-a-structure) in a Java test world. The five [examples](examples/) each include a structure and a layer plan. Use the [truth tables](examples/tables/) with `--table`. The [benchmark collection](verification/README.md) includes the other layouts and their measurements.

| Structure | What it does | Plan | Mean / peak game ticks |
| --- | --- | --- | ---: |
| [Sorter](examples/sort.nbt) | Outputs the smaller and larger inputs | [5 × 4 floor](examples/sort.svg) | 3.918 / 6 |
| [Half adder](examples/spatial_adder.nbt) | Adds two hex digits and outputs the carry | [6 × 7 floor](examples/spatial_adder.svg) | 6.945 / 10 |
| [Torch comparison](examples/torch_le.nbt) | Outputs 15 when A ≤ B, otherwise 0 | [3 × 2 floor](examples/torch_le.svg) | 2.039 / 4 |
| [Slab attenuator](examples/slab_loss4.nbt) | Reduces A by four, stopping at zero | [3 × 1 floor](examples/slab_loss4.svg) | 1.727 / 2 |
| [Four-digit adder](examples/cca4.nbt) | Adds two 16-bit numbers with carry-in | [16 × 7 floor](examples/cca4.svg) | 17.023 / 18 |

These are 512-trial measurements in vanilla Java 26.4.1. Wire timings exclude the external input comparator. The [four-digit test](docs/cca.md#verification) uses a separate set of transitions.

![Sorter floor plan](examples/sort.svg)

## Measured in Minecraft

- **Timing accuracy.** The simulator matched all 8,854,272 signal readings across [20 mechanics tests](verification/README.md#3d-signal-traces) in the stress run. Dust update order can still depend on where you build.
- **[Glitch-aware ranking](docs/glitches.md)** reduced transitions with extra output changes from 1,326 to 955 out of 2,016 on the [3D full adder](verification/fixtures/low_stack_full_adder.nbt). One extra comparator fits in the same 11 × 3 × 9 space. Peak delay stayed at 20 game ticks and mean delay rose from 14.047 to 14.274.
- **[Four-digit addition](docs/cca.md)** peaked at 18 game ticks with carry-cancel and 46 with [ripple](verification/fixtures/tiled4_full_adder.nbt) on the same 2,016 transitions. Carry-cancel uses 110 devices versus 92 and fits on a 16 × 7 floor versus 10 × 12.

[Usage and CLI flags](docs/guide.md) · [Benchmarks and verification](verification/README.md)
