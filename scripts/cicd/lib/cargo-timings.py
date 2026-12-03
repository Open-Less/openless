#!/usr/bin/env python3
"""Summarize Cargo --timings HTML, including the chain of observed unit-unblock events."""
import json
from pathlib import Path
import re
import sys


def summarize(path):
    html = path.read_text(encoding='utf-8')
    units, _ = json.JSONDecoder().raw_decode(html.split('const UNIT_DATA = ', 1)[1])
    by_id = {unit['i']: unit for unit in units}
    # A child can start as soon as metadata is ready. Charging the parent's
    # entire codegen time for that edge would double-count overlapping work.
    scores = {unit['i']: 0 for unit in units}
    parents = {}
    for unit in sorted(units, key=lambda u: u['start']):
        index = unit['i']
        sections = dict(unit.get('sections') or [])
        for edge, children in [('finish', unit['unblocked_units']), ('metadata', unit['unblocked_rmeta_units'])]:
            if not children:
                continue
            weight = unit['duration'] if edge == 'finish' else sections['frontend']['end']
            for child in children:
                if child in by_id and scores[index] + weight > scores[child]:
                    scores[child] = scores[index] + weight
                    parents[child] = index, weight, edge
    chain = []
    if units:
        index = max(scores, key=lambda i: scores[i] + by_id[i]['duration'])
        weight, edge = by_id[index]['duration'], 'finish'
        while True:
            unit = by_id[index]
            chain.append({'unit': unit['name'] + unit['target'], 'until': edge, 'seconds': weight})
            if index not in parents:
                break
            index, weight, edge = parents[index]
    wall = float(re.search(r'Total time:</td><td>([\d.]+)s', html)[1])
    return dict(file=path.name, wall_seconds=wall, dirty_units=len(units),
                unit_wall_seconds=round(sum(u['duration'] for u in units), 2),
                unblock_chain_seconds=round(sum(n['seconds'] for n in chain), 2), chain=chain[::-1])


if __name__ == '__main__':
    for name in sys.argv[1:]:
        print(json.dumps(summarize(Path(name))))
