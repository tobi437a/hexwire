"""Bundle the Rust worker, verified library and UI into one offline file."""
import base64
import json
import os
from pathlib import Path
import subprocess

ROOT = Path(__file__).resolve().parents[1]
WEB = ROOT / "web"
TARGET = ROOT / "target"
WASM = "wasm32-unknown-unknown"


def library():
    recipes = {line.split()[0] for line in (ROOT / "verification/exports.txt").read_text().splitlines()}
    result = []
    for line in (WEB / "library.txt").read_text(encoding="utf-8-sig").splitlines():
        if line.startswith("#") or not line.strip():
            continue
        title, note, specs, builds = map(str.strip, line.split("|"))
        outputs = []
        for name in specs.split():
            out = {"name": name.lstrip("@")}
            if name.startswith("@"):
                table = ROOT / "examples/tables" / (name[1:] + ".hex")
                out["hex"] = "".join(table.read_text().split())
            outputs.append(out)
        variants = {}
        for key in builds.split():
            if key not in recipes:
                raise ValueError(f"Unknown benchmark {key}")
            paths = [ROOT / d / (key + ".nbt") for d in ("examples", "verification/fixtures")]
            data = next(p for p in paths if p.exists()).read_bytes()
            variants[key] = base64.b64encode(data).decode()
        result.append(dict(title=title, note=note, outputs=outputs, variants=variants))
    return result


def main():
    os.chdir(ROOT)
    flags = [f"--remap-path-prefix={Path.home()}=/home", f"--remap-path-prefix={ROOT}=/hexwire",
             "-Cstrip=symbols", "-Clink-arg=-zstack-size=8388608"]
    subprocess.run(["cargo", "build", "--release", "--locked", "-j", "2", "--target", WASM, "--bin", "hexwire"],
                   check=True, env={**os.environ, "CARGO_ENCODED_RUSTFLAGS": "\x1f".join(flags)})
    wasm = (TARGET / WASM / "release/hexwire.wasm").read_bytes()
    assets = {"library": json.dumps(library(), separators=(",", ":")),
              "wasm": base64.b64encode(wasm).decode()}
    for name in ("style.css", "worker.js", "scene.js", "app.js"):
        assets[name] = (WEB / name).read_text(encoding="utf-8-sig")
    html = (WEB / "index.html").read_text(encoding="utf-8-sig")
    for key, content in assets.items():
        html = html.replace("{{" + key + "}}", content)
    dst = TARGET / "Hexwire.html"
    dst.write_text(html, encoding="utf-8", newline="\n")
    print(f"Built {dst} ({len(wasm):,} bytes of WebAssembly)")


if __name__ == "__main__":
    main()
