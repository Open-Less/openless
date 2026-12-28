"""Regression for Finder's complete picture-mode icon-view schema.

The reference is Obsidian 1.13.7's shipped DS_Store and a macOS 27 Finder A/B:
adding only the three RGB reals made the original background/icon layout render.
These tests use the real DSStore codec; native mounts and image decoding are
covered by that actual UDZO/Finder experiment, not emulated here.
"""

import contextlib
import importlib.util
import io
import json
import os
from pathlib import Path
import plistlib
import tempfile
from types import SimpleNamespace
import unittest
from unittest.mock import patch

from ds_store import DSStore


SPEC = importlib.util.spec_from_file_location(
    "macos_dmg_layout", Path(__file__).with_name("macos-dmg-layout.py")
)
layout = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(layout)
RGB = ("backgroundColorRed", "backgroundColorGreen", "backgroundColorBlue")


class FinderPictureSchemaTests(unittest.TestCase):
    def setUp(self):
        temporary = tempfile.TemporaryDirectory(prefix="openless-dmg-schema-")
        self.addCleanup(temporary.cleanup)
        self.root = Path(temporary.name)
        self.app_root = self.root / "macos"
        self.volume = self.root / "volume"
        contents = self.volume / "OpenLess.app/Contents"
        contents.mkdir(parents=True)
        (contents / "Info.plist").write_bytes(
            plistlib.dumps({"CFBundleShortVersionString": "1.2.3"})
        )
        (self.volume / "Applications").symlink_to("/Applications")
        background = self.root / "macos/dmg/background.tiff"
        background.parent.mkdir(parents=True)
        background.write_bytes(b"controlled-background-fixture")
        self.dmg = {
            "windowPosition": {"x": 120, "y": 120},
            "windowSize": {"width": 768, "height": 512},
            "appPosition": {"x": 216, "y": 253},
            "applicationFolderPosition": {"x": 552, "y": 253},
        }
        self.style = {
            "iconSize": 128,
            "textSize": 14,
            "retinaBackground": "dmg/background.tiff",
        }
        mocks = contextlib.ExitStack()
        self.addCleanup(mocks.close)
        mocks.enter_context(patch.object(layout, "APP_ROOT", self.app_root))
        mocks.enter_context(patch.object(layout, "settings", return_value=(
            {"productName": "OpenLess", "version": "1.2.3"}, self.dmg, self.style
        )))
        mocks.enter_context(patch.object(layout.Alias, "for_file", return_value=
            SimpleNamespace(to_bytes=lambda: b"controlled-alias-fixture")))
        mocks.enter_context(patch.object(layout.Alias, "from_bytes", return_value=
            SimpleNamespace(target=SimpleNamespace(posix_path="/.background/installer-background.tiff"))))
        mocks.enter_context(patch.object(layout, "mounted", side_effect=
            lambda _image: contextlib.nullcontext(self.volume)))
        mocks.enter_context(patch.object(layout, "verify_retina_background"))

    def verify(self):
        with contextlib.redirect_stdout(io.StringIO()):
            layout.verify_layout(self.root / "fixture.dmg")

    def replace_component(self, key, value, remove=False):
        layout.write_layout(self.volume)
        with DSStore.open(str(self.volume / ".DS_Store"), "r+") as store:
            icon = store["."]["icvp"]
            if remove:
                del icon[key]
            else:
                icon[key] = value
            store["."]["icvp"] = icon

    def test_writer_preserves_version_one_and_complete_rgb_real_values(self):
        layout.write_layout(self.volume)
        with DSStore.open(str(self.volume / ".DS_Store"), "r") as store:
            icon = store["."]["icvp"]
            self.assertEqual(icon["viewOptionsVersion"], 1)
            self.assertEqual(store["."]["icvl"], (b"type", b"icnv"))
            for key in RGB:
                self.assertIs(type(icon[key]), float)
                self.assertEqual(icon[key], 1.0)
        self.verify()

    def test_each_missing_rgb_component_is_rejected(self):
        for key in RGB:
            with self.subTest(key=key):
                self.replace_component(key, None, remove=True)
                with self.assertRaisesRegex(ValueError, "RGB real components"):
                    self.verify()

    def test_non_real_or_non_white_component_is_rejected(self):
        for value in (1, True, "1.0", 0.0):
            with self.subTest(value=value):
                self.replace_component("backgroundColorRed", value)
                with self.assertRaisesRegex(ValueError, "RGB real components"):
                    self.verify()


class LayoutPathResolutionTests(unittest.TestCase):
    def make_repo_fixture(self):
        temporary = tempfile.TemporaryDirectory(prefix="openless-dmg-paths-")
        self.addCleanup(temporary.cleanup)
        root = Path(temporary.name)
        macos = root / "platforms/macos"
        desktop = root / "apps/desktop"
        (macos / "dmg").mkdir(parents=True)
        desktop.mkdir(parents=True)
        (root / "VERSION").write_text("1.2.3\n")
        (desktop / "tauri.conf.json").write_text(json.dumps({
            "productName": "OpenLess",
            "identifier": "com.openless.app",
            "bundle": {
                "macOS": {
                    "dmg": {
                        "windowPosition": {"x": 120, "y": 120},
                        "windowSize": {"width": 768, "height": 512},
                        "appPosition": {"x": 216, "y": 253},
                        "applicationFolderPosition": {"x": 552, "y": 253},
                    }
                }
            },
        }))
        (macos / "dmg/layout.json").write_text(json.dumps({
            "iconSize": 128,
            "textSize": 14,
            "retinaBackground": "dmg/installer-background.tiff",
        }))
        return root, macos

    def test_settings_resolves_repository_paths(self):
        app, dmg, style = layout.settings()
        self.assertEqual(app["productName"], "OpenLess")
        self.assertEqual(app["identifier"], "com.openless.app")
        self.assertEqual(app["version"], (layout.repo_root() / "VERSION").read_text().strip())
        self.assertTrue((layout.APP_ROOT / style["retinaBackground"]).is_file())
        for key in ("windowPosition", "windowSize", "appPosition", "applicationFolderPosition"):
            self.assertIn(key, dmg)

    def test_conversion_source_defaults_to_apps_desktop_target(self):
        root, macos = self.make_repo_fixture()
        folder = root / "apps/desktop/target/release/bundle/macos"
        folder.mkdir(parents=True)
        rw_dmg = folder / "rw.12345.OpenLess_1.2.3_aarch64.dmg"
        rw_dmg.write_bytes(b"dmg")
        out_dmg = folder / "OpenLess_1.2.3_aarch64.dmg"

        stale_folder = root / "platforms/desktop/target/release/bundle/macos"
        stale_folder.mkdir(parents=True)
        stale_rw = stale_folder / "rw.12345.OpenLess_1.2.3_aarch64.dmg"
        stale_rw.write_bytes(b"dmg")
        stale_out = stale_folder / "OpenLess_1.2.3_aarch64.dmg"

        clean_env = {k: v for k, v in os.environ.items() if k != "CARGO_TARGET_DIR"}
        with patch.object(layout, "APP_ROOT", macos), patch.dict(os.environ, clean_env, clear=True):
            resolved = layout.conversion_source(["convert", str(rw_dmg), "-format", "UDZO", "-o", str(out_dmg)])
            self.assertEqual(resolved, rw_dmg.resolve())
            with self.assertRaisesRegex(ValueError, "outside the current Tauri bundle"):
                layout.conversion_source(["convert", str(stale_rw), "-format", "UDZO", "-o", str(stale_out)])

    def test_conversion_source_honors_cargo_target_dir(self):
        root, macos = self.make_repo_fixture()
        custom = root / "custom-target"
        folder = custom / "release/bundle/macos"
        folder.mkdir(parents=True)
        rw_dmg = folder / "rw.77.OpenLess_1.2.3_aarch64.dmg"
        rw_dmg.write_bytes(b"dmg")
        out_dmg = folder / "OpenLess_1.2.3_aarch64.dmg"

        default_folder = root / "apps/desktop/target/release/bundle/macos"
        default_folder.mkdir(parents=True)
        default_rw = default_folder / "rw.77.OpenLess_1.2.3_aarch64.dmg"
        default_rw.write_bytes(b"dmg")
        default_out = default_folder / "OpenLess_1.2.3_aarch64.dmg"

        with patch.object(layout, "APP_ROOT", macos), patch.dict(os.environ, {"CARGO_TARGET_DIR": str(custom)}):
            resolved = layout.conversion_source(["convert", str(rw_dmg), "-format", "UDZO", "-o", str(out_dmg)])
            self.assertEqual(resolved, rw_dmg.resolve())
            with self.assertRaisesRegex(ValueError, "outside the current Tauri bundle"):
                layout.conversion_source(["convert", str(default_rw), "-format", "UDZO", "-o", str(default_out)])


if __name__ == "__main__":
    unittest.main()
