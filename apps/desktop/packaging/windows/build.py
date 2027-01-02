"""Run in the MSVC developer environment with the Windows SDK installed."""
import argparse
import json
from pathlib import Path
import shutil
import subprocess
import tempfile
import xml.etree.ElementTree as ET

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[3]


def build(icon, destination):
    if destination.exists() or destination.suffix.lower() != ".exe":
        raise ValueError("Supply a new .exe destination")
    metadata = subprocess.check_output(
        ["cargo", "metadata", "--locked", "--no-deps", "--format-version", "1"], cwd=ROOT
    )
    version = next(
        p["version"] for p in json.loads(metadata)["packages"] if p["name"] == "openless-desktop"
    )
    major, minor, patch = map(int, version.split("."))
    with tempfile.TemporaryDirectory() as scratch:
        stage = Path(scratch)
        shutil.copyfile(icon, stage / "OpenLess.ico")
        resource = stage / "OpenLess.res"
        header = (
            f"#define OPENLESS_VERSION {major},{minor},{patch},0\n"
            f'#define OPENLESS_VERSION_TEXT "{version}"\n'
        )
        (stage / "app.rc").write_text(header + (HERE / "OpenLess.rc").read_text(encoding="utf-8"))
        subprocess.run(["rc.exe", "/nologo", "/fo", resource, "app.rc"], cwd=stage, check=True)
        output = subprocess.check_output(
            ["cargo", "rustc", "--release", "--locked", "--jobs", "4", "-p", "openless-desktop",
             "--bin", "openless-desktop", "--message-format", "json-render-diagnostics",
             "--", "-C", f"link-arg={resource}"], cwd=ROOT, text=True
        )
        exe = next(
            entry["executable"] for entry in map(json.loads, output.splitlines())
            if entry.get("executable") and entry["target"]["name"] == "openless-desktop"
        )
        manifest = stage / "embedded.manifest"
        subprocess.run(["mt.exe", "-nologo", f"-inputresource:{exe};#1", f"-out:{manifest}"], check=True)
        if ET.parse(manifest).findtext(".//{*}dpiAwareness") != "PerMonitorV2":
            raise ValueError("Missing per-monitor DPI awareness in the linked executable")
        destination.parent.mkdir(parents=True, exist_ok=True)
        shutil.copyfile(exe, destination)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("icon", type=Path)
    parser.add_argument("destination", type=Path)
    args = parser.parse_args()
    build(args.icon, args.destination)
