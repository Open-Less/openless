"""Report reproducible tokenizer counts for synthetic dictation, without an API key."""
import hashlib
import json
from pathlib import Path
import re
import sys


def literal(source, function):
    # The historical kernel and both anchors are plain Rust string literals.
    match = re.search(r"fn " + function + r"\(\) -> &'static str \{\s*(.*?)\n\}", source, re.S)
    if not match:
        raise ValueError(f"cannot extract {function}")
    return json.loads(re.sub(r"\\\n[ \t]*", "", match[1]))


def messages(source, kernel, sample):
    anchor = literal(source, "user_output_anchor")
    speech = re.sub(r"<(?=/?(?:system|speech)>)", "&lt;", sample)
    return (
        kernel + "\n\n保留原意。\n\n<glossary>iOS</glossary>",
        "<speech>\n" + speech + "\n</speech>\n\n" + anchor,
    )


def main():
    import tiktoken

    base = Path(sys.argv[1]).read_bytes()
    if hashlib.sha256(base).hexdigest() != "3422a04c0607195757d5ae673cdf58e71f95f6cf4981a88c8ace3b40a1a3a39c":
        raise ValueError("unexpected Beta.3 source bytes")
    src = Path("crates/core/src")
    source = (src / "prompts.rs").read_text()
    old_kernel = literal(base.decode(), "speech_kernel")
    kernel = (
        (src / "prompts/speech_role.md").read_text()
        + (src / "prompts/spoken_fidelity.md").read_text()
    ).rstrip()
    tests = Path("crates/core/tests/prompt_contract.rs").read_text()
    block = tests.split("const DICTATION_CASES:", 1)[1].split("];", 1)[0]
    cases = re.findall(r'^\s*\(("(?:[^"\\]|\\.)*"), (\d+), (\d+)\),', block, re.M)
    if len(cases) != 4:
        raise ValueError("review the synthetic workload before changing its baseline")
    tokenizers = [tiktoken.get_encoding(name) for name in ("cl100k_base", "o200k_base")]
    for index, (value, chars, size) in enumerate(cases, 1):
        sample = json.loads(value)
        old = messages(base.decode(), old_kernel, sample)
        new = messages(source, kernel, sample)
        if (sum(map(len, old)), sum(len(s.encode()) for s in old)) != (int(chars), int(size)):
            raise ValueError("old synthetic prompt dimensions changed")
        for encoding in tokenizers:
            before, after = (sum(len(encoding.encode_ordinary(s)) for s in pair) for pair in (old, new))
            print(f"synthetic speech {index} {encoding.name} tokens {before} -> {after}, "
                  f"UTF-8 bytes {size} -> {sum(len(s.encode()) for s in new)}")
            if after >= before:
                raise ValueError("dictation token budget regressed")


if __name__ == "__main__":
    main()
