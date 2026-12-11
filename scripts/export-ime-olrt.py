#!/usr/bin/env python3
"""Export reviewed, independently licensed numeric LightGBM-style trees to OLRT v1.
No dependencies, downloads, training or vendor resources. Input is the explicit interchange
format documented in docs/ime-backend-next-wave-batch2.md, not an arbitrary LightGBM dump.
"""
import argparse
import json
import math
import struct
import unittest
import zlib
from pathlib import Path

PERSONAL = sum(1 << i for i in (18, 19, 20, 21, 24, 25, 31))
POLICY = (1 << 22) | (1 << 23)
BASE = 0xffffffff ^ (PERSONAL | POLICY)


def f32(value):
    result = struct.unpack('<f', struct.pack('<f', value))[0]
    if not math.isfinite(result):
        raise ValueError('nonfinite f32')
    return result


def next_f32(value, up):
    if value == 0:
        return struct.unpack('<f', struct.pack('<I', 1 if up else 0x80000001))[0]
    bits = struct.unpack('<I', struct.pack('<f', value))[0]
    bits += 1 if (value > 0) == up else -1
    return struct.unpack('<f', struct.pack('<I', bits))[0]


def floor_f32(threshold):
    """Largest finite f32 <= f64 threshold. Preserve x_f32 <= t_f64 routing exactly."""
    if not math.isfinite(threshold):
        raise ValueError('nonfinite threshold')
    value = f32(threshold)
    if value > threshold:
        value = next_f32(value, False)
    if not math.isfinite(value) or value > threshold:
        raise ValueError('unrepresentable threshold')
    # Adjacent f32 must be above the source threshold, not just close numerically.
    if next_f32(value, True) <= threshold:
        raise ValueError('threshold is not floor-to-f32')
    return value


def export(source):
    provenance = source['provenance']
    if provenance.get('reviewed_for_training_and_distribution') is not True:
        raise ValueError('license review required')
    for key in ('source', 'license', 'revision'):
        if not isinstance(provenance.get(key), str) or not provenance[key].strip():
            raise ValueError('missing provenance ' + key)
    trees = source['trees']
    if not 1 <= len(trees) <= 192:
        raise ValueError('tree count')
    ordered = sorted(trees, key=lambda t: {'base': 0, 'personal': 1}[t['head']])
    base_count = sum(t['head'] == 'base' for t in ordered)
    if not base_count:
        raise ValueError('base head required')
    nodes, directory, depths = [], [], []
    bounds = [0., 0.]
    for tree in ordered:
        head = int(tree['head'] == 'personal')
        allowed = PERSONAL if head else BASE
        local, leaves = [], []
        def visit(node, depth=0):
            if depth > 5 or len(local) >= 63:
                raise ValueError('tree budget')
            index = len(local)
            local.append(None)
            if 'leaf_value' in node:
                value = f32(node['leaf_value'])
                leaves.append(abs(value))
                local[index] = struct.pack('<BBHHHff', 255, 1, 0, 0, 0, 0., value)
                return index, depth
            feature = node['split_feature']
            if type(feature) is not int or not 0 <= feature < 32 or not allowed & (1 << feature):
                raise ValueError('head feature allowlist')
            if node.get('decision_type', '<=') != '<=' or node.get('missing_type', 'NaN') not in ('None', 'NaN'):
                raise ValueError('numeric <= and explicit missing only; zero-as-missing unsupported')
            if type(node.get('default_left')) is not bool:
                raise ValueError('explicit missing branch required')
            threshold = floor_f32(node['threshold'])
            left, ld = visit(node['left_child'], depth + 1)
            right, rd = visit(node['right_child'], depth + 1)
            local[index] = struct.pack('<BBHHHff', feature, 2 if node['default_left'] else 0, left, right, 0, threshold, 0.)
            return index, max(ld, rd)
        _, depth = visit(tree['tree_structure'])
        directory.append(struct.pack('<IHBB', len(nodes), len(local), head, depth))
        nodes.extend(local)
        depths.append(depth)
        bounds[head] += max(leaves)
    bias = [f32(x) for x in source.get('bias', [0., 0.])]
    if len(bias) != 2:
        raise ValueError('two biases required')
    scale = f32(source.get('scale', 1.))
    if scale <= 0:
        raise ValueError('scale')
    f32(1. / scale)  # Runtime computes the reciprocal in f32, not Python's f64.
    safe = (2 - 2 ** -23) * 2 ** 127 / 8
    if any(max(b + abs(a), (b + abs(a)) / scale) > safe for b, a in zip(bounds, bias)):
        raise ValueError('accumulation overflow')
    off = (64 + 8 * len(trees) + 15) & ~15
    payload = b''.join(directory) + bytes(off - 64 - 8 * len(trees)) + b''.join(nodes)
    header = bytearray(64)
    struct.pack_into('<4sHHIIHHHBBIIIfff', header, 0, b'OLRT', 1, 64, 64 + len(payload), 1, 32,
                     base_count, len(trees) - base_count, max(depths), 0, len(nodes), 64, off, *bias, scale)
    struct.pack_into('<I', header, 48, zlib.crc32(payload))
    struct.pack_into('<I', header, 52, zlib.crc32(header))
    output = bytes(header) + payload
    if len(output) > 300000:
        raise ValueError('artifact budget')
    return output


class Golden(unittest.TestCase):
    def test_boundaries(self):
        for t in [0., -0., 0.1, -0.1, 1. + 2 ** -24, -1. - 2 ** -24, 1e-45, -1e-45, 12345.6789]:
            floor = floor_f32(t)
            for x in [next_f32(floor, False), floor, next_f32(floor, True), 0.]:
                self.assertEqual(x <= t, x <= floor, (t, x))
        for t in [math.inf, -math.inf, math.nan, 1e100, -1e100]:
            with self.assertRaises((ValueError, OverflowError)):
                floor_f32(t)

    def test_fixture_and_missing(self):
        fixture = Path(__file__).resolve().parents[1] / 'openless-all/app/crates/openless-core/src/ime_reranker/fixtures/boundary.json'
        source = json.loads(fixture.read_text())
        blob = export(source)
        self.assertEqual(blob, fixture.with_suffix('.olrt').read_bytes())
        # Two base trees, opposite missing branches; feature zero is observed, not missing.
        off = struct.unpack_from('<I', blob, 32)[0]
        self.assertEqual(blob[off + 1], 2)
        self.assertEqual(blob[off + 3 * 16 + 1], 0)
        source['trees'][0]['tree_structure']['split_feature'] = 18
        with self.assertRaises(ValueError):
            export(source)
        source['provenance']['reviewed_for_training_and_distribution'] = False
        with self.assertRaises(ValueError):
            export(source)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('input', nargs='?', type=Path)
    parser.add_argument('output', nargs='?', type=Path)
    parser.add_argument('--self-test', action='store_true')
    parser.add_argument('--check', action='store_true', help='verify existing artifact without overwriting it')
    args = parser.parse_args()
    if args.self_test:
        unittest.main(argv=['export-ime-olrt'], exit=True)
    if args.input is None or args.output is None:
        parser.error('input and output required')
    blob = export(json.loads(args.input.read_text()))
    if args.check:
        if args.output.read_bytes() != blob:
            raise SystemExit('OLRT differs from reviewed source export')
    else:
        args.output.write_bytes(blob)


if __name__ == '__main__':
    main()
