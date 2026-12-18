//! Top-layer plans use the same positions and pad order as the NBT export.
//! Symbols describe blocks, not inferred dust shapes or instantaneous power.
use crate::{
    circuit::{A, B, C, Mode, ONE},
    design::Design,
    layout::{
        Block::{self, *},
        Dir::{self, *},
        Pos,
    },
};
use std::fmt::Write;

fn arrow(d: Dir) -> (char, i32) {
    match d {
        West => ('>', 0),
        East => ('<', 180),
        South => ('^', -90),
        North => ('v', 90),
    }
}

struct Symbol {
    label: &'static str,
    color: &'static str,
    facing: Option<Dir>,
    description: String,
}

impl Symbol {
    fn new(b: Block, first: bool, names: &[String]) -> Self {
        let (label, color, facing, description) = match b {
            Comparator(d, Mode::Compare) => ("C", "#b4e6df", Some(d), "Compare"),
            Comparator(d, Mode::Sub) => ("S", "#a9cbf8", Some(d), "Subtract"),
            Repeater(d) => ("R", "#d9c6fd", Some(d), "Repeater, min delay"),
            Source(A) => ("A", "#72b7ff", None, "Barrel on blue"),
            Source(B) => ("B", "#ffae6c", None, "Barrel on orange"),
            Source(C) => ("Ci", "#9ce08b", None, "Barrel on lime"),
            InputWire(A) => ("A", "#72b7ff", None, "Input stone on blue"),
            InputWire(B) => ("B", "#ffae6c", None, "Input stone on orange"),
            InputWire(C) => ("Ci", "#9ce08b", None, "Input stone on lime"),
            Source(ONE) => ("1", "#ebd0ad", None, "Composter, level 1"),
            FullBarrel => ("15", "#ebd0ad", None, "Full barrel"),
            Solid | Conductor(_) => ("##", "#c5ceda", None, "Smooth stone"),
            Glass => ("GL", "#b2eafa", None, "Glass"),
            Wire => ("..", "#ffb6b0", None, "Redstone dust"),
            Pad if first => ("O1", "#fbd463", None, "Output 1"),
            Pad => ("O2", "#fbd463", None, "Output 2"),
            Source(_) | InputWire(_) => unreachable!("unsupported design source"),
        };
        let description = if b == Pad && !names.is_empty() {
            format!("Dust on gold · {}", names[usize::from(!first)])
        } else {
            description.to_string()
        };
        Self {
            label,
            color,
            facing,
            description,
        }
    }

    fn draw(&self, x: i32, y: i32, size: i32) -> String {
        let (color, label) = (self.color, self.label);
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
    let symbol = Symbol::new(block, first, &[]);
    let mut label = symbol.label.to_owned();
    if let Some(d) = symbol.facing {
        label.push(arrow(d).0);
    }
    label
}

// Names come only from the built-in target list or the literal "table".
// Never interpolate user paths or file contents into XML.
pub fn svg(design: &Design, names: &[String]) -> String {
    let layout = &design.layout;
    let (Pos(x0, _, z0), Pos(w, _, l)) = layout.bounds();
    let first = layout.pads()[0];
    let mut key = Vec::<Symbol>::new();
    let mut board = String::new();
    for row in 0..l {
        for col in 0..w {
            let p = Pos(x0 + col, 0, z0 + row);
            let (x, y) = (col * 64 + 32, row * 64 + 32);
            if let Some(b) = layout.at(p) {
                let s = Symbol::new(b, p == first, names);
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

    key.sort_by_key(|s| {
        [
            "A", "B", "Ci", "O1", "O2", "C", "S", "R", "..", "##", "15", "1",
        ]
        .iter()
        .position(|&k| k == s.label)
    });
    let grid = (64 * w).max(240);
    let width = grid + 330;
    let body = (64 * l).max(42 * key.len() as i32);
    let height = body + 170;
    let depth = design.depth;
    let count = design.devices;
    let mut svg = format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="{height}" viewBox="0 0 {width} {height}">
<title>Hexwire floor plan, {w} by {l} blocks</title>
<rect width="100%" height="100%" fill="#f7fafc"/>
<g font-family="Arial, sans-serif" fill="#163045" font-size="16">
<text x="32" y="45" font-weight="bold" font-size="24">Hexwire</text>
<text x="{}" y="44" text-anchor="end">{w} × {l} blocks    ·    {count} devices    ·    depth {depth}</text>
<path d="M32 64 H{}" stroke="#cedae4"/>
<g transform="translate({} {})">
{board}</g>
<g transform="translate({} {})">
"##,
        width - 32,
        width - 32,
        32 + (grid - w * 64) / 2,
        88 + (body - l * 64) / 2,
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
    writeln!(svg, r##"</g>
<path d="M32 {} H{}" stroke="#cedae4"/>
<text x="32" y="{}" font-size="15">North is up. Arrows point out. Use smooth stone under unmarked parts.</text>
</g></svg>"##,height-56,width-32,height-23).unwrap();
    svg
}
