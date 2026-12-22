use super::*;
use crate::{layout::Dir::West, search::table};
use fastnbt::Value;
use flate2::{Compression, read::GzDecoder, write::GzEncoder};

fn change(data: &[u8], edit: impl FnOnce(&mut file::Map)) -> Vec<u8> {
    let mut root = fastnbt::from_reader(GzDecoder::new(data)).unwrap();
    edit(&mut root);
    let mut out = GzEncoder::new(vec![], Compression::default());
    out.write_all(&fastnbt::to_bytes(&root).unwrap()).unwrap();
    out.finish().unwrap()
}

fn board(data: &[u8]) -> Result<blocks::Board, String> {
    blocks::Board::read(&file::File::parse(data)?, &Ports::default())
}

fn chain() -> Layout {
    let mut l = Layout(vec![(Pos(0, 0, 0), Source(A)), (Pos(10, 0, 0), Pad)]);
    for x in 1..10 {
        l.0.push((Pos(x, 0, 0), Comparator(West, Mode::Compare)));
    }
    l.0.push((Pos(6, 0, 2), Repeater(West, 3)));
    l
}

#[test]
fn every_format_shrinks_and_keeps_outputs_and_inventory() {
    let source = chain();
    let grid = Grid::new(&source).unwrap();
    for (format, data) in [
        ("nbt", nbt::structure(&source).unwrap().data),
        ("litematic", nbt::litematic(&grid).unwrap()),
        ("schem", nbt::schem(&grid).unwrap()),
    ] {
        let b = Import::open(data, Ports::default()).unwrap();
        assert_eq!(b.format(), format);
        let (seed, targets) = b.analyze(false).unwrap();
        assert_eq!(targets.tables[0], table(|a, _| a));
        assert_eq!(seed.timing.worst, 18);
        // Saving an unchanged build returns the file itself.
        assert_eq!(b.export(&seed, &targets.tables).unwrap(), b.bytes);
        let mut seen = 0;
        let done = b
            .improve(seed, &targets.tables, RankMode::Fast, |_| seen += 1)
            .unwrap();
        let best = done.design;
        assert!(seen > 0 && done.rewrites > 0 && done.modes.is_none());
        assert!(best.devices < source.devices() && best.timing.worst < 18);
        let data = b.export(&best, &targets.tables).unwrap();
        let saved = Import::open(data, Ports::default()).unwrap();
        assert_eq!(saved.format(), format);
        assert_eq!(saved.layout.0, best.layout.0);
        assert!(saved.ports == b.ports);
    }
}

#[test]
fn sponge_files_keep_metadata_materials_and_both_versions() {
    let grid = Grid::new(&chain()).unwrap();
    let v3 = change(&nbt::schem(&grid).unwrap(), |root| {
        let Value::Compound(s) = root.get_mut("Schematic").unwrap() else {
            panic!()
        };
        s.insert(
            "Offset".into(),
            Value::IntArray(fastnbt::IntArray::new(vec![4, 5, 6])),
        );
        let Value::Compound(b) = s.get_mut("Blocks").unwrap() else {
            panic!()
        };
        let Value::Compound(p) = b.get_mut("Palette").unwrap() else {
            panic!()
        };
        let i = p.remove("minecraft:smooth_stone").unwrap();
        p.insert("minecraft:oak_planks".into(), i);
    });
    // Version 2 keeps the fields unnested and the inventory beside Pos.
    let v2 = change(&v3, |root| {
        let Value::Compound(mut s) = root.remove("Schematic").unwrap() else {
            panic!()
        };
        let Value::Compound(mut b) = s.remove("Blocks").unwrap() else {
            panic!()
        };
        s.insert("Version".into(), Value::Int(2));
        s.insert("Palette".into(), b.remove("Palette").unwrap());
        s.insert("BlockData".into(), b.remove("Data").unwrap());
        let Value::List(mut entities) = b.remove("BlockEntities").unwrap() else {
            panic!()
        };
        for e in &mut entities {
            let Value::Compound(e) = e else { panic!() };
            let Value::Compound(data) = e.remove("Data").unwrap() else {
                panic!()
            };
            e.extend(data);
        }
        s.insert("BlockEntities".into(), Value::List(entities));
        *root = s;
    });
    for data in [v3, v2] {
        let b = Import::open(data, Ports::default()).unwrap();
        assert_eq!(
            b.layout.0,
            board(&nbt::schem(&grid).unwrap()).unwrap().layout.0
        );
        let (seed, targets) = b.analyze(false).unwrap();
        let done = b
            .improve(seed, &targets.tables, RankMode::Latency, |_| {})
            .unwrap();
        let data = b.export(&done.design, &targets.tables).unwrap();
        let root: file::Map = fastnbt::from_reader(GzDecoder::new(&data[..])).unwrap();
        let s = file::map(&root["Schematic"]).unwrap();
        assert_eq!(s["Version"], Value::Int(3));
        assert_eq!(
            s["Offset"],
            Value::IntArray(fastnbt::IntArray::new(vec![4, 5, 6]))
        );
        let saved = Import::open(data, Ports::default()).unwrap();
        assert!(saved.materials.contains_key("oak_planks"));
    }
}

#[test]
fn preview_offers_every_block_when_ports_are_unclear() {
    let mut l = chain();
    l.0.push((Pos(4, 0, 4), Wire));
    let data = nbt::structure(&l).unwrap().data;
    let unmarked = change(&data, |root| {
        let Value::List(pal) = root.get_mut("palette").unwrap() else {
            panic!()
        };
        for state in pal {
            let Value::Compound(m) = state else { panic!() };
            if m["Name"].as_str().unwrap().ends_with("_concrete") {
                m.insert("Name".into(), Value::String("minecraft:bricks".into()));
            }
            if m["Name"].as_str() == Some("minecraft:gold_block") {
                m.insert("Name".into(), Value::String("minecraft:lever".into()));
            }
        }
    });
    let p = preview(&unmarked, &Ports::default()).unwrap();
    assert!(p.blocked && p.problem.unwrap().contains("lever"));
    assert_eq!(p.blocks.len(), Grid::new(&l).unwrap().cells.len());
    let clear = preview(&data, &Ports::default()).unwrap();
    assert!(clear.problem.is_none());
    assert_eq!(clear.ports.inputs[&A], Pos(0, 1, 0));
    // Two digits marked with the same color need a slice, not a guess.
    l.0.push((Pos(0, 0, 6), Source(A)));
    let two = preview(&nbt::structure(&l).unwrap().data, &Ports::default()).unwrap();
    assert!(!two.blocked && two.problem.unwrap().contains("one digit"));
}

#[test]
fn unmarked_barrel_and_terminal_wire_on_signed_region_with_offset() {
    let l = chain();
    let data = nbt::litematic(&Grid::new(&l).unwrap()).unwrap();
    let data = change(&data, |root| {
        let Value::Compound(regions) = root.get_mut("Regions").unwrap() else {
            panic!()
        };
        let Value::Compound(r) = regions.get_mut("Circuit").unwrap() else {
            panic!()
        };
        for (key, n) in [("Size", -11), ("Position", 40)] {
            let Value::Compound(pt) = r.get_mut(key).unwrap() else {
                panic!()
            };
            pt.insert("x".into(), Value::Int(n));
        }
        let Value::List(pal) = r.get_mut("BlockStatePalette").unwrap() else {
            panic!()
        };
        for state in pal {
            let Value::Compound(m) = state else { panic!() };
            if matches!(
                m["Name"].as_str(),
                Some("minecraft:blue_concrete" | "minecraft:gold_block")
            ) {
                m.insert("Name".into(), Value::String("minecraft:stone".into()));
            }
        }
        let r = regions.remove("Circuit").unwrap();
        regions.insert("Custom region".into(), r);
    });
    let b = board(&data).unwrap();
    assert_eq!(b.ports.inputs[&A], Pos(0, 1, 0));
    assert!(b.ports.outputs.contains(&Pos(10, 1, 0)));
    let mut after = b.layout.clone();
    after
        .0
        .iter_mut()
        .find(|(p, _)| *p == Pos(3, 1, 0))
        .unwrap()
        .1 = Solid;
    let saved = file::File::parse(&data)
        .unwrap()
        .export(&Grid::new(&b.layout).unwrap(), &Grid::new(&after).unwrap())
        .unwrap();
    let root: file::Map = fastnbt::from_reader(GzDecoder::new(&saved[..])).unwrap();
    let r = file::map(&file::map(&root["Regions"]).unwrap()["Custom region"]).unwrap();
    assert_eq!(file::map(&r["Position"]).unwrap()["x"], Value::Int(40));
    assert_eq!(file::map(&r["Size"]).unwrap()["x"], Value::Int(-11));
    assert_eq!(board(&saved).unwrap().layout.0, after.0);
}

#[test]
fn read_both_adder_pads_and_all_sixteen_barrel_levels() {
    let b = board(include_bytes!("../../examples/spatial_adder.nbt")).unwrap();
    let targets = Compiled::build(&b.layout, 2).unwrap().analyze(256, false);
    assert_eq!(targets.names, ["wrap", "carry"]);
    for n in 0..16 {
        let mut layout = chain();
        layout.0.push((Pos(1, 0, 3), Barrel(n)));
        let file = nbt::structure(&layout).unwrap();
        assert_eq!(
            board(&file.data).unwrap().layout.at(Pos(1, 1, 3)),
            Some(Barrel(n))
        );
    }
}

#[test]
fn reject_unsupported_or_corrupt_data() {
    let original = nbt::litematic(&Grid::new(&chain()).unwrap()).unwrap();
    for k in ["BlockStates", "Size", "BlockStatePalette"] {
        let bad = change(&original, |root| {
            let Value::Compound(regions) = root.get_mut("Regions").unwrap() else {
                panic!()
            };
            let Value::Compound(r) = regions.get_mut("Circuit").unwrap() else {
                panic!()
            };
            r.remove(k);
        });
        assert!(board(&bad).is_err());
    }
    let multi = change(&original, |root| {
        let Value::Compound(regions) = root.get_mut("Regions").unwrap() else {
            panic!()
        };
        regions.insert("second".into(), regions["Circuit"].clone());
    });
    assert!(board(&multi).is_err());
    assert!(board(&original[..original.len() / 2]).is_err());
    let mut layout = chain();
    layout.0.push((Pos(0, 0, 3), Observer(West)));
    assert!(
        board(&nbt::structure(&layout).unwrap().data)
            .err()
            .unwrap()
            .contains("observer")
    );
}

#[test]
fn pad_arm_change_is_forbidden_even_for_identical_strengths() {
    let mut l = chain();
    let a = Grid::new(&l).unwrap();
    let mut ports = Ports::default();
    ports.outputs.insert(l.pads()[0]);
    l.0.push((Pos(10, 0, 1), Solid));
    let b = Grid::new(&l).unwrap();
    l.0.last_mut().unwrap().1 = Wire;
    let c = Grid::new(&l).unwrap();
    assert!(ports.preserved(&a, &a));
    assert!(!ports.preserved(&b, &c));
}

#[test]
fn fixed_operand_checks_cover_every_ordered_control_change() {
    for (data, rows, expected) in [
        (
            &include_bytes!("../../verification/fixtures/full_carry.nbt")[..],
            512,
            512,
        ),
        (
            &include_bytes!("../../verification/fixtures/alu_mix.nbt")[..],
            1024,
            3072,
        ),
    ] {
        let b = board(data).unwrap();
        assert_eq!(b.ports.rows(), rows);
        let t = Compiled::build(&b.layout, 1)
            .unwrap()
            .mode_changes(rows)
            .unwrap();
        assert_eq!(t.trials, expected);
        assert!(t.worst > 0);
    }
}

#[test]
fn malformed_lengths_and_excessive_depth_fail_before_deserialization() {
    for raw in [
        vec![10, 0, 0, 12, 0, 1, b'x', 255, 255, 255, 255, 0],
        [[10, 0, 0].repeat(30), vec![0; 30]].concat(),
        vec![10, 0, 0, 0, 42],
    ] {
        let mut out = GzEncoder::new(vec![], Compression::default());
        out.write_all(&raw).unwrap();
        assert!(file::File::parse(&out.finish().unwrap()).is_err());
    }
}
