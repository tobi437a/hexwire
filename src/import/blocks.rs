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

fn block(cell: &Cell, id: &str) -> Result<Option<Block>, String> {
    let props = cell.state.get("Properties").map(map).transpose()?;
    let prop = |k: &str| props.and_then(|m| m.get(k)).and_then(Value::as_str);
    let facing = || Dir::parse(prop("facing").ok_or("missing facing")?);
    if prop("waterlogged") == Some("true") || prop("locked") == Some("true") {
        return Err("waterlogged blocks and locked repeaters are unsupported".into());
    }
    if cell.entity.is_some() && !matches!(id, "barrel" | "comparator") {
        return Err(format!("unexpected block entity on {id}"));
    }
    Ok(Some(match id {
        "air" | "cave_air" => return Ok(None),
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
        "glass" => Glass,
        "stone_slab" | "smooth_stone_slab" if prop("type") == Some("top") => TopSlab,
        "gold_block" | "iron_block" | "smooth_stone" | "stone" | "cobblestone" | "stone_bricks"
        | "quartz_block" | "dirt" | "deepslate" | "terracotta" => Solid,
        s if s.ends_with("_concrete")
            || s.ends_with("_wool")
            || s.ends_with("_planks")
            || s.ends_with("_terracotta") =>
        {
            Solid
        }
        s if s.ends_with("_stained_glass") => Glass,
        _ => return Err(format!("unsupported block minecraft:{id}")),
    }))
}

pub struct Board {
    pub layout: Layout,
    #[cfg(not(target_arch = "wasm32"))]
    pub materials: BTreeMap<String, usize>,
    #[cfg(not(target_arch = "wasm32"))]
    pub ports: Ports,
}

impl Board {
    pub fn read(file: &file::File, manual: &Ports) -> Result<Self, String> {
        let cells = file.cells()?;
        let mut layout = Layout::default();
        #[cfg(not(target_arch = "wasm32"))]
        let mut materials = BTreeMap::new();
        let mut ports = manual.clone();
        let mut empty = vec![];
        let mut dust = vec![];
        let mut order: Vec<_> = cells.keys().copied().collect();
        order.sort_by_key(|p| p.scan_order());
        for p in order {
            let cell = &cells[&p];
            let id = name(cell)?;
            let Some(b) = block(cell, id).map_err(|why| format!("{p:?}: {why}"))? else {
                continue;
            };
            #[cfg(not(target_arch = "wasm32"))]
            {
                *materials.entry(id.to_string()).or_default() += 1;
            }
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
                    ports.add(k, p)?;
                } else if b == Barrel(0) {
                    empty.push(p);
                }
            }
            layout.0.push((p, b));
        }
        if ports.inputs.is_empty() && !empty.is_empty() {
            if empty.len() > 2 {
                return Err("ambiguous barrel inputs, supply --input NAME=X,Y,Z".into());
            }
            for (k, p) in [A, B].into_iter().zip(empty) {
                ports.add(k, p)?;
            }
            println!("Inferred inputs from empty barrels in scan order.");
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
            let [p] = ends[..] else {
                return Err("missing or ambiguous dust outputs, supply --pad X,Y,Z".into());
            };
            ports.outputs.insert(p);
            println!("Inferred output from a terminal dust wire.");
        }
        if ports.outputs.len() > 2 {
            return Err("expected one or two output pads".into());
        }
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
            #[cfg(not(target_arch = "wasm32"))]
            materials,
            #[cfg(not(target_arch = "wasm32"))]
            ports,
        })
    }
}
