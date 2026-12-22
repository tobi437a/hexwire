use crate::{
    circuit::{A, B, C, D, FULL, Mode, ONE},
    grid::{Arm, Grid},
    layout::{Block, Dir, Layout, Pos},
};
use flate2::{Compression, write::GzEncoder};
use std::io::Write;

const DATA_VERSION: i32 = 3955; // Java 1.21.1
const INT: u8 = 3;
const STRING: u8 = 8;
const LIST: u8 = 9;
const COMPOUND: u8 = 10;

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
pub struct State(pub &'static str, pub Vec<(&'static str, &'static str)>);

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

pub fn state(grid: &Grid, pos: Pos, block: Block) -> State {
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
    n.int("DataVersion", DATA_VERSION);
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
            n.entity(block, &name, true);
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
    fn entity(&mut self, block: Block, name: &str, include_id: bool) {
        let kind = match block {
            Block::Lectern(_) => "minecraft:lectern",
            Block::Furnace(_) => "minecraft:furnace",
            _ => "minecraft:barrel",
        };
        if include_id {
            self.string("id", kind);
        } else {
            self.string("Id", kind);
            self.tag(COMPOUND, "Data");
        }
        self.payload(block, name);
        if !include_id {
            self.end();
        }
    }

    fn payload(&mut self, block: Block, name: &str) {
        if let Block::Lectern(n) = block {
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

struct Volume {
    palette: Vec<State>,
    blocks: Vec<(usize, usize)>,
    entities: Vec<(i32, i32, i32, Block, String)>,
}

// Air at index zero. X varies fastest in both schematic formats.
fn volume_data(grid: &Grid, origin: Pos, size: Pos, keep: impl Fn(Pos) -> bool) -> Volume {
    let Pos(w, _, l) = size;
    let Pos(x0, y0, z0) = origin;
    let mut palette = vec![State("air", vec![])];
    let mut blocks = Vec::with_capacity(grid.cells.len());
    let mut entities = vec![];
    for &(p @ Pos(x, y, z), b) in &grid.cells {
        if !keep(p) {
            continue;
        }
        let (x, y, z) = (x - x0, y - y0, z - z0);
        blocks.push((
            ((y * l + z) * w + x) as usize,
            index(&mut palette, state(grid, p, b)),
        ));
        if let Some(name) = entity(b) {
            entities.push((x, y, z, b, name))
        }
    }
    Volume {
        palette,
        blocks,
        entities,
    }
}

// Litematic indices straddle word boundaries, least significant bits first.
pub fn litematic(grid: &Grid) -> Result<Vec<u8>, String> {
    litematic_box(grid, grid.min, grid.size, |_| true)
}

pub fn litematic_box(
    grid: &Grid,
    origin: Pos,
    size: Pos,
    keep: impl Fn(Pos) -> bool,
) -> Result<Vec<u8>, String> {
    let Pos(w, h, l) = size;
    let volume = w * h * l;
    let Volume {
        palette,
        blocks,
        entities,
    } = volume_data(grid, origin, size, keep);
    let total_blocks = blocks.len() as i32;
    let data = pack(volume as usize, palette.len(), blocks);
    let mut n = Nbt::default();
    n.tag(COMPOUND, "");
    n.int("Version", 6);
    n.int("SubVersion", 1);
    n.int("MinecraftDataVersion", DATA_VERSION);
    n.tag(COMPOUND, "Metadata");
    n.string("Name", "Hexwire");
    n.string("Author", "Hexwire");
    n.string("Description", "Analog redstone");
    n.int("RegionCount", 1);
    n.int("TotalVolume", volume);
    n.int("TotalBlocks", total_blocks);
    n.point("EnclosingSize", size);
    for field in ["TimeCreated", "TimeModified"] {
        n.tag(4, field);
        n.0.extend(0i64.to_be_bytes())
    }
    n.end();
    n.tag(COMPOUND, "Regions");
    n.tag(COMPOUND, "Circuit");
    n.point("Position", Pos(0, 0, 0));
    n.point("Size", size);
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
        n.entity(b, &name, true);
        n.end();
    }
    n.end();
    n.end();
    n.end();
    n.compress()
}

// Sponge v3 uses an unnamed root, a nested Schematic compound and
// unsigned varints for palette indices, including air in empty slots.
pub fn varint(data: &mut Vec<u8>, mut value: usize) {
    while value >= 128 {
        data.push((value as u8) | 128);
        value >>= 7;
    }
    data.push(value as u8);
}

pub fn schem(grid: &Grid) -> Result<Vec<u8>, String> {
    schem_box(grid, grid.min, grid.size, |_| true)
}

pub fn schem_box(
    grid: &Grid,
    origin: Pos,
    size: Pos,
    keep: impl Fn(Pos) -> bool,
) -> Result<Vec<u8>, String> {
    let Pos(w, h, l) = size;
    let Volume {
        palette,
        blocks,
        entities,
    } = volume_data(grid, origin, size, keep);
    let mut n = Nbt::default();
    n.tag(COMPOUND, "");
    n.tag(COMPOUND, "Schematic");
    n.int("Version", 3);
    n.int("DataVersion", DATA_VERSION);
    for (field, size) in [("Width", w), ("Height", h), ("Length", l)] {
        n.tag(2, field);
        n.0.extend(
            u16::try_from(size)
                .map_err(|_| "schematic dimension exceeds 65535")?
                .to_be_bytes(),
        );
    }
    n.tag(COMPOUND, "Blocks");
    n.tag(COMPOUND, "Palette");
    for (i, State(name, props)) in palette.into_iter().enumerate() {
        let mut key = format!("minecraft:{name}");
        if !props.is_empty() {
            let properties = props
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join(",");
            key.push_str(&format!("[{properties}]"));
        }
        n.int(&key, i as i32);
    }
    n.end();
    let mut indices = vec![0; (w * h * l) as usize];
    for (i, v) in blocks {
        indices[i] = v;
    }
    let mut data = Vec::with_capacity(indices.len());
    for v in indices {
        varint(&mut data, v);
    }
    n.tag(7, "Data");
    n.0.extend((data.len() as i32).to_be_bytes());
    n.0.extend(data);
    n.list("BlockEntities", COMPOUND, entities.len());
    for (x, y, z, b, name) in entities {
        n.tag(11, "Pos");
        for v in [3, x, y, z] {
            n.0.extend(v.to_be_bytes());
        }
        n.entity(b, &name, false);
        n.end();
    }
    n.end();
    n.end();
    n.end();
    n.compress()
}

#[cfg(test)]
mod tests {
    use super::*;
    use fastnbt::Value;
    use flate2::read::GzDecoder;

    fn field<'a>(v: &'a Value, key: &str) -> &'a Value {
        let Value::Compound(map) = v else {
            panic!("expected compound")
        };
        &map[key]
    }

    #[test]
    fn sponge_blocks_and_inventory_are_relative_to_the_minimum_corner() {
        let grid = Grid::new(&Layout(vec![
            (Pos(-1, 4, 2), Block::Barrel(15)),
            (Pos(0, 4, 2), Block::Comparator(Dir::West, Mode::Sub)),
            (Pos(1, 4, 2), Block::Pad),
            (Pos(1, 4, 3), Block::Glass),
        ]))
        .unwrap();
        let data = schem(&grid).unwrap();
        let root: Value = fastnbt::from_reader(GzDecoder::new(&data[..])).unwrap();
        let s = field(&root, "Schematic");
        assert_eq!(field(s, "Version"), &Value::Int(3));
        assert_eq!(field(s, "DataVersion"), &Value::Int(3955));
        assert_eq!(field(s, "Width"), &Value::Short(3));
        assert_eq!(field(s, "Height"), &Value::Short(2));
        assert_eq!(field(s, "Length"), &Value::Short(2));
        let b = field(s, "Blocks");
        let p = field(b, "Palette");
        let Value::ByteArray(d) = field(b, "Data") else {
            panic!()
        };
        assert_eq!(d.len(), 12);
        for (i, key) in [
            (2, "gold_block"),
            (3, "air"),
            (6, "barrel[facing=up,open=false]"),
            (7, "comparator[facing=west,mode=subtract,powered=false]"),
            (11, "glass"),
        ] {
            assert_eq!(
                field(p, &format!("minecraft:{key}")),
                &Value::Int(i32::from(d[i]))
            );
        }
        let Value::List(entities) = field(b, "BlockEntities") else {
            panic!()
        };
        assert_eq!(entities.len(), 1);
        let e = &entities[0];
        assert_eq!(field(e, "Id").as_str(), Some("minecraft:barrel"));
        let Value::IntArray(pos) = field(e, "Pos") else {
            panic!()
        };
        assert_eq!(&pos[..], &[0, 1, 0]);
        let Value::List(items) = field(field(e, "Data"), "Items") else {
            panic!()
        };
        assert_eq!(items.len(), 27);
    }

    #[test]
    fn sponge_varints_cross_byte_boundaries() {
        let mut bytes = vec![];
        for n in [0, 127, 128, 255, 16384] {
            varint(&mut bytes, n);
        }
        assert_eq!(bytes, [0, 127, 128, 1, 255, 1, 128, 128, 1]);
    }
}
