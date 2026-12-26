# Model comparison

Evaluation uses character next prediction on the held out rows available in `corpus.jsonl`. Both artifacts use order 6. `chars-large.ollm` was retrained with a 200,000 row cap.

| model | Top1 | Top5 | Top10 | MRR |
|---|---:|---:|---:|---:|
| chars.ollm | 0.9526 | 0.9621 | 0.9621 | 0.9574 |
| chars-large.ollm | 0.9526 | 0.9621 | 0.9621 | 0.9574 |

The equality is expected because both models currently use the same five-document corpus and the cap is not reached. This is a pipeline check, not evidence of production quality. A larger licensed corpus and a separate test split are required before claiming improvement.
