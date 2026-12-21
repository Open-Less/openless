"""Use the local Swift parser, including nested comments and interpolations."""
import json
import subprocess
from pathlib import Path

DRIVER = Path("App/Voice/AppleAudioSessionDriver.swift")
PERMISSIONS = Path("PlatformShared/SystemPermissions.swift")
EXCLUSIVE = {"duckOthers", "interruptSpokenAudioAndMixWithOthers"}


def references(node):
    if isinstance(node, list):
        for item in node:
            yield from references(item)
    elif isinstance(node, dict):
        if node.get("_kind") in {"unresolved_dot_expr", "unresolved_member_expr"}:
            member = node.get("field", node.get("name"))
            base = node.get("base", {})
            if member == "sharedInstance" and "AVAudioSession" in (base.get("name"), base.get("field")):
                yield "AVAudioSession.sharedInstance"
            if member in EXCLUSIVE:
                yield member
        for child in node.values():
            yield from references(child)


def check(root):
    driver_found = False
    for folder in ("App", "Keyboard", "PlatformShared", "Packages/OpenLessShared/Sources"):
        for path in (root / folder).rglob("*.swift"):
            text = path.read_text()
            if not any(word in text for word in ("sharedInstance", *EXCLUSIVE)):
                continue
            ast = json.loads(subprocess.check_output([
                "xcrun", "swiftc", "-frontend", "-dump-parse", "-dump-ast-format", "json", str(path)
            ]))
            relative = path.relative_to(root)
            for ref in set(references(ast)):
                if ref in EXCLUSIVE:
                    raise ValueError(f"{relative} uses {ref}, which can interrupt other audio")
                if relative == DRIVER:
                    driver_found = True
                elif relative != PERMISSIONS:
                    raise ValueError(f"{relative} must use AudioSessionCoordinator instead of {ref}")
    # Detect changes to the compiler's dump schema as well as a missing owner.
    if not driver_found:
        raise ValueError(f"Swift parser could not verify audio session ownership in {DRIVER}")


if __name__ == "__main__":
    check(Path(__file__).resolve().parents[1])
    print("Verified iOS audio session ownership and mixing policy")
