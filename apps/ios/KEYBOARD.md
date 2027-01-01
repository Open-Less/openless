# OpenLess iOS 键盘来源

| 角色 | 项目 | 维护方 | 仓库 / 协议 | 固定基线 |
| :--- | :--- | :--- | :--- | :--- |
| 键面 UI 与交互基座 | **Dictus iOS** | PIVI Solutions | `https://github.com/getdictus/dictus-ios`（MIT） | `Keyboard/DictusEngine/`、`PlatformShared/SharedKeyboardModels.swift`、`OpenLessShared/KeyboardLayout.swift` |
| UIKit 键面渲染与触摸引擎 | **Giella Keyboard iOS** | Giellatekno / Divvun (UiT) | `https://github.com/giellalt/giellakbd-ios`（Apache-2.0 / MIT） | `GiellaKeyboardView.swift`、`KeyOverlayView`、`LongPressController` |
| 空格触控板光标算法 | **Hex** | anomalyco | `https://github.com/anomalyco/hex`（MIT） | `TrackpadCursor.swift` |
| 中文拼音输入法引擎 | **Rime (`librime` + `rime-pinyin-simp`)** | Rime 社区 | `https://github.com/rime/librime`（BSD-3-Clause） | `librime`: `1c23358157934bd6e6d6981f0c0164f05393b497`；`rime-pinyin-simp`: `0c6861ef7420ee780270ca6d993d18d4101049d0`；Boost 1.85.0 |
| 中文拼音词库 | **雾凇拼音 (`rime-ice`)** | iDvel | `https://github.com/iDvel/rime-ice`（GPL-3.0-only） | `da1fbe602e38f26db846fa10120ee64c2b0324c0`（208,757 词条） |
| 英文纠错与二元联想 | **SymSpell** | Wolf Garbe | `https://github.com/wolfgarbe/SymSpell`（MIT） | `c239062ae02961df18ab7da1671d01b4388204e0`（`Resources/Prediction/lexicon.sqlite3`，校验见 `manifest.json`） |
| 后台 PiP 保活参考 | **GlobalRefresh-PiP** | Yoroin | `https://github.com/Yoroin/GlobalRefresh-PiP`（MIT） | 仅非 AppStore 构建启用（`#if !OPENLESS_APPSTORE`）；AppStore 二进制禁止私有符号（由 `scripts/validate-product.py` 扫描 Mach-O 强制验证） |
