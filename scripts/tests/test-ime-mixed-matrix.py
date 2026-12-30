#!/usr/bin/env python3
"""Synthetic full-pinyin smoke matrix over the real host C ABI, not historical recall.

Set IME_HARMONY_LIVE_LIBRARY to a host cdylib and OPENLESS_IME_TEST_ASSET_DIR
as for production_mixed_and_long_recall_replay. Never commit or learn a row.
"""

import argparse
import ctypes as ct
import json
import os
from collections import Counter


VERBS = """
dakai:打开 shiyong:使用 xiazai:下载 anzhuang:安装 gengxin:更新
qidong:启动 guanbi:关闭 jiancha:检查 peizhi:配置 shanchu:删除
fabu:发布 xuanze:选择 shuru:输入 sousuo:搜索 xiugai:修改
yong:用 xuexi:学习 ceshi:测试 zhichi:支持 yunxing:运行
""".split()
PRODUCTS = """
gith:GitHub py:Python chatg:ChatGPT iph:iPhone maco:macOS
dock:Docker andr:Android linu:Linux windo:Windows chro:Chrome
goog:Google micro:Microsoft javasc:JavaScript type:TypeScript vsc:VSCode
wech:WeChat yout:YouTube bluet:Bluetooth macb:MacBook opena:OpenAI
""".split()


class Host:
    def __init__(self):
        self.lib = ct.CDLL(os.environ["IME_HARMONY_LIVE_LIBRARY"])
        self.call = self.lib.openless_ime_actor_live_call
        self.call.argtypes = [ct.c_char_p] * 3
        self.call.restype = ct.c_void_p
        self.free = self.lib.openless_free
        self.free.argtypes = [ct.c_void_p]
        self.free.restype = None
        self.handle = ""
        self.sequence = 0
        self.handle = self.send("create", {
            "dataset": "101", "replica": "auto",
            "asset_dir": os.environ["OPENLESS_IME_TEST_ASSET_DIR"],
        })["handle"]
        self.selection = {"start": 0, "end": 0}
        self.send("state", {
            "editor": "10", "document_revision": "1", "selection": self.selection,
            "field": "normal", "verified": True, "composing_region": False, "document": "",
        })
        self.command("enter_editor", editor="10", field="normal", allow_learning=False, target="verified")
        self.refresh("")
        self.command("configure_pro", config={"emoji": True})

    def send(self, op, payload):
        pointer = self.call(op.encode(), self.handle.encode(), json.dumps(payload).encode())
        if not pointer:
            raise RuntimeError(f"no reply to {op}")
        try:
            reply = json.loads(ct.string_at(pointer))
        finally:
            self.free(pointer)
        if not reply["ok"]:
            raise RuntimeError(reply)
        return reply

    def command(self, command, **args):
        self.sequence += 1
        reply = self.send("dispatch", {
            "version": 1, "request": str(self.sequence), "command": {"command": command, **args},
        })
        events = json.loads(reply["response"])["events"]
        assert not any(e["event"] == "rejected" for e in events), events
        return events

    def refresh(self, raw):
        return self.command("refresh_context", document_revision="1", selection=self.selection,
                            composition=raw, before="", after="")[-1]["scope"]

    def publish(self, raw, native):
        plan = self.command("plan_pro", scope=self.refresh(raw), input=raw, english=False)[0]
        # A partial native phrase competes with the graph, with no full-span evidence.
        results = [[] for _ in plan["queries"]]
        if native:
            results[0] = [native]
        events = self.command("publish_pro", ticket=plan["ticket"], results=results, evidence=[],
                              clock={"year": 2026, "month": 1, "day": 1, "hour": 0, "minute": 0})
        snapshot = events[-1]["snapshot"]
        rows = snapshot["candidates"]
        texts = [c["text"] for c in rows]
        assert snapshot["raw"]["text"] == raw and raw not in texts
        assert len(set(texts)) == len(texts)
        assert all(0 < c["consume_end"] <= len(raw) for c in rows)
        if snapshot["preferred"] == "0":
            rows.insert(0, snapshot["raw"])
        assert rows[0]["id"] == snapshot["preferred"]
        return rows


def cases():
    for item in PRODUCTS:
        prefix, name = item.split(":")
        yield "brand", name.lower(), name
        yield "prefix", prefix, name
    for name in "API SDK GPU CPU USB PDF SQL JSON DNS HTTP".split():
        yield "acronym", name.lower(), name
    for item in PRODUCTS[:10]:
        name = item.split(":")[1]
        yield "adjacent", name.lower() + "api", name + " API"


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--per-key", action="store_true", help="publish every growing prefix too")
    args = parser.parse_args()
    host = Host()
    counts = Counter()
    publications = 0
    try:
        for verb in VERBS:
            py, han = verb.split(":")
            for kind, key, word in cases():
                raw = py + key
                if args.per_key:
                    for end in range(1, len(raw)):
                        host.publish(raw[:end], han if end >= len(py) else None)
                        publications += 1
                rows = host.publish(raw, han)
                publications += 1
                counts[kind, "total"] += 1
                for rank, row in enumerate(rows, 1):
                    if row["text"] == han + word:
                        assert row["consume_end"] == len(raw), (raw, row)
                        for k in (1, 3, 20):
                            counts[kind, k] += rank <= k
                        break
    finally:
        host.send("destroy", {})
    print(publications, "publications checked; final-key ranks:")
    for kind in ("brand", "prefix", "acronym", "adjacent"):
        print(kind, "Top1/3/20:", *(counts[kind, k] for k in (1, 3, 20)), "of", counts[kind, "total"])


if __name__ == "__main__":
    main()
