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
    match block {
        Block::Repeater(dir) => State(
            "repeater",
            vec![
                ("facing", facing(dir)),
                ("delay", "1"),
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
        Block::Solid | Block::Conductor(_) => State(stone, vec![]),
        Block::Torch => State("redstone_torch", vec![("lit", "true")]),
        Block::TopSlab => State(
            "smooth_stone_slab",
            vec![("type", "top"), ("waterlogged", "false")],
        ),
        Block::Glass => State("glass", vec![]),
        Block::InputWire(_) => State("smooth_stone", vec![]),
        Block::Pad | Block::Wire => {
            // Preserve the established planar fixtures, which reshape on load.
            let [north, south, west, east] = if grid.planar {
                ["none", "none", "side", "side"]
            } else {
                grid.arms(pos).map(|a| match a {
                    Arm::None => "none",
                    Arm::Side => "side",
                    Arm::Up => "up",
                })
            };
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
    let mut palette = Vec::new();
    let mut placed = Vec::new();
    let mut comparators = 0;
    let mut repeaters = 0;
    let mut torches = 0;
    let grid = Grid::new(layout)?;
    let Pos(x0, y0, z0) = grid.min;
    let Pos(w, h, l) = grid.size;
    let mut emit = |pos @ Pos(x, y, z): Pos, block| {
        comparators += usize::from(matches!(block, Block::Comparator(..)));
        repeaters += usize::from(matches!(block, Block::Repeater(..)));
        torches += usize::from(block == Block::Torch);
        let state = state(&grid, pos, block);
        let idx = palette.iter().position(|v| *v == state).unwrap_or_else(|| {
            palette.push(state);
            palette.len() - 1
        });
        placed.push(([x - x0, y - y0, z - z0], idx as i32, block));
    };
    if grid.planar {
        // Keep the original palette insertion order for flat structures.
        for &(p, b) in &layout.0 {
            emit(p.below(), Block::Solid);
            emit(p, b);
        }
    } else {
        for &(p, b) in &grid.cells {
            emit(p, b);
        }
    }
    let mut n = Nbt::default();
    n.tag(COMPOUND, "");
    n.int("DataVersion", 3955); // Java 1.21.1
    let size = [w, h, l];
    n.xyz("size", size);
    n.list("palette", COMPOUND, palette.len());
    for State(name, props) in palette {
        n.string("Name", &format!("minecraft:{name}"));
        if !props.is_empty() {
            n.tag(COMPOUND, "Properties");
            for (key, value) in props {
                n.string(key, value);
            }
            n.end();
        }
        n.end();
    }
    placed.sort_by_key(|(pos, ..)| pos[1]);
    n.list("blocks", COMPOUND, placed.len());
    for (pos, state, block) in placed {
        n.xyz("pos", pos);
        n.int("state", state);
        let label = match block {
            Block::Source(id @ (A | B | C)) => Some(crate::circuit::name(id)),
            Block::Barrel(level) => Some(level.to_string()),
            _ => None,
        };
        if let Some(name) = label {
            n.tag(COMPOUND, "nbt");
            n.string("id", "minecraft:barrel");
            n.string("CustomName", &format!(r#"{{"text":"{name}"}}"#));
            if let Block::Barrel(level) = block {
                // Each unstackable item fills one of the 27 slots.
                let slots = match level {
                    0 => 0,
                    1 => 1,
                    15 => 27,
                    _ => 2 * (level - 1),
                };
                n.list("Items", COMPOUND, usize::from(slots));
                for slot in 0..slots {
                    n.tag(1, "Slot");
                    n.0.push(slot);
                    n.string("id", "minecraft:wooden_shovel");
                    n.int("count", 1);
                    n.end();
                }
            }
            n.end();
        }
        n.end();
    }
    n.list("entities", COMPOUND, 0);
    n.end();
    let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
    gzip.write_all(&n.0).map_err(|e| e.to_string())?;
    let data = gzip.finish().map_err(|e| e.to_string())?;
    Ok(Structure {
        data,
        size,
        comparators,
        repeaters,
        torches,
    })
}
