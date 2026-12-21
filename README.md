# Hexwire

Hexwire turns analog redstone logic into build plans and loadable Minecraft Java structures. Each input wire carries a hex digit (strength 0–15). Hexwire searches for a circuit, routes it in 2D and 3D, and checks every input combination for a single slice.

**[Download Hexwire Studio](https://github.com/tobi437a/hexwire/releases/latest/download/Hexwire.html)** and open the saved HTML file in your browser. It runs offline without Rust or a terminal. Explore **64 builds**, generate a design, replay signals in 3D and export a Java structure, Litematic or Sponge schematic. [Studio guide](docs/studio.md)

## Try a circuit

[Load the sorter](docs/guide.md#load-a-structure) or build it from [the plan](examples/sort.svg). Set the blue barrel to strength 9 and the orange one to 3. After settling, the dust on gold reads **3 at O1** and **9 at O2**. Swap the inputs and the outputs stay in the same order.

| Structure | What it does | Plan | Mean / peak game ticks |
| --- | --- | --- | ---: |
| [Sorter](examples/sort.nbt) | Outputs the smaller and larger inputs | [5 × 4 floor](examples/sort.svg) | 3.918 / 6 |
| [Half adder](examples/spatial_adder.nbt) | Adds two hex digits and outputs the carry | [6 × 7 floor](examples/spatial_adder.svg) | 6.945 / 10 |
| [Selectable arithmetic](verification/fixtures/select_sat_free.nbt) | C = 0 subtracts, C = 15 adds, clamped to 0–15 | [4 × 4 floor](verification/fixtures/select_sat_free.svg) | 2.660 / 6 |
| [Torch comparison](examples/torch_le.nbt) | Outputs 15 when A ≤ B, otherwise 0 | [3 × 2 floor](examples/torch_le.svg) | 2.039 / 4 |
| [Slab attenuator](examples/slab_loss4.nbt) | Reduces A by four, stopping at zero | [3 × 1 floor](examples/slab_loss4.svg) | 1.727 / 2 |
| [Four-digit adder](examples/cca4.nbt) | Adds two 16-bit numbers with carry-in | [16 × 7 floor](examples/cca4.svg) | 17.023 / 18 |

These are 512-trial measurements in vanilla Java 26.4.1. Wire timings exclude the external input comparator. The [four-digit test](docs/cca.md#verification) uses a separate set of transitions.

![Sorter floor plan](examples/sort.svg)

## Start with an existing build

Run `cargo run --release --locked -- analyze examples/spatial_adder.nbt` to see the ports, output functions, critical paths and simulated glitches. For a supported feed-forward schematic, try `hexwire optimize adder.litematic --preserve-ports --fast --output improved.litematic`. Hexwire reads the result back and checks every settled input combination. [Choose ports and compare rewrites](docs/import.md).

## Design your own

Write `output enabled = abs(A - B) <= 2` in a [Hexwire program](docs/language.md) to detect nearby values. Run `cargo run --release --locked -- compile examples/programs/near.hw --inputs wire --3d --torches --nbt near.nbt`. The same language handles [four-way selection](examples/programs/alu.hw) and [8-bit multiplication](examples/programs/product.hw).

With stable Rust installed, run these from the repository folder.

```sh
cargo run --release --locked -- design min max --svg sort.svg --nbt sort.nbt
cargo run --release --locked -- design wrap carry --svg adder.svg --nbt adder.nbt
cargo run --release --locked -- design --help
```

Choose [one or two outputs](docs/guide.md#built-in-targets) or supply [hex tables](examples/tables/). Add `--inputs wire --flow` for west-to-east connections. The report lists the pads, estimated game ticks and any simulated glitches.

Use [material profiles and components](docs/primitives.md) to choose parts for a build. Try `design range:3:8 --inputs wire --3d --profile survival` for a detector with a furnace, cake and wall torch. For a register, run `primitive locked --nbt register.nbt`. All 50 component builds passed 512 steps each in vanilla 26.4.1.

For fixed ports, run `cargo run --release --locked -- route verification/routes/difference.site --nbt difference.nbt`. The [site file](verification/routes/difference.site) sets the size, port locations, device budget and deadline. This [five-comparator subtractor](verification/fixtures/route_difference.svg) reaches the raised east pad in at most eight game ticks across 2,016 vanilla trials. [Route between modules, avoid blocks and stack copies](docs/routing.md).

Try `design carry --2d --pareto` to [compare designs](docs/optimization.md). Add `--pick 2 --nbt carry.nbt` to save the second choice. Use `--optimize` to shrink a single build.

Use a third input to [switch between two operations](docs/selectors.md), or two control bits for a [four-operation ALU](docs/alu.md). Run `cargo run --release --locked -- design alu4 --inputs wire --3d --glitch-free --nbt alu.nbt` for subtraction, clear, capped addition and pass B.

Try [experimental instant wire](docs/instant.md) with `hexwire instant bus --nbt bus.nbt`. All three taps changed in the same game tick at strength 4 across 12 placements. Requesting strength 14 added one repeater and two ticks.

## From comparisons to lookup tables

[Equality](verification/fixtures/equal.svg) uses four comparators and a torch. Add a second pad with `design abs eq --inputs wire --3d --torches` to read both the distance and the equality flag with the same five devices.

Try `design within:2 --inputs wire --3d --torches` or `design alu-mix --inputs wire --3d` for capped addition, clamped subtraction, minimum and maximum. The [synthesis guide](docs/synthesis.md) covers custom tables and the automatic lookup fallback. It can build any pair of 256-row outputs with unrestricted ports and enough space. The 4 × 4-bit multiplier takes 6,002 devices and peaked at 228 game ticks.

## Measured in Minecraft

The [survival range detector](verification/fixtures/survival_range.svg) fits in **two layers**. Its bounding volume fell 30% from [5 × 3 × 4](verification/fixtures/standing_range.svg) to 7 × 2 × 3. The floor grew by one block. Both builds used five devices and matched delay on all 2,016 stress trials, with no observed glitches.

The [8-bit multiplier](verification/fixtures/product8.litematic) produced the correct 16-bit result in all 64 vanilla trials. It takes 27,590 devices and peaked at 1,478 game ticks. See [wiring and limits](docs/language.md#two-8-bit-inputs).

[Importing the mixed ALU](docs/import.md#vanilla-results) and running `optimize --fast` cut 158 devices to **101** and peak delay from 60 to 46 game ticks. Glitch trials rose from 659 to 1,560 out of 4,352. The 124-device `--glitch-free` build kept the 46-tick peak and reduced glitch trials to 551.

On 4,352 transitions the [six-comparator ALU](verification/fixtures/alu_low.nbt) glitched on **120 trials** versus **941** for the [five-comparator version](verification/fixtures/alu_small.nbt). Both peaked at six game ticks. The extra comparator increased mean delay from 3.157 to 3.538 ticks. [Plans, wiring and results](docs/alu.md)

[Four-digit addition](docs/cca.md) peaked at **18 game ticks** with carry-cancel and **46** with [ripple](verification/fixtures/tiled4_full_adder.nbt) on the same 2,016 transitions. Carry-cancel uses 110 devices versus 92 and fits on a 16 × 7 floor versus 10 × 12.

[Builder guide](docs/guide.md) · [Glitches](docs/glitches.md) · [Benchmarks and verification](verification/README.md)
