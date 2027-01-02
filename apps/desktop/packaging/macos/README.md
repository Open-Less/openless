# Local macOS packaging

Pass the platform icon and a new output path to `./build.sh OpenLess.icns OUTPUT.app`.
Set `APPLE_SIGNING_IDENTITY` to the identity used by `codesign`. Set it explicitly to
`-` for a local ad-hoc signature. Run `./bundle.sh EXECUTABLE OpenLess.icns VERSION
OUTPUT.app` to package an executable that was already built. The bundle uses macOS
14.0 as its minimum version and derives native release and build numbers from the
public version and revision in `shared/version.json`.

The app seals the original guide WAVs, prompt files and license notices under
`Contents/Resources` before signing. The video clips and locales are embedded in
the executable. The separate `./dmg.sh OpenLess.app OUTPUT.dmg` command verifies
both the input bundle and its staged copy before creating the read-only disk image.
Developer ID signing and notarization are separate release operations.

Run `./tests/resources.sh` here to check a signed fixture with the production icon
and resources. Run the `openless-os-macos` tests for isolated preferences, paths,
and native bundle identity. On a graphical Mac, run
`crates/adapters/os-macos/tests/chrome.sh` from the repository root to compare
the UI kit window with AppKit. These tests leave login registration alone.
