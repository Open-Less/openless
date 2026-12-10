#!/bin/bash
set -euo pipefail
root="$(cd "$(dirname "$0")/.." && pwd)"
cache="$root/.vendor"
mkdir -p "$cache"

fetch_revision() {
  local repository="$1" directory="$2" revision="$3"
  if [[ ! -e "$directory/.git" ]]; then
    git init --quiet "$directory"
    git -C "$directory" remote add origin "$repository"
  fi
  if ! git -C "$directory" cat-file -e "$revision^{commit}" 2>/dev/null; then
    git -C "$directory" fetch --depth 1 origin "$revision"
  fi
  git -C "$directory" switch --quiet --detach "$revision"
}

fetch_revision https://github.com/rime/librime.git "$cache/librime" 1c23358157934bd6e6d6981f0c0164f05393b497
git -C "$cache/librime" submodule update --init --recursive --depth 1
fetch_revision https://github.com/rime/rime-pinyin-simp.git "$cache/rime-pinyin-simp" 0c6861ef7420ee780270ca6d993d18d4101049d0

boost="$cache/boost_1_85_0.tar.bz2"
verify_boost() {
  printf '7009fe1faa1697476bdc7027703a2badb84e849b7b0baad5086b087b971f8617  %s\n' "$1" | shasum -a 256 -c -
}
if [[ ! -f "$boost" ]]; then
  curl -fLSs --retry 2 --connect-timeout 20 --max-time 300 \
    https://archives.boost.io/release/1.85.0/source/boost_1_85_0.tar.bz2 -o "$boost.download"
  verify_boost "$boost.download"
  mv "$boost.download" "$boost"
fi
verify_boost "$boost"
if [[ ! -d "$cache/boost_1_85_0/boost" ]]; then
  tar -xjf "$boost" -C "$cache" boost_1_85_0/boost boost_1_85_0/LICENSE_1_0.txt
fi
