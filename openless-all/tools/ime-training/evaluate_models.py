"""Evaluate every next-token position, including document starts and OOVs."""
import argparse
from bisect import bisect_right
from collections import defaultdict
import json
import struct

from export_olzhng1 import MAGIC, RECORD
from train_char_ngram import load as load_training, texts, tokenize


def load(path):
    with open(path, 'rb') as f:
        if f.read(8) != MAGIC:
            return load_training(path)
        header = json.loads(f.read(struct.unpack('<I', f.read(4))[0]))
        vocab = header['vocabulary']
        scores = {}
        for n, size in enumerate(header['counts'], 1):
            for _ in range(size):
                key, q = RECORD.unpack(f.read(RECORD.size))
                gram = tuple(vocab[(key >> (21 * i)) & 0x1fffff] for i in reversed(range(n)))
                scores[gram] = -q / 8
        return header['order'], scores


def evaluate(model, rows):
    order, scores = model
    tables = defaultdict(dict)
    legacy = ('<unk>',) not in scores
    reserved = {'$'} if legacy else {'<unk>', '<s>'}
    for gram, score in scores.items():
        if gram[-1] not in reserved:
            tables[gram[:-1]][gram[-1]] = score
    vocab = tables[()]
    base = sorted((score, word) for word, score in vocab.items())
    total = top1 = top5 = top10 = unseen = 0
    mrr = 0.0
    for text in rows:
        history = ('^',) * (order - 1) if legacy else ('<s>',)[:order - 1]
        for gold in tokenize(text, vocab):
            total += 1
            unseen += history not in tables
            # Subtract the common unigram penalty from all scores. Longer
            # matches replace (not maximize over) shorter matches as in Rust.
            overrides = {}
            for n in range(1, len(history) + 1):
                for word, score in tables.get(history[-n:], {}).items():
                    overrides[word] = score + n
            score = overrides.get(gold, vocab.get(gold))
            if score is not None:
                target = (score, gold)
                rank = 1 + len(base) - bisect_right(base, target)
                for word, value in overrides.items():
                    if word in vocab:
                        rank -= (vocab[word], word) > target
                    rank += (value, word) > target
                top1 += rank == 1
                top5 += rank <= 5
                top10 += rank <= 10
                mrr += 1 / rank
            if order > 1:
                token = gold if gold in vocab or not vocab else '<unk>'
                history = (history + (token,))[1-order:]
    denom = max(total, 1)
    return dict(examples=total, unseen_history=unseen, top1=top1 / denom,
                top5=top5 / denom, top10=top10 / denom, mrr=mrr / denom)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('corpus')
    parser.add_argument('old', nargs='?')
    parser.add_argument('new')
    parser.add_argument('out')
    args = parser.parse_args()
    model = load(args.new)
    result = {'corpus': args.corpus, 'new': evaluate(model, texts(args.corpus))}
    if args.old:
        old = load(args.old)
        def pairs(m):
            return {g[0] for g in m[1] if len(g) == 1 and len(g[0]) == 2}
        if pairs(old) != pairs(model):
            parser.error('different tokenizations: evaluate separately')
        result['old'] = evaluate(old, texts(args.corpus))
        result['delta'] = {k: result['new'][k] - result['old'][k]
                           for k in ('top1', 'top5', 'top10', 'mrr')}
    report = json.dumps(result, ensure_ascii=False, indent=2)
    with open(args.out, 'w', encoding='utf8') as f:
        print(report, file=f)
    print(report)


if __name__ == '__main__':
    main()
