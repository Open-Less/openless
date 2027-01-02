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


DOMAIN = {"domain", "contract", "values"}
CORE = DOMAIN | {"application", "facade", "test-runtime"}
ALLOWED = {
    "values": set(),
    "contract": {"contract", "values"},
    "domain": DOMAIN,
    "facade": {"contract", "values"},
    "application": DOMAIN | {"facade", "application"},
    "adapter": DOMAIN | {"facade"},
    "host": DOMAIN | {"facade", "application", "adapter"},
    "test-runtime": set(),
}
ADAPTER = "crates/adapters/"
KIT = ADAPTER + "desktop-ui-kit"
TEST_RUNTIME = "crates/application/tests/runtime"
VIEW_INPUTS = {
    "crates/application/facade": "openless-facade",
    KIT: "openless-desktop-ui-kit",
}
OS_PREFIX = "crates/adapters/os-"
DESKTOP_SYSTEMS = {"macos", "windows", "linux"}
ADAPTER_INPUTS = {
    "desktop-host": {"desktop-ui-kit", "desktop-views", "desktop-services", "storage",
                     "os-common", "os-macos", "os-linux", "os-windows"},
    "desktop-ui-kit": {"desktop-ui-kit/macos"},
    "desktop-views": {"desktop-ui-kit"},
    "os-macos": {"os-common"},
    "os-linux": {"os-common"},
    "os-windows": {"os-common"},
    "sync": {"sync/sync-client"},
    "sync/sync-client": {"sync/sync-protocol"},
}
ADAPTER_TEST_INPUTS = {"storage": {"credentials", "sync"}, "sync": {"credentials"}}

# Metadata has no capability tags. Review external core dependencies at introduction
# so new runtimes, drivers and frameworks cannot slip through under a different name.
CORE_LIBRARIES = {
    "base64", "futures-util", "image", "minisign-verify", "percent-encoding", "regex",
    "rhai", "semver", "serde", "serde_json", "similar", "subtle", "unicode-normalization",
    "unicode-segmentation", "url", "zeroize", "zhconv", "zip",
}
PLATFORM_LIBRARIES = {
    "macos": ("objc", "cocoa", "core-foundation", "core-graphics", "coreaudio",
              "security-framework", "metal", "appkit"),
    "windows": ("windows", "winapi", "winreg", "widestring", "ntapi"),
    "linux": ("alsa", "dbus", "libpulse", "pipewire", "wayland", "x11", "zbus"),
}


def layer(path, name):
    if path == TEST_RUNTIME:
        return "test-runtime"
    if path == "crates/domain/values":
        return "values"
    if path.startswith("crates/domain/"):
        return "contract" if path.endswith("/contract") or name.endswith("-contract") else "domain"
    if path == "crates/application/facade" or path.startswith("crates/application/facade/"):
        return "facade"
    if path == "crates/application" or path.startswith("crates/application/"):
        return "application"
    if path.startswith("crates/adapters/"):
        return "adapter"
    if path.startswith("apps/"):
        return "host"
    raise ValueError(f"{path}: unrecognized workspace layer")


def core_library_allowed(source, dep):
    name = dep["name"]
    if source == TEST_RUNTIME:
        return name == "tokio" and dep.get("kind") is None
    if name in CORE_LIBRARIES:
        return True
    if dep.get("kind") == "dev" and name in {"futures", "minisign"}:
        return True
    # Tokio's sync primitives and select! work on the injected host executor.
    return (source == "crates/application" and name == "tokio"
            and dep.get("uses_default_features") is False
            and set(dep.get("features", [])) == {"sync", "macros"})


def platform(path):
    if path.startswith(OS_PREFIX):
        system = path[len(OS_PREFIX):].split("/")[0]
        return None if system == "common" else system
    if path.startswith(KIT + "/"):
        system = path[len(KIT) + 1:].split("/")[0]
        return system if system in DESKTOP_SYSTEMS else None
    return None


def platform_errors(source, dest, dep):
    owner = platform(source)
    target = dep.get("target")
    if owner and target and "target_os" in target and target != f'cfg(target_os = "{owner}")':
        yield f"{source}: foreign target {target} for {dep['name']}"
    if dest is None:
        for system, names in PLATFORM_LIBRARIES.items():
            if dep["name"].startswith(names) and owner != system:
                yield f"{source}: {dep['name']} belongs in the {system} adapter"
        return
    system = platform(dest)
    if system and owner != system:
        expected = f'cfg(target_os = "{system}")'
        if owner or target != expected:
            yield f"{source} -> {dest} requires {expected} in a shared host"


def internal_allowed(source, dest, layers, kind):
    if dest == TEST_RUNTIME:
        return source == "crates/application" and kind == "dev"
    if layers[source] == layers[dest] == "adapter":
        if kind == "build":
            return False
        inputs = ADAPTER_TEST_INPUTS if kind == "dev" else ADAPTER_INPUTS
        return dest.removeprefix(ADAPTER) in inputs.get(source.removeprefix(ADAPTER), ())
    return layers[dest] in ALLOWED[layers[source]]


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

    layers = {path: layer(path, package["name"]) for path, package in members.items()}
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
            if dep["name"] in {"gpui", "gpui-component"} and source != KIT:
                errors.append(f"{source}: {dep['name']} is private to desktop-ui-kit")
            errors.extend(platform_errors(source, dest, dep))
            if source == "crates/adapters/desktop-views":
                if dest not in VIEW_INPUTS or members[dest]["name"] != VIEW_INPUTS[dest]:
                    errors.append(f"{source}: forbidden dependency {dep['name']}")
            if dest is None:
                external += 1
                if layers[source] in CORE and not core_library_allowed(source, dep):
                    errors.append(f"{source}: forbidden external core dependency {dep['name']}")
                continue
            graph[source].add(dest)
            if not internal_allowed(source, dest, layers, dep.get("kind")):
                errors.append(f"forbidden dependency: {source} -> {dest}")
            if source == "apps/desktop" and dest.startswith(OS_PREFIX):
                system = dest[len(OS_PREFIX):].split("/")[0]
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
        self.members[feature]["dependencies"].append({"name": "serde"})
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

    def test_core_rejects_io_and_runtimes_even_under_aliases(self):
        for source in ["crates/domain/new", "crates/domain/new/contract",
                       "crates/application", "crates/application/facade"]:
            self.member(source)
            edges = self.members[source]["dependencies"]
            edges.append({"name": "serde"})
            self.assertEqual(self.check(), [])
            for name in ["egui", "sqlx", "reqwest", "windows-sys", "async-std", "tokio"]:
                with self.subTest(source=source, name=name):
                    edges.append({"name": name, "rename": "alias", "kind": "build",
                                  "target": 'cfg(target_os = "linux")', "optional": True})
                    self.assertTrue(self.check())
                    edges.pop()
            self.members.clear()

    def test_application_uses_executor_independent_coordination(self):
        app, runtime = "crates/application", "crates/application/tests/runtime"
        self.member(app)
        self.member(runtime)
        sync = {"name": "tokio", "rename": "tokio-sync", "uses_default_features": False,
                "features": ["sync", "macros"]}
        self.members[app]["dependencies"].append(sync)
        self.members[runtime]["dependencies"].append({"name": "tokio", "features": ["rt"]})
        self.link(app, runtime, kind="dev")
        self.assertEqual(self.check(), [])
        sync["features"].append("rt")
        self.assertTrue(self.check())
        sync["features"].pop()
        self.members[runtime]["dependencies"].append({"name": "reqwest", "rename": "test-client"})
        self.assertTrue(self.check())
        self.members[runtime]["dependencies"].pop()
        self.link(app, runtime)
        self.assertTrue(self.check())

    def test_contracts_only_consume_values_and_other_contracts(self):
        values, contract = "crates/domain/values", "crates/domain/new/contract"
        sync, feature = "crates/domain/sync", "crates/domain/other"
        self.member(values)
        self.member(contract)
        self.member(sync, "openless-sync-contract")
        self.member(feature)
        self.link(contract, values)
        self.link(contract, sync)
        self.assertEqual(self.check(), [])
        for source in (contract, sync, values):
            with self.subTest(source=source):
                self.link(source, feature)
                self.assertTrue(self.check())
                self.members[source]["dependencies"].pop()

    def test_ui_dependencies_are_private_to_kit(self):
        kit = "crates/adapters/desktop-ui-kit"
        self.member(kit)
        for name in ("gpui", "gpui-component"):
            dep = {"name": name, "rename": "widgets", "kind": "dev"}
            self.members[kit]["dependencies"].append(dep)
            self.assertEqual(self.check(), [])
            for source in ["apps/tool", "crates/adapters/storage", "crates/adapters/desktop-ui-kit-copy"]:
                with self.subTest(source=source, name=name):
                    self.member(source)
                    self.members[source]["dependencies"].append(dep)
                    self.assertTrue(self.check())
                    self.members.pop(source)

    def test_adapter_dependencies_have_specific_purposes(self):
        storage, creds = "crates/adapters/storage", "crates/adapters/credentials"
        self.member(storage)
        self.member(creds)
        self.link(storage, creds, kind="dev")
        self.assertEqual(self.check(), [])
        self.link(storage, creds)
        self.assertTrue(self.check())
        self.members[storage]["dependencies"].clear()
        self.link(creds, storage, kind="dev")
        self.assertTrue(self.check())

    def test_platform_specific_dependencies_are_isolated(self):
        mac, win = "crates/adapters/os-macos", "crates/adapters/os-windows"
        shared = "crates/adapters/os-common"
        kit, ax = "crates/adapters/desktop-ui-kit", "crates/adapters/desktop-ui-kit/macos"
        for path in [mac, win, shared, kit, ax]:
            self.member(path)
        self.link(mac, shared)
        self.link(win, shared)
        self.link(kit, ax, target='cfg(target_os = "macos")')
        self.assertEqual(self.check(), [])
        self.link(mac, win, target='cfg(target_os = "windows")')
        self.assertTrue(self.check())
        self.members[mac]["dependencies"].pop()
        for source, name in [(mac, "windows-sys"), (win, "objc2"), (shared, "x11rb")]:
            with self.subTest(source=source):
                self.members[source]["dependencies"].append({"name": name})
                self.assertTrue(self.check())
                self.members[source]["dependencies"].pop()
        self.members[kit]["dependencies"][0]["target"] = None
        self.assertTrue(self.check())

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
