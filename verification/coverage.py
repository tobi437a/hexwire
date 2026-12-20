"""Exercise synthesis from anonymous truth tables. Run from any directory."""
from pathlib import Path
import random
import re
import subprocess
import tempfile

ROOT = Path(__file__).resolve().parents[1]
TARGET = ROOT / "target"
WIRE = ["--inputs", "wire", "--3d", "--torches"]
CAP = [*WIRE, "--max", "10"]


def table(fn):
    return "".join(format(fn(a, b), "x") for a in range(16) for b in range(16))


def flag(fn):
    return table(lambda a, b: 15 * fn(a, b))


def cases():
    equal = flag(lambda a, b: a == b)
    yield "equal", [equal], CAP
    yield "unequal", [flag(lambda a, b: a != b)], CAP
    yield "within two", [flag(lambda a, b: abs(a - b) <= 2)], CAP
    yield "range", [flag(lambda a, b: 3 <= a <= 9)], CAP
    yield "shared distance and equality", [table(lambda a, b: abs(a - b)), equal], CAP
    add = table(lambda a, b: min(15, a + b))
    sub = table(lambda a, b: max(0, a - b))
    yield "four operations", [add + sub + table(min) + table(max)], WIRE
    yield "XOR", [table(lambda a, b: a ^ b)], WIRE
    yield "both product digits", [table(lambda a, b: a*b % 16), table(lambda a, b: a*b // 16)], WIRE
    yield "nonlinear remap", [table(lambda a, b: (a*a + 3*a + 2) % 16)], WIRE
    rng = random.Random(437)
    yield "random table", [table(lambda a, b: rng.randrange(16))], WIRE


def main():
    subprocess.run(["cargo", "build", "--release", "--locked", "-j", "2"], cwd=ROOT, check=True)
    binary = TARGET / "release" / "hexwire"
    passed = 0
    tests = list(cases())
    with tempfile.TemporaryDirectory(dir=TARGET) as tmp:
        for name, tables, options in tests:
            nbt = Path(tmp) / "build.nbt"
            nbt.unlink(missing_ok=True)
            args = [binary, "design", *options, "--nbt", nbt]
            for i, data in enumerate(tables):
                path = Path(tmp) / f"{i}.hex"
                path.write_text(data, encoding="ascii")
                args.extend(["--table", path])
            run = subprocess.run(args, text=True, capture_output=True, cwd=ROOT)
            cost = re.search(r"^\d+ devices?, depth .*", run.stdout, re.M)
            verified = f"Verified all {len(tables[0])} input states" in run.stdout
            if run.returncode or not verified or not cost or not nbt.is_file():
                print(name, "FAILED", run.stderr or run.stdout)
                continue
            print(name, cost[0], flush=True)
            passed += 1
    print(f"{passed}/{len(tests)} cases synthesized and physically simulated")
    if passed != len(tests):
        raise SystemExit(1)


if __name__ == "__main__":
    main()
