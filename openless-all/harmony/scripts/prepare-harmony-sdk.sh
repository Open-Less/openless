#!/usr/bin/env bash
# Download and verify a local HarmonyOS SDK into $OPENLESS_HARMONY_TOOLCHAIN.
set -euo pipefail

DEFAULT_URL=https://huggingface.co/csukuangfj/harmonyos-commandline-tools/resolve/main/commandline-tools-linux-x64-6.0.1.251.zip
DEFAULT_SHA256=e971348eabe959b41b1d07fae037b3cc53ab2c0a8306f0895357dd45f98ad421
url=${HARMONY_SDK_URL:-$DEFAULT_URL}
sha=${HARMONY_SDK_SHA256:-$DEFAULT_SHA256}
root=${OPENLESS_HARMONY_TOOLCHAIN:-$HOME/.local/share/harmony/current}
hvigor_version=${HARMONY_HVIGOR_VERSION:-6.26.8}
registry=${HARMONY_NPM_REGISTRY:-https://repo.harmonyos.com/npm/}
sdk_root=$root/sdk

die() {
  echo "error: $*" >&2
  exit 1
}

validate_sdk_tree() {
  local dir=$1
  [ -d "$dir" ] || die "SDK root $dir does not exist"
  local packages
  packages=$(find "$dir" -maxdepth 3 -name sdk-pkg.json | head -50)
  if [ -z "$packages" ]; then
    die "no sdk-pkg.json under $dir: this looks like an OpenHarmony SDK (oh-uni-package.json), which hvigor rejects for runtimeOS HarmonyOS"
  fi
  if ! xargs -r grep -l '"apiVersion"' <<< "$packages" > /dev/null; then
    die "sdk-pkg.json under $dir carries no apiVersion; the tarball is not a usable HarmonyOS SDK"
  fi
  if [ ! -d "$dir/default/openharmony/ets" ] \
    && [ -z "$(find "$dir" -maxdepth 3 -type d -name 'ets*' | head -1)" ]; then
    die "SDK has no ArkTS component under $dir"
  fi
  if [ ! -d "$dir/default/openharmony/toolchains" ] \
    && [ -z "$(find "$dir" -maxdepth 3 -type d -name 'toolchains*' | head -1)" ]; then
    die "SDK has no toolchains component under $dir"
  fi
  local api
  api=$(xargs -r grep -h '"apiVersion"' <<< "$packages" | head -1 | sed 's/[^0-9]//g')
  echo "SDK ready at $dir (API ${api:-unknown})"
}

if [ -n "$(find "$sdk_root" -maxdepth 3 -name sdk-pkg.json 2> /dev/null | head -1)" ] \
  && [ -x "$root/bin/hvigorw" ]; then
  echo "HarmonyOS toolchain already present at $root"
else
  [ -n "$url" ] || die "HARMONY_SDK_URL is required to install the SDK"
  [ -n "$sha" ] || die "HARMONY_SDK_SHA256 is required to install the SDK"

  archive=$(mktemp)
  record=$archive.${url##*.}
  echo "downloading $url"
  curl --fail --location --retry 3 --output "$record" "$url"
  actual=$(sha256sum "$record" | awk '{print $1}')
  if [ "$actual" != "$sha" ]; then
    rm -f "$record"
    die "SDK archive checksum mismatch: got $actual, expected $sha"
  fi

  staging=$(mktemp -d)
  case "$record" in
    *.zip)
      command -v unzip > /dev/null 2>&1 || die "unzip is required to extract the tools archive"
      unzip -q "$record" -d "$staging"
      ;;
    *)
      tar -xf "$archive" -C "$staging"
      ;;
  esac
  rm -f "$record"

  source_root=$staging
  if [ ! -d "$staging/sdk" ] && [ -z "$(find "$staging" -maxdepth 3 -name sdk-pkg.json | head -1)" ]; then
    inner=$(find "$staging" -maxdepth 3 -type d -name sdk | head -1)
    [ -n "$inner" ] || die "SDK archive contains neither sdk/ nor sdk-pkg.json"
    source_root=$(dirname "$inner")
  fi

  mkdir -p "$root"
  if [ -d "$source_root/sdk" ]; then
    for part in sdk bin hvigor ohpm tool lib; do
      [ -d "$source_root/$part" ] || continue
      rm -rf "${root:?}/$part"
      cp -a "$source_root/$part" "$root/$part"
    done
    echo "HarmonyOS command-line tools installed at $root"
  else
    rm -rf "$sdk_root"
    cp -a "$source_root" "$sdk_root"
    echo "SDK installed at $sdk_root"
  fi
  rm -rf "$staging"
fi

validate_sdk_tree "$sdk_root"

standalone=$root/standalone-hvigor
if [ -x "$root/bin/hvigorw" ]; then
  echo "hvigor ships with the toolchain at $root/bin/hvigorw"
elif [ -f "$standalone/node_modules/@ohos/hvigor/bin/hvigor.js" ]; then
  echo "hvigor already installed at $standalone"
else
  mkdir -p "$standalone"
  (
    cd "$standalone"
    npm init -y > /dev/null
    npm install --no-audit --no-fund --registry="$registry" \
      "@ohos/hvigor@${hvigor_version}" "@ohos/hvigor-ohos-plugin@${hvigor_version}"
  )
  echo "hvigor installed at $standalone"
fi
