# Components and material profiles

For a compact zero detector, try a wall torch on the input stone. This fits one device on a 3 Ã— 1 floor with two layers including supports.

```sh
cargo run --release --locked -- design range:0:0 --inputs wire --flow --height 2 --max 1 --profile survival
cargo run --release --locked -- design range:3:8 --inputs wire --3d --profile creative --svg range.svg
cargo run --release --locked -- primitive feedback --nbt peak.nbt --svg peak.svg
cargo run --release --locked -- primitive repeater --delay 3 --litematic delay.litematic
```

## Choosing parts

Use one `--profile NAME` with `design`, `compile`, `adder`, `split-add`, `route`, `cca` or `primitive`. Omitting the flag keeps the original build recipes. Fixed templates such as the word compiler and CCA use the same material rules and retain their geometry. The logical `solve` command has no blocks.

| Profile | Choices |
| --- | --- |
| `survival` | Allow torches in spatial search. Prefer cakes at clear even strengths and furnaces for other fixed barrels. |
| `creative` | Allow torches in spatial search. Use adjustable lecterns for clear nonzero fixed barrels. |
| `computational` | Keep fixed barrels. Exclude cake, lectern, observer, bulb, rail and piston. Comparator memory and locking remain available as components. |
| `silent` | Exclude pistons and copper bulbs. This covers the switching parts, with no guarantee about player interactions or torch burnout. |
| `pistonless` | Exclude pistons. |
| `torchless` | Exclude standing and wall torches. Conflicts with `--torches`. |

Profiles set preferences and exclusions. They do not estimate crafting costs. A named component must be allowed by the profile. Input barrels stay adjustable. The solver preserves full blocks where supports or surrounding wires need them. Keep projectiles away from targets and leave books and inventories alone during operation.

- With a profile, spatial torch search tries wall and standing mounts. Enable `--torches` explicitly where the profile leaves torches off. The site router can turn dust with a target and accepts `limit targets 0` to disable those turns.
- With a profile and `--glitch-free`, untiled designs up to 512 devices try settings 1â€“4 at each existing repeater. Every accepted change improves the glitch-first score across two simulated update orders. `--pareto` also considers these variants. A slower path can remove a glitch but increase settling time. The reported depth counts devices, independent of their settings.
- The example range detector outputs 15 for A from 3 through 8. Both profiles above give a 7 Ã— 2 Ã— 3 build with four comparators and a wall torch. Survival uses a strength-3 furnace and a strength-8 cake. Creative keeps a barrel at 3 and sets the lectern to page 8. The barrel is next to dust.

For the [survival build](../verification/fixtures/survival_range.nbt), use the [one-layer plan](../verification/fixtures/survival_range.svg) on top of a support floor. Set the furnace output to 28 stone with both other slots empty and remove three slices from the cake. Compare it with the [standing-torch version](../verification/fixtures/standing_range.svg).

## Standalone components

Run `primitive NAME` with any of `--nbt FILE`, `--svg FILE` and `--litematic FILE`. [Load the structure](guide.md#load-a-structure) into empty space. Strongly power the blue A and orange B input stones with external comparators. Read the dust on gold. Times below exclude the external reader.

| Name and setting | How to use it |
| --- | --- |
| `repeater --delay N` | Set N from 1 to 4 redstone ticks, or 2 to 8 game ticks. Any positive A gives 15. Plans show R for 1 and R2 through R4 for the others. |
| `wall-torch` | WT attaches to A and points away from it. Output 15 only at A = 0. Allow cooldown to avoid burnout. |
| `target` | A repeater boosts A, then dust turns into a target (TG) and a comparator reads through it. |
| `furnace --level N` | F0 through F15. For N > 0 use min(192, 1 + floor((N âˆ’ 1) Ã— 192 / 14)) items. Fill output with stone, then fuel with coal, then input with cobblestone, up to 64 each. A full output stops smelting. |
| `lectern --level N` | L1 through L15. Use page N of the supplied 15-page writable book. Page changes can briefly power the lectern. |
| `cake --level N` | K2 through K14, even levels. Eat (14 âˆ’ N) / 2 slices from a fresh cake. |
| `locked` | A sets a bit. Raise B and let the side repeater lock before changing A. Lower B to follow A again. |
| `feedback` | Hold the highest A seen. Write with B off. For reset, lower A, raise B, wait for the loop to clear, then lower B. The subtracting feedback comparator clears even strength 15. |
| `observer` | A dust change triggers a two-game-tick pulse. |
| `bulb` | A rising edge toggles a waxed copper bulb. The comparator reads 15 while lit. |
| `piston` | A sticky piston moves a redstone block next to the pad. Leave the gap empty and allow retraction before the next write. |
| `rail` | Nine powered rails carry an on/off change to an observer. The pad pulses on both edges. |

The last six circuits depend on history or movement. They stay separate from combinational search and its settled truth-table verifier. The rail circuit sends edge pulses and does not preserve analog strength.

## Vanilla verification

`python verification/run.py --primitives` exports 50 fresh NBTs and drives them together for 64 steps of 24 game ticks. Add `--stress` for 512 steps, covering all feedback strengths. [PrimitiveProbe](../verification/PrimitiveProbe.java) checks both repeater edges, the dust turn, every constant setting, pulses, all nine rails, toggling, locking, peak hold, clearing and piston output after movement. Tests allow settling time for the lock, feedback loop and piston.

The general suite drives the standing and survival detectors in the same game ticks, alternating drive order. The survival build takes 42 bounding blocks versus 60 with a standing torch. Its floor grows from 20 to 21 blocks. Both settle in 1.797 mean / 4 peak game ticks over 512 standard transitions and 1.456 / 4 over 2,016 stress transitions. Every paired delay tied, with zero observed glitches in either build.

Use `python verification/run.py --3d --stress` for tick-by-tick comparisons of Rust and vanilla, including the two range builds and a target between delayed repeaters. These trials do not establish maximum clock rates, immunity to burnout, reliability across chunk boundaries or behavior after a mod places a schematic.
