"""Run with a local Java Edition 26.4.1 installation and JDK 25."""
import argparse
import json
import os
from pathlib import Path
import shutil
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
VERSION = "26.4.1"


def fixture(name):
    example = ROOT / "examples" / name
    return example if example.is_file() else ROOT / "verification/fixtures" / name


parser = argparse.ArgumentParser()
parser.add_argument("--3d", dest="three_d", action="store_true",
                    help="Compare every signal and tick on the Rust-generated 3D probes")
parser.add_argument("--cca", action="store_true", help="Compare multi-digit carry-cancel and ripple adders")
parser.add_argument("--stress", action="store_true", help="Also test carry and borrow transitions and single-input sweeps")
parser.add_argument("--check", type=Path, nargs="+", metavar="FILE",
                    help="Also test a design NBT against one or two .hex files in pad order")
parser.add_argument("--minecraft", type=Path, default=Path(os.environ.get("APPDATA", Path.home())) / ".minecraft")
parser.add_argument("--jdk", type=Path, default=Path(shutil.which("javac") or "javac").resolve().parents[1])
args = parser.parse_args()
if args.cca and (args.three_d or args.check):
    parser.error("--cca is a separate suite")
tables = []
if args.check:
    if args.three_d:
        parser.error("--3d and --check are separate suites")
    if len(args.check) not in (2, 3):
        parser.error("--check needs a structure and one or two output tables")
    for path in args.check[1:]:
        table = "".join(path.read_text(encoding="utf-8").split()).lower()
        if len(table) not in (256, 512) or set(table) - set("0123456789abcdef"):
            parser.error(f"{path} must contain 256 or 512 hex digits")
        tables.append(table)
client = args.minecraft / "versions" / VERSION / VERSION
metadata = json.loads(Path(str(client) + ".json").read_text())
libs = [args.minecraft / "libraries" / x["downloads"]["artifact"]["path"] for x in metadata["libraries"]]
cp = os.pathsep.join(str(p.resolve()) for p in [Path(str(client) + ".jar"), *libs] if p.is_file())
bin_dir = args.jdk / "bin"
target = ROOT / "target"
target.mkdir(exist_ok=True)
with tempfile.TemporaryDirectory(dir=target, prefix="gametest-") as tmp:
    work = Path(tmp)
    pack = work / "world/datapacks/hexwire"
    data = pack / "data/hexwire"
    (data / "test_instance").mkdir(parents=True)
    (data / "structure").mkdir()
    if args.cca:
        (work / "cca.txt").touch()
        for name in ("cca1", "cca2", "cca3", "cca4", "tiled2_full_adder", "tiled4_full_adder"):
            shutil.copyfile(fixture(name + ".nbt"), data / "structure" / (name + ".nbt"))
    elif args.three_d:
        probes = ["cargo", "run", "--quiet", "--locked", "-j", "2", "--", "probes-3d", str(work)]
        subprocess.run(probes, cwd=ROOT, check=True)
        for path in work.glob("*.nbt"):
            shutil.copyfile(path, data / "structure" / path.name)
    else:
        for name in ("adder", "sat_add", "min", "max", "abs", "carry"):
            shutil.copyfile(fixture(name + ".nbt"), data / "structure" / (name + ".nbt"))
            shutil.copyfile(ROOT / "verification/before" / (name + ".nbt"), data / "structure" / ("old_" + name + ".nbt"))
        for name in ("split_add.nbt", "sort.nbt", "overflow.nbt",
                     "low_adder.nbt", "low_full_adder.nbt", "low_stack_full_adder.nbt",
                     "low_stack_full_subtractor.nbt", "low_carry.nbt",
                     "compact_adder.nbt", "subtractor.nbt", "compact_subtractor.nbt", "shallow_subtractor.nbt",
                     "fast_adder.nbt", "fast_carry.nbt", "full_adder.nbt", "full_subtractor.nbt",
                     "full_carry.nbt", "full_borrow.nbt", "wire_sat_add.nbt", "wire_split_add.nbt",
                     "wire_sort.nbt", "wire_min.nbt", "wire_carry.nbt",
                     "auto_wire_min.nbt", "auto_wire_sort.nbt", "auto_wire_carry.nbt",
                     "auto_wire_sat_add.nbt", "auto_sat_add.nbt", "auto_full_carry.nbt",
                     "stack_max.nbt", "stack_abs.nbt", "wire_abs.nbt",
                     "wire_full_borrow.nbt", "wire_full_carry.nbt", "spatial_adder.nbt", "wire_subtractor.nbt",
                     "stack_full_adder.nbt", "wire_full_adder.nbt", "flow_full_adder.nbt",
                     "stack_full_subtractor.nbt", "wire_full_subtractor.nbt",
                     "tile_carry.nbt", "tile_half_adder.nbt", "tile_full_adder.nbt", "tile_full_subtractor.nbt",
                     "tiled2_carry.nbt", "tiled2_abs.nbt", "tiled2_full_adder.nbt", "tiled2_full_subtractor.nbt"):
            shutil.copyfile(fixture(name), data / "structure" / name)
        if tables:
            shutil.copyfile(args.check[0], data / "structure/custom.nbt")
            (work / "custom.hex").write_text("\n".join(tables), encoding="ascii")
        for name in ("v2_adder.nbt", "v3_adder.nbt", "v4_adder.nbt", "v2_sat_add.nbt", "v1_split_add.nbt",
                     "v1_abs.nbt", "v1_sort.nbt", "v1_min.nbt",
                     "v1_shallow_subtractor.nbt", "v1_full_subtractor.nbt",
                     "v1_wire_carry.nbt", "v2_wire_carry.nbt", "v1_fast_adder.nbt", "v1_low_carry.nbt"):
            shutil.copyfile(ROOT / "verification/before" / name, data / "structure" / name)
    (pack / "pack.mcmeta").write_text(json.dumps({"pack": {
        "description": "Hexwire test fixtures", "min_format": 129, "max_format": 129
    }}))
    # Keep the vanilla tick loop running. Only the probe's own assertions determine success.
    (data / "test_instance/clock.json").write_text(json.dumps({
        "type": "minecraft:function", "environment": "minecraft:default", "function": "minecraft:always_pass",
        "max_ticks": 1, "setup_ticks": 150000 if args.cca else 75000, "structure": "minecraft:empty"
    }))
    (work / "classpath.args").write_text('-cp "' + ('.' + os.pathsep + cp).replace("\\", "/") + '"')
    subprocess.run([str(bin_dir / "javac"), "-proc:none", "@classpath.args", "-d", ".",
                    str(ROOT / "verification/Probe.java")], cwd=work, check=True)
    with (target / "gametest.log").open("w") as log:
        proc = subprocess.run([str(bin_dir / "java"), "-Xmx1G", "-XX:ActiveProcessorCount=2",
                               "-Djava.awt.headless=true", "@classpath.args", "Probe",
                               *(["--stress"] if args.stress else [])],
                              cwd=work, stdout=log, stderr=subprocess.STDOUT, timeout=240)
    lines = (target / "gametest.log").read_text(errors="replace").splitlines()
    for line in lines:
        if "HEXWIRE" in line:
            print(line)
    result = work / ("recorded.txt" if args.three_d else "verified.txt")
    if proc.returncode or not result.exists():
        print("\n".join(lines[-30:]))
        raise SystemExit("Verification failed. See target/gametest.log")
    print(result.read_text(), flush=True)
    if args.three_d:
        subprocess.run([*probes, "--stress" if args.stress else "--check"], cwd=ROOT, check=True)
