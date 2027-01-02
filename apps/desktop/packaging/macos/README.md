# Local packaging

Pass an ICNS file and a new output path to `./build.sh ICON.icns OUTPUT.app`.
Set `APPLE_SIGNING_IDENTITY` to the identity used by codesign. A local fixture
may explicitly use `-` for ad-hoc signing. Use `./bundle.sh EXECUTABLE ICON.icns
VERSION OUTPUT.app` to package a binary that has already been built.

The separate `./dmg.sh OpenLess.app OUTPUT.dmg` step verifies and copies the
signed bundle without rebuilding it. The production icon, installed login-item
verification and distribution artifact belong to desktop assembly and release.

Run `cargo test --jobs 4 -p openless-os-macos` for the isolated defaults, directory
and signed fixture checks. On a graphical Mac, run
`crates/adapters/os-macos/tests/chrome.sh` from the repository root to compare
the hidden UI kit window with AppKit. Neither test enables login at startup.
