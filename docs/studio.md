# Hexwire Studio

[Download Hexwire.html](https://github.com/tobi437a/hexwire/releases/latest/download/Hexwire.html) and open the saved file in a modern browser with JavaScript and WebAssembly enabled. The app runs offline. It needs no server, account, Rust installation or Minecraft installation.

## Try the sorter

1. Start with **Sorter**. At A = 9 and B = 3, the two gold pads show O1 = 3 and O2 = 9.
2. Drag A to zero. The settled answer changes to 0 and 3. Press **Play** to replay the last transition. Step through individual game ticks with the adjacent buttons or drag the timeline.
3. Watch the red dust and the port labels. Hover over dust or a device to see its strength. Rotate by dragging, pan with Shift-drag or right-drag and zoom with the wheel. The focused preview also accepts arrow keys, +, − and Home.
4. Choose **Compare designs**. The four-device auto layout peaks at four simulated game ticks versus six on the five-device barrel layout. It needs wire inputs and glitched on 82 of the 512 simulated transitions, versus zero on the barrel layout. Select a row to replay the same inputs on that build.
5. Choose **Build** to start with a north-up view of the lowest layer. Select a placement to highlight it. Coordinates are zero-based, relative to the minimum corner. The layer number starts at one, so layer 1 is Y = 0. Uncheck **Only this layer** to include the supports below.

## Find or generate a design

- **Library** searches 31 functions, including 69 layouts from the [benchmark recipes](../verification/exports.txt). Numbers by the names count variants. Search by function, description or fixture ID. Each layout is checked against its expected truth tables on opening.
- **Design** runs the Rust search locally in a worker. Choose barrel or strongly driven wire inputs and prioritize device count, speed, floor area or fewest glitches. Enable torches if appropriate. As verified candidates improve, the 3D view updates live with the best build found so far. **Stop & keep best** ends a long search early and keeps that build ready to inspect and export (or **Cancel** before any candidate is found).
- Choose **Custom program** at the bottom of the function list to enter [Hexwire expressions](language.md). For example, with wire inputs and torches enabled, try `output near = abs(A - B) <= 2`. Data inputs map in declaration order to A and B. C and D are control bits, each 0 or 15. For four modes, C is the low bit.
- Generate again with another priority. **Compare designs** keeps successful runs for the current function or identical program alongside any library variants. Changing function clears that history. A different priority can find the same design. No optimality guarantee.
- **Share** encodes the specification and last input transition. Paste it into **Open shared spec** on another copy of Studio. A custom program is included as readable data. Generated designs are searched again and can differ between versions. Library codes select a specific fixture.

## Import and improve a build

1. Open **Import** and choose or drop a `.litematic`, `.schem` or `.nbt` file. It stays on your computer. Save only the circuit, supports included, without levers or lamps attached.
2. Check **Ports**. Hexwire finds inputs and outputs that use its colored markers and guesses simple unmarked ones. Otherwise choose each block from its list, or press **Pick** and click it in the 3D view. Then press **Read build** to see the function, delays and glitches.
3. **Improve in place** keeps the ports, size and materials and swaps single blocks. **Build** lists every change by coordinate. **Redesign from scratch** searches for a new build with the same outputs, where the ports can move. Both show the old numbers beside the new ones.
4. **Export** an improved build in its original format, or any other. **Compare designs** adds library layouts when they compute the same function.

A build without feedback, such as an adder, decoder or comparison, works best. Unsupported blocks are listed with their positions. See the [import limits](import.md#scope-and-limits).

## Build in Minecraft

The materials list counts placed blocks including markers and supports. Fixed barrel contents appear separately. For input barrels use empty slots for zero, one wooden shovel for one, 27 for fifteen, or twice the desired strength minus two for strengths 2–14. For wire inputs, point an external comparator at the marked stone. The external driver is outside the build.

**Export** saves the selected layout and its fixed inventories. Slider settings and transient power are for preview only. Set the inputs after placement. Use an empty area, especially when pasting air.

| File | Use |
| --- | --- |
| `.nbt` | [Java structure block](guide.md#load-a-structure) |
| `.litematic` | One Litematica region, version 6.1 |
| `.schem` | [Sponge schematic version 3](https://github.com/SpongePowered/Schematic-Specification/blob/master/versions/schematic-3.md) |

All three use Java 1.21.1 data version 3955. The Minecraft tests use Java 26.4.1. Actual mod placement and the 1.21.1 runtime remain untested.

## What verification covers

**Verified** means every settled combination passed the Rust physical model. Timing uses 512 simulated transitions, or 1,024 for a four-mode design. Glitches count transitions with extra output changes in the worse of two simulated update orders. Playback shows normal order. Tick zero includes passive propagation. Diode updates occur every two game ticks, so the intervening odd ticks repeat the preceding frame. Playback ends after the final scheduled event, which can be later than output settling.

Minecraft update order can depend on position. Torch burnout is outside the model. Check [vanilla results](../verification/README.md) before relying on timing. The studio covers single-slice digit designs with one or two pads, up to 512 devices. Use the CLI for wider words, large lookup tables, fixed sites, tiling and experimental mechanisms.

## Rebuild and check the download

From the repository root with stable Rust, Python 3.11+ and Node 22+ installed, run

```sh
rustup target add wasm32-unknown-unknown
python web/build.py
node web/test.mjs
python verification/run.py --stress --check target/studio-sort.nbt examples/tables/min.hex examples/tables/max.hex
```

The build embeds the worker, WebAssembly, UI and selected structures in `target/Hexwire.html`. The Node check exercises that bundle, verifies all library entries, reimports the saved formats, reads and improves sample builds, tests custom searches and writes the sorter used by the optional vanilla command. Rust tests decode the Sponge container and check palette positions, variable-length indices and inventory data. After testing, upload `target/Hexwire.html` to the latest GitHub Release to update the public download. Edit the sources under [web](../web/) and [src/studio.rs](../src/studio.rs).
