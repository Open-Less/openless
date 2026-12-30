#!/usr/bin/env python3
"""Manually inspect public Rime Ice dictionary updates; never change local locks."""
import argparse
import json
from pathlib import Path
import re
import sys
from urllib.error import HTTPError, URLError
from urllib.parse import quote
from urllib.request import Request, build_opener, HTTPRedirectHandler

HERE = Path(__file__).resolve().parent
LOCK_PATH = HERE / 'ime-native-sources.json'
REPOSITORY = 'iDvel/rime-ice'
API_HOST = 'api.github.com'


class NoRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        return None


def locked_records():
    sources = json.loads(LOCK_PATH.read_text(encoding='utf-8'))
    records = []
    for name, row in sources.items():
        if len(row) != 4 or not isinstance(row[2], str):
            continue
        parts = row[2].split('/', 2)
        if len(parts) != 3 or '/'.join(parts[:2]) != REPOSITORY:
            continue
        commit, path = parts[2].split('/', 1)
        if not re.fullmatch(r'[0-9a-f]{40}', commit) or '..' in path.split('/'):
            raise ValueError(f'invalid locked source for {name}')
        records.append((name, path, commit, row[3]))
    if not records:
        raise ValueError(f'no {REPOSITORY} records in {LOCK_PATH.name}')
    return records


def check(path):
    url = f'https://{API_HOST}/repos/{REPOSITORY}/commits?path={quote(path, safe="/")}&per_page=1'
    request = Request(url, headers={
        'Accept': 'application/vnd.github+json',
        'X-GitHub-Api-Version': '2022-11-28',
        'User-Agent': 'openless-rime-ice-update-inspector',
    })
    opener = build_opener(NoRedirect)
    with opener.open(request, timeout=15) as response:
        if response.geturl().split('/', 3)[:3] != ['https:', '', API_HOST]:
            raise ValueError('GitHub API response escaped the fixed official host')
        payload = json.load(response)
    if not isinstance(payload, list) or not payload:
        return None
    item = payload[0]
    sha = item.get('sha', '')
    commit = item.get('commit', {})
    date = commit.get('committer', {}).get('date', '')
    html_url = item.get('html_url', '')
    if not re.fullmatch(r'[0-9a-f]{40}', sha):
        raise ValueError('GitHub API returned an invalid commit SHA')
    if not isinstance(date, str) or not html_url.startswith(f'https://github.com/{REPOSITORY}/commit/'):
        raise ValueError('GitHub API returned an unexpected provenance URL')
    return sha, date, html_url


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--check', action='store_true', help='query only the official public GitHub commits API')
    args = parser.parse_args()
    try:
        for name, path, commit, digest in locked_records():
            print(f'{name}: {REPOSITORY}/{path}')
            print(f'  locked commit: {commit}')
            print(f'  locked SHA-256: {digest}')
            print(f'  locked source: https://github.com/{REPOSITORY}/blob/{commit}/{path}')
            if args.check:
                candidate = check(path)
                if candidate is None:
                    print('  candidate: no matching public commit returned')
                else:
                    sha, date, url = candidate
                    print(f'  latest candidate: {sha} ({date})')
                    print(f'  candidate source: {url}')
                    print(f'  status: {"same commit" if sha == commit else "review required; lock unchanged"}')
            else:
                print('  check: offline; pass --check to query GitHub')
        print('No files, locks, or sources were modified.')
    except (OSError, ValueError, json.JSONDecodeError, HTTPError, URLError) as exc:
        print(f'update inspection failed: {exc}', file=sys.stderr)
        return 1
    return 0


if __name__ == '__main__':
    raise SystemExit(main())
