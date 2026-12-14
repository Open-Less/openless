#!/usr/bin/env python3
"""Verify published GitHub Releases (minisign + SHA-256), mirror binaries to Aliyun OSS,
and atomically promote rolling Stable/Beta updater manifests only after binary upload succeeds.
"""
from __future__ import annotations

import base64
from concurrent.futures import ThreadPoolExecutor
import hashlib
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import urllib.parse

DEFAULT_REPO = "Open-Less/openless"
DEFAULT_CDN_BASE = "https://dl.aeoform.com"
SIGNATURE_INDEX = "updater-signatures.json"
BETA_CACHE_CONTROL = 'public, no-cache, max-age=0, must-revalidate'
BETA_PROOF = 'SHA256SUMS.minisig'

UPDATER_TARGETS = {
    "darwin-aarch64": r"^OpenLess_aarch64\.app\.tar\.gz$",
    "darwin-x86_64": r"^OpenLess_x86_64\.app\.tar\.gz$",
    "windows-x86_64": r"^OpenLess_\d.*_x64-setup\.exe$",
    "android-aarch64": r"^OpenLess_\d.*_arm64-v8a\.apk$",
    "android-armv7": r"^OpenLess_\d.*_armeabi-v7a\.apk$",
    "android-i686": r"^OpenLess_\d.*_x86\.apk$",
    "android-x86_64": r"^OpenLess_\d.*_x86_64\.apk$",
}

PARALLEL_TRANSFERS = 4


def public_tag_commit(repo: str, tag: str) -> str:
    ref = f'refs/tags/{tag}'
    text = subprocess.check_output(['git', 'ls-remote', f'https://github.com/{repo}.git', ref, ref + '^{}'], text=True)
    refs = dict(reversed(line.split('\t')) for line in text.splitlines())
    sha = refs.get(ref + '^{}', refs.get(ref, ''))
    if not re.fullmatch('[a-f0-9]{40}', sha):
        raise ValueError(f'Missing public tag {tag}')
    return sha


def verify_beta_proof(directory: Path, key: Path, tag: str, sha: str) -> None:
    proof = directory / BETA_PROOF
    subprocess.run(['minisign', '-Vqm', directory / 'SHA256SUMS', '-p', key, '-x', proof], check=True)
    if proof.read_text().splitlines()[2] != f'trusted comment: OpenLess Beta {tag} source {sha}':
        raise ValueError('Release proof is for a different commit or tag')


def file_digest(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open('rb') as source:
        for block in iter(lambda: source.read(1024 * 1024), b''):
            digest.update(block)
    return digest.hexdigest()


def release_sort_key(release: dict) -> tuple:
    tag = release.get("tag_name", "")
    match = re.fullmatch(r"v(\d+)\.(\d+)\.(\d+)(?:-([A-Za-z0-9.-]+))?-tauri", tag)
    if not match:
        return (0, 0, 0, 0, (), release.get("published_at") or "")
    major, minor, patch = int(match.group(1)), int(match.group(2)), int(match.group(3))
    prerelease = match.group(4) or ""
    if not prerelease:
        return (major, minor, patch, 1, (), release.get("published_at") or "")
    parts = tuple((0, int(p)) if p.isdigit() else (1, p.lower()) for p in prerelease.split("."))
    return (major, minor, patch, 0, parts, release.get("published_at") or "")


def select_releases(releases: list[dict], requested_channel: str = "all") -> dict[str, dict]:
    if requested_channel not in ("all", "stable", "beta"):
        raise ValueError(f"Invalid mirror channel: {requested_channel}")
    published = [
        r
        for r in releases
        if not r.get("draft")
        and re.fullmatch(r"v\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?-tauri", r.get("tag_name", ""))
    ]
    selected: dict[str, dict] = {}
    for channel, is_prerelease in [("stable", False), ("beta", True)]:
        if requested_channel not in ("all", channel):
            continue
        candidates = [r for r in published if bool(r.get("prerelease")) == is_prerelease]
        if candidates:
            selected[channel] = max(candidates, key=release_sort_key)
    return selected


def tag_version(tag: str) -> str:
    match = re.fullmatch(r"v(\d+\.\d+\.\d+(?:-[A-Za-z0-9.-]+)?)-tauri", tag)
    if not match:
        raise ValueError(f"Invalid release tag: {tag}")
    return match.group(1)


def signature_for(directory: Path, tag: str, name: str, digests: dict[str, str] | None = None) -> str:
    index_path = directory / SIGNATURE_INDEX
    if index_path.exists():
        index = json.loads(index_path.read_text(encoding="utf-8"))
        if index.get("schema") != 1 or index.get("release_tag") != tag:
            raise ValueError("Signature index schema/tag mismatch")
        entry = index["artifacts"][name]
        payload = directory / name
        digest = digests[name] if digests is not None else file_digest(payload)
        if entry["size"] != payload.stat().st_size or entry["sha256"] != digest:
            raise ValueError(f"Signature index digest mismatch for {name}")
        return entry["signature"].strip()
    return (directory / f"{name}.sig").read_text(encoding="utf-8").strip()


def signed_version(signature: str, name: str, tag: str, legacy_version: str | None = None) -> str:
    decoded = base64.b64decode(signature, validate=True).decode("utf-8")
    comment = next(
        line[len("trusted comment: ") :]
        for line in decoded.splitlines()
        if line.startswith("trusted comment: ")
    )
    fields = dict(part.split(":", 1) for part in comment.split("\t") if ":" in part)
    version = fields.get("version")
    if name.endswith(".apk"):
        if fields.get("file") != name:
            raise ValueError(f"APK signed filename mismatch: {name}")
        match = re.fullmatch(r"OpenLess_(.+)_(?:arm64-v8a|armeabi-v7a|x86_64|x86)\.apk", name)
        version = match.group(1) if match else None
    if not version and legacy_version is not None:
        match = re.fullmatch(
            r"OpenLess_(.+)_(?:x64-setup\.exe|arm64-v8a\.apk|armeabi-v7a\.apk|x86_64\.apk|x86\.apk)",
            fields.get("file", ""),
        )
        version = match.group(1) if match else (legacy_version if name.endswith(".app.tar.gz") else None)
    if not version or version.split("+", 1)[0] != tag_version(tag):
        raise ValueError(f"Signed version {version!r} does not match tag {tag}")
    return version


def generate_manifests(
    directory: Path,
    tag: str,
    channel: str,
    published_at: str,
    output: Path,
    verify_fn,
    cdn_base: str = DEFAULT_CDN_BASE,
    digests: dict[str, str] | None = None,
) -> None:
    expected = tag_version(tag)
    if channel not in ("stable", "beta") or (channel == "beta") != ("-" in expected):
        raise ValueError(f"Channel {channel} does not match tag {tag}")
    names = [p.name for p in directory.iterdir() if p.is_file()]
    documents = {}
    legacy_version = None
    if not (directory / SIGNATURE_INDEX).exists():
        versions = set()
        for name in names:
            match = re.fullmatch(
                r"OpenLess_(\d[^_]+)_(?:x64-setup\.exe|arm64-v8a\.apk|armeabi-v7a\.apk|x86_64\.apk|x86\.apk)",
                name,
            )
            if match and match.group(1).split("+", 1)[0] == expected:
                versions.add(match.group(1))
        if len(versions) != 1:
            raise ValueError("Historical release has inconsistent full versions")
        legacy_version = versions.pop()

    base = cdn_base.rstrip("/")
    for target, pattern in UPDATER_TARGETS.items():
        matches = [n for n in names if re.fullmatch(pattern, n)]
        if len(matches) != 1:
            raise ValueError(f"{tag}: expected one payload for {target}, found {matches}")
        name = matches[0]
        sig = signature_for(directory, tag, name, digests)
        payload_path = directory / name
        verify_fn(payload_path, sig)
        ver = signed_version(sig, name, tag, legacy_version)
        documents[target] = {
            "version": ver,
            "pub_date": published_at,
            "url": f"{base}/releases/{urllib.parse.quote(tag, safe='')}/{urllib.parse.quote(name, safe='')}",
            "signature": sig,
            "size": payload_path.stat().st_size,
        }

    output.mkdir(parents=True, exist_ok=True)
    for target, doc in documents.items():
        stem = f"latest-{target}" + ("-beta" if channel == "beta" else "")
        for suffix in ("", "-mirror"):
            (output / f"{stem}{suffix}.json").write_text(
                json.dumps(doc, indent=2) + "\n", encoding="utf-8"
            )


def rclone_copy_dir(directory: Path, destination: str, cache_control: str, budget_seconds: int, *, immutable: bool = False) -> None:
    subprocess.run(
        [
            'rclone', 'copy', str(directory), destination, '--max-depth', '1', '--checksum',
            *(['--immutable'] if immutable else []),
            '--transfers', str(PARALLEL_TRANSFERS), '--checkers', '8', '--retries', '2',
            '--retries-sleep', '5s', '--timeout', '60s', '--contimeout', '20s',
            '--stats', '30s', '--stats-one-line', '--stats-log-level', 'NOTICE', '--log-level', 'INFO',
            '--s3-upload-cutoff', '8Mi', '--s3-chunk-size', '8Mi', '--s3-upload-concurrency', '4',
            '--header-upload', f'Cache-Control: {cache_control}',
        ],
        check=True, timeout=budget_seconds,
    )


def download_assets(release: dict, repo: str, stage_dir: Path) -> dict[str, str]:
    prefix = f"https://github.com/{repo}/releases/download/{release['tag_name']}/"
    assets = {}
    for asset in release.get('assets', []):
        name = asset['name']
        if Path(name).name != name or '\\' in name or name in ('', '.', '..') or name in assets:
            raise ValueError(f'Invalid or duplicate asset name: {name}')
        if not (re.search(r'\.(dmg|exe|msi|deb|rpm|apk|hap|ipa|sig|tar\.gz)$', name) or name in (SIGNATURE_INDEX, 'SHA256SUMS', 'SHA256SUMS-linux', 'SHA256SUMS.minisig')):
            continue
        url = asset['browser_download_url']
        if not url.startswith(prefix) or urllib.parse.unquote(url[len(prefix):]) != name:
            raise ValueError(f'Unexpected asset URL: {url}')
        assets[name] = asset

    def download(asset: dict) -> tuple[str, str]:
        name = asset['name']
        part = stage_dir / f'{name}.download'
        subprocess.run(
            ['curl', '-fsSL', '--retry', '3', '--connect-timeout', '20', '--max-time', '600',
             '-o', str(part), asset['browser_download_url']],
            check=True,
        )
        if part.stat().st_size != asset['size']:
            raise ValueError(f'Size mismatch downloading {name}')
        digest = file_digest(part)
        expected = asset.get('digest') or ''
        if expected.startswith('sha256:') and expected[7:] != digest:
            raise ValueError(f'SHA-256 mismatch downloading {name}')
        part.replace(stage_dir / name)
        return name, digest

    with ThreadPoolExecutor(max_workers=PARALLEL_TRANSFERS) as pool:
        return dict(pool.map(download, assets.values()))


def main() -> None:
    bucket = os.environ.get("OSS_BUCKET", "").strip()
    ak = os.environ.get("OSS_AK", "").strip() or os.environ.get("OSS_ACCESS_KEY_ID", "").strip()
    sk = os.environ.get("OSS_SK", "").strip() or os.environ.get("OSS_ACCESS_KEY_SECRET", "").strip()
    if not (bucket and ak and sk):
        raise ValueError("OSS_BUCKET, OSS_ACCESS_KEY_ID, and OSS_ACCESS_KEY_SECRET are required.")

    repo = os.environ.get("GITHUB_REPOSITORY", DEFAULT_REPO).strip() or DEFAULT_REPO
    cdn_base = os.environ.get("OPENLESS_UPDATE_CDN_BASE_URL", DEFAULT_CDN_BASE).strip() or DEFAULT_CDN_BASE
    requested_channel = os.environ.get("MIRROR_CHANNEL", "all").strip() or "all"
    endpoint = os.environ.get("OSS_ENDPOINT", "oss-cn-zhangjiakou.aliyuncs.com").strip()

    raw_lines = subprocess.check_output(
        ["gh", "api", "--paginate", f"repos/{repo}/releases?per_page=100", "--jq", ".[]"],
        text=True,
    )
    releases = [json.loads(line) for line in raw_lines.splitlines() if line.strip()]
    selected = select_releases(releases, requested_channel)
    if not selected:
        print(f"[mirror] no published releases found for channel={requested_channel}", flush=True)
        return

    os.environ.update(
        RCLONE_CONFIG_OSS_TYPE="s3",
        RCLONE_CONFIG_OSS_PROVIDER="Alibaba",
        RCLONE_CONFIG_OSS_ACCESS_KEY_ID=ak,
        RCLONE_CONFIG_OSS_SECRET_ACCESS_KEY=sk,
        RCLONE_CONFIG_OSS_ENDPOINT=endpoint,
    )

    subprocess.run(
        ["rclone", "backend", "cleanup", f"oss:{bucket}", "-o", "max-age=1m", "--stats", "30s", "--stats-one-line"],
        check=False,
    )

    repo_root = Path(__file__).resolve().parents[4]
    tauri_conf = repo_root / "openless-all" / "macos" / "src-tauri" / "tauri.conf.json"
    pubkey_b64 = json.loads(tauri_conf.read_text(encoding="utf-8"))["plugins"]["updater"]["pubkey"]

    work_root = Path(os.environ.get("RUNNER_TEMP", tempfile.gettempdir())) / f"openless-oss-mirror-{os.getpid()}"
    work_root.mkdir(parents=True, exist_ok=True)
    pub_path = work_root / "updater.pub"
    pub_path.write_bytes(base64.b64decode(pubkey_b64, validate=True))

    def verify_minisign(payload: Path, signature_b64: str) -> None:
        sig_path = work_root / "verify.minisig"
        sig_path.write_bytes(base64.b64decode(signature_b64, validate=True))
        subprocess.run(
            ["minisign", "-Vm", str(payload), "-p", str(pub_path), "-x", str(sig_path), "-q"],
            check=True,
        )

    failures = []
    try:
        for channel, release in selected.items():
            try:
                tag = release["tag_name"]
                stage_dir = work_root / "stage" / tag
                stage_dir.mkdir(parents=True, exist_ok=True)
                digests = download_assets(release, repo, stage_dir)

                sums_path = stage_dir / "SHA256SUMS"
                if sums_path.exists():
                    listed = set()
                    for line in sums_path.read_text(encoding="utf-8").splitlines():
                        line = line.strip()
                        if not line:
                            continue
                        parts = line.split()
                        if len(parts) != 2:
                            raise ValueError(f"Malformed SHA256SUMS entry in {tag}: {line}")
                        expected_hex, fname = parts[0].lower(), parts[1].lstrip("*")
                        if fname.startswith('./'):
                            fname = fname[2:]
                        if fname in listed:
                            raise ValueError(f"Duplicate checksum entry for {fname}")
                        listed.add(fname)
                        if fname in digests and digests[fname] != expected_hex:
                            raise ValueError(f"SHA256SUMS mismatch for {fname} in {tag}")

                if BETA_PROOF in digests:
                    if channel != 'beta' or not sums_path.exists() or listed != set(digests) - {'SHA256SUMS', BETA_PROOF}:
                        raise ValueError(f'Incomplete signed Beta inventory for {tag}')
                    verify_beta_proof(stage_dir, pub_path, tag, public_tag_commit(repo, tag))

                channel_dir = work_root / "channels" / channel
                generate_manifests(
                    stage_dir,
                    tag,
                    channel,
                    release["published_at"],
                    channel_dir,
                    verify_minisign,
                    cdn_base,
                    digests,
                )
                rclone_copy_dir(stage_dir, f"oss:{bucket}/releases/{tag}", "public, max-age=31536000, immutable", 3600, immutable=BETA_PROOF in digests)
                if channel == "stable":
                    alias_dir = work_root / "aliases" / tag
                    alias_dir.mkdir(parents=True, exist_ok=True)
                    alias_rules = [
                        (r"^OpenLess_\d.*_aarch64\.dmg$", "OpenLess_macos_aarch64.dmg"),
                        (r"^OpenLess_\d.*_x64\.dmg$", "OpenLess_macos_x86_64.dmg"),
                        (r"^OpenLess_\d.*_x64-setup\.exe$", "OpenLess_windows_x86_64-setup.exe"),
                        (r"^OpenLess_\d.*_arm64-v8a\.apk$", "OpenLess_android_arm64-v8a.apk"),
                        (r"^OpenLess_\d.*_armeabi-v7a\.apk$", "OpenLess_android_armeabi-v7a.apk"),
                        (r"^OpenLess_\d.*_x86\.apk$", "OpenLess_android_x86.apk"),
                        (r"^OpenLess_\d.*_x86_64\.apk$", "OpenLess_android_x86_64.apk"),
                    ]
                    import shutil
                    for pattern, alias_name in alias_rules:
                        matched = [p for p in stage_dir.iterdir() if p.is_file() and re.fullmatch(pattern, p.name)]
                        if len(matched) == 1:
                            shutil.copy2(matched[0], alias_dir / alias_name)
                    if any(alias_dir.iterdir()):
                        rclone_copy_dir(alias_dir, f"oss:{bucket}/releases/latest", "public, max-age=300", 600)
                cache_control = BETA_CACHE_CONTROL if channel == 'beta' else 'public, max-age=60'
                rclone_copy_dir(channel_dir, f"oss:{bucket}/updates/{channel}", cache_control, 180)
                print(f"[mirror] mirrored {channel}: {tag}", flush=True)
            except Exception as exc:
                failures.append(channel)
                print(f"[mirror] {channel} failed: {exc}", file=sys.stderr, flush=True)
    finally:
        import shutil
        shutil.rmtree(work_root, ignore_errors=True)

    if failures:
        raise RuntimeError(f"Mirror failed for channels: {', '.join(failures)}")


if __name__ == "__main__":
    main()
