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
parser = argparse.ArgumentParser()
parser.add_argument("--stress", action="store_true", help="Also test carry transitions and single-input sweeps")
parser.add_argument("--minecraft", type=Path, default=Path(os.environ.get("APPDATA", Path.home())) / ".minecraft")
parser.add_argument("--jdk", type=Path, default=Path(shutil.which("javac") or "javac").resolve().parents[1])
args = parser.parse_args()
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
    for name in ("adder", "sat_add"):
        shutil.copyfile(ROOT / "examples" / (name + ".nbt"), data / "structure" / (name + ".nbt"))
        shutil.copyfile(ROOT / "verification/before" / (name + ".nbt"), data / "structure" / ("old_" + name + ".nbt"))
    shutil.copyfile(ROOT / "examples/split_add.nbt", data / "structure/split_add.nbt")
    for name in ("v2_adder.nbt", "v3_adder.nbt"):
        shutil.copyfile(ROOT / "verification/before" / name, data / "structure" / name)
    (pack / "pack.mcmeta").write_text(json.dumps({"pack": {
        "description": "Hexwire test fixtures", "min_format": 129, "max_format": 129
    }}))
    # Keep the vanilla tick loop running. Only the probe's own assertions determine success.
    (data / "test_instance/clock.json").write_text(json.dumps({
        "type": "minecraft:function", "environment": "minecraft:default", "function": "minecraft:always_pass",
        "max_ticks": 1, "setup_ticks": 75000, "structure": "minecraft:empty"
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
    if proc.returncode or not (work / "verified.txt").exists():
        print("\n".join(lines[-30:]))
        raise SystemExit("Verification failed. See target/gametest.log")
    print((work / "verified.txt").read_text())
