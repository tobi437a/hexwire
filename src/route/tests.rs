use super::*;

fn parse(spec: &str) -> Result<Site, String> {
    Site::parse(spec, Path::new("examples/tables"))
}

fn build(spec: &str) -> Result<Build, String> {
    let site = parse(spec)?;
    place::search(&site, &site.signals()?)
}

#[test]
fn rejects_bad_geometry_graph_and_constraints() {
    let base = "area 10 4 9\ninput A 0 1 1 west\noutput A 9 2 4 east\n";
    for bad in [
        "input A 0 2 4 west",
        "input B 0 2 1 west",
        "input B 1 1 2 west",
        "input B 0 0 3 west",
        "output Z 9 1 1 east",
        "output A 9 2 5 south",
        "output A 9 2 6 east strength 16",
        "bus input 0 1 3 west 0 B C",
        "keep stone 9 1 4",
        "forbid 0 1 1",
        "forbid 1 0 2 10 3 2",
        "module x min A x",
        "module x sub A A",
        "limit dust -1",
        "limit obsidian 5",
        "stack z 8 2",
        "stack y 30 3",
        "stack x 11 2\nstack y 10 2",
    ] {
        assert!(parse(&format!("{base}{bad}")).is_err(), "{bad}");
    }
    assert!(
        build(&base.replace("east", "east strength 9"))
            .err()
            .unwrap()
            .contains("peaks at 15")
    );
}

#[test]
fn detours_around_forbidden_floor_and_keeps_real_blocks_out_of_the_budget() {
    let spec = "area 9 3 7
input A 0 1 3 west
output A 8 1 3 east
forbid 4 0 3 4 2 3
keep glass 3 0 0 3 1 0";
    let b = build(spec).unwrap();
    assert_eq!(b.keep.len(), 2);
    assert_eq!(b.counts[0] + 2, b.layout.0.len());
    assert!(b.layout.0.iter().all(|(p, _)| p.0 != 4 || p.2 != 3));
    assert!(build(&spec.replace("4 0 3 4 2 3", "4 0 0 4 2 6")).is_err());
}

#[test]
fn fanout_deadlines_are_independent_and_stacked_costs_include_both_copies() {
    let spec = "area 9 2 7
input A 0 1 2 west
output A 0 1 3 west ticks 0
output A 8 1 2 east ticks 10
stack y 6 2";
    let b = build(spec).unwrap();
    assert_eq!(b.peaks[1], 0);
    assert!(b.peaks[0] > 0);
    assert_eq!(
        b.layout.pads(),
        [Pos(8, 1, 2), Pos(0, 1, 3), Pos(8, 7, 2), Pos(0, 7, 3)]
    );
    assert_eq!(b.counts[12], 6);
    let tight = spec.replace("ticks 10", "ticks 0");
    assert!(build(&tight).err().unwrap().contains("deadline"));
    assert!(
        build(&format!("{spec}\nlimit markers 5"))
            .err()
            .unwrap()
            .contains("limit markers")
    );
}

#[test]
fn custom_tables_and_binary_controls_compose_in_declared_order() {
    let site = parse(
        "area 10 4 9
bus input 1 1 0 north 2 A B C D
module lo @min.hex B A
module op alu4 A lo C D
output op 5 1 8 south",
    )
    .unwrap();
    let values = site.signals().unwrap();
    assert_eq!(values["op"][0x93], 6);
    assert_eq!(values["op"][0x193], 0);
    assert_eq!(values["op"][0x293], 12);
    assert_eq!(values["op"][0x393], 3);
}

#[test]
fn placed_module_can_share_exact_boundary_ports() {
    let spec = "area 3 2 2
bus input 0 1 0 west 1 B A
module diff sub A B at 0 0 0 east
output diff 2 1 1 east ticks 2
limit devices 1";
    assert_eq!(build(spec).unwrap().layout.devices(), 1);
    assert!(build(&spec.replace("0 0 0 east", "1 0 0 east")).is_err());
}

#[test]
fn single_output_programs_are_module_targets() {
    let site=parse("area 12 6 10\nbus input 0 2 2 west 4 A B\nmodule near @../programs/near.hw A B\noutput near 11 3 4 east").unwrap();
    assert_eq!(
        site.modules[0].table,
        crate::specs::builtin("within:2").unwrap()
    );
}

#[test]
fn profile_routes_a_one_comparator_bend_and_honors_target_limits() {
    let mut site = parse(
        "area 4 2 3
input A 0 1 0 north
output A 3 1 2 east
forbid 1 0 0 3 1 1",
    )
    .unwrap();
    site.profile = crate::profile::Profile::Computational;
    let signals = site.signals().unwrap();
    let turn = place::search(&site, &signals).unwrap();
    assert_eq!(turn.counts[13], 1);
    assert_eq!(turn.peaks, [2]);
    assert_eq!(turn.layout.devices(), 1);
    site.limits.insert("targets".into(), 0);
    let stone = place::search(&site, &signals).unwrap();
    assert_eq!(stone.counts[13], 0);
}
