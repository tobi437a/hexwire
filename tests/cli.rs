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
        .args(["solve", "--table", "examples/min.hex"])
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
fn exported_structures_match_examples() {
    for (args, name) in [
        (&["adder"][..], "adder"),
        (&["split-add"][..], "split_add"),
        (&["design", "sat-add", "excess"][..], "split_add"),
        (&["design", "sat-add"][..], "sat_add"),
        (&["design", "min"][..], "min"),
        (&["design", "max"][..], "max"),
        (&["design", "abs"][..], "abs"),
        (&["design", "carry"][..], "carry"),
        (&["design", "min", "max"][..], "sort"),
        (
            &["design", "carry", "--table", "examples/over16.hex"][..],
            "overflow",
        ),
    ] {
        let path = std::env::temp_dir().join(format!("hexwire-{name}-{}.nbt", std::process::id()));
        let mut command = cli();
        command.args(args).arg("--nbt").arg(&path);
        let svg = path.with_extension("svg");
        if name == "sort" {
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
        let example = fs::read(format!("examples/{name}.nbt")).unwrap();
        assert_eq!(unpack(&data), unpack(&example));
        if name == "sort" {
            let plan = fs::read_to_string(&svg).unwrap();
            fs::remove_file(svg).unwrap();
            let example = fs::read_to_string("examples/sort.svg").unwrap();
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
fn design_rejects_bad_constraints_and_impossible_floors() {
    for args in [
        &["design"][..],
        &["design", "min", "max", "abs"],
        &["design", "max", "--max", "7"],
        &["design", "max", "--size", "3"],
        &["design", "max", "--size", "0x1"],
        &["design", "max", "--size", "2x2", "--max", "2"],
        &["design", "min", "--table"],
    ] {
        let out = cli().args(args).output().unwrap();
        assert!(!out.status.success(), "{args:?}");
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
        "2 devices, depth 1, 1 x 5",
        "O1 = max(",
        "via dust",
        "Verified all 256",
    ] {
        assert!(text.contains(part), "{text}");
    }
}
