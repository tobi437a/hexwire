use super::*;
use fastnbt::Value;
use file::{Cell, Map, list, map};

fn name<'a>(cell: &Cell<'a>) -> Result<&'a str, String> {
    cell.state
        .get("Name")
        .and_then(Value::as_str)
        .and_then(|n| n.strip_prefix("minecraft:"))
        .ok_or_else(|| "expected a minecraft: block name".into())
}

fn inventory(entity: Option<&Map>) -> Result<u8, String> {
    let Some(e) = entity else { return Ok(0) };
    if e.contains_key("LootTable") {
        return Err("unresolved barrel loot table".into());
    }
    if !e.contains_key("Items") {
        return Ok(0);
    }
    let mut slots = HashSet::new();
    let mut units = 0;
    for v in list(e, "Items")? {
        let item = map(v)?;
        let slot = item
            .get("Slot")
            .and_then(Value::as_i64)
            .ok_or("missing item slot")?;
        if !(0..27).contains(&slot) || !slots.insert(slot) || item.contains_key("components") {
            return Err("unsupported barrel slot or item components".into());
        }
        let count = item
            .get("count")
            .or_else(|| item.get("Count"))
            .and_then(Value::as_i64)
            .unwrap_or(1);
        let unit = match item.get("id").and_then(Value::as_str) {
            Some(
                "minecraft:wooden_shovel" | "minecraft:wooden_sword" | "minecraft:water_bucket",
            ) => 64,
            Some(
                "minecraft:stone"
                | "minecraft:cobblestone"
                | "minecraft:dirt"
                | "minecraft:redstone"
                | "minecraft:stick",
            ) => 1,
            _ => return Err("unknown barrel item stack size".into()),
        };
        if !(1..=64 / unit).contains(&count) {
            return Err("invalid barrel item count".into());
        }
        units += count * unit;
    }
    Ok(if units == 0 {
        0
    } else {
        (1 + 14 * units / (64 * 27)) as u8
    })
}

enum Kind {
    Air,
    Known(Block),
    Unknown,
}

// Full opaque cubes that conduct power and hold components. Anything with
// gravity, a block entity or its own redstone behavior stays out.
fn conducts(id: &str) -> bool {
    if matches!(id, "chiseled_bookshelf" | "melon_stem" | "pumpkin_stem")
        || id.starts_with("attached_")
    {
        return false;
    }
    const FAMILIES: &[&str] = &[
        "stone",
        "granite",
        "diorite",
        "andesite",
        "deepslate",
        "tuff",
        "calcite",
        "basalt",
        "blackstone",
        "sandstone",
        "red_sandstone",
        "prismarine",
        "dark_prismarine",
        "netherrack",
        "end_stone",
        "obsidian",
        "bedrock",
        "dirt",
        "coarse_dirt",
        "grass_block",
        "clay",
        "packed_mud",
        "purpur_block",
        "purpur_pillar",
        "quartz_block",
        "quartz",
        "quartz_pillar",
        "bone_block",
        "bookshelf",
        "hay_block",
        "melon",
        "pumpkin",
        "note_block",
        "redstone_lamp",
        "snow_block",
        "terracotta",
        "cobblestone",
        "mossy_cobblestone",
        "cobbled_deepslate",
        "bricks",
    ];
    let bare = [
        "smooth_",
        "polished_",
        "cut_",
        "chiseled_",
        "cracked_",
        "mossy_",
    ]
    .iter()
    .fold(id, |id, p| id.strip_prefix(p).unwrap_or(id));
    FAMILIES.contains(&id)
        || FAMILIES.contains(&bare)
        || matches!(
            id,
            "gold_block"
                | "iron_block"
                | "diamond_block"
                | "emerald_block"
                | "lapis_block"
                | "coal_block"
                | "netherite_block"
        )
        || [
            "_concrete",
            "_wool",
            "_planks",
            "_terracotta",
            "_bricks",
            "_log",
            "_wood",
            "_stem",
            "_hyphae",
        ]
        .iter()
        .any(|end| id.ends_with(end))
}

fn block(cell: &Cell, id: &str) -> Result<Kind, String> {
    let props = cell.state.get("Properties").map(map).transpose()?;
    let prop = |k: &str| props.and_then(|m| m.get(k)).and_then(Value::as_str);
    let facing = || Dir::parse(prop("facing").ok_or("missing facing")?);
    if prop("waterlogged") == Some("true") || prop("locked") == Some("true") {
        return Err("waterlogged blocks and locked repeaters are unsupported".into());
    }
    Ok(Kind::Known(match id {
        "air" | "cave_air" | "void_air" | "structure_void" => return Ok(Kind::Air),
        "redstone_wire" => Wire,
        "comparator" => Comparator(
            facing()?,
            match prop("mode") {
                Some("compare") => Mode::Compare,
                Some("subtract") => Mode::Sub,
                _ => return Err("invalid comparator mode".into()),
            },
        ),
        "repeater" => Repeater(
            facing()?,
            prop("delay")
                .and_then(|s| s.parse().ok())
                .filter(|n| (1..=4).contains(n))
                .ok_or("invalid repeater delay")?,
        ),
        "redstone_torch" => Torch,
        "redstone_wall_torch" => WallTorch(facing()?.opposite()),
        "target" => Target,
        "cake" => Cake(
            14 - 2 * prop("bites")
                .and_then(|s| s.parse::<u8>().ok())
                .filter(|&n| n <= 6)
                .ok_or("invalid cake bites")?,
        ),
        "redstone_block" => Source(FULL),
        "composter" if prop("level") == Some("1") => Source(ONE),
        "barrel" => Barrel(inventory(cell.entity)?),
        "glass" | "tinted_glass" | "glowstone" => Glass,
        s if s.ends_with("_stained_glass") => Glass,
        s if s.ends_with("_slab") && prop("type") == Some("top") => TopSlab,
        s if s.ends_with("_slab") && prop("type") == Some("double") => Solid,
        s if conducts(s) => Solid,
        _ => return Ok(Kind::Unknown),
    }))
}

pub struct Board {
    pub layout: Layout,
    pub materials: BTreeMap<String, usize>,
    pub ports: Ports,
    pub notes: Vec<String>,
}

/// Blocks and whatever ports could be found. A missing or ambiguous port is
/// a `problem` rather than a failure, so an editor can ask for the rest.
pub struct Scan {
    pub layout: Layout,
    pub materials: BTreeMap<String, usize>,
    pub ports: Ports,
    pub notes: Vec<String>,
    pub problem: Option<String>,
}

impl Scan {
    pub fn new(file: &file::File, manual: &Ports) -> Result<Self, String> {
        let cells = file.cells()?;
        let mut layout = Layout::default();
        let mut materials = BTreeMap::new();
        let mut ports = manual.clone();
        let mut notes = vec![];
        let mut problem = None;
        let mut unknown = BTreeMap::<&str, (usize, Pos)>::new();
        let mut empty = vec![];
        let mut dust = vec![];
        let mut order: Vec<_> = cells.keys().copied().collect();
        order.sort_by_key(|p| p.scan_order());
        for p in order {
            let cell = &cells[&p];
            let id = name(cell)?;
            let b = match block(cell, id).map_err(|why| format!("{p:?}: {why}"))? {
                Kind::Air => continue,
                Kind::Unknown => {
                    unknown.entry(id).or_insert((0, p)).0 += 1;
                    continue;
                }
                Kind::Known(b) => b,
            };
            *materials.entry(id.to_string()).or_default() += 1;
            let floor = cells.get(&p.below()).map(name).transpose()?;
            if b == Wire {
                dust.push(p);
                if manual.outputs.is_empty() && floor == Some("gold_block") {
                    ports.outputs.insert(p);
                }
            }
            if manual.inputs.is_empty() && matches!(b, Solid | Barrel(_)) {
                let key = match floor {
                    Some("blue_concrete") => Some(A),
                    Some("orange_concrete") => Some(B),
                    Some("lime_concrete") => Some(C),
                    Some("magenta_concrete") => Some(D),
                    _ => None,
                };
                if let Some(k) = key {
                    if let Err(why) = ports.add(k, p) {
                        problem.get_or_insert(why);
                    }
                } else if b == Barrel(0) {
                    empty.push(p);
                }
            }
            layout.0.push((p, b));
        }
        if !unknown.is_empty() {
            let list: Vec<_> = unknown
                .iter()
                .map(|(id, (n, p))| format!("minecraft:{id} ({n}, first at {p:?})"))
                .collect();
            let hint = if unknown.keys().any(|id| {
                *id == "lever" || id.ends_with("_button") || id.ends_with("_pressure_plate")
            }) {
                ". Remove levers and buttons, then mark the block they power as the input"
            } else {
                ""
            };
            return Err(format!("unsupported block {}{hint}", list.join(", ")));
        }
        if ports.inputs.is_empty() && empty.len() > 2 {
            problem.get_or_insert("ambiguous barrel inputs, supply --input NAME=X,Y,Z".into());
        } else if ports.inputs.is_empty() && !empty.is_empty() {
            for (k, p) in [A, B].into_iter().zip(empty) {
                ports.add(k, p)?;
            }
            notes.push("Inferred inputs from empty barrels in scan order.".into());
        }
        if ports.outputs.is_empty() {
            let grid = Grid::new(&layout)?;
            // A single dust endpoint directly in front of a diode with no
            // other nearby components is an unambiguous simple probe.
            let ends: Vec<_> = dust
                .into_iter()
                .filter(|&p| {
                    let mut drivers = 0;
                    for d in crate::grid::DIRS {
                        let q = p.step(d);
                        if grid.at(q).is_some_and(|b| crate::settled::driver(b, d)) {
                            drivers += 1;
                        } else if matches!(
                            grid.at(q),
                            Some(Comparator(..) | Repeater(..) | Wire | Torch | WallTorch(_))
                        ) {
                            return false;
                        }
                        if [q.above(), q.below()]
                            .into_iter()
                            .any(|r| grid.at(r) == Some(Wire))
                        {
                            return false;
                        }
                    }
                    drivers == 1
                })
                .collect();
            if let [p] = ends[..] {
                ports.outputs.insert(p);
                notes.push("Inferred output from a terminal dust wire.".into());
            } else {
                problem
                    .get_or_insert("missing or ambiguous dust outputs, supply --pad X,Y,Z".into());
            }
        }
        if ports.outputs.len() > 2 {
            problem.get_or_insert("expected one or two output pads".into());
        }
        Ok(Self {
            layout,
            materials,
            ports,
            notes,
            problem,
        })
    }
}

impl Board {
    pub fn read(file: &file::File, manual: &Ports) -> Result<Self, String> {
        let Scan {
            mut layout,
            materials,
            ports,
            notes,
            problem,
        } = Scan::new(file, manual)?;
        if let Some(why) = problem {
            return Err(why);
        }
        let cells = file.cells()?;
        let mut marked = 0;
        for (p, b) in &mut layout.0 {
            if let Some((&k, _)) = ports.inputs.iter().find(|&(_, q)| q == p) {
                *b = match *b {
                    Solid => InputWire(k),
                    Barrel(_) if k != D => Source(k),
                    _ => {
                        return Err(format!(
                            "expected a solid input block or A/B/C barrel at {p:?}"
                        ));
                    }
                };
                marked += 1;
            }
            if ports.outputs.contains(p) {
                if *b != Wire {
                    return Err(format!("expected output dust at {p:?}"));
                }
                *b = Pad;
                marked += 1;
            }
        }
        if marked != ports.inputs.len() + ports.outputs.len() {
            return Err("port on air or outside the region".into());
        }
        if layout.0.len() > 8192 || layout.devices() > 512 {
            return Err("import budget is 8192 blocks and 512 devices".into());
        }
        let grid = Grid::new(&layout)?;
        if grid.cells.len() != layout.0.len() {
            return Err("missing support blocks in import".into());
        }
        for &(p, b) in &layout.0 {
            if !b.dust() {
                continue;
            }
            if let Some(props) = cells[&p].state.get("Properties") {
                let props = map(props)?;
                for (key, arm) in ["north", "south", "west", "east"]
                    .into_iter()
                    .zip(grid.arms(p))
                {
                    let expected = match arm {
                        crate::grid::Arm::None => "none",
                        crate::grid::Arm::Side => "side",
                        crate::grid::Arm::Up => "up",
                    };
                    if props.get(key).is_some_and(|v| v.as_str() != Some(expected)) {
                        return Err(format!(
                            "unsupported dust shape at {p:?} ({key} should be {expected})"
                        ));
                    }
                }
            }
        }
        Ok(Self {
            layout,
            materials,
            ports,
            notes,
        })
    }
}
