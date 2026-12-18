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
        (&["solve", "sat-add"][..], "sat_add"),
    ] {
        let path = std::env::temp_dir().join(format!("hexwire-{name}-{}.nbt", std::process::id()));
        let out = cli().args(args).arg("--nbt").arg(&path).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let data = fs::read(&path).unwrap();
        fs::remove_file(path).unwrap();
        let example = fs::read(format!("examples/{name}.nbt")).unwrap();
        assert_eq!(unpack(&data), unpack(&example));
    }
}
