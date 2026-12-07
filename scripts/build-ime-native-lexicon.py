#!/usr/bin/env python3
"""Fetch SHA-256 locked upstream sources and generate native IME asset TSVs.

Usage: python3 scripts/build-ime-native-lexicon.py [--output ASSET_DIRECTORY]
The default output is outside the checkout; no Cargo build-time network access.
"""
import argparse
import importlib.util
from pathlib import Path

spec = importlib.util.spec_from_file_location(
    'ime_assets', Path(__file__).resolve().parents[1] / 'openless-all/app/scripts/ime-assets.py')
assets = importlib.util.module_from_spec(spec)
spec.loader.exec_module(assets)

if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--output', type=Path, default=assets.CACHE / 'data')
    args = parser.parse_args()
    assets.generate_lexicon(args.output)
    print(args.output)
