"""Read Cargo's lock entries and selected manifest fields in one process."""

import json
import sys

try:
    import tomllib
except ModuleNotFoundError:
    try:
        import tomli as tomllib
    except ModuleNotFoundError:
        try:
            from pip._vendor import tomli as tomllib
        except ImportError:
            sys.exit(78)


def load(path):
    with open(path, "rb") as stream:
        return tomllib.loads(stream.read().decode("utf-8"))


def read_package(path):
    try:
        package = load(path).get("package")
    except (OSError, ValueError):
        return None
    if not isinstance(package, dict):
        return None

    fields = ("name", "version", "license", "license-file", "license_file", "repository", "authors")
    fields = {key: package.get(key) for key in fields}
    if any(isinstance(value, dict) and value.get("workspace") is True for value in fields.values()):
        return None  # Cargo must evaluate inherited workspace values.

    authors = fields.pop("authors")
    # Other metadata can contain TOML dates and non-finite floats.
    strings = {key: value for key, value in fields.items() if isinstance(value, str)}
    return {
        **strings,
        "authors": [author for author in authors if isinstance(author, str)]
        if isinstance(authors, list) else [],
    }


request = json.load(sys.stdin)
try:
    packages = load(request["lockPath"]).get("package", [])
    if not isinstance(packages, list) or any(not isinstance(package, dict) for package in packages):
        raise ValueError("expected [[package]] entries")
except (OSError, ValueError) as error:
    sys.exit(f"Could not parse {request['lockPath']}: {error}")

workspace = load(request["workspacePath"]).get("workspace", {}) if request.get("workspacePath") else {}
keys = ("name", "version", "source", "checksum")
json.dump({
    "workspaceDependencies": [
        spec.get("package", key) if isinstance(spec, dict) else key
        for key, spec in workspace.get("dependencies", {}).items()
    ],
    "lockPackages": [
        {key: package[key] for key in keys if isinstance(package.get(key), str)}
        for package in packages
    ],
    "manifests": {path: read_package(path) for path in request["manifestPaths"]},
}, sys.stdout)
