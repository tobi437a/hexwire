pub const HELP: &str = "Hexwire | Analog redstone for Minecraft Java Edition

  hexwire design min max --svg sort.svg --nbt sort.nbt
  hexwire design wrap carry --nbt adder.nbt
  hexwire design alu4 --inputs wire --3d --nbt alu.nbt
  hexwire cca --slices 4 --nbt adder16.nbt

  analyze  Inspect a feed-forward Litematic or Java structure
  optimize  Rewrite an imported circuit with fixed ports
  instant  Experiment with binary links, priming and carry or borrow flags
  primitive  Export a component, including memory and edge detectors
  compile  Compile an expression file, see compile --help
  design   Build one or two outputs from named targets or hex tables
  route    Connect modules at fixed ports, see route --help
  cca      Add one to four hex digits with carry-in and wire inputs
  solve    Search comparator logic for a single two-input target

Run hexwire design --help for targets, wiring and search options.";

pub const DESIGN_HELP: &str = "hexwire design TARGET [TARGET] [options]

Each target names an output pad, in order. Use --table FILE for .hex or single-pad .hw.
  A, B        min max abs sub cmp complement sat-add excess wrap carry
              wrap-sub borrow generate propagate cancel
              eq ne within:N range:LOW:HIGH (inclusive on A, bounds 0..15)
              mul-lo mul-hi div mod avg inc dec signed-min priority
              and or xor shl shr bit set-bit
  A, B, C     full-sum full-carry full-diff full-borrow
  A, B, C, D  alu4 (clamped A-B, zero, capped A+B, B). Use --inputs wire.
              alu-mix (capped A+B, clamped A-B, min, max). Use --inputs wire.
  --table     256 hex digits (B changes fastest) or 512 (C=0 then C=15)
              Use C as a mode switch with --inputs wire. For example,
              design --table examples/tables/select_sat.hex --inputs wire --3d
              Four modes take one 1024-digit table, --inputs wire, no tiling.
              Supply four grids in order DC=00,01,10,11 with 1 meaning 15.

Build
  --nbt FILE          Save a Java structure
  --litematic FILE    Save a Litematica schematic
  --schem FILE        Save a Sponge v3 schematic
  --svg FILE          Save a layer plan for one slice
  --verbose           Include the network and text plan when exporting
  --inputs wire       Drive input stones instead of the default barrels
  --flow              Place inputs on the west and outputs on the east
  --size WxL          Limit the floor, up to 48x48

Search first tries compact layouts, normally up to four blocks high.
Expanded builds can reach 48 layers and thousands of devices.
  --rom               Direct lookup for 256-row targets, without --flow
  --optimize          Try wider logic and shrink connected sections in place
  --pareto            Compare verified trade-offs, including optimized layouts
  --pick N            Select a numbered --pareto row for display and export
                      Optimization and Pareto search require untiled builds
  --2d | --3d         Run only one search
  --height H          Use spatial search with 2..48 layers including supports
  --max N, --depth N  Limit device count or longest chain (positive integers)
  --profile NAME      survival | creative | computational | silent | pistonless | torchless
                      Profiles enable wall mounts and repeater tuning with --glitch-free.
                      Survival and creative also enable torches in spatial search.
  --torches           Allow torches in 3D. Burnout is not simulated.
  --internal-flag     Allow a staged binary output inside the footprint
  --tile z:P|y:P      Repeat side by side or vertically at pitch P with --flow
  --slices N          Assemble 1..16 copies with --tile. Use --nbt to save.

Choose one priority. The default minimizes devices, then peak and mean ticks.
  --fast              Minimize estimated game ticks first
  --compact           Favor floor area at minimum device count
  --glitch-free       Minimize glitches on 512 transitions (1024 for four modes)
                      Check the reported count before connecting a latch.";

pub const CCA_HELP: &str = "hexwire cca [--profile NAME] [--slices 1..4] [--svg FILE] [--nbt FILE] [--litematic FILE] [--schem FILE]
Build a carry-cancel adder with wire inputs. Each slice adds one hex digit.
The default is four digits (16 bits). The lowest digit goes at the bottom.";

pub const SOLVE_HELP: &str = "hexwire solve TARGET [--max N] [--sat | --beam]
Use a two-input target from design --help or --table FILE (.hw or .hex, 256 rows).
Enumerate 0..6 logical comparators (default limit 4).
  --sat   Prove the minimum count or rule out counts through the bound (0..6)
  --beam  Heuristic search with a larger bound (0..12), no minimality proof
Use design for physical builds, timing and SVG plans.";

pub const PROBE_HELP: &str = "hexwire probes-3d DIR [--check|--stress]";

pub const ROUTE_HELP: &str = "hexwire route SITE [--profile NAME] [--nbt FILE] [--svg FILE]

Specify one slice, including supports. Faces point out of the area.
  area 12 6 10
  bus input 0 2 2 west 4 A B
  module result sub A B
  output result 11 3 4 east ticks 8 strength 15

Use input NAME X Y Z FACE for individual ports. Repeat output lines for fan-out.
Use a target, @file.hw or @file.hex and earlier signal names for each module.
Optional directives include forbid X Y Z [X Y Z], keep stone|glass X Y Z [X Y Z],
limit comparators N, and stack x|y|z PITCH COPIES. See docs/routing.md.";

pub const COMPILE_HELP: &str = "hexwire compile FILE.hw [design options] [--emit-tables DIR]
  output enabled = abs(A - B) <= 2

Omit inputs for two hex inputs A and B. Use bit or bits[2] for controls.
Use --emit-tables DIR to also save each output digit as O1_NAME.hex, etc.
Control programs default to wire inputs. See design --help and docs/language.md.
For two uint8 inputs, use + and * with a uint8 or uint16 output.
Word builds use wire inputs and support --profile NAME and --litematic FILE.";
