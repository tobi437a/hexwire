use flate2::read::GzDecoder;
use std::{fs, io::Read, process::Command};

fn cli() -> Command {
    Command::new(env!("CARGO_BIN_EXE_hexwire"))
}

#[test]
fn help_starts_with_builds_and_groups_options_by_command() {
    for (command, expected) in [
        ("--help", "design min max"),
        ("instant", "--stages"),
        ("analyze", "--pad"),
        ("optimize", "--preserve-ports"),
        ("compile", "--emit-tables"),
        ("design", "--glitch-free"),
        ("route", "module result sub A B"),
        ("solve", "logical comparators"),
        ("cca", "carry-cancel"),
    ] {
        let out = cli().args([command, "--help"]).output().unwrap();
        assert!(out.status.success());
        let help = String::from_utf8(out.stdout).unwrap();
        assert!(help.contains(expected), "{help}");
        if command == "--help" {
            assert!(!help.contains("--glitch-free"));
        }
    }
}

#[test]
fn import_reports_both_tables_and_rejects_bad_ports() {
    let dir = std::env::temp_dir().join(format!("hexwire-tables-{}", std::process::id()));
    let result = cli()
        .args([
            "analyze",
            "examples/sort.nbt",
            "--input",
            "A=4,1,3",
            "--input",
            "B=3,1,2",
            "--pad",
            "4,1,0",
            "--pad",
            "0,1,0",
            "--verbose",
            "--emit-tables",
        ])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(result.status.success(), "{:?}", result.stderr);
    let report = String::from_utf8(result.stdout).unwrap();
    for msg in [
        "5 x 2 x 4",
        "5 comparator",
        "O1 (min)",
        "O2 (max)",
        "Critical path",
        "dust loss",
        "3.918 mean",
        "glitches",
    ] {
        assert!(report.contains(msg), "{report}");
    }
    for (i, name) in [(1, "min"), (2, "max")] {
        let path = dir.join(format!("O{i}_{name}.hex"));
        let text = |p| {
            fs::read_to_string(p)
                .unwrap()
                .split_whitespace()
                .collect::<String>()
                .to_lowercase()
        };
        assert_eq!(
            text(&path),
            text(&std::path::PathBuf::from(format!(
                "examples/tables/{name}.hex"
            )))
        );
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(dir).unwrap();
    for flags in [
        &["--input", "Z=0,0,0"][..],
        &["--input", "A=4,1,3", "--input", "A=3,1,2"],
        &["--pad", "4,1,3"],
        &["--pad", "999,1,0"],
        &["--fast", "--glitch-free"],
    ] {
        assert!(
            !cli()
                .args(["analyze", "examples/sort.nbt"])
                .args(flags)
                .output()
                .unwrap()
                .status
                .success()
        );
    }
}

#[test]
fn imported_repeater_tunes_delay_without_overwriting_source() {
    let dir = std::env::temp_dir().join(format!("hexwire-import-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    let src = dir.join("before.litematic");
    let dst = dir.join("after.litematic");
    assert!(
        cli()
            .args(["primitive", "repeater", "--delay", "4", "--litematic"])
            .arg(&src)
            .output()
            .unwrap()
            .status
            .success()
    );
    let bytes = fs::read(&src).unwrap();
    let optimize = |path: &std::path::Path| {
        cli()
            .arg("optimize")
            .arg(&src)
            .args(["--preserve-ports", "--fast", "--output"])
            .arg(path)
            .output()
            .unwrap()
    };
    assert!(!optimize(&src).status.success());
    let result = optimize(&dst);
    assert!(result.status.success(), "{:?}", result.stderr);
    let report = String::from_utf8(result.stdout).unwrap();
    for msg in ["8 peak game ticks", "2 peak game ticks", "verified all 256"] {
        assert!(report.contains(msg), "{report}");
    }
    assert!(!optimize(&dst).status.success());
    assert_eq!(fs::read(&src).unwrap(), bytes);
    fs::remove_file(src).unwrap();
    fs::remove_file(dst).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn import_rejects_stateful_primitives_and_merged_inputs() {
    let dir = std::env::temp_dir().join(format!("hexwire-stateful-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for (name, reason) in [
        ("locked", "locking"),
        ("feedback", "input wire merged"),
        ("observer", "unsupported block"),
    ] {
        let path = dir.join(format!("{name}.litematic"));
        assert!(
            cli()
                .args(["primitive", name, "--litematic"])
                .arg(&path)
                .output()
                .unwrap()
                .status
                .success()
        );
        let out = cli().arg("analyze").arg(&path).output().unwrap();
        let err = String::from_utf8(out.stderr).unwrap();
        assert!(!out.status.success() && err.contains(reason), "{err}");
        if name == "feedback" {
            // Only drive the reset port. The data port is now an ordinary
            // stone, leaving the active loop as the reason for rejection.
            let out = cli()
                .arg("analyze")
                .arg(&path)
                .args(["--input", "A=2,1,3"])
                .output()
                .unwrap();
            let err = String::from_utf8(out.stderr).unwrap();
            assert!(
                !out.status.success() && err.contains("feedback through a device"),
                "{err}"
            );
        }
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn exports_label_pads_and_keep_the_text_plan_on_request() {
    let path = std::env::temp_dir().join(format!("hexwire-plan-{}.svg", std::process::id()));
    for verbose in [false, true] {
        let mut cmd = cli();
        cmd.args(["design", "min", "max", "--2d", "--svg"])
            .arg(&path);
        if verbose {
            cmd.arg("--verbose");
        }
        let out = cmd.output().unwrap();
        assert!(out.status.success());
        let report = String::from_utf8(out.stdout).unwrap();
        assert!(report.contains("O1 = min, O2 = max"), "{report}");
        assert_eq!(report.contains("arrows point to outputs"), verbose);
        assert_eq!(report.contains("g1 ="), verbose);
        fs::remove_file(&path).unwrap();
    }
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

#[test]
fn compiler_labels_tables_and_exports_the_verified_grid() {
    let dir = std::env::temp_dir().join(format!("hexwire-program-{}", std::process::id()));
    let nbt = dir.join("near.nbt");
    let lite = dir.join("near.litematic");
    let schem = dir.join("near.schem");
    let out = cli()
        .args([
            "compile",
            "examples/programs/near.hw",
            "--inputs",
            "wire",
            "--3d",
            "--torches",
            "--emit-tables",
        ])
        .arg(&dir)
        .arg("--nbt")
        .arg(&nbt)
        .arg("--litematic")
        .arg(&lite)
        .arg("--schem")
        .arg(&schem)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("O1 = enabled"));
    assert_eq!(
        unpack(&fs::read(&nbt).unwrap()),
        unpack(&fs::read("verification/fixtures/within_two.nbt").unwrap())
    );
    let data = unpack(&fs::read(&lite).unwrap());
    for key in [
        "BlockStates",
        "BlockStatePalette",
        "TileEntities",
        "minecraft:redstone_torch",
    ] {
        assert!(data.windows(key.len()).any(|s| s == key.as_bytes()));
    }
    let data = unpack(&fs::read(&schem).unwrap());
    for key in ["Schematic", "BlockEntities", "minecraft:redstone_torch"] {
        assert!(data.windows(key.len()).any(|s| s == key.as_bytes()));
    }
    let table = dir.join("O1_enabled.hex");
    let expected: String = (0..256_i32)
        .map(|i| {
            if (i / 16 - i % 16).abs() <= 2 {
                'f'
            } else {
                '0'
            }
        })
        .collect();
    assert_eq!(
        fs::read_to_string(&table).unwrap().replace('\n', ""),
        expected
    );
    for path in [nbt, lite, schem, table] {
        fs::remove_file(path).unwrap();
    }
    fs::remove_dir(dir).unwrap();
}

#[test]
fn logical_search_distinguishes_proof_from_a_beam_miss() {
    let sat = cli()
        .args(["solve", "sat-add", "--sat", "--max", "2"])
        .output()
        .unwrap();
    assert!(!sat.status.success());
    assert!(String::from_utf8_lossy(&sat.stdout).contains("SAT lower bound: 3"));
    let miss = cli()
        .args(["solve", "min", "--beam", "--max", "1"])
        .output()
        .unwrap();
    assert!(!miss.status.success());
    assert!(String::from_utf8_lossy(&miss.stderr).contains("no lower bound"));
    for mode in ["--sat", "--beam"] {
        let out = cli().args(["solve", "sat-add", mode]).output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8_lossy(&out.stdout).contains("Verified all 256"));
    }
}

#[test]
fn pareto_selection_exports_the_requested_row() {
    let file = std::env::temp_dir().join(format!("hexwire-front-{}.nbt", std::process::id()));
    for (row, n) in [("1", 4), ("2", 5)] {
        let out = cli()
            .args([
                "design", "carry", "--2d", "--pareto", "--pick", row, "--nbt",
            ])
            .arg(&file)
            .output()
            .unwrap();
        let report = String::from_utf8_lossy(&out.stdout);
        assert!(
            out.status.success() && report.contains("fewest glitches"),
            "{report}"
        );
        assert!(report.contains(&format!("{n} devices, depth")), "{report}");
        let data = unpack(&fs::read(&file).unwrap());
        fs::remove_file(&file).unwrap();
        let reference = if row == "1" { "carry" } else { "fast_carry" };
        assert_eq!(
            data,
            unpack(&fs::read(format!("verification/fixtures/{reference}.nbt")).unwrap())
        );
    }
    for args in [
        &["design", "carry", "--pick", "1"][..],
        &["design", "carry", "--2d", "--pareto", "--pick", "99"],
        &["design", "carry", "--tile", "z:3", "--optimize"],
        &["solve", "min", "--sat", "--beam"],
        &["solve", "min", "--beam", "--max", "13"],
    ] {
        assert!(
            !cli().args(args).output().unwrap().status.success(),
            "{args:?}"
        );
    }
}

fn unpack(bytes: &[u8]) -> Vec<u8> {
    let mut result = Vec::new();
    GzDecoder::new(bytes).read_to_end(&mut result).unwrap();
    result
}

#[test]
fn exported_structures_match_examples_and_fixtures() {
    check_fixtures(false);
}

#[test]
fn routed_sites_reproduce_their_ports_and_exports() {
    check_fixtures(true);
}

fn check_fixtures(routed: bool) {
    for line in include_str!("../verification/exports.txt").lines() {
        let mut args = line.split_whitespace();
        let name = args.next().unwrap();
        let kind = args.next();
        let with_svg = match kind {
            Some("nbt" | "litematic") => false,
            Some("nbt+svg") => true,
            _ => panic!("missing export type in {line}"),
        };
        if (args.clone().next() == Some("route")) != routed {
            continue;
        }
        let extension = if kind == Some("litematic") {
            "litematic"
        } else {
            "nbt"
        };
        let dir = if std::path::Path::new(&format!("examples/{name}.{extension}")).exists() {
            "examples"
        } else {
            "verification/fixtures"
        };
        let path =
            std::env::temp_dir().join(format!("hexwire-{name}-{}.{extension}", std::process::id()));
        let svg = path.with_extension("svg");
        let plan_path = format!("{dir}/{name}.svg");
        let mut command = cli();
        command.args(args).arg(format!("--{extension}")).arg(&path);
        if with_svg {
            command.arg("--svg").arg(&svg);
        }
        let out = command.output().unwrap();
        assert!(
            out.status.success(),
            "{line}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let report = String::from_utf8(out.stdout).unwrap();
        assert!(!report.contains("arrows point to outputs"), "{line}");
        assert!(report.contains("Verified"), "{line}");
        if name == "product8" {
            assert!(report.contains("Verified all 65536") && report.contains("4 gold pads"));
        }
        if routed {
            assert!(report.contains("65536 ordered transitions"), "{report}");
            if name == "tiled2_route_difference" {
                assert!(report.contains("10 x 12 x 12"), "{report}");
                assert!(
                    report.contains("Verified slice isolation at offset Pos(0, 6, 0)"),
                    "{report}"
                );
            }
        }
        let data = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        let example = fs::read(format!("{dir}/{name}.{extension}")).unwrap();
        assert_eq!(unpack(&data), unpack(&example), "{name}");
        if with_svg {
            let plan = fs::read_to_string(&svg).unwrap();
            fs::remove_file(svg).unwrap();
            let example = fs::read_to_string(plan_path).unwrap();
            assert_eq!(plan, example.replace("\r\n", "\n"));
        }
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
fn four_mode_control_delay_trades_one_comparator_for_fewer_glitches() {
    for (budget, glitches) in [("5", 262), ("6", 71)] {
        let out = cli()
            .args([
                "design",
                "alu4",
                "--3d",
                "--inputs",
                "wire",
                "--glitch-free",
                "--max",
                budget,
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let report = String::from_utf8(out.stdout).unwrap();
        for expected in [
            format!("{budget} devices, depth 3"),
            format!("glitches on {glitches}/1024 transitions"),
            "6 peak game ticks".into(),
            "Verified all 1024 input states".into(),
        ] {
            assert!(report.contains(&expected), "{report}");
        }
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
        &["design", "min", "--svg", "--nbt", "missing"],
        &["design", "min", "--svg", "same", "--nbt", "same"],
        &["design", "min", "--nbt", "one", "--nbt", "two"],
        &["design", "min", "max", "abs"],
        &["design", "max", "--max", "0"],
        &["design", "max", "--depth", "0"],
        &["design", "min", "alu4", "--inputs", "wire"],
        &["design", "max", "--inputs", "invalid"],
        &["design", "max", "--fast", "--compact"],
        &["design", "max", "--fast", "--glitch-free"],
        &["design", "max", "--glitch-free", "--compact"],
        &["design", "min", "max", "--internal-flag"],
        &["design", "carry", "--internal-flag"],
        &["design", "min", "--depth", "1"],
        &["design", "max", "--2d", "--torches"],
        &[
            "design",
            "--table",
            "examples/tables/select_sat.hex",
            "--inputs",
            "wire",
            "--max",
            "3",
        ],
        &[
            "design",
            "--table",
            "examples/tables/select_min.hex",
            "--inputs",
            "wire",
            "--3d",
            "--depth",
            "1",
        ],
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
fn multi_slice_preview_checks_the_whole_structure_limit() {
    let out = cli()
        .args([
            "design", "max", "--3d", "--inputs", "wire", "--tile", "z:4", "--max", "2", "--slices",
            "16",
        ])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(err.contains("structure block limits"), "{err}");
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

#[test]
fn lookup_fallback_respects_limits_and_rejects_bad_bounds() {
    for args in [
        &["design", "within:16"][..],
        &["design", "range:8:7"],
        &["design", "range:0:16"],
        &["design", "range:0"],
        &["design", "xor", "--rom", "--size", "23x48"],
        &["design", "xor", "--rom", "--height", "47"],
        &["design", "xor", "--rom", "--depth", "113"],
        &["design", "xor", "--rom", "--max", "3365"],
        &["design", "xor", "--rom", "--2d"],
        &["design", "xor", "--rom", "--flow"],
        &["design", "xor", "--rom", "--tile", "z:12"],
        &["design", "alu4", "--rom", "--inputs", "wire"],
        &["solve", "min", "--nbt", "unused.nbt"],
    ] {
        assert!(
            !cli().args(args).output().unwrap().status.success(),
            "{args:?}"
        );
    }
    let out = cli()
        .args([
            "design", "mod", "--3d", "--inputs", "wire", "--max", "3366", "--depth", "114",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("3366 devices"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("lookup table"));
}

#[test]
fn bitwise_targets_need_no_table_and_schematics_import() {
    let dir = std::env::temp_dir().join(format!("hexwire-bits-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    for (name, most) in [("and", 56), ("or", 57), ("xor", 58)] {
        let path = dir.join(format!("{name}.schem"));
        let out = cli()
            .args(["design", name, "--inputs", "wire", "--flow", "--schem"])
            .arg(&path)
            .output()
            .unwrap();
        assert!(out.status.success() && out.stderr.is_empty(), "{name}");
        let report = String::from_utf8(out.stdout).unwrap();
        let devices = report
            .lines()
            .find(|l| l.contains(" devices, depth"))
            .unwrap();
        let n: usize = devices.split(' ').next().unwrap().parse().unwrap();
        assert!(n <= most, "{devices}");
        // The file names its own function when read back.
        let out = cli().arg("analyze").arg(&path).output().unwrap();
        let report = String::from_utf8(out.stdout).unwrap();
        assert!(
            out.status.success() && report.contains(&format!("({name})")),
            "{report}"
        );
    }
    fs::remove_dir_all(dir).unwrap();
}

#[test]
fn material_profiles_and_settings_are_enforced_before_export() {
    for args in [
        &["primitive", "repeater", "--delay", "0"][..],
        &["primitive", "repeater", "--delay", "5"],
        &["primitive", "lectern", "--level", "0"],
        &["primitive", "cake", "--level", "3"],
        &["primitive", "furnace", "--level", "16"],
        &["primitive", "piston", "--delay", "4"],
        &["primitive", "piston", "--profile", "pistonless"],
        &["primitive", "bulb", "--profile", "silent"],
        &["primitive", "wall-torch", "--profile", "torchless"],
        &[
            "primitive",
            "lectern",
            "--level",
            "5",
            "--profile",
            "computational",
        ],
        &["design", "min", "--profile", "unknown"],
        &["design", "min", "--torches", "--profile", "torchless"],
        &[
            "design",
            "min",
            "--profile",
            "creative",
            "--profile",
            "silent",
        ],
    ] {
        assert!(
            !cli().args(args).output().unwrap().status.success(),
            "{args:?}"
        );
    }
    let out = cli()
        .args([
            "design",
            "range:0:0",
            "--inputs",
            "wire",
            "--profile",
            "survival",
            "--height",
            "2",
            "--flow",
            "--max",
            "1",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(String::from_utf8_lossy(&out.stdout).contains("WT>"));
}

#[test]
fn primitive_exports_share_block_entity_data() {
    let path = std::env::temp_dir().join(format!("hexwire-part-{}.nbt", std::process::id()));
    let schematic = path.with_extension("litematic");
    let out = cli()
        .args([
            "primitive",
            "lectern",
            "--profile",
            "creative",
            "--level",
            "12",
            "--nbt",
        ])
        .arg(&path)
        .arg("--litematic")
        .arg(&schematic)
        .output()
        .unwrap();
    assert!(out.status.success());
    for file in [path, schematic] {
        let bytes = unpack(&fs::read(&file).unwrap());
        fs::remove_file(file).unwrap();
        for field in [
            "minecraft:lectern",
            "minecraft:writable_book_content",
            "Hexwire 15",
            "Page\0\0\0\u{b}",
        ] {
            assert!(
                bytes.windows(field.len()).any(|w| w == field.as_bytes()),
                "{field}"
            );
        }
    }
}

#[test]
fn instant_bus_exports_three_passive_pads() {
    let path = std::env::temp_dir().join(format!("hexwire-bus-{}.nbt", std::process::id()));
    let schematic = path.with_extension("litematic");
    let plan = path.with_extension("svg");
    let out = cli()
        .args(["instant", "bus", "--nbt"])
        .arg(&path)
        .arg("--litematic")
        .arg(&schematic)
        .arg("--svg")
        .arg(&plan)
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
    let report = String::from_utf8(out.stdout).unwrap();
    assert!(report.contains("three pads at 0/4") && report.contains("0 game ticks"));
    for file in [path, schematic] {
        let data = unpack(&fs::read(&file).unwrap());
        fs::remove_file(file).unwrap();
        for block in [
            "minecraft:blue_concrete",
            "minecraft:gold_block",
            "minecraft:redstone_wire",
        ] {
            assert!(data.windows(block.len()).any(|b| b == block.as_bytes()));
        }
    }
    let svg = fs::read_to_string(&plan).unwrap();
    fs::remove_file(plan).unwrap();
    assert!(svg.contains("depth 0") && svg.contains("O3"));
}

#[test]
fn route_exports_litematic_and_schem() {
    let dir = std::env::temp_dir().join(format!("hexwire-route-{}", std::process::id()));
    fs::create_dir_all(&dir).unwrap();
    let lite = dir.join("diff.litematic");
    let schem = dir.join("diff.schem");
    let out = cli()
        .args([
            "route",
            "verification/routes/difference.site",
            "--litematic",
        ])
        .arg(&lite)
        .arg("--schem")
        .arg(&schem)
        .output()
        .unwrap();
    assert!(out.status.success(), "{:?}", out.stderr);
    assert!(
        unpack(&fs::read(&lite).unwrap())
            .windows(11)
            .any(|w| w == b"BlockStates")
    );
    assert!(
        unpack(&fs::read(&schem).unwrap())
            .windows(9)
            .any(|w| w == b"Schematic")
    );
    fs::remove_file(lite).unwrap();
    fs::remove_file(schem).unwrap();
    fs::remove_dir(dir).unwrap();
}
