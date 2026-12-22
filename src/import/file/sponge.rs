//! Sponge schematics (WorldEdit .schem), versions 2 and 3. Reading converts
//! the blocks to structure form. Writing always produces version 3.
use super::*;
use fastnbt::{ByteArray, IntArray};

fn compound<const N: usize>(fields: [(&str, Value); N]) -> Value {
    Value::Compound(fields.into_iter().map(|(k, v)| (k.into(), v)).collect())
}

fn state(key: &str) -> Result<Value, String> {
    let (name, rest) = key.split_once('[').unwrap_or((key, ""));
    let mut map = Map::from([("Name".into(), Value::String(name.into()))]);
    let props = rest.trim_end_matches(']');
    if !props.is_empty() {
        let pairs = props
            .split(',')
            .map(|kv| {
                kv.split_once('=')
                    .map(|(k, v)| (k.into(), Value::String(v.into())))
            })
            .collect::<Option<Map>>()
            .ok_or_else(|| format!("invalid block state {key}"))?;
        map.insert("Properties".into(), Value::Compound(pairs));
    }
    Ok(Value::Compound(map))
}

fn key(state: &Map) -> Result<String, String> {
    let name = state
        .get("Name")
        .and_then(Value::as_str)
        .ok_or("expected a block name")?;
    let Some(props) = state.get("Properties") else {
        return Ok(name.into());
    };
    let mut pairs: Vec<_> = map(props)?
        .iter()
        .filter_map(|(k, v)| Some(format!("{k}={}", v.as_str()?)))
        .collect();
    pairs.sort();
    Ok(format!("{name}[{}]", pairs.join(",")))
}

/// Replace a schematic root with an equivalent structure root. Returns the
/// other fields, or nothing when the file is not a schematic.
pub fn unpack(root: &mut Map) -> Result<Option<Map>, String> {
    if let Some(Value::Compound(inner)) = root.remove("Schematic") {
        *root = inner;
    } else if !root.contains_key("Width") {
        return Ok(None);
    }
    let version = root.get("Version").and_then(Value::as_i64);
    let Some(2 | 3) = version else {
        return Err("expected Sponge schematic version 2 or 3".into());
    };
    if root.contains_key("Entities") && !list(root, "Entities")?.is_empty() {
        return Err("unsupported entities".into());
    }
    let mut side = |k: &str| match root.remove(k) {
        Some(Value::Short(n)) if (1..=48).contains(&n) => Ok(i32::from(n)),
        Some(Value::Short(_)) => Err("import requires dimensions in 1..48".to_string()),
        _ => Err(format!("missing {k}")),
    };
    let (w, h, l) = (side("Width")?, side("Height")?, side("Length")?);
    let mut holder = if version == Some(3) {
        match root.remove("Blocks") {
            Some(Value::Compound(m)) => m,
            _ => return Err("missing Blocks".into()),
        }
    } else {
        let keys = ["Palette", "BlockData", "BlockEntities"];
        keys.into_iter()
            .filter_map(|k| Some((k.to_string(), root.remove(k)?)))
            .collect()
    };
    let Some(Value::Compound(names)) = holder.remove("Palette") else {
        return Err("missing Palette".into());
    };
    let mut palette = vec![None; names.len()];
    for (name, id) in &names {
        *palette
            .get_mut(int(id)? as usize)
            .ok_or("invalid palette index")? = Some(state(name)?);
    }
    let palette: Vec<Value> = palette
        .into_iter()
        .collect::<Option<_>>()
        .ok_or("duplicate palette index")?;
    let mut entities = HashMap::new();
    if holder.contains_key("BlockEntities") {
        for tag in list(&holder, "BlockEntities")? {
            let e = map(tag)?;
            let Some(Value::IntArray(p)) = e.get("Pos") else {
                return Err("missing block entity position".into());
            };
            let &[x, y, z] = &p[..] else {
                return Err("invalid block entity position".into());
            };
            let mut data = if version == Some(3) {
                e.get("Data")
                    .map(map)
                    .transpose()?
                    .cloned()
                    .unwrap_or_default()
            } else {
                let mut rest = e.clone();
                rest.remove("Pos");
                rest.remove("Id");
                rest
            };
            if let Some(id) = e.get("Id") {
                data.insert("id".into(), id.clone());
            }
            if entities.insert(Pos(x, y, z), data).is_some() {
                return Err("duplicate block entity".into());
            }
        }
    }
    let field = if version == Some(3) {
        "Data"
    } else {
        "BlockData"
    };
    let Some(Value::ByteArray(data)) = holder.remove(field) else {
        return Err("missing block data".into());
    };
    let mut bytes = data.iter().map(|&b| b as u8);
    let mut blocks = vec![];
    for i in 0..w * h * l {
        let mut id = 0usize;
        for shift in (0..).step_by(7) {
            let b = bytes.next().ok_or("truncated block data")?;
            if shift > 21 {
                return Err("invalid block data".into());
            }
            id |= usize::from(b & 127) << shift;
            if b < 128 {
                break;
            }
        }
        let p = Pos(i % w, i / w / l, i / w % l);
        let entity = entities.remove(&p);
        let s = palette.get(id).ok_or("invalid palette index")?;
        if map(s)?["Name"].as_str() == Some("minecraft:air") {
            continue;
        }
        let xyz = Value::List([p.0, p.1, p.2].map(Value::Int).to_vec());
        let Value::Compound(mut block) = compound([("pos", xyz), ("state", Value::Int(id as i32))])
        else {
            unreachable!()
        };
        if let Some(e) = entity {
            block.insert("nbt".into(), Value::Compound(e));
        }
        blocks.push(Value::Compound(block));
    }
    if bytes.next().is_some() || !entities.is_empty() {
        return Err("extra block data".into());
    }
    let size = Value::List([w, h, l].map(Value::Int).to_vec());
    let Value::Compound(converted) = compound([
        ("size", size),
        ("palette", Value::List(palette)),
        ("blocks", Value::List(blocks)),
    ]) else {
        unreachable!()
    };
    Ok(Some(std::mem::replace(root, converted)))
}

pub fn pack(root: &Map, fields: &Map, Pos(w, h, l): Pos) -> Result<Map, String> {
    // A palette can hold the same state twice after an edit.
    let mut names = vec!["minecraft:air".to_string()];
    let mut ids = vec![];
    for s in list(root, "palette")? {
        let key = key(map(s)?)?;
        ids.push(names.iter().position(|n| *n == key).unwrap_or_else(|| {
            names.push(key);
            names.len() - 1
        }));
    }
    let mut cells = vec![0; (w * h * l) as usize];
    let mut entities = vec![];
    for tag in list(root, "blocks")? {
        let b = map(tag)?;
        let Pos(x, y, z) = pos(b, "pos")?;
        cells[((y * l + z) * w + x) as usize] = ids[int(&b["state"])? as usize];
        if let Some(e) = b.get("nbt") {
            let mut data = map(e)?.clone();
            let id = data.remove("id").ok_or("missing block entity id")?;
            entities.push(compound([
                ("Pos", Value::IntArray(IntArray::new(vec![x, y, z]))),
                ("Id", id),
                ("Data", Value::Compound(data)),
            ]));
        }
    }
    let mut data = vec![];
    for id in cells {
        nbt::varint(&mut data, id);
    }
    let data = data.into_iter().map(|b| b as i8).collect();
    let palette = names
        .into_iter()
        .enumerate()
        .map(|(i, n)| (n, Value::Int(i as i32)))
        .collect();
    let mut out = fields.clone();
    out.remove("PaletteMax");
    out.insert("Version".into(), Value::Int(3));
    for (k, n) in [("Width", w), ("Height", h), ("Length", l)] {
        out.insert(k.into(), Value::Short(n as i16));
    }
    out.insert(
        "Blocks".into(),
        compound([
            ("Palette", Value::Compound(palette)),
            ("Data", Value::ByteArray(ByteArray::new(data))),
            ("BlockEntities", Value::List(entities)),
        ]),
    );
    Ok(Map::from([("Schematic".into(), Value::Compound(out))]))
}
