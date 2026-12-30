"""Generate deterministic synthetic spelling and touch-error pairs.
Input JSONL records must contain text and licensed source metadata.
This creates evaluation/training scaffolding only. It does not include vendor data.
"""
import argparse, json, random

SUBS = {"q": "w", "w": "e", "a": "s", "s": "d", "z": "x", "x": "c"}

def variants(text, seed):
    rng = random.Random(seed)
    out = [(text, text, "clean")]
    letters = [i for i, c in enumerate(text) if c.isascii() and c.isalpha()]
    for i in letters[:3]:
        c = text[i].lower()
        if c in SUBS:
            out.append((text[:i] + SUBS[c] + text[i+1:], text, "adjacent_substitution"))
    for i in letters[:2]:
        out.append((text[:i] + text[i+1:], text, "deletion"))
    for i in letters[:-1][:2]:
        if rng.random() < .8:
            s = list(text); s[i], s[i+1] = s[i+1], s[i]
            out.append(("".join(s), text, "transpose"))
    return out

def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("input")
    ap.add_argument("output")
    args = ap.parse_args()
    with open(args.input, encoding="utf-8") as src, open(args.output, "w", encoding="utf-8") as dst:
        for n, line in enumerate(src):
            row = json.loads(line)
            for raw, target, kind in variants(row["text"], n):
                dst.write(json.dumps({"raw": raw, "target": target, "kind": kind,
                                      "source": row.get("source", "synthetic"),
                                      "license": row.get("license", "unknown")}, ensure_ascii=False) + "\n")

if __name__ == "__main__":
    main()
