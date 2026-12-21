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
fn both_formats_shrink_and_keep_outputs_and_inventory() {
    let source = chain();
    for data in [
        nbt::structure(&source).unwrap().data,
        nbt::litematic(&Grid::new(&source).unwrap()).unwrap(),
    ] {
        let b = board(&data).unwrap();
        let net = Compiled::build(&b.layout, 1).unwrap();
        let targets = net.analyze(256, false);
        assert_eq!(targets.tables[0], table(|a, _| a));
        let (depth, timing) = rank_layout(&b.layout, &targets.tables, true).unwrap();
        assert_eq!(timing.worst, 18);
        let seed = Design {
            devices: b.layout.devices(),
            layout: b.layout.clone(),
            depth,
            timing,
            cells: vec![],
            pads: vec![],
        };
        let (best, n) = search(seed, &targets.tables, &b.ports, RankMode::Fast).unwrap();
        assert!(n > 0 && best.devices < source.devices() && best.timing.worst < 18);
        let data = file::File::parse(&data)
            .unwrap()
            .export(
                &Grid::new(&b.layout).unwrap(),
                &Grid::new(&best.layout).unwrap(),
            )
            .unwrap();
        let saved = board(&data).unwrap();
        assert_eq!(saved.layout.0, best.layout.0);
        assert!(saved.ports == b.ports);
        assert_eq!(
            rank_layout(&saved.layout, &targets.tables, true).unwrap().1,
            best.timing
        );
    }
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
