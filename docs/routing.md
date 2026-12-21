# Route a circuit into a machine

Use `route` when the machine already has sockets. Coordinates in the site, NBT and layer plan share the same origin. Empty margins are preserved. For a free-standing circuit, [design](guide.md) can usually use fewer devices.

```sh
cargo run --release --locked -- route verification/routes/difference.site --nbt difference.nbt --svg difference.svg
```

[This site](../verification/routes/difference.site) asks for clamped A − B. Both inputs arrive on the west face, four blocks apart. The output must land one layer higher on the east face.

```text
area 12 6 10
bus input 0 2 2 west 4 A B
module result sub A B
output result 11 3 4 east ticks 8 strength 15
limit comparators 10
```

The [plan](../verification/fixtures/route_difference.svg) uses five comparators including four for transmission. The [structure](../verification/fixtures/route_difference.nbt) occupies 34 blocks including supports. The site reserves the full 12 × 6 × 10.

## Site file

Use one directive per line. Blank lines and text following `#` are ignored. Names are case sensitive. Coordinates are zero-based X Y Z, increasing east, up and south. Y includes supports. The origin is at the bottom northwest corner.

| Directive | Meaning |
| --- | --- |
| `area X Y Z` | Required first line. Each side is at most 48. Y is at least 2 and sets the height limit. |
| `input A 0 2 2 west` | Place one input stone. A and B accept strengths 0–15. C and D accept 0 or 15. |
| `output result 11 3 4 east` | Place a dust pad on gold. Repeat a name for multiple destinations. Raw inputs can also be routed. |
| `bus input 0 2 2 west 4 A B` | Place the first port at the given coordinates. Each following port advances by the pitch along +Z on west/east faces or +X on north/south faces. Also accepts `bus output`. |
| `module hi max A B` | Synthesize one wire-input result. Use an input or a previous result for each operand. |
| `module lo @map.hex A B` | Load a [truth table](guide.md) relative to the site file. Supply 2, 3 or 4 operands for 256, 512 or 1,024 rows. Any operands after the first two must be binary. |
| `module lo @map.hw A B` | Compile a [single-pad expression](language.md) relative to the site file. Supply operands in the same order as a table. |
| `module diff sub hi B at 6 0 5 south` | Pin the minimum corner of the module including supports and rotate its normal eastward flow to the south. Unpinned modules may also be mirrored. |
| `forbid 3 0 4 4 4 5` | Leave this inclusive box empty, even of support blocks. Omit the second corner to reserve one cell. |
| `keep stone 12 0 3 12 3 3` | Model existing stone or glass. These cells participate in simulation, are marked K in the plan and are omitted from NBT and material counts. |
| `stack y 6 2` | Place two independent copies six blocks apart along +Y. Also accepts x or z. Pitch must cover the slice area on that axis and the assembly must fit in 48³. Obstacles repeat too. |
| `limit dust 20` | Bound materials across all copies. Counts include port blocks and automatically added floors. |

Each face must point out from a horizontal boundary. Leave space immediately outside it for an external comparator and its support. Point the driver into the input stone and read the output pad from the named side. Pad numbers follow Y, then Z, then X. The terminal prints first-slice coordinates and the repeat offset. The SVG shows all copies.

Append `ticks N` and/or `strength N` to an individual output. The deadline is in game ticks from a driven stone to a settled pad. External devices are excluded. Strength is the required peak across the composed table. Analog values must match exactly. For a 0/15 flag, a lower requested high level of 1–14 adds a repeater and a straight attenuating dust line behind that pad. Other destinations retain the original signal.

Material names are `blocks`, `devices`, `comparators`, `repeaters`, `torches`, `dust`, `stone`, `glass`, `slabs`, `barrels`, `composters`, `redstone-blocks`, `markers`, `targets`, `cakes`, `furnaces` and `lecterns`. A [material profile](primitives.md) lets the router use targets to turn dust. Markers count the colored concrete and gold supports separately from stone. Devices count comparators, repeaters and torches.

## What gets checked

- Hexwire composes the expected tables, synthesizes each module, and tries positions, orientations, sink orders and branches. The search tracks strong and weak power separately. A strongly powered stone can drive dust, while weak power needs a reader.
- The verifier checks the placed modules and every output against all settled states. It simulates every ordered pair of settled states in each of two device notification orders. Two analog inputs give 65,536 transitions per order. A pad must stay correct from its deadline through the simulation window. Adjacent copies must have identical internal power paths with no cross-slice coupling.
- The search is bounded. It retains up to 12 partial and 256 complete placements, tries four routing orders and ranks up to six successes by devices, peak ticks and blocks. Failure does not prove infeasibility. Pin a module, make space for a port or relax a limit.
- Test at the final location. External wiring, other block types and rapid repeated changes are outside the model. Dust update order can depend on position. `forbid` assumes air. Use `keep` for existing stone or glass. The structure writes only listed blocks, so clear other cells before loading.
- See the [two-module branch](../verification/routes/branch.site) for a maximum feeding both a north pad and a subtractor, and the [carry flag](../verification/routes/flag.site) for a high strength of 11. The [GameTest runner](../verification/README.md) checks these along with the difference circuit.

## Vanilla results

The general GameTest in Java 26.4.1 checked these structures side by side. All four passed 512 standard and 2,016 stress trials, including their individual deadlines. Times are mean / peak game ticks after the external input comparator. Stress includes the standard trials.

| Build | Devices | Standard | Stress | Stress trials with extra pad changes |
| --- | ---: | ---: | ---: | ---: |
| [Raised difference](../verification/fixtures/route_difference.nbt) | 5 | 5.547 / 8 | 3.917 / 8 | 0 |
| [Maximum and difference](../verification/fixtures/route_branch.svg) | 14 | 12.316 / 14 | 11.557 / 14 | 461 |
| [Carry at strength 11](../verification/fixtures/route_flag.svg) | 5 | 4.352 / 10 | 4.300 / 10 | 0 |
| [Two stacked differences](../verification/fixtures/tiled2_route_difference.nbt) | 10 | 7.531 / 8 | 7.091 / 8 | 0 |

The branch keeps a four-block stone column and sends max(A,B) to the north pad and a subtractor. The second pad reads max(A,B) − B. Wait for settling before sampling it. The two pads made 814 extra changes in stress. The [stack](../verification/routes/stack.site) turns the bus north to south and repeats it at pitch six. The test drives different values on each slice and checks both south-facing connections through external comparators. Its delay covers both pads together.
