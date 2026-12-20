"""Convert a multi-order OLLM1 to the runtime's sorted OLZHNG1 tables."""
import argparse
import json
import struct

from train_char_ngram import load

MAGIC = b'OLZHNG1\0'
RECORD = struct.Struct('<QB')


def export(source, target):
    order, scores = load(source)
    if order != 3 or {len(g) for g in scores} != {1, 2, 3}:
        raise ValueError('need all three orders; retrain with --order 3')
    words = {t for gram in scores for t in gram}
    vocab = ['<unk>'] + sorted(words - {'<unk>'})
    if len(vocab) > 1 << 21:
        raise ValueError('21-bit vocabulary overflow')
    ids = {word: i for i, word in enumerate(vocab)}
    tables = [[], [], []]
    for gram, log2p in scores.items():
        key = 0
        for token in gram:
            key = (key << 21) | ids[token]
        tables[len(gram) - 1].append((key, min(255, max(0, round(-8 * log2p)))))
    header = json.dumps(dict(format='OLZHNG1', version=1, order=3, vocabulary=vocab,
                             counts=list(map(len, tables)), quantization_bits=8,
                             backoff_penalty_log2=1.0), ensure_ascii=False).encode()
    with open(target, 'wb') as f:
        f.write(MAGIC + struct.pack('<I', len(header)) + header)
        for table in tables:
            for record in sorted(table):
                f.write(RECORD.pack(*record))


if __name__ == '__main__':
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('source')
    parser.add_argument('target')
    args = parser.parse_args()
    export(args.source, args.target)
