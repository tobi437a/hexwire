//! Floor and multilayer plans use the same positions and pad order as the NBT export.
//! Symbols describe blocks, not inferred dust shapes or instantaneous power.
use crate::{
    circuit::{A, B, C, D, Mode, ONE},
    grid::Grid,
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Layout, Pos,
    },
};
use std::{collections::HashSet, fmt::Write};

fn arrow(d: Dir) -> (char, i32) {
    match d {
        West => ('>', 0),
        East => ('<', 180),
        South => ('^', -90),
        North => ('v', 90),
    }
}

struct Symbol {
    label: String,
    color: &'static str,
    facing: Option<Dir>,
    description: String,
}

impl Symbol {
    fn new(b: Block, index: usize, names: &[String]) -> Self {
        let (label, color, facing, description) = match b {
            Comparator(d, Mode::Compare) => ("C", "#b4e6df", Some(d), "Compare"),
            Comparator(d, Mode::Sub) => ("S", "#a9cbf8", Some(d), "Subtract"),
            Repeater(d, 1) => ("R", "#d9c6fd", Some(d), "Repeater, min delay"),
            Repeater(d, n) => {
                return Self {
                    label: format!("R{n}"),
                    color: "#d9c6fd",
                    facing: Some(d),
                    description: format!("Repeater, {} game ticks", 2 * n),
                };
            }
            WallTorch(d) => ("WT", "#ff947c", Some(d), "Wall torch, points out"),
            Target => ("TG", "#f1b5b5", None, "Target"),
            Observer(d) => ("Ob", "#bdd2e2", Some(d), "Observer, arrow toward output"),
            Bulb => ("Cu", "#e5a56a", None, "Waxed copper bulb"),
            StickyPiston(d) => ("P", "#b6dea5", Some(d), "Sticky piston"),
            PoweredRail(d) => (
                if matches!(d, West | East) { "=" } else { "||" },
                "#efd88c",
                None,
                "Powered rail",
            ),
            Source(crate::circuit::FULL) => ("RB", "#eb655d", None, "Redstone block"),
            Source(A) => ("A", "#72b7ff", None, "Barrel on blue"),
            Source(B) => ("B", "#ffae6c", None, "Barrel on orange"),
            Source(C) => ("Ci", "#9ce08b", None, "Barrel on lime"),
            InputWire(A) => ("A", "#72b7ff", None, "Input stone on blue"),
            InputWire(B) => ("B", "#ffae6c", None, "Input stone on orange"),
            InputWire(D) => ("D", "#eba0da", None, "Input stone on magenta"),
            InputWire(C) => ("Ci", "#9ce08b", None, "Input stone on lime"),
            Source(ONE) => ("1", "#ebd0ad", None, "Composter, level 1"),
            Barrel(15) => ("15", "#ebd0ad", None, "Full barrel"),
            Barrel(n) | Cake(n) | Furnace(n) | Lectern(n) => {
                let (letter, kind) = match b {
                    Cake(_) => ("K", "Cake"),
                    Furnace(_) => ("F", "Furnace"),
                    Lectern(_) => ("L", "Lectern"),
                    _ => ("B", "Barrel"),
                };
                return Self {
                    label: format!("{letter}{n}"),
                    color: "#ebd0ad",
                    facing: None,
                    description: format!("{kind}, strength {n}"),
                };
            }
            Solid | Conductor => ("##", "#c5ceda", None, "Smooth stone"),
            Torch => ("T", "#ff947c", None, "Redstone torch, standing"),
            TopSlab => ("TS", "#a9bacd", None, "Smooth stone top slab"),
            Glass => ("GL", "#b2eafa", None, "Glass"),
            Wire => ("..", "#ffb6b0", None, "Redstone dust"),
            Pad => ("O", "#fbd463", None, "Output"),
            Source(_) | InputWire(_) => unreachable!("unsupported design source"),
        };
        let (label, description) = if b == Pad {
            let number = index + 1;
            let name = names.get(index).map_or_else(
                || format!("Output {number}"),
                |name| format!("Dust on gold · {name}"),
            );
            (format!("O{number}"), name)
        } else {
            (label.to_owned(), description.to_owned())
        };
        Self {
            label,
            color,
            facing,
            description,
        }
    }

    fn draw(&self, x: i32, y: i32, size: i32) -> String {
        let (color, label) = (self.color, self.label.as_str());
        let mut tile = format!(
            r#"<g transform="translate({x} {y}) scale({})">
<rect x="-28" y="-28" width="56" height="56" rx="8" fill="{color}"/>"#,
            size as f32 / 56.
        );
        if let Some(d) = self.facing {
            let angle = arrow(d).1;
            write!(tile, r##"<path transform="rotate({angle})" d="M17 -9 L25 0 L17 9" fill="none" stroke="#163045" stroke-width="4" stroke-linecap="round"/>"##).unwrap();
        }
        match label {
            ".." => tile.push_str(r##"<path fill="#b52835" d="M0 -13 L13 0 L0 13 L-13 0Z"/>"##),
            "##" => tile.push_str(r##"<path stroke="#607287" stroke-width="4" d="M-14 3L3 -14M-12 14L14 -12M-2 14L14 -2"/>"##),
            _ => write!(tile, r#"<text text-anchor="middle" y="7" font-size="21" font-weight="bold">{label}</text>"#).unwrap(),
        }
        tile.push_str("</g>");
        tile
    }
}

pub fn ascii(block: Block, first: bool) -> String {
    let symbol = Symbol::new(block, usize::from(!first), &[]);
    let mut label = symbol.label;
    if let Some(d) = symbol.facing {
        label.push(arrow(d).0);
    }
    label
}

pub fn device_count(count: usize) -> String {
    if count == 1 {
        "1 device".into()
    } else {
        format!("{count} devices")
    }
}

// Names come from built-ins, validated signal identifiers or the literal "table".
// Never interpolate user paths or file contents into XML.
pub fn svg(layout: &Layout, count: usize, depth: usize, names: &[String]) -> String {
    render(layout, count, depth, names, None)
}

pub fn site_svg(
    layout: &Layout,
    depth: usize,
    names: &[String],
    size: Pos,
    keep: &HashSet<Pos>,
) -> String {
    render(layout, layout.devices(), depth, names, Some((size, keep)))
}

fn render(
    layout: &Layout,
    count: usize,
    depth: usize,
    names: &[String],
    site: Option<(Pos, &HashSet<Pos>)>,
) -> String {
    let (Pos(x0, y0, z0), Pos(w, layers, l)) =
        site.map_or_else(|| layout.bounds(), |(size, _)| (Pos(0, 0, 0), size));
    let stack = (layers > 1).then(|| Grid::new(layout).expect("verified layout"));
    let h = site.map_or_else(|| stack.as_ref().map_or(1, |g| g.size.1), |_| layers);
    let columns = h.min(2);
    let rows = (h + columns - 1) / columns;
    let gap = if stack.is_some() { 40 } else { 0 };
    let board_width = 64 * w * columns + gap * (columns - 1);
    let board_height = (64 * l + gap) * rows;
    let pads = layout.pads();
    let mut key = Vec::<Symbol>::new();
    let mut board = String::new();
    for layer in 0..h {
        let left = layer % columns * (64 * w + gap);
        let top = layer / columns * (64 * l + gap);
        let y_level = if site.is_some() {
            layer
        } else {
            stack.as_ref().map_or(y0, |g| g.min.1 + layer)
        };
        if stack.is_some() {
            writeln!(
                board,
                r#"<text x="{}" y="{}" font-weight="bold">Y = {layer}</text>"#,
                left + 4,
                top + 26
            )
            .unwrap();
        }
        for row in 0..l {
            for col in 0..w {
                let p = Pos(x0 + col, y_level, z0 + row);
                let (x, y) = (left + col * 64 + 32, top + gap + row * 64 + 32);
                if let Some(b) = stack.as_ref().map_or_else(|| layout.at(p), |g| g.at(p)) {
                    let mut s = Symbol::new(
                        b,
                        pads.iter().position(|&q| q == p).unwrap_or_default(),
                        names,
                    );
                    if site.is_some_and(|(_, keep)| keep.contains(&p)) {
                        s.label = "K".into();
                        s.color = "#e5c4aa";
                        s.description = "Existing block, keep".into();
                    } else if matches!(b, Solid | Conductor)
                        && let Some(g) = &stack
                    {
                        let mut tile = Symbol::new(b, 0, names);
                        tile.description = "Stone or colored support".into();
                        if !key.iter().any(|k| k.label == tile.label) {
                            key.push(tile);
                        }
                        if let Some(above @ (Pad | Source(A | B | C) | InputWire(_))) =
                            g.at(p.above())
                        {
                            s.color = Symbol::new(above, 0, &[]).color;
                        }
                    }
                    writeln!(board, "{}", s.draw(x, y, 56)).unwrap();
                    if !key.iter().any(|k| k.label == s.label) {
                        key.push(s);
                    }
                } else {
                    writeln!(
                        board,
                        r##"<rect x="{}" y="{}" width="56" height="56" rx="8" fill="#e7edf3"/>"##,
                        x - 28,
                        y - 28
                    )
                    .unwrap();
                }
            }
        }
    }
    key.sort_by_key(|s| {
        [
            "A", "B", "Ci", "D", "O1", "O2", "O3", "O4", "O5", "C", "S", "R", "T", "..", "##",
            "GL", "TS", "15", "1",
        ]
        .iter()
        .position(|&k| k == s.label)
    });
    let grid = board_width.max(if stack.is_some() { 400 } else { 240 });
    let width = grid + 330;
    let body = board_height.max(42 * key.len() as i32);
    let height = body + 170;
    let dimensions = if stack.is_some() {
        format!("{w} × {h} × {l}")
    } else {
        format!("{w} × {l}")
    };
    let title = if stack.is_some() {
        format!("Hexwire layers, {w} by {h} by {l} blocks")
    } else {
        format!("Hexwire floor plan, {w} by {l} blocks")
    };
    let note = if stack.is_some() {
        "North is up. Arrows point out. Use concrete under inputs and gold under outputs."
    } else {
        "North is up. Arrows point out. Use smooth stone under unmarked parts."
    };
    let devices = device_count(count);
    let timing = if depth == 0 && count != 0 {
        "sequence".into()
    } else {
        format!("depth {depth}")
    };
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
<title>{title}</title>
<rect width="100%" height="100%" fill="#f7fafc"/>
<g font-family="Arial, sans-serif" fill="#163045" font-size="16">
<text x="32" y="45" font-weight="bold" font-size="24">Hexwire</text>
<text x="{}" y="44" text-anchor="end">{dimensions} blocks    ·    {devices}    ·    {timing}</text>
<path d="M32 64 H{}" stroke="#cedae4"/>
<g transform="translate({} {})">
{board}</g>
<g transform="translate({} {})">
"##,
        width - 32,
        width - 32,
        32 + (grid - board_width) / 2,
        88 + (body - board_height) / 2,
        grid + 96,
        88 + (body - 42 * key.len() as i32) / 2
    );
    for (i, mut s) in key.into_iter().enumerate() {
        let y = 21 + i as i32 * 42;
        s.facing = s.facing.map(|_| West);
        writeln!(
            svg,
            r#"{}<text x="30" y="{}">{}</text>"#,
            s.draw(0, y, 34),
            y + 6,
            s.description
        )
        .unwrap();
    }
    writeln!(
        svg,
        r##"</g>
<path d="M32 {} H{}" stroke="#cedae4"/>
<text x="32" y="{}" font-size="15">{note}</text>
</g></svg>"##,
        height - 56,
        width - 32,
        height - 23
    )
    .unwrap();
    svg
}
