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
suite = parser.add_mutually_exclusive_group()
suite.add_argument("--instant", action="store_true", help="Measure experimental links, recovery and rate limits")
suite.add_argument("--primitives", action="store_true", help="Test exported components and memory sequences")
suite.add_argument("--word", action="store_true", help="Compile and test the 8-bit multiplier schematic")
suite.add_argument("--3d", dest="three_d", action="store_true",
                    help="Compare every signal and tick on the Rust-generated 3D probes")
suite.add_argument("--imports", action="store_true", help="Compare a fresh Litematic with both imported ALU rewrites")
suite.add_argument("--alu", action="store_true", help="Check all four modes and compare control delays")
suite.add_argument("--rom", action="store_true", help="Run the longer lookup-table trials")
suite.add_argument("--cca", action="store_true", help="Compare multi-digit carry-cancel and ripple adders")
parser.add_argument("--stress", action="store_true", help="Add stress transitions, including every mode change in the ALU suite")
parser.add_argument("--check", type=Path, nargs="+", metavar="FILE",
                    help="Also test a design NBT against one or two .hex files in pad order")
parser.add_argument("--minecraft", type=Path, default=Path(os.environ.get("APPDATA", Path.home())) / ".minecraft")
parser.add_argument("--jdk", type=Path, default=Path(shutil.which("javac") or "javac").resolve().parents[1])
args = parser.parse_args()
if args.check and (args.instant or args.imports or args.primitives or args.word or args.cca or args.three_d):
    parser.error("--check can only extend the general, ROM or ALU suite")
args.alu = args.alu or args.imports
tables = []
if args.check:
    if len(args.check) not in (2, 3):
        parser.error("--check needs a structure and one or two output tables")
    for path in args.check[1:]:
        table = "".join(path.read_text(encoding="utf-8").split()).lower()
        if len(table) not in (256, 512, 1024) or set(table) - set("0123456789abcdef"):
            parser.error(f"{path} must contain 256, 512 or 1024 hex digits")
        tables.append(table)
    if len(set(map(len, tables))) > 1:
        parser.error("output tables must have the same length")
    if args.rom and len(tables[0]) != 256:
        parser.error("--rom checks 256-row tables")
    args.alu = args.alu or len(tables[0]) == 1024
if args.alu and tables and (len(tables) != 1 or len(tables[0]) != 1024):
    parser.error("--alu requires a separate suite and a single 1024-row custom table if supplied")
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
    if args.instant or args.primitives or args.imports:
        mode = "release" if args.imports else "debug"
        subprocess.run(["cargo", "build", "--locked", "-j", "2", *(["--release"] if args.imports else [])],
                       cwd=ROOT, check=True)
        exe = target / mode / ("hexwire.exe" if os.name == "nt" else "hexwire")
    if args.instant:
        cases = {
            "bus": "bus", "buffer": "bus --buffered", "boost": "bus --min 14",
            "carry1": "carry --slices 1", "carry4": "carry",
            "borrow1": "borrow --slices 1", "borrow4": "borrow",
            "carry_raw4": "carry --raw", "borrow_raw4": "borrow --raw",
            "plain": "prime", "prime": "prime", "observer": "observer", "rail": "rail",
            "piston1": "piston --stages 1", "piston3": "piston",
            "hybrid": "hybrid", "gated": "hybrid --buffered",
        }
        for key, command in cases.items():
            subprocess.run([exe, "instant", *command.split(), "--nbt", data / "structure" / (key + ".nbt")],
                           cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
        (work / "instant.txt").write_text("\n".join(cases), encoding="ascii")
    elif args.primitives:
        cases = [(name, []) for name in ("wall-torch", "target", "locked", "feedback", "observer", "bulb", "piston", "rail")]
        for name, levels in [("repeater", range(1, 5)), ("furnace", range(16)),
                             ("lectern", range(1, 16)), ("cake", range(2, 15, 2))]:
            cases.extend((name, ["--delay" if name == "repeater" else "--level", str(n)]) for n in levels)
        ids = []
        for name, flags in cases:
            key = name + ("_" + flags[-1] if flags else "")
            ids.append(key)
            subprocess.run([exe, "primitive", name, *flags, "--nbt", data / "structure" / (key + ".nbt")],
                           cwd=ROOT, check=True, stdout=subprocess.DEVNULL)
        (work / "primitives.txt").write_text("\n".join(ids), encoding="ascii")
    elif args.word:
        subprocess.run(["cargo", "run", "--quiet", "--release", "--locked", "-j", "2", "--",
                        "compile", "examples/programs/product.hw", "--litematic", str(work / "product.litematic")],
                       cwd=ROOT, check=True)
    elif args.cca:
        (work / "cca.txt").touch()
        for name in ("cca1", "cca2", "cca3", "cca4", "tiled2_full_adder", "tiled4_full_adder"):
            shutil.copyfile(fixture(name + ".nbt"), data / "structure" / (name + ".nbt"))
    elif args.three_d:
        probes = ["cargo", "run", "--quiet", "--locked", "-j", "2", "--", "probes-3d", str(work)]
        subprocess.run(probes, cwd=ROOT, check=True)
        for path in work.glob("*.nbt"):
            shutil.copyfile(path, data / "structure" / path.name)
    else:
        # Several command lines can reproduce the same fixture.
        recipes = (ROOT / "verification/exports.txt").read_text(encoding="utf-8").splitlines()
        if args.rom:
            (work / "rom.txt").touch()
        if args.alu:
            (work / "alu.txt").touch()
        if args.imports:
            source = work / "import_original.litematic"
            subprocess.run([exe, "design", "alu-mix", "--3d", "--inputs", "wire", "--flow",
                            "--litematic", source], cwd=ROOT, check=True)
            for name, flag in [("import_fast", "--fast"), ("import_low", "--glitch-free")]:
                subprocess.run([exe, "optimize", source, "--preserve-ports", flag, "--output",
                                work / (name + ".litematic")], cwd=ROOT, check=True)
        for name in sorted({line.split()[0] for line in recipes if line.split()[1].startswith("nbt")}):
            if name.startswith("alu_") != args.alu or name.startswith("rom_") != args.rom:
                continue
            shutil.copyfile(fixture(name + ".nbt"), data / "structure" / (name + ".nbt"))
        if not args.alu and not args.rom:
            for path in (ROOT / "verification/before").glob("*.nbt"):
                name = path.name if path.name.startswith("v") else "old_" + path.name
                shutil.copyfile(path, data / "structure" / name)
        if tables:
            shutil.copyfile(args.check[0], data / "structure/custom.nbt")
            (work / "custom.hex").write_text("\n".join(tables), encoding="ascii")
    (pack / "pack.mcmeta").write_text(json.dumps({"pack": {
        "description": "Hexwire test fixtures", "min_format": 129, "max_format": 129
    }}))
    # Keep the vanilla tick loop running. Only the probe's own assertions determine success.
    (data / "test_instance/clock.json").write_text(json.dumps({
        "type": "minecraft:function", "environment": "minecraft:default", "function": "minecraft:always_pass",
        "max_ticks": 1, "setup_ticks": 500000 if args.rom else 320000 if args.alu else 150000 if args.cca or args.word else 75000, "structure": "minecraft:empty"
    }))
    (work / "classpath.args").write_text('-cp "' + ('.' + os.pathsep + cp).replace("\\", "/") + '"')
    subprocess.run([str(bin_dir / "javac"), "-proc:none", "@classpath.args", "-d", ".",
                    str(ROOT / "verification/Probe.java"), str(ROOT / "verification/WordProbe.java"),
                    str(ROOT / "verification/PrimitiveProbe.java"), str(ROOT / "verification/InstantProbe.java")], cwd=work, check=True)
    with (target / "gametest.log").open("w") as log:
        proc = subprocess.run([str(bin_dir / "java"), "-Xmx1G", "-XX:ActiveProcessorCount=2",
                               "-Djava.awt.headless=true", "@classpath.args", "Probe",
                               *(["--stress"] if args.stress else [])],
                              cwd=work, stdout=log, stderr=subprocess.STDOUT, timeout=1200 if args.rom or args.word or args.instant else 240)
    lines = (target / "gametest.log").read_text(errors="replace").splitlines()
    for line in lines:
        if "HEXWIRE" in line:
            print(line)
    result = work / ("recorded.txt" if args.three_d else "verified.txt")
    if args.instant and (work / "instant.csv").exists():
        shutil.copyfile(work / "instant.csv", target / "instant.csv")
    if proc.returncode or not result.exists():
        print("\n".join(lines[-30:]))
        raise SystemExit("Verification failed. See target/gametest.log")
    print(result.read_text(), flush=True)
    if args.three_d:
        subprocess.run([*probes, "--stress" if args.stress else "--check"], cwd=ROOT, check=True)
