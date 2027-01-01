# OpenLess iOS 外部物料与对应厂商清单

| 物料 / 模块 | 选型方案 | 对应厂商 / 维护方 | 仓库地址 | 开源协议 |
| :--- | :--- | :--- | :--- | :--- |
| 键盘 UI 与键面交互引擎 | Dictus iOS（含上游 Giella Keyboard iOS、Hex 触控板算法） | PIVI Solutions（上游：Giellatekno / UiT、anomalyco） | `https://github.com/getdictus/dictus-ios`<br>`https://github.com/giellalt/giellakbd-ios`<br>`https://github.com/anomalyco/hex` | MIT / Apache-2.0（Giella） |
| 后台 PiP 保活参考 | GlobalRefresh-PiP（仅非 AppStore 构建启用） | Yoroin | `https://github.com/Yoroin/GlobalRefresh-PiP` | MIT（见 `Resources/Licenses/GlobalRefresh-PiP-NOTICE.txt`） |
| 中文拼音输入法引擎及 C++ 依赖 | Rime（`librime`、`rime-pinyin-simp`、Boost、leveldb、marisa-trie、opencc、yaml-cpp） | Rime Input Method Engine 等上游社区 | `https://github.com/rime/librime`<br>`https://github.com/rime/rime-pinyin-simp` | BSD-3-Clause / Boost / MIT / Apache-2.0（见 `Resources/Licenses/`） |
| 中文离线拼音词库 | 雾凇拼音 (`rime-ice`) | iDvel | `https://github.com/iDvel/rime-ice` | GPL-3.0-only |
| 英文离线拼写与联想词典 | SymSpell | Wolf Garbe | `https://github.com/wolfgarbe/SymSpell` | MIT |
| 本地离线语音识别（iOS 17+ ANE / iOS 16 ONNX） | SenseVoice CoreML (`sensevoice-small-coreml`) / `sherpa-onnx` + `onnxruntime-libs` | FluidInference / FunAudioLLM / k2-fsa / Microsoft | `https://huggingface.co/FluidInference/sensevoice-small-coreml`<br>`https://github.com/k2-fsa/sherpa-onnx`<br>`https://github.com/csukuangfj/onnxruntime-libs` | MIT / Apache-2.0 |
