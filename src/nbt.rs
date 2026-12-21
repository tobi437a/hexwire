use crate::{
    circuit::{A, B, C, D, FULL, Mode, ONE},
    grid::{Arm, Grid},
    layout::{Block, Dir, Layout, Pos},
};
use flate2::{Compression, write::GzEncoder};
use std::io::Write;

const INT: u8 = 3;
const STRING: u8 = 8;
const LIST: u8 = 9;
const COMPOUND: u8 = 10;

// Structure block palettes only need ASCII names, integers, lists and compounds.
#[derive(Default)]
struct Nbt(Vec<u8>);

impl Nbt {
    fn text(&mut self, s: &str) {
        assert!(s.is_ascii() && s.len() <= u16::MAX as usize);
        self.0.extend((s.len() as u16).to_be_bytes());
        self.0.extend(s.as_bytes());
    }
    fn tag(&mut self, kind: u8, name: &str) {
        self.0.push(kind);
        self.text(name);
    }
    fn string(&mut self, name: &str, value: &str) {
        self.tag(STRING, name);
        self.text(value);
    }
    fn int(&mut self, name: &str, value: i32) {
        self.tag(INT, name);
        self.0.extend(value.to_be_bytes());
    }
    fn list(&mut self, name: &str, kind: u8, len: usize) {
        self.tag(LIST, name);
        self.0.push(kind);
        self.0.extend((len as i32).to_be_bytes());
    }
    fn xyz(&mut self, name: &str, pos: [i32; 3]) {
        self.list(name, INT, 3);
        for n in pos {
            self.0.extend(n.to_be_bytes());
        }
    }
    fn end(&mut self) {
        self.0.push(0);
    }
}

#[derive(PartialEq, Eq)]
struct State(&'static str, Vec<(&'static str, &'static str)>);

pub fn palette_entry(grid: &Grid, pos: Pos, block: Block) -> fastnbt::Value {
    use fastnbt::Value::{Compound, String};
    let State(name, props) = state(grid, pos, block);
    let mut map =
        std::collections::HashMap::from([("Name".into(), String(format!("minecraft:{name}")))]);
    if !props.is_empty() {
        map.insert(
            "Properties".into(),
            Compound(
                props
                    .into_iter()
                    .map(|(k, v)| (k.into(), String(v.into())))
                    .collect(),
            ),
        );
    }
    Compound(map)
}

fn state(grid: &Grid, pos: Pos, block: Block) -> State {
    let stone = match grid.at(pos.above()) {
        Some(Block::Source(A) | Block::InputWire(A)) => "blue_concrete",
        Some(Block::Source(B) | Block::InputWire(B)) => "orange_concrete",
        Some(Block::Source(C) | Block::InputWire(C)) => "lime_concrete",
        Some(Block::InputWire(D)) => "magenta_concrete",
        Some(Block::Pad) => "gold_block",
        _ => "smooth_stone",
    };
    let facing = |dir| match dir {
        Dir::West => "west",
        Dir::East => "east",
        Dir::North => "north",
        Dir::South => "south",
    };
    let digit = |n: u8| ["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"][n as usize];
    match block {
        Block::WallTorch(d) => State(
            "redstone_wall_torch",
            vec![("facing", facing(d.opposite())), ("lit", "true")],
        ),
        Block::Target => State("target", vec![("power", "0")]),
        Block::Cake(n) => State("cake", vec![("bites", digit(7 - n / 2))]),
        Block::Furnace(_) => State("furnace", vec![("facing", "north"), ("lit", "false")]),
        Block::Lectern(_) => State(
            "lectern",
            vec![
                ("facing", "north"),
                ("powered", "false"),
                ("has_book", "true"),
            ],
        ),
        Block::Observer(d) => State(
            "observer",
            vec![("facing", facing(d)), ("powered", "false")],
        ),
        Block::Bulb => State(
            "waxed_copper_bulb",
            vec![("lit", "false"), ("powered", "false")],
        ),
        Block::StickyPiston(d) => State(
            "sticky_piston",
            vec![("facing", facing(d.opposite())), ("extended", "false")],
        ),
        Block::PoweredRail(d) => State(
            "powered_rail",
            vec![
                (
                    "shape",
                    if matches!(d, Dir::East | Dir::West) {
                        "east_west"
                    } else {
                        "north_south"
                    },
                ),
                ("powered", "false"),
                ("waterlogged", "false"),
            ],
        ),
        Block::Repeater(dir, delay) => State(
            "repeater",
            vec![
                ("facing", facing(dir)),
                ("delay", digit(delay)),
                ("locked", "false"),
                ("powered", "false"),
            ],
        ),
        Block::Comparator(dir, mode) => {
            let mode = match mode {
                Mode::Compare => "compare",
                Mode::Sub => "subtract",
            };
            State(
                "comparator",
                vec![
                    ("facing", facing(dir)),
                    ("mode", mode),
                    ("powered", "false"),
                ],
            )
        }
        Block::Source(FULL) => State("redstone_block", vec![]),
        Block::Source(ONE) => State("composter", vec![("level", "1")]),
        Block::Source(A | B | C) | Block::Barrel(_) => {
            State("barrel", vec![("facing", "up"), ("open", "false")])
        }
        Block::Source(_) => unreachable!("zero wires are eliminated by synthesis"),
        Block::Solid | Block::Conductor => State(stone, vec![]),
        Block::Torch => State("redstone_torch", vec![("lit", "true")]),
        Block::TopSlab => State(
            "smooth_stone_slab",
            vec![("type", "top"), ("waterlogged", "false")],
        ),
        Block::Glass => State("glass", vec![]),
        Block::InputWire(_) => State("smooth_stone", vec![]),
        Block::Pad | Block::Wire => {
            let [north, south, west, east] = grid.arms(pos).map(|a| match a {
                Arm::None => "none",
                Arm::Side => "side",
                Arm::Up => "up",
            });
            State(
                "redstone_wire",
                vec![
                    ("east", east),
                    ("west", west),
                    ("north", north),
                    ("south", south),
                    ("power", "0"),
                ],
            )
        }
    }
}

pub struct Structure {
    pub data: Vec<u8>,
    pub size: [i32; 3],
    pub comparators: usize,
    pub repeaters: usize,
    pub torches: usize,
}

pub fn structure(layout: &Layout) -> Result<Structure, String> {
    let grid = Grid::new(layout)?;
    encode(&grid, grid.min, grid.size, |_| true)
}

pub fn encode(
    grid: &Grid,
    Pos(x0, y0, z0): Pos,
    Pos(w, h, l): Pos,
    include: impl Fn(Pos) -> bool,
) -> Result<Structure, String> {
    let mut palette = Vec::new();
    let mut placed = Vec::new();
    let mut comparators = 0;
    let mut repeaters = 0;
    let mut torches = 0;
    for &(pos @ Pos(x, y, z), block) in &grid.cells {
        if !include(pos) {
            continue;
        }
        if !(0..w).contains(&(x - x0)) || !(0..h).contains(&(y - y0)) || !(0..l).contains(&(z - z0))
        {
            return Err("block outside export area".into());
        }
        comparators += usize::from(matches!(block, Block::Comparator(..)));
        repeaters += usize::from(matches!(block, Block::Repeater(..)));
        torches += usize::from(block.torch());
        let idx = index(&mut palette, state(grid, pos, block));
        placed.push(([x - x0, y - y0, z - z0], idx as i32, block));
    }
    let mut n = Nbt::default();
    n.tag(COMPOUND, "");
    n.int("DataVersion", 3955); // Java 1.21.1
    let size = [w, h, l];
    n.xyz("size", size);
    n.palette("palette", palette);
    placed.sort_by_key(|(pos, ..)| pos[1]);
    n.list("blocks", COMPOUND, placed.len());
    for (pos, state, block) in placed {
        n.xyz("pos", pos);
        n.int("state", state);
        if let Some(name) = entity(block) {
            n.tag(COMPOUND, "nbt");
            n.entity(block, &name);
            n.end();
        }
        n.end();
    }
    n.list("entities", COMPOUND, 0);
    n.end();
    let data = n.compress()?;
    Ok(Structure {
        data,
        size,
        comparators,
        repeaters,
        torches,
    })
}

fn entity(block: Block) -> Option<String> {
    match block {
        Block::Source(id @ (A | B | C)) => Some(crate::circuit::name(id)),
        Block::Barrel(level) | Block::Furnace(level) | Block::Lectern(level) => {
            Some(level.to_string())
        }
        _ => None,
    }
}

impl Nbt {
    fn entity(&mut self, block: Block, name: &str) {
        if let Block::Lectern(n) = block {
            self.string("id", "minecraft:lectern");
            self.int("Page", i32::from(n) - 1);
            self.tag(COMPOUND, "Book");
            self.string("id", "minecraft:writable_book");
            self.int("count", 1);
            self.tag(COMPOUND, "components");
            self.tag(COMPOUND, "minecraft:writable_book_content");
            self.list("pages", STRING, 15);
            for level in 1..=15 {
                self.text(&format!("Hexwire {level}"));
            }
            self.end();
            self.end();
            self.end();
            return;
        }
        if let Block::Furnace(level) = block {
            self.string("id", "minecraft:furnace");
            // Fill the output first. When both fuel and input are present,
            // a full output prevents smelting and preserves the signal.
            let mut items = if level == 0 {
                0
            } else {
                ((i32::from(level) - 1) * 192 / 14 + 1).min(192)
            };
            self.list("Items", COMPOUND, ((items + 63) / 64) as usize);
            for (slot, item) in [(2, "stone"), (1, "coal"), (0, "cobblestone")] {
                if items <= 0 {
                    break;
                }
                self.tag(1, "Slot");
                self.0.push(slot);
                self.string("id", &format!("minecraft:{item}"));
                self.int("count", items.min(64));
                self.end();
                items -= 64;
            }
            return;
        }
        self.string("id", "minecraft:barrel");
        self.string("CustomName", &format!(r#"{{"text":"{name}"}}"#));
        if let Block::Barrel(level) = block {
            // Each unstackable item fills one of the 27 slots.
            let slots = match level {
                0 => 0,
                1 => 1,
                15 => 27,
                _ => 2 * (level - 1),
            };
            self.list("Items", COMPOUND, usize::from(slots));
            for slot in 0..slots {
                self.tag(1, "Slot");
                self.0.push(slot);
                self.string("id", "minecraft:wooden_shovel");
                self.int("count", 1);
                self.end();
            }
        }
    }
    fn palette(&mut self, key: &str, palette: Vec<State>) {
        self.list(key, COMPOUND, palette.len());
        for State(name, props) in palette {
            self.string("Name", &format!("minecraft:{name}"));
            if !props.is_empty() {
                self.tag(COMPOUND, "Properties");
                for (key, value) in props {
                    self.string(key, value);
                }
                self.end();
            }
            self.end();
        }
    }
    fn compress(self) -> Result<Vec<u8>, String> {
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        gzip.write_all(&self.0).map_err(|e| e.to_string())?;
        gzip.finish().map_err(|e| e.to_string())
    }
    fn point(&mut self, name: &str, Pos(x, y, z): Pos) {
        self.tag(COMPOUND, name);
        self.int("x", x);
        self.int("y", y);
        self.int("z", z);
        self.end();
    }
}

fn index(palette: &mut Vec<State>, v: State) -> usize {
    palette.iter().position(|s| *s == v).unwrap_or_else(|| {
        palette.push(v);
        palette.len() - 1
    })
}

pub fn palette_bits(colors: usize) -> usize {
    ((colors.saturating_sub(1).max(1)).ilog2() + 1).max(2) as usize
}

pub fn pack(
    volume: usize,
    colors: usize,
    blocks: impl IntoIterator<Item = (usize, usize)>,
) -> Vec<u64> {
    let bits = palette_bits(colors);
    let mut data = vec![0u64; (volume * bits).div_ceil(64)];
    for (slot, value) in blocks {
        let bit = slot * bits;
        let offset = bit % 64;
        data[bit / 64] |= (value as u64) << offset;
        if offset + bits > 64 {
            data[bit / 64 + 1] |= (value as u64) >> (64 - offset);
        }
    }
    data
}

// Single-region Litematic. Index zero is air. Unlike modern chunk sections,
// palette indices here straddle word boundaries, least significant bits first.
pub fn litematic(grid: &Grid) -> Result<Vec<u8>, String> {
    let Pos(w, h, l) = grid.size;
    let volume = w * h * l;
    let Pos(x0, y0, z0) = grid.min;
    let mut palette = vec![State("air", vec![])];
    let mut blocks = Vec::with_capacity(grid.cells.len());
    let mut entities = vec![];
    for &(p @ Pos(x, y, z), b) in &grid.cells {
        let (x, y, z) = (x - x0, y - y0, z - z0);
        blocks.push((
            ((y * l + z) * w + x) as usize,
            index(&mut palette, state(grid, p, b)),
        ));
        if let Some(name) = entity(b) {
            entities.push((x, y, z, b, name))
        }
    }
    let data = pack(volume as usize, palette.len(), blocks);
    let mut n = Nbt::default();
    n.tag(COMPOUND, "");
    n.int("Version", 6);
    n.int("SubVersion", 1);
    n.int("MinecraftDataVersion", 3955);
    n.tag(COMPOUND, "Metadata");
    n.string("Name", "Hexwire");
    n.string("Author", "Hexwire");
    n.string("Description", "Analog redstone");
    n.int("RegionCount", 1);
    n.int("TotalVolume", volume);
    n.int("TotalBlocks", grid.cells.len() as i32);
    n.point("EnclosingSize", grid.size);
    for field in ["TimeCreated", "TimeModified"] {
        n.tag(4, field);
        n.0.extend(0i64.to_be_bytes())
    }
    n.end();
    n.tag(COMPOUND, "Regions");
    n.tag(COMPOUND, "Circuit");
    n.point("Position", Pos(0, 0, 0));
    n.point("Size", grid.size);
    n.palette("BlockStatePalette", palette);
    n.tag(12, "BlockStates");
    n.0.extend((data.len() as i32).to_be_bytes());
    for word in data {
        n.0.extend(word.to_be_bytes())
    }
    for key in ["Entities", "PendingBlockTicks", "PendingFluidTicks"] {
        n.list(key, COMPOUND, 0);
    }
    n.list("TileEntities", COMPOUND, entities.len());
    for (x, y, z, b, name) in entities {
        n.int("x", x);
        n.int("y", y);
        n.int("z", z);
        n.entity(b, &name);
        n.end();
    }
    n.end();
    n.end();
    n.end();
    n.compress()
}
