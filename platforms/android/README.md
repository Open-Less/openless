# OpenLess Android

[简体中文](README.zh.md)

Android has a standalone Gradle project for the native app and keyboard. The [Rust host](rust/Cargo.toml) runs OpenLess Core. The default macOS, Windows, Linux, and iOS builds skip Android.

## Current limits

The [native bridge](rust/src/lib.rs) lacks keyboard recognition statistics, clipboard vocabulary editing, parts of vocabulary learning and legacy provider import. Recording sessions use a separate native entry point.

## Build and verification

The host declares `readyForDistribution=false`. Rust and JVM tests can run on this checkout, and Gradle rejects APK assembly with this host. See the [Android build and upgrade guide](../../docs/development/future-platforms.md#android) for test commands, stage requirements, signing, and in-place upgrades.

See [Mobile Rime](../mobile-ime/README.md) for dictionary behavior and privacy settings.
