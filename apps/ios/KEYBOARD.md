# OpenLess iOS 键盘来源、禁区与稳定性说明

> [键面](Packages/OpenLessShared/Sources/OpenLessShared/KeyboardLayout.swift)和[触控几何](Packages/OpenLessShared/Sources/OpenLessShared/KeyboardLayoutGeometry.swift)由键盘扩展与设置预览共用。颜色、连删节奏与光标逻辑见[`SharedKeyboardModels.swift`](PlatformShared/SharedKeyboardModels.swift)、[`GiellaKeyboardView.swift`](Keyboard/DictusEngine/GiellaKeyboardView.swift)、[`TrackpadCursor.swift`](Keyboard/DictusEngine/TrackpadCursor.swift)。本文仅保留上游 provenance、不可从代码推导的设计决策与 P0 崩溃复盘。

## 1. 上游开源项目与基线

| 角色 | 项目 | 维护方 | 仓库 / 协议 | 固定基线 |
| :--- | :--- | :--- | :--- | :--- |
| 键面 UI 与交互基座 | **Dictus iOS** | PIVI Solutions | `https://github.com/getdictus/dictus-ios`（MIT） | `Keyboard/DictusEngine/`、`PlatformShared/SharedKeyboardModels.swift`、`OpenLessShared/KeyboardLayout.swift` |
| UIKit 键面渲染与触摸引擎 | **Giella Keyboard iOS** | Giellatekno / Divvun (UiT) | `https://github.com/giellalt/giellakbd-ios`（Apache-2.0 / MIT） | `GiellaKeyboardView.swift`、`KeyOverlayView`、`LongPressController` |
| 空格触控板光标算法 | **Hex** | anomalyco | `https://github.com/anomalyco/hex`（MIT） | `TrackpadCursor.swift` |
| 中文拼音输入法引擎 | **Rime (`librime` + `rime-pinyin-simp`)** | Rime 社区 | `https://github.com/rime/librime`（BSD-3-Clause） | `librime`: `1c23358157934bd6e6d6981f0c0164f05393b497`；`rime-pinyin-simp`: `0c6861ef7420ee780270ca6d993d18d4101049d0`；Boost 1.85.0 |
| 中文拼音词库 | **雾凇拼音 (`rime-ice`)** | iDvel | `https://github.com/iDvel/rime-ice`（GPL-3.0-only） | `da1fbe602e38f26db846fa10120ee64c2b0324c0`（208,757 词条） |
| 英文纠错与二元联想 | **SymSpell** | Wolf Garbe | `https://github.com/wolfgarbe/SymSpell`（MIT） | `c239062ae02961df18ab7da1671d01b4388204e0`（`Resources/Prediction/lexicon.sqlite3`，校验见 `manifest.json`） |
| 后台 PiP 保活参考 | **GlobalRefresh-PiP** | Yoroin | `https://github.com/Yoroin/GlobalRefresh-PiP`（MIT） | 仅非 AppStore 构建启用（`#if !OPENLESS_APPSTORE`）；AppStore 二进制禁止私有符号（由 `scripts/validate-product.py` 扫描 Mach-O 强制验证） |

## 2. 永久禁止：`KeyboardKit`

- **为何永久剔除**：早期原型曾使用 `KeyboardKit`，因纯 SwiftUI 按键树在 iOS 键盘扩展内存在**触摸延迟、内存开销过高**（在 50–70 MB JetSam 内存红线下极易触发闪退）以及**与原生 iOS 26 键面实测几何偏差**，已彻底移除。
- **自动化门禁**：[`scripts/validate-project.py`](scripts/validate-project.py) 强制禁止 `project.yml` 重新引入 `KeyboardKit`，同时禁止扩展代码调用 `AVAudioEngine` / `URLSession` / `UIApplication.shared`。
- **架构路线**：统一采用 **Dictus iOS（纯 UIKit 键面 + 52pt 固定高度顶栏 / SwiftUI 覆层）**。

## 3. 硬件红线与 P0 回归教训

1. **JetSam 50–70 MB 扩展内存红线**：加载 Rime 词典 + SQLite 预测 + 视图后剩余预算极紧。禁止在扩展内无界缓存 PCM，必须在 `viewWillDisappear` / `didReceiveMemoryWarning` 立即销毁 `WKWebView`；每次语音改动须通过 10+ 轮连续录/停/识/插压测（见 `AppTests/EndToEndVoiceAndSenseVoiceTests.swift`）与真机/模拟器内存峰值观察。
2. **事务化插入**：语音会话必须绑定 `sessionID` + `InputTarget`，插入前认领并校验目标未变更，插入后立即 ACK（见 `OpenLessSharedTests/MailboxTransactionTests.swift`）。
3. **覆层触摸劫持**：空闲/隐藏态覆层必须卸载或设置 `allowsHitTesting(false)` / `isUserInteractionEnabled = false`，不得在 `GiellaKeyboardView` 之上叠加拦截触摸的透明 SwiftUI 手势层。
4. **候选词防折行与滑动防误触**：候选单元须保持 `fixedSize(horizontal: true, vertical: false)`，避免紧凑宽度下被压成省略号或横向滑动时误触上屏。
5. **非仅靠静态检查交付**：涉及键面、Rime、剪贴板或语音录插的改动须在真实模拟器/真机安装拉起键盘并完成端到端录停插核对。

## 4. 历史算法只读参考

如需回查旧构建脚本或算法基线，可用只读 `git show` 查阅重构前基线 `1f3418ae` 与清理前快照 `3c61552c`（切勿整块复制旧 UI 或状态机）。
