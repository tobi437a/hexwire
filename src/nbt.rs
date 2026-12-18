use crate::{
    circuit::{A, B, C, FULL, Mode, ONE},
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

fn blocks(block: Block) -> [State; 2] {
    let floor = match block {
        Block::Source(A) | Block::InputWire(A) => "blue_concrete",
        Block::Source(B) | Block::InputWire(B) => "orange_concrete",
        Block::Source(C) | Block::InputWire(C) => "lime_concrete",
        Block::Pad => "gold_block",
        _ => "smooth_stone",
    };
    let facing = |dir| match dir {
        Dir::West => "west",
        Dir::East => "east",
        Dir::North => "north",
        Dir::South => "south",
    };
    let top = match block {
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
        Block::Source(A | B | C) | Block::FullBarrel => {
            State("barrel", vec![("facing", "up"), ("open", "false")])
        }
        Block::Source(_) => unreachable!("zero wires are eliminated by synthesis"),
        Block::Solid | Block::Conductor(_) | Block::InputWire(_) => State("smooth_stone", vec![]),
        Block::Pad | Block::Wire => State(
            "redstone_wire",
            vec![
                ("east", "side"),
                ("west", "side"),
                ("north", "none"),
                ("south", "none"),
                ("power", "0"),
            ],
        ),
    };
    [State(floor, vec![]), top]
}

pub struct Structure {
    pub data: Vec<u8>,
    pub size: [i32; 3],
    pub comparators: usize,
    pub repeaters: usize,
}

pub fn structure(layouts: &[Layout]) -> Result<Structure, String> {
    let mut palette = Vec::new();
    let mut placed = Vec::new();
    let (mut width, mut length) = (0, 0);
    let mut comparators = 0;
    let mut repeaters = 0;
    for layout in layouts {
        let (Pos(x0, z0), Pos(w, l)) = layout.bounds();
        if length > 0 {
            length += 2;
        }
        width = width.max(w);
        for &(Pos(x, z), block) in &layout.0 {
            comparators += usize::from(matches!(block, Block::Comparator(..)));
            repeaters += usize::from(matches!(block, Block::Repeater(..)));
            for (y, state) in blocks(block).into_iter().enumerate() {
                let label = match (y, block) {
                    (1, Block::Source(A)) => Some("A"),
                    (1, Block::Source(B)) => Some("B"),
                    (1, Block::Source(C)) => Some("C"),
                    (1, Block::FullBarrel) => Some("15"),
                    _ => None,
                };
                let idx = palette.iter().position(|v| *v == state).unwrap_or_else(|| {
                    palette.push(state);
                    palette.len() - 1
                });
                placed.push(([x - x0, y as i32, z - z0 + length], idx as i32, label));
            }
        }
        length += l;
    }
    if width > 48 || length > 48 {
        return Err("layout exceeds structure block limits".into());
    }
    let mut n = Nbt::default();
    n.tag(COMPOUND, "");
    n.int("DataVersion", 3955); // Java 1.21.1
    let size = [width, 2, length];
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
    for (pos, state, label) in placed {
        n.xyz("pos", pos);
        n.int("state", state);
        if let Some(name) = label {
            n.tag(COMPOUND, "nbt");
            n.string("id", "minecraft:barrel");
            n.string("CustomName", &format!(r#"{{"text":"{name}"}}"#));
            if name == "15" {
                n.list("Items", COMPOUND, 27);
                for slot in 0..27 {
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
    })
}
