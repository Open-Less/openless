"""Train interpolated n-grams. OLLM1 flag 1 stores token-array histories."""
import argparse
import json
import math
import struct
from collections import Counter


def texts(path):
    with open(path, encoding='utf8') as rows:
        for line in rows:
            if line.strip():
                yield ''.join(json.loads(line)['text'].split())


def tokenize(text, vocabulary):
    # Match CompactLm::split_token, including final single scalars.
    i = 0
    while i < len(text):
        pair = text[i:i + 2]
        token = pair if pair in vocabulary else text[i]
        yield token
        i += len(token)


def learn_pairs(path, limit):
    pairs = Counter()
    for text in texts(path):
        text = text[:limit]
        for i in range(len(text) - 1):
            pair = text[i:i + 2]
            if all('\u3400' <= c <= '\u9fff' for c in pair):
                pairs[pair] += 1
        limit -= len(text)
        if not limit:
            break
    return {p for p, n in pairs.items() if n >= 3}


def train(path, order, limit, word):
    pairs = learn_pairs(path, 2 * limit) if word else set()
    counts = [Counter() for _ in range(order)]
    seen = 0
    for text in texts(path):
        history = ('<s>',)
        for token in tokenize(text, pairs):
            gram = history + (token,)
            for n in range(1, min(order, len(gram)) + 1):
                counts[n - 1][gram[-n:]] += 1
            history = gram[1-order:] if order > 1 else ()
            seen += 1
            if seen == limit:
                break
        if seen == limit:
            break
    if not seen:
        raise ValueError('empty corpus')
    counts[0][('<unk>',)] = 1
    print('tokens', seen, 'counts', list(map(len, counts)))
    return counts


def probabilities(counts):
    # One pseudo-observation distributed according to the shorter history.
    lower = {}
    for level in counts:
        totals = Counter()
        for gram, count in level.items():
            totals[gram[:-1]] += count
        current = {}
        for gram, count in level.items():
            p = count / totals[gram[:-1]]
            if lower:
                p = (count + lower[gram[1:]]) / (totals[gram[:-1]] + 1)
            current[gram] = p
            yield gram, math.log(p)
        lower = current


def load(path):
    with open(path, 'rb') as f:
        if f.read(5) != b'OLLM1':
            raise ValueError('expected OLLM1')
        order, flag, size = struct.unpack('<BBI', f.read(6))
        if flag not in (0, 1):
            raise ValueError('unknown history encoding')
        scores = {}
        for _ in range(size):
            history, token = (f.read(f.read(1)[0]).decode() for _ in range(2))
            prefix = tuple(json.loads(history) if flag else history)
            scores[prefix + (token,)] = struct.unpack('<f', f.read(4))[0] / math.log(2)
        if len(scores) != size or f.read(1):
            raise ValueError('duplicate or trailing records')
        return order, scores


def main():
    p = argparse.ArgumentParser()
    p.add_argument('corpus')
    p.add_argument('out')
    p.add_argument('--order', type=int, default=3, choices=range(1, 7))
    p.add_argument('--limit', type=int, default=200000)
    p.add_argument('--unit', choices=('char', 'word'), default='char')
    a = p.parse_args()
    if a.limit < 1:
        p.error('limit must be positive')
    counts = train(a.corpus, a.order, a.limit, a.unit == 'word')
    with open(a.out, 'wb') as f:
        f.write(b'OLLM1' + struct.pack('<BBI', a.order, 1, sum(map(len, counts))))
        for gram, score in probabilities(counts):
            history = json.dumps(gram[:-1], ensure_ascii=False).encode()
            token = gram[-1].encode()
            f.write(bytes([len(history)]) + history + bytes([len(token)]) + token)
            f.write(struct.pack('<f', score))


if __name__ == '__main__':
    main()
