use flate2::read::GzDecoder;
use std::{fs, io::Read, process::Command};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_hexwire"))
}

#[test]
fn rejects_invalid_budgets_and_unsolved_targets() {
    for budget in ["-1", "7", "NaN", "1"] {
        let out = cli()
            .args(["solve", "min", "--max", budget])
            .output()
            .unwrap();
        assert!(!out.status.success());
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(err.contains(if budget == "1" {
            "no solution"
        } else {
            "--max"
        }));
    }
}

#[test]
fn reads_custom_table() {
    let out = cli()
        .args(["solve", "--table", "examples/tables/min.hex"])
        .output()
        .unwrap();
    assert!(out.status.success());
    assert!(
        String::from_utf8(out.stdout)
            .unwrap()
            .contains("2 logical comparators")
    );
}

fn unpack(bytes: &[u8]) -> Vec<u8> {
    let mut result = Vec::new();
    GzDecoder::new(bytes).read_to_end(&mut result).unwrap();
    result
}

#[test]
fn exported_structures_match_examples_and_fixtures() {
    for (args, name) in [
        (
            &[
                "design",
                "--table",
                "examples/tables/torch_le.hex",
                "--3d",
                "--torches",
                "--inputs",
                "wire",
                "--flow",
                "--max",
                "2",
            ][..],
            "torch_le",
        ),
        (
            &[
                "design",
                "--table",
                "examples/tables/slab_loss4.hex",
                "--height",
                "6",
                "--size",
                "3x1",
                "--max",
                "1",
            ][..],
            "slab_loss4",
        ),
        (&["cca", "--slices", "1"][..], "cca1"),
        (&["cca", "--slices", "2"][..], "cca2"),
        (&["cca", "--slices", "3"][..], "cca3"),
        (&["cca"][..], "cca4"),
        (
            &[
                "design",
                "full-sum",
                "full-carry",
                "--inputs",
                "wire",
                "--tile",
                "y:4",
                "--slices",
                "4",
            ][..],
            "tiled4_full_adder",
        ),
        (&["adder"][..], "spatial_adder"),
        (&["design", "--2d", "wrap", "carry"][..], "adder"),
        (
            &["design", "--2d", "wrap", "carry", "--fast"][..],
            "fast_adder",
        ),
        (
            &[
                "design",
                "--2d",
                "wrap",
                "carry",
                "--internal-flag",
                "--max",
                "10",
            ][..],
            "compact_adder",
        ),
        (
            &["design", "--2d", "wrap-sub", "borrow", "--compact"][..],
            "subtractor",
        ),
        (
            &["design", "--2d", "wrap-sub", "borrow"][..],
            "shallow_subtractor",
        ),
        (
            &["design", "--2d", "wrap-sub", "borrow", "--depth", "4"][..],
            "shallow_subtractor",
        ),
        (
            &[
                "design",
                "--2d",
                "--table",
                "examples/tables/wrap_sub.hex",
                "--table",
                "examples/tables/borrow.hex",
                "--internal-flag",
                "--max",
                "7",
            ][..],
            "compact_subtractor",
        ),
        (&["split-add"][..], "split_add"),
        (&["design", "sat-add", "excess"][..], "split_add"),
        (&["design", "--2d", "sat-add"][..], "sat_add"),
        (&["design", "--2d", "min"][..], "min"),
        (&["design", "max"][..], "max"),
        (&["design", "--2d", "abs"][..], "abs"),
        (&["design", "--2d", "carry"][..], "carry"),
        (&["design", "--2d", "carry", "--fast"][..], "fast_carry"),
        (
            &["design", "--2d", "carry", "--glitch-free"][..],
            "low_carry",
        ),
        (
            &["design", "--2d", "wrap", "carry", "--glitch-free"][..],
            "low_adder",
        ),
        (
            &["design", "--2d", "full-sum", "full-carry", "--glitch-free"][..],
            "low_full_adder",
        ),
        (
            &["design", "--3d", "full-sum", "full-carry", "--glitch-free"][..],
            "low_stack_full_adder",
        ),
        (
            &[
                "design",
                "--3d",
                "full-diff",
                "full-borrow",
                "--glitch-free",
            ][..],
            "low_stack_full_subtractor",
        ),
        (&["design", "min", "max"][..], "sort"),
        (
            &[
                "design",
                "--2d",
                "carry",
                "--table",
                "examples/tables/over16.hex",
            ][..],
            "overflow",
        ),
        (&["design", "--2d", "full-carry"][..], "full_carry"),
        (&["design", "full-borrow"][..], "full_borrow"),
        (
            &["design", "--2d", "full-sum", "full-carry"][..],
            "full_adder",
        ),
        (
            &["design", "--2d", "full-diff", "full-borrow"][..],
            "full_subtractor",
        ),
        (
            &["design", "--2d", "sat-add", "--inputs", "wire", "--flow"][..],
            "wire_sat_add",
        ),
        (
            &["design", "--2d", "sat-add", "excess", "--inputs", "wire"][..],
            "wire_split_add",
        ),
        (
            &["design", "--2d", "min", "max", "--inputs", "wire"][..],
            "wire_sort",
        ),
        (
            &["design", "--2d", "min", "--inputs", "wire", "--flow"][..],
            "wire_min",
        ),
        (
            &["design", "--2d", "carry", "--inputs", "wire", "--flow"][..],
            "wire_carry",
        ),
        (&["design", "wrap", "carry"][..], "spatial_adder"),
        (&["design", "wrap", "carry", "--fast"][..], "spatial_adder"),
        (
            &["design", "full-sum", "full-carry"][..],
            "stack_full_adder",
        ),
        (
            &["design", "max", "--compact", "--max", "2"][..],
            "stack_max",
        ),
        (
            &["design", "abs", "--inputs", "wire", "--max", "4"][..],
            "wire_abs",
        ),
        (&["design", "sat-add"][..], "auto_sat_add"),
        (&["design", "full-carry"][..], "auto_full_carry"),
        (
            &["design", "min", "--inputs", "wire", "--flow"][..],
            "auto_wire_min",
        ),
        (
            &["design", "min", "max", "--inputs", "wire"][..],
            "auto_wire_sort",
        ),
        (
            &["design", "carry", "--inputs", "wire", "--flow"][..],
            "auto_wire_carry",
        ),
        (
            &["design", "sat-add", "--inputs", "wire", "--flow"][..],
            "auto_wire_sat_add",
        ),
        (
            &["design", "max", "--3d", "--compact", "--max", "2"][..],
            "stack_max",
        ),
        (&["design", "abs", "--3d", "--max", "5"][..], "stack_abs"),
        (
            &["design", "abs", "--3d", "--inputs", "wire", "--max", "4"][..],
            "wire_abs",
        ),
        (
            &[
                "design",
                "full-borrow",
                "--3d",
                "--inputs",
                "wire",
                "--max",
                "6",
            ][..],
            "wire_full_borrow",
        ),
        (
            &[
                "design",
                "full-carry",
                "--3d",
                "--inputs",
                "wire",
                "--max",
                "7",
            ][..],
            "wire_full_carry",
        ),
        (
            &["design", "wrap", "carry", "--3d", "--max", "9"][..],
            "spatial_adder",
        ),
        (
            &[
                "design",
                "wrap-sub",
                "borrow",
                "--3d",
                "--inputs",
                "wire",
                "--internal-flag",
                "--max",
                "6",
            ][..],
            "wire_subtractor",
        ),
        (
            &["design", "full-sum", "full-carry", "--3d"][..],
            "stack_full_adder",
        ),
        (
            &[
                "design",
                "full-sum",
                "full-carry",
                "--3d",
                "--inputs",
                "wire",
            ][..],
            "wire_full_adder",
        ),
        (
            &[
                "design",
                "full-sum",
                "full-carry",
                "--3d",
                "--inputs",
                "wire",
                "--flow",
            ][..],
            "flow_full_adder",
        ),
        (
            &["design", "full-diff", "full-borrow", "--3d"][..],
            "stack_full_subtractor",
        ),
        (
            &[
                "design",
                "full-diff",
                "full-borrow",
                "--3d",
                "--inputs",
                "wire",
                "--flow",
            ][..],
            "wire_full_subtractor",
        ),
        (
            &[
                "design", "carry", "--3d", "--inputs", "wire", "--tile", "z:3", "--max", "3",
            ][..],
            "tile_carry",
        ),
        (
            &[
                "design", "wrap", "carry", "--inputs", "wire", "--tile", "y:3", "--max", "10",
            ][..],
            "tile_half_adder",
        ),
        (
            &[
                "design",
                "full-sum",
                "full-carry",
                "--inputs",
                "wire",
                "--tile",
                "y:4",
            ][..],
            "tile_full_adder",
        ),
        (
            &[
                "design",
                "full-diff",
                "full-borrow",
                "--inputs",
                "wire",
                "--tile",
                "y:5",
            ][..],
            "tile_full_subtractor",
        ),
        (
            &[
                "design", "carry", "--3d", "--inputs", "wire", "--tile", "z:3", "--max", "3",
                "--slices", "2",
            ][..],
            "tiled2_carry",
        ),
        (
            &[
                "design", "abs", "--3d", "--inputs", "wire", "--tile", "y:4", "--max", "4",
                "--slices", "2",
            ][..],
            "tiled2_abs",
        ),
        (
            &[
                "design",
                "full-sum",
                "full-carry",
                "--inputs",
                "wire",
                "--tile",
                "y:4",
                "--slices",
                "2",
            ][..],
            "tiled2_full_adder",
        ),
        (
            &[
                "design",
                "full-diff",
                "full-borrow",
                "--inputs",
                "wire",
                "--tile",
                "y:5",
                "--slices",
                "2",
            ][..],
            "tiled2_full_subtractor",
        ),
    ] {
        let path = std::env::temp_dir().join(format!("hexwire-{name}-{}.nbt", std::process::id()));
        let mut command = cli();
        command.args(args).arg("--nbt").arg(&path);
        let svg = path.with_extension("svg");
        let with_svg = name.starts_with("auto_")
            || name.starts_with("low_")
            || name == "cca4"
            || args[0] == "design"
                && matches!(
                    name,
                    "sort"
                        | "torch_le"
                        | "slab_loss4"
                        | "adder"
                        | "fast_adder"
                        | "subtractor"
                        | "shallow_subtractor"
                        | "full_adder"
                        | "full_subtractor"
                        | "wire_sat_add"
                        | "stack_max"
                        | "stack_abs"
                        | "wire_abs"
                        | "wire_full_borrow"
                        | "wire_full_carry"
                        | "spatial_adder"
                        | "wire_subtractor"
                        | "stack_full_adder"
                        | "wire_full_adder"
                        | "flow_full_adder"
                        | "stack_full_subtractor"
                        | "wire_full_subtractor"
                        | "tile_carry"
                        | "tile_half_adder"
                        | "tile_full_adder"
                        | "tile_full_subtractor"
                );
        if with_svg {
            command.arg("--svg").arg(&svg);
        }
        let out = command.output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let data = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        let dir = if std::path::Path::new(&format!("examples/{name}.nbt")).exists() {
            "examples"
        } else {
            "verification/fixtures"
        };
        let example = fs::read(format!("{dir}/{name}.nbt")).unwrap();
        assert_eq!(unpack(&data), unpack(&example), "{name}");
        if with_svg {
            let plan = fs::read_to_string(&svg).unwrap();
            fs::remove_file(svg).unwrap();
            let example = fs::read_to_string(format!("{dir}/{name}.svg")).unwrap();
            assert_eq!(plan, example.replace("\r\n", "\n"));
        }
    }
}

#[test]
fn legacy_solver_still_reproduces_the_comparison_builds() {
    for (name, fixture) in [
        ("sat-add", "v2_sat_add"),
        ("min", "min"),
        ("max", "max"),
        ("abs", "abs"),
        ("carry", "carry"),
    ] {
        let path =
            std::env::temp_dir().join(format!("hexwire-old-{name}-{}.nbt", std::process::id()));
        let out = cli()
            .args(["solve", name, "--max", "5", "--nbt"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let data = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        let old = fs::read(format!("verification/before/{fixture}.nbt")).unwrap();
        assert_eq!(unpack(&data), unpack(&old));
    }
}

#[test]
fn glitch_ranking_spends_a_device_only_when_allowed() {
    for (max, expected, warning) in [
        ("4", "37/512 transitions, 74 extra output changes", true),
        ("5", "0/512 transitions, 0 extra output changes", false),
    ] {
        let out = cli()
            .args(["design", "carry", "--2d", "--glitch-free", "--max", max])
            .output()
            .unwrap();
        let stdout = String::from_utf8(out.stdout).unwrap();
        assert!(out.status.success());
        assert!(stdout.contains(&format!("{max} devices,")));
        assert!(stdout.contains(expected), "{stdout}");
        assert_eq!(
            String::from_utf8(out.stderr)
                .unwrap()
                .contains("glitches remain"),
            warning
        );
    }
}

#[test]
fn design_rejects_bad_constraints_and_impossible_floors() {
    for args in [
        &["cca", "--slices", "0"][..],
        &["cca", "--slices", "5"],
        &["cca", "--slices"],
        &["cca", "--svg", "same", "--nbt", "same"],
        &["cca", "--inputs", "barrel"],
        &["design"][..],
        &["design", "min", "max", "abs"],
        &["design", "max", "--max", "25"],
        &["design", "max", "--depth", "0"],
        &["design", "max", "--depth", "25"],
        &["design", "max", "--inputs", "invalid"],
        &["design", "max", "--fast", "--compact"],
        &["design", "max", "--fast", "--glitch-free"],
        &["design", "max", "--glitch-free", "--compact"],
        &["design", "min", "max", "--internal-flag"],
        &["design", "carry", "--internal-flag"],
        &["design", "min", "--depth", "1"],
        &["design", "max", "--2d", "--torches"],
        &["design", "max", "--2d", "--3d"],
        &["design", "max", "--height", "2", "--2d"],
        &["design", "max", "--2d", "--tile", "y:4"],
        &["design", "max", "--2d", "--size", "3x1", "--max", "2"],
        &["design", "max", "--height", "1"],
        &["design", "max", "--height", "49"],
        &["design", "max", "--height", "NaN"],
        &[
            "design", "max", "--height", "3", "--3d", "--size", "3x1", "--max", "2",
        ],
        &["design", "max", "--size", "3"],
        &["design", "max", "--size", "0x1"],
        &["design", "max", "--size", "2x2", "--max", "2"],
        &["design", "min", "--table"],
        &["design", "max", "--tile", "x:4"],
        &["design", "max", "--tile", "y:1"],
        &["design", "max", "--tile", "z:0"],
        &["design", "max", "--slices", "2"],
        &["design", "max", "--tile", "y:4", "--height", "5"],
        &["design", "full-sum", "full-carry", "--tile", "y:4"],
    ] {
        let out = cli().args(args).output().unwrap();
        assert!(!out.status.success(), "{args:?}");
    }
}

#[test]
fn custom_flag_infers_the_internal_dust_run_in_either_pad_order() {
    let out = cli()
        .args([
            "design",
            "--table",
            "examples/tables/borrow.hex",
            "--table",
            "examples/tables/tolerance.hex",
            "--max",
            "6",
            "--depth",
            "3",
            "--size",
            "4x7",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    for part in [
        "6 devices, depth 3,",
        "4 x 7 floor",
        "- 2 via dust",
        "O2 = max(",
        "Verified all 256",
    ] {
        assert!(text.contains(part), "{text}");
    }
}

#[test]
fn design_prints_the_placed_network() {
    let out = cli()
        .args(["design", "max", "--size", "1x5"])
        .output()
        .unwrap();
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    for part in [
        "2 devices, depth 1,",
        "1 x 5 floor",
        "O1 = max(",
        "via dust",
        "Verified all 256",
    ] {
        assert!(text.contains(part), "{text}");
    }
}

#[test]
fn spatial_floor_limits_allow_rotation_and_count_supports() {
    for (size, flow, dims) in [("3x1", true, "3 x 4 x 1"), ("1x3", false, "1 x 4 x 3")] {
        let mut cmd = cli();
        cmd.args([
            "design", "max", "--height", "4", "--size", size, "--max", "2",
        ]);
        if flow {
            cmd.arg("--flow");
        }
        let output = cmd.output().unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(text.contains(&format!("{dims} including supports, volume 12")));
        assert!(text.contains("Y=0") && text.contains("Y=3"));
        assert!(text.contains("Verified all 256 input states"));
    }
}

#[test]
fn tileable_mode_verifies_pitch_and_multi_slice_export() {
    let path = std::env::temp_dir().join(format!("hexwire-tile-max-{}.nbt", std::process::id()));
    let out = cli()
        .args([
            "design", "max", "--3d", "--inputs", "wire", "--tile", "z:2", "--max", "2", "--slices",
            "3", "--nbt",
        ])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let text = String::from_utf8(out.stdout).unwrap();
    assert!(text.contains("Verified tileable at z:2"), "{text}");
    assert!(
        text.contains("Assembled 3 tiled slices at pitch z:2"),
        "{text}"
    );
    assert!(
        text.contains("3 x 4 x 5, 6 comparators, 0 repeaters"),
        "{text}"
    );
    fs::remove_file(path).unwrap();
}

#[test]
fn standalone_carry_flags_match_both_pad_orders() {
    for pair in [
        ["generate", "cancel"],
        ["generate", "propagate"],
        ["propagate", "cancel"],
    ] {
        let out = cli()
            .args(["design", pair[0], pair[1], "--inputs", "wire", "--3d"])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{pair:?} {}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(String::from_utf8_lossy(&out.stdout).contains("Verified all 256"));
    }
}
