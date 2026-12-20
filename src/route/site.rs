//! A site is one repeatable slice. Coordinates include floors and empty margins.
use super::*;
use crate::{
    circuit::{A, B, C, D},
    specs,
};
use std::path::Path;

pub struct Module {
    pub name: String,
    pub table: Vec<u8>,
    pub args: Vec<String>,
    pub fixed: Option<(Pos, Dir)>,
}

pub struct Port {
    pub net: String,
    pub pos: Pos,
    pub face: Dir,
    pub ticks: Option<u16>,
    pub strength: Option<u8>,
}

pub struct Site {
    pub size: Pos,
    pub inputs: Vec<Port>,
    pub outputs: Vec<Port>,
    pub modules: Vec<Module>,
    pub blocked: HashSet<Pos>,
    pub keep: Layout,
    pub limits: HashMap<String, usize>,
    pub delta: Pos,
    pub copies: i32,
}

pub const IDS: [usize; 4] = [A, B, C, D];

pub fn input(name: &str) -> Option<usize> {
    Some(match name {
        "A" => A,
        "B" => B,
        "C" => C,
        "D" => D,
        _ => return None,
    })
}

fn number(s: &str) -> Result<i32, String> {
    s.parse()
        .ok()
        .filter(|v| (0..=48).contains(v))
        .ok_or_else(|| format!("expected 0..48, got '{s}'"))
}

fn pos(fields: &[&str]) -> Result<Pos, String> {
    let [x, y, z] = fields else {
        return Err("expected X Y Z".into());
    };
    Ok(Pos(number(x)?, number(y)?, number(z)?))
}

fn dir(s: &str) -> Result<Dir, String> {
    match s {
        "west" => Ok(Dir::West),
        "east" => Ok(Dir::East),
        "north" => Ok(Dir::North),
        "south" => Ok(Dir::South),
        _ => Err(format!("expected west, east, north or south, got '{s}'")),
    }
}

pub fn inside(Pos(w, h, l): Pos, Pos(x, y, z): Pos) -> bool {
    (0..w).contains(&x) && (0..h).contains(&y) && (0..l).contains(&z)
}

impl Site {
    pub fn parse(text: &str, base: &Path) -> Result<Self, String> {
        let mut lines = text.lines().enumerate().filter_map(|(i, l)| {
            let parts: Vec<_> = l.split('#').next()?.split_whitespace().collect();
            (!parts.is_empty()).then_some((i + 1, parts))
        });
        let (_, header) = lines.next().ok_or("missing area")?;
        let ["area", dims @ ..] = header.as_slice() else {
            return Err("start with area X Y Z".into());
        };
        let size = pos(dims)?;
        if size.0 < 1 || size.1 < 2 || size.2 < 1 {
            return Err("area needs positive sides and room for supports".into());
        }
        let mut site = Self {
            size,
            inputs: vec![],
            outputs: vec![],
            modules: vec![],
            blocked: HashSet::new(),
            keep: Layout::default(),
            limits: HashMap::new(),
            delta: Pos(0, 0, 0),
            copies: 1,
        };
        for (i, parts) in lines {
            site.line(&parts, base)
                .map_err(|why| format!("line {i}: {why}"))?;
        }
        if site.inputs.is_empty() || site.outputs.is_empty() {
            return Err("need input and output ports".into());
        }
        let mut names = HashSet::new();
        let mut occupied = HashSet::new();
        for port in site.inputs.iter().chain(&site.outputs) {
            let p = port.pos;
            if !inside(size, p) || p.1 == 0 || inside(size, p.step(port.face)) {
                return Err(format!(
                    "{} must face out from the boundary with room for its support",
                    port.net
                ));
            }
            for q in [p, p.below()] {
                if site.blocked.contains(&q) || !occupied.insert(q) {
                    return Err(format!("port or support collision at {q:?}"));
                }
            }
        }
        for port in &site.inputs {
            if input(&port.net).is_none() || !names.insert(&port.net) {
                return Err("use A, B, C or D once per input".into());
            }
        }
        for m in &site.modules {
            if m.args.iter().any(|a| !names.contains(a)) {
                return Err(format!("{} needs previously defined signals", m.name));
            }
            if input(&m.name).is_some() || !names.insert(&m.name) {
                return Err(format!("duplicate signal {}", m.name));
            }
        }
        site.outputs.sort_by_key(|o| o.pos.scan_order());
        let mut needed = HashSet::new();
        for o in &site.outputs {
            if !names.contains(&o.net) {
                return Err(format!("unknown output signal {}", o.net));
            }
            needed.insert(&o.net);
        }
        for m in site.modules.iter().rev() {
            if !needed.contains(&m.name) {
                return Err(format!("unconnected module {}", m.name));
            }
            needed.extend(&m.args);
        }
        Ok(site)
    }

    fn line(&mut self, fields: &[&str], base: &Path) -> Result<(), String> {
        match fields {
            [kind @ ("input" | "output"), net, x, y, z, f, opts @ ..] => {
                let mut port = Port {
                    net: net.to_string(),
                    pos: pos(&[x, y, z])?,
                    face: dir(f)?,
                    ticks: None,
                    strength: None,
                };
                if *kind == "input" && opts.is_empty() {
                    self.inputs.push(port);
                    return Ok(());
                }
                if *kind == "input" {
                    return Err("input takes a name, position and face".into());
                }
                for pair in opts.chunks(2) {
                    match pair {
                        ["ticks", t] if port.ticks.is_none() => {
                            port.ticks = Some(t.parse().map_err(|_| "invalid game tick limit")?)
                        }
                        ["strength", n] if port.strength.is_none() => {
                            port.strength = Some(
                                n.parse()
                                    .ok()
                                    .filter(|&v| v <= 15)
                                    .ok_or("expected strength 0..15")?,
                            )
                        }
                        _ => return Err("expected [ticks N] [strength N] once each".into()),
                    }
                }
                self.outputs.push(port);
            }
            [
                "bus",
                kind @ ("input" | "output"),
                x,
                y,
                z,
                f,
                pitch,
                names @ ..,
            ] if names.len() >= 2 => {
                let mut p = pos(&[x, y, z])?;
                let face = dir(f)?;
                let pitch = number(pitch)?;
                if pitch == 0 {
                    return Err("bus pitch must be positive".into());
                }
                for name in names {
                    let port = Port {
                        net: name.to_string(),
                        pos: p,
                        face,
                        ticks: None,
                        strength: None,
                    };
                    if *kind == "input" {
                        self.inputs.push(port)
                    } else {
                        self.outputs.push(port)
                    }
                    p = match face {
                        Dir::West | Dir::East => p.offset(0, 0, pitch),
                        _ => p.offset(pitch, 0, 0),
                    };
                }
            }
            ["module", name, target, args @ ..] => {
                if !name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                {
                    return Err("invalid module name".into());
                }
                let table = if let Some(file) = target.strip_prefix('@') {
                    specs::parse_design_table(
                        &fs::read_to_string(base.join(file)).map_err(|e| format!("{file}: {e}"))?,
                    )?
                } else {
                    specs::design_builtin(target)?
                };
                let n = match table.len() {
                    256 => 2,
                    512 => 3,
                    _ => 4,
                };
                if args.len() < n {
                    return Err(format!("{target} needs {n} operands"));
                }
                let fixed = match &args[n..] {
                    [] => None,
                    ["at", x, y, z, d] => Some((pos(&[x, y, z])?, dir(d)?)),
                    _ => {
                        return Err(format!(
                            "expected {n} operands then optional at X Y Z DIRECTION"
                        ));
                    }
                };
                self.modules.push(Module {
                    name: name.to_string(),
                    table,
                    args: args[..n].iter().map(|a| a.to_string()).collect(),
                    fixed,
                });
            }
            ["forbid", x, y, z, end @ ..] | ["keep", _, x, y, z, end @ ..] => {
                let Pos(a, b, c) = pos(&[x, y, z])?;
                let last @ Pos(u, v, w) = if end.is_empty() {
                    Pos(a, b, c)
                } else {
                    pos(end)?
                };
                if a > u || b > v || c > w || !inside(self.size, last) {
                    return Err("invalid or out-of-area obstacle".into());
                }
                let existing = if fields[0] == "keep" {
                    Some(match fields[1] {
                        "stone" => Solid,
                        "glass" => Glass,
                        _ => return Err("keep supports stone or glass".into()),
                    })
                } else {
                    None
                };
                for y in b..=v {
                    for z in c..=w {
                        for x in a..=u {
                            let p = Pos(x, y, z);
                            if !self.blocked.insert(p) {
                                return Err(format!("overlapping obstacles at {p:?}"));
                            }
                            if let Some(block) = existing {
                                self.keep.0.push((p, block));
                            }
                        }
                    }
                }
            }
            ["limit", kind, n] => {
                let count = n
                    .parse()
                    .map_err(|_| "expected a nonnegative material count")?;
                if !MATERIALS.contains(kind)
                    || self.limits.insert(kind.to_string(), count).is_some()
                {
                    return Err(format!("unknown or repeated limit {kind}"));
                }
            }
            ["stack", axis, pitch, count] if self.copies == 1 => {
                let pitch = number(pitch)?;
                self.copies = number(count)?;
                let (span, delta) = match *axis {
                    "x" => (self.size.0, Pos(pitch, 0, 0)),
                    "y" => (self.size.1, Pos(0, pitch, 0)),
                    "z" => (self.size.2, Pos(0, 0, pitch)),
                    _ => return Err("expected stack x, y or z".into()),
                };
                if self.copies < 2 || pitch < span || span + (self.copies - 1) * pitch > 48 {
                    return Err("stack needs 2+ disjoint slices within 48 blocks".into());
                }
                self.delta = delta;
            }
            _ => {
                return Err(format!(
                    "invalid directive '{}', see route --help",
                    fields[0]
                ));
            }
        }
        Ok(())
    }

    pub fn shift(&self, p: Pos, k: i32) -> Pos {
        let Pos(x, y, z) = self.delta;
        p.offset(k * x, k * y, k * z)
    }
}
