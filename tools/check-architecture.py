#!/usr/bin/env python3
"""Check OpenLess workspace boundaries using Cargo metadata (format version 1) on stdin."""

import argparse
import json
import os
import sys
import unittest
from graphlib import CycleError, TopologicalSorter
from pathlib import Path

try:
    import tomllib
except ImportError:
    try:
        from pip._vendor import tomli as tomllib
    except ImportError:
        sys.exit("TOML parser unavailable. Use Python 3.11+ or Python with pip's vendored tomli.")


DOMAIN = {"domain", "contract"}
ALLOWED = {
    "contract": DOMAIN,
    "domain": DOMAIN,
    "facade": DOMAIN,
    "application": DOMAIN | {"facade", "application"},
    "adapter": DOMAIN | {"facade", "adapter"},
    "host": DOMAIN | {"facade", "application", "adapter"},
}
VIEW_INPUTS = {
    "crates/application/facade": "openless-facade",
    "crates/adapters/desktop-ui-kit": "openless-desktop-ui-kit",
}
OS_PREFIX = "crates/adapters/os-"
DESKTOP_SYSTEMS = {"macos", "windows", "linux"}


def layer(path):
    if path.startswith("crates/domain/"):
        return "contract" if path.endswith("/contract") else "domain"
    if path == "crates/application/facade" or path.startswith("crates/application/facade/"):
        return "facade"
    if path == "crates/application" or path.startswith("crates/application/"):
        return "application"
    if path.startswith("crates/adapters/"):
        return "adapter"
    if path.startswith("apps/"):
        return "host"
    raise ValueError(f"{path}: unrecognized workspace layer")


def check_inheritance(member, manifest):
    # Cargo metadata expands workspace entries, losing the original inheritance flag.
    package = manifest.get("package", {})
    if "version" in package and package["version"] != {"workspace": True}:
        yield f"{member}: use version.workspace = true in [package]"
    sections = {"dependencies", "dev-dependencies", "build-dependencies"}
    for scope in [manifest, *manifest.get("target", {}).values()]:
        for section, dependencies in scope.items():
            if section.replace("_", "-") not in sections:
                continue
            for name, spec in dependencies.items():
                if (
                    not isinstance(spec, dict)
                    or spec.get("workspace") is not True
                    or spec.keys() - {"workspace", "optional"}
                ):
                    yield f"{member}: {section}.{name} must inherit with workspace = true"


def audit(metadata, read_manifest=Path.read_bytes):
    root = Path(metadata["workspace_root"])
    packages = {p["id"]: p for p in metadata["packages"]}
    members = {}
    for member_id in metadata["workspace_members"]:
        package = packages[member_id]
        path = Path(package["manifest_path"]).parent.relative_to(root).as_posix()
        members[path] = package
    if not members:
        raise ValueError("empty Cargo workspace")

    layers = {path: layer(path) for path in members}
    graph = {path: set() for path in members}
    paths = {root / path: path for path in members}
    errors = []
    external = 0
    os_inputs = set()
    for source, package in members.items():
        manifest = read_manifest(Path(package["manifest_path"]))
        errors.extend(check_inheritance(source, tomllib.loads(manifest.decode("utf-8"))))

        # The declarations retain all target, optional, build and dev edges even with --no-deps.
        for dep in package["dependencies"]:
            dest = paths.get(Path(os.path.normpath(dep["path"]))) if dep.get("path") else None
            if source == "crates/adapters/desktop-views":
                if dest not in VIEW_INPUTS or members[dest]["name"] != VIEW_INPUTS[dest]:
                    errors.append(f"{source}: forbidden dependency {dep['name']}")
            if dest is None:
                external += 1
                continue
            graph[source].add(dest)
            if layers[dest] not in ALLOWED[layers[source]]:
                errors.append(f"forbidden dependency: {source} -> {dest}")
            if source == "apps/desktop" and dest.startswith(OS_PREFIX):
                system = dest[len(OS_PREFIX):].split("/")[0]
                expected = f'cfg(target_os = "{system}")'
                if dep.get("target") != expected:
                    errors.append(f"{source} -> {dest} requires {expected}")
                if dep.get("kind") is None and not dep.get("optional") and dest == OS_PREFIX + system:
                    os_inputs.add(system)

    if "apps/desktop" in members:
        for missing in sorted(DESKTOP_SYSTEMS - os_inputs):
            errors.append(f"apps/desktop: missing normal dependency on {OS_PREFIX}{missing}")
    try:
        TopologicalSorter(graph).prepare()
        cycles = "0"
    except CycleError as exc:
        # graphlib reports successors. Show the cycle in dependency order.
        errors.append("cycle: " + " -> ".join(reversed(exc.args[1])))
        cycles = ">=1"
    summary = (f"{len(members)} members, {sum(map(len, graph.values()))} internal edges, "
               f"{external} external declarations, {len(packages) - len(members)} external "
               f"packages in metadata, cyclic SCCs: {cycles}")
    return errors, summary


class ArchitectureTests(unittest.TestCase):
    """Exercise the audit with synthetic Cargo metadata and in-memory manifests."""

    def setUp(self):
        self.members = {}
        self.root = Path.cwd()
        self.manifests = {}

    def member(self, path, name=None):
        manifest = self.root / path / "Cargo.toml"
        self.manifests[manifest] = ""
        self.members[path] = {
            "id": path, "name": name or path.replace("/", "-"),
            "manifest_path": str(manifest), "dependencies": [],
        }

    def link(self, source, dest, **kwargs):
        self.members[source]["dependencies"].append({
            "name": self.members[dest]["name"], "path": str(self.root / dest), **kwargs,
        })

    def check(self):
        metadata = {
            "workspace_root": str(self.root), "workspace_members": list(self.members),
            "packages": list(self.members.values()), "resolve": None,
        }
        return audit(metadata, lambda path: self.manifests[path].encode("utf-8"))[0]

    def test_new_domain_and_cycles_across_dependency_kinds(self):
        feature, ports = "crates/domain/new", "crates/domain/new/contract"
        self.member(feature)
        self.member(ports)
        self.member("crates/application/new")
        self.link("crates/application/new", feature)
        self.members[feature]["dependencies"].append({"name": "third-party"})
        self.link(feature, ports, kind="build", optional=True)
        self.assertEqual(self.check(), [])
        self.link(ports, feature, kind="dev", target='cfg(target_os = "windows")')
        self.assertTrue(self.check())
        self.members[ports]["dependencies"].clear()
        self.link(feature, feature)
        self.assertTrue(self.check())

    def test_layer_inversions(self):
        for source, target in [
            ("crates/domain/new", "crates/application/facade"),
            ("crates/domain/new/contract", "crates/adapters/store"),
            ("crates/application", "crates/adapters/sync/client"),
            ("crates/application/facade", "apps/test"),
            ("crates/adapters/store", "apps/test"),
        ]:
            with self.subTest(source=source, target=target):
                self.member(source)
                self.member(target)
                self.link(source, target, rename="alias")
                self.assertTrue(self.check())
                self.members.clear()

    def test_views_require_real_workspace_dependencies(self):
        views = "crates/adapters/desktop-views"
        self.member(views)
        for path, name in [
            ("crates/application/facade", "openless-facade"),
            ("crates/adapters/desktop-ui-kit", "openless-desktop-ui-kit"),
        ]:
            self.member(path, name)
            self.link(views, path)
        self.assertEqual(self.check(), [])
        edges = self.members[views]["dependencies"]
        edges.append({"name": "openless-facade"})
        self.assertTrue(self.check())
        edges.pop()
        self.member("crates/domain/extra")
        self.link(views, "crates/domain/extra", rename="openless-facade")
        self.assertTrue(self.check())

    def test_os_adapters_require_matching_targets(self):
        desktop = "apps/desktop"
        self.member(desktop)
        for system in ("linux", "macos", "windows"):
            path = f"crates/adapters/os-{system}"
            self.member(path)
            self.link(desktop, path, target=f'cfg(target_os = "{system}")')
        self.assertEqual(self.check(), [])
        edges = self.members[desktop]["dependencies"]
        self.member("crates/adapters/os-freebsd")
        self.link(desktop, "crates/adapters/os-freebsd")
        self.assertTrue(self.check())
        edges[-1]["target"] = 'cfg(target_os = "freebsd")'
        self.assertEqual(self.check(), [])
        edges[0]["target"] = edges[1]["target"]
        self.assertTrue(self.check())
        edges[0]["target"] = None
        self.assertTrue(self.check())
        edges.pop(0)
        self.assertTrue(self.check())

    def test_workspace_inheritance(self):
        self.member("crates/domain/new")
        manifest = next(iter(self.manifests))
        self.manifests[manifest] = (
            "[package]\nversion.workspace = true\n[dependencies]\nmath.workspace = true"
        )
        self.assertEqual(self.check(), [])
        for declaration in [
            '[package]\nversion = "1.2.3"',
            '[dependencies]\nmath = "1"',
            '[build-dependencies]\nmath = { workspace = true, version = "1" }',
            '[target.\'cfg(unix)\'.dev-dependencies.math]\npath = "../math"',
            '[dev-dependencies]\nmath.workspace = 1',
        ]:
            with self.subTest(declaration=declaration):
                self.manifests[manifest] = declaration
                self.assertTrue(self.check())


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--self-test", action="store_true")
    if parser.parse_args().self_test:
        unittest.main(argv=[sys.argv[0]])
    try:
        errors, summary = audit(json.load(sys.stdin))
    except (KeyError, OSError, ValueError, TypeError) as exc:
        sys.exit(f"Cannot inspect Cargo workspace: {exc}")
    for error in errors:
        print(error, file=sys.stderr)
    print(summary)
    return int(bool(errors))


if __name__ == "__main__":
    sys.exit(main())
