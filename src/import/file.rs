//! Keep the original NBT tree. Only edited block states, affected dust
//! arms and obsolete comparator entities change on export.
use super::*;
mod sponge;
use fastnbt::{LongArray, Value};
use flate2::{Compression, read::GzDecoder, write::GzEncoder};
use std::io::{Read, Write};

pub type Map = HashMap<String, Value>;

pub fn map(v: &Value) -> Result<&Map, String> {
    if let Value::Compound(m) = v {
        Ok(m)
    } else {
        Err("expected NBT compound".into())
    }
}

pub fn list<'a>(m: &'a Map, key: &str) -> Result<&'a [Value], String> {
    match m.get(key) {
        Some(Value::List(v)) => Ok(v),
        _ => Err(format!("missing or invalid list {key}")),
    }
}

fn int(v: &Value) -> Result<i32, String> {
    if let Value::Int(n) = v {
        Ok(*n)
    } else {
        Err("expected NBT integer".into())
    }
}

fn xyz(m: &Map) -> Result<Pos, String> {
    let get = |k| int(m.get(k).ok_or("missing coordinate")?);
    Ok(Pos(get("x")?, get("y")?, get("z")?))
}

fn unpack(words: &[i64], bits: usize, i: i32) -> usize {
    let bit = i as usize * bits;
    let offset = bit % 64;
    let mut value = (words[bit / 64] as u64) >> offset;
    if offset + bits > 64 {
        value |= (words[bit / 64 + 1] as u64) << (64 - offset);
    }
    value as usize & ((1 << bits) - 1)
}

fn pos(m: &Map, k: &str) -> Result<Pos, String> {
    let [x, y, z] = list(m, k)? else {
        return Err(format!("invalid {k}"));
    };
    Ok(Pos(int(x)?, int(y)?, int(z)?))
}

// Bound recursion and aggregate allocation before deserializing arbitrary
// user files. Lengths in NBT are big endian, strings use byte lengths.
fn validate(mut bytes: &[u8]) -> Result<(), String> {
    fn take<'a>(buf: &mut &'a [u8], n: usize) -> Result<&'a [u8], String> {
        buf.split_off(..n).ok_or_else(|| "truncated NBT".into())
    }
    fn text(buf: &mut &[u8]) -> Result<(), String> {
        let n = u16::from_be_bytes(take(buf, 2)?.try_into().unwrap());
        take(buf, n as usize)?;
        Ok(())
    }
    fn len(buf: &mut &[u8]) -> Result<usize, String> {
        let n = u32::from_be_bytes(take(buf, 4)?.try_into().unwrap()) as usize;
        if n > 250_000 {
            return Err("invalid or oversized NBT list or array".into());
        }
        Ok(n)
    }
    fn walk(buf: &mut &[u8], kind: u8, depth: u8, budget: &mut usize) -> Result<(), String> {
        if depth > 20 || *budget == 0 {
            return Err("NBT nesting or tag budget exceeded".into());
        }
        *budget -= 1;
        match kind {
            1..=6 => {
                take(buf, [0, 1, 2, 4, 8, 4, 8][kind as usize])?;
            }
            7 | 11 | 12 => {
                let n = len(buf)?;
                take(
                    buf,
                    n * match kind {
                        7 => 1,
                        11 => 4,
                        _ => 8,
                    },
                )?;
            }
            8 => text(buf)?,
            9 => {
                let child = take(buf, 1)?[0];
                for _ in 0..len(buf)? {
                    walk(buf, child, depth + 1, budget)?;
                }
            }
            10 => loop {
                let child = take(buf, 1)?[0];
                if child == 0 {
                    break;
                }
                text(buf)?;
                walk(buf, child, depth + 1, budget)?;
            },
            _ => return Err(format!("invalid NBT type {kind}")),
        }
        Ok(())
    }
    if take(&mut bytes, 1)? != [10] {
        return Err("expected NBT root compound".into());
    }
    text(&mut bytes)?;
    walk(&mut bytes, 10, 0, &mut 500_000)?;
    if !bytes.is_empty() {
        return Err("extra bytes after NBT root".into());
    }
    Ok(())
}

pub struct File {
    root: Map,
    region: Option<String>,
    // Fields to carry over when the file is a Sponge schematic. Its blocks
    // live in `root` in structure form, without air.
    sponge: Option<Map>,
    pub size: Pos,
}

pub struct Cell<'a> {
    pub state: &'a Map,
    pub entity: Option<&'a Map>,
}

impl File {
    pub fn parse(data: &[u8]) -> Result<Self, String> {
        let mut bytes = Vec::new();
        GzDecoder::new(data)
            .take(16_777_217)
            .read_to_end(&mut bytes)
            .map_err(|e| format!("gzip: {e}"))?;
        if bytes.len() > 16_777_216 {
            return Err("uncompressed NBT exceeds 16 MiB".into());
        }
        validate(&bytes)?;
        let root: Map = fastnbt::from_bytes(&bytes).map_err(|e| format!("NBT: {e}"))?;
        let mut root = root;
        let sponge = sponge::unpack(&mut root)?;
        let (region, size) = if let Some(regions) = root.get("Regions") {
            if !matches!(root.get("Version"), Some(Value::Int(5..=7))) {
                return Err("expected Litematic version 5, 6 or 7".into());
            }
            let regions = map(regions)?;
            if regions.len() != 1 {
                return Err("expected a single Litematic region".into());
            }
            let (name, r) = regions.iter().next().unwrap();
            let r = map(r)?;
            let Pos(x, y, z) = xyz(map(r.get("Size").ok_or("missing region Size")?)?)?;
            (
                Some(name.clone()),
                Pos(x.saturating_abs(), y.saturating_abs(), z.saturating_abs()),
            )
        } else {
            if root.contains_key("palettes") {
                return Err("multiple structure palettes are unsupported".into());
            }
            (None, pos(&root, "size")?)
        };
        if [size.0, size.1, size.2]
            .iter()
            .any(|v| !(1..=48).contains(v))
        {
            return Err("import requires dimensions in 1..48".into());
        }
        Ok(Self {
            root,
            region,
            sponge,
            size,
        })
    }

    pub fn extension(&self) -> &'static str {
        if self.region.is_some() {
            "litematic"
        } else if self.sponge.is_some() {
            "schem"
        } else {
            "nbt"
        }
    }

    pub fn raw(&self) -> Result<Vec<Raw>, String> {
        let mut blocks = vec![];
        for (pos, cell) in self.cells()? {
            let name = cell.state.get("Name").and_then(Value::as_str);
            let name = name.ok_or("expected a block name")?;
            let name = name.strip_prefix("minecraft:").unwrap_or(name);
            if name.ends_with("air") {
                continue;
            }
            let mut props = BTreeMap::new();
            if let Some(p) = cell.state.get("Properties") {
                for (k, v) in map(p)? {
                    props.insert(k.clone(), v.as_str().unwrap_or_default().to_string());
                }
            }
            blocks.push(Raw {
                pos,
                name: name.to_string(),
                props,
            });
        }
        blocks.sort_by_key(|b| b.pos.scan_order());
        Ok(blocks)
    }

    pub fn cells<'a>(&'a self) -> Result<HashMap<Pos, Cell<'a>>, String> {
        let mut cells = HashMap::new();
        let mut add = |p: Pos, state: &'a Value, entity: Option<&'a Map>| {
            if !p.inside(self.size)
                || cells
                    .insert(
                        p,
                        Cell {
                            state: map(state)?,
                            entity,
                        },
                    )
                    .is_some()
            {
                return Err(format!("duplicate or out-of-bounds block at {p:?}"));
            }
            Ok(())
        };
        if let Some(name) = &self.region {
            let r = map(&map(&self.root["Regions"])?[name])?;
            for k in ["Entities", "PendingBlockTicks", "PendingFluidTicks"] {
                if r.contains_key(k) && !list(r, k)?.is_empty() {
                    return Err(format!("unsupported {k}"));
                }
            }
            let mut entities = HashMap::new();
            if r.contains_key("TileEntities") {
                for tag in list(r, "TileEntities")? {
                    let e = map(tag)?;
                    if entities.insert(xyz(e)?, e).is_some() {
                        return Err("duplicate block entity".into());
                    }
                }
            }
            let palette = list(r, "BlockStatePalette")?;
            let Some(Value::LongArray(words)) = r.get("BlockStates") else {
                return Err("missing BlockStates".into());
            };
            let Pos(w, h, l) = self.size;
            let bits = nbt::palette_bits(palette.len());
            if words.len() != (bits * (w * h * l) as usize).div_ceil(64) {
                return Err("invalid BlockStates length".into());
            }
            for i in 0..w * h * l {
                let state = palette
                    .get(unpack(words, bits, i))
                    .ok_or("invalid palette index")?;
                let p = Pos(i % w, i / w / l, i / w % l);
                add(p, state, entities.remove(&p))?;
            }
            if !entities.is_empty() {
                return Err("out-of-bounds block entity".into());
            }
        } else {
            if self.root.contains_key("entities") && !list(&self.root, "entities")?.is_empty() {
                return Err("unsupported entities".into());
            }
            let palette = list(&self.root, "palette")?;
            for tag in list(&self.root, "blocks")? {
                let b = map(tag)?;
                let idx = int(b.get("state").ok_or("missing state")?)? as usize;
                add(
                    pos(b, "pos")?,
                    palette.get(idx).ok_or("invalid palette index")?,
                    b.get("nbt").map(map).transpose()?,
                )?;
            }
        }
        Ok(cells)
    }

    pub fn export(&self, before: &Grid, after: &Grid) -> Result<Vec<u8>, String> {
        let mut root = self.root.clone();
        let mut edits = HashMap::new();
        for &(p, b) in &after.cells {
            if before.at(p) != Some(b) || (b.dust() && before.arms(p) != after.arms(p)) {
                edits.insert(p, nbt::palette_entry(after, p, b));
            }
        }
        let mut index = |palette: &mut Vec<Value>, p| {
            let v = edits.remove(&p)?;
            Some(palette.iter().position(|s| s == &v).unwrap_or_else(|| {
                palette.push(v);
                palette.len() - 1
            }))
        };
        if let Some(name) = &self.region {
            let Some(Value::Compound(regions)) = root.get_mut("Regions") else {
                unreachable!()
            };
            let Some(Value::Compound(r)) = regions.get_mut(name) else {
                unreachable!()
            };
            let Some(Value::List(mut palette)) = r.remove("BlockStatePalette") else {
                unreachable!()
            };
            let Pos(w, h, l) = self.size;
            let Some(Value::LongArray(words)) = r.get("BlockStates") else {
                unreachable!()
            };
            let bits = nbt::palette_bits(palette.len());
            let mut slots = Vec::new();
            for i in 0..w * h * l {
                let p = Pos(i % w, i / w / l, i / w % l);
                slots.push((
                    i as usize,
                    index(&mut palette, p).unwrap_or(unpack(words, bits, i)),
                ));
            }
            let data = nbt::pack(slots.len(), palette.len(), slots);
            r.insert(
                "BlockStates".into(),
                Value::LongArray(LongArray::new(data.into_iter().map(|w| w as i64).collect())),
            );
            r.insert("BlockStatePalette".into(), Value::List(palette));
            if let Some(Value::List(tags)) = r.get_mut("TileEntities") {
                tags.retain(|tag| {
                    let p = xyz(map(tag).unwrap()).unwrap();
                    !matches!(before.at(p), Some(Comparator(..)))
                        || matches!(after.at(p), Some(Comparator(..)))
                });
            }
        } else {
            let Some(Value::List(mut palette)) = root.remove("palette") else {
                unreachable!()
            };
            let Some(Value::List(blocks)) = root.get_mut("blocks") else {
                unreachable!()
            };
            for tag in blocks {
                let Value::Compound(b) = tag else {
                    unreachable!()
                };
                let p = pos(b, "pos")?;
                if let Some(i) = index(&mut palette, p) {
                    b.insert("state".into(), Value::Int(i as i32));
                    if !matches!(after.at(p), Some(Comparator(..))) {
                        b.remove("nbt");
                    }
                }
            }
            root.insert("palette".into(), Value::List(palette));
        }
        if !edits.is_empty() {
            return Err("rewrite needs an absent block".into());
        }
        if let Some(fields) = &self.sponge {
            root = sponge::pack(&root, fields, self.size)?;
        }
        let mut gzip = GzEncoder::new(Vec::new(), Compression::default());
        let bytes = fastnbt::to_bytes(&root).map_err(|e| e.to_string())?;
        gzip.write_all(&bytes).map_err(|e| e.to_string())?;
        gzip.finish().map_err(|e| e.to_string())
    }
}
