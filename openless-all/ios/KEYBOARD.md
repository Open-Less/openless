# OpenLess iOS 键盘来源说明与重写开发规范

> 本文档是 `openless-all/ios/` 清空重建后留给后续 AI 与开发者的**唯一键盘权威规格书**。  
> 它同时回答两个核心问题：
> 1. **我们之前的键盘用的是哪家的开源项目、上游厂商与参考资料是什么？**
> 2. **从零重写 OpenLess iOS 键盘时，必须写什么、怎么写、哪些必须保持一致、哪些前版交互雷区必须彻底避开？**

---

## 1. 键盘来源、上游厂商与参考资料

OpenLess iOS 键盘与之前版本保持一致的技术选型为：**以 Dictus iOS 为核心键盘 UI 与交互基座，搭配 Rime（librime + 雾凇拼音）做中文拼音引擎，搭配 SymSpell 做英文纠错与二元预测**，在其上构建 OpenLess 自己的语音/风格/翻译/剪贴板能力。

### 1.1 上游开源项目与厂商/维护者清单

| 角色 | 项目名称 | 厂商 / 作者 / 维护组织 | 权威仓库与参考资料 | 开源协议 | 历史验证基线（可复现） | 在 OpenLess 键盘中的职责 |
| :--- | :--- | :--- | :--- | :--- | :--- | :--- |
| **键盘 UI、键面几何、按键弹窗与语音覆层（核心基座）** | **Dictus iOS** | **PIVI Solutions** | `https://github.com/getdictus/dictus-ios` | MIT License | 直接源码移植（原 `Keyboard/DictusEngine/` 与 `PlatformShared/SharedKeyboardModels.swift`） | 整套贴近 Apple iOS 26 原生键盘比例的视觉体系、实测键面几何（`KeyPlaneGeometry`）、按键圆角与明暗主题、52pt 顶栏、56×36pt 蓝色麦克风胶囊、30 柱 `CADisplayLink` 实时波形与录音覆盖层。**我们的键盘 UI 与基础键面架构就是采用 Dictus iOS，重写须与其保持一致。** |
| **Dictus 上游 #1：UIKit 键面渲染与触摸引擎** | **Giella Keyboard iOS** | **Giellatekno / Divvun（UiT 挪威北极大学）** | `https://github.com/giellalt/giellakbd-ios` | 随 Dictus 移植（上游 Apache-2.0 / MIT） | 通过 Dictus `DictusKeyboard/Vendored/` 引入 | 基于 UIKit `UICollectionView` 的高性能键盘视图（`GiellaKeyboardView`）、原生 `UITouch` 直连按键追踪、气泡放大弹层（`KeyOverlayView`）与长按多字符候选控制器（`LongPressController`）。 |
| **Dictus 上游 #2：空格键触控板光标算法** | **Hex** | **anomalyco** | `https://github.com/anomalyco/hex` | MIT License | 通过 Dictus `DictusCore/TrackpadCursor.swift` 引入 | 长按空格键进入触控板光标模式后的速度采样、非线性增益曲线与贴边自动连续滚动算法。 |
| **中文拼音输入法引擎** | **Rime (`librime`)** | **Rime Input Method Engine（中州韻輸入法引擎社区）** | `https://github.com/rime/librime`<br>方案骨架：`https://github.com/rime/rime-pinyin-simp` | BSD-3-Clause | `librime`: `1c23358157934bd6e6d6981f0c0164f05393b497`<br>`rime-pinyin-simp`: `0c6861ef7420ee780270ca6d993d18d4101049d0` | 离线中文全拼/简拼解析、整句组词、候选分页与个人词库热部署。静态链接为 `libOpenLessRime.a`，依赖子库 `marisa-trie`、`yaml-cpp`、`leveldb`、`opencc` 与 `Boost 1.85.0`。 |
| **中文拼音词库** | **雾凇拼音 (`rime-ice`)** | **iDvel** | `https://github.com/iDvel/rime-ice` | GPL-3.0-only | `da1fbe602e38f26db846fa10120ee64c2b0324c0` | 离线抽取 `cn_dicts/8105.dict.yaml` 全部常用字 + `cn_dicts/base.dict.yaml` 词频前 200,000 词条（合计 208,757 条）编译为移动端轻量词库。 |
| **英文纠错与上下文二元联想** | **SymSpell** | **Wolf Garbe** | `https://github.com/wolfgarbe/SymSpell` | MIT License | `c239062ae02961df18ab7da1671d01b4388204e0` | 离线抽取 `frequency_dictionary_en_82_765.txt` 与 `frequency_bigramdictionary_en_243_342.txt`，连同 `rime-ice` 中文续写表一起构建为只读 SQLite 词典 `lexicon.sqlite3`（82,833 英文词 + 115,314 英文二元词组 + 178,855 中文续写，约 15.15 MB）。 |
| **宿主回跳与 PiP 保活背景参考（仅用于主 App 语音协同）** | **GlobalRefresh-PiP** / **VivaDicta** | **CaiWanFeng / Yoroin**（GlobalRefresh-PiP） | `https://github.com/CaiWanFeng/PiP`<br>`https://github.com/Yoroin/GlobalRefresh-PiP` | 需保留原作者与维护者署名 | `1b62341c1d62308962fb3656192d6783631aa00c` | 仅作背景参考：研究系统语音采集与从主 App 返回原宿主 App 的交互路径；**禁止**使用私有 KVC（如 `controlsStyle`）等脆弱 hack。 |

### 1.2 历史已弃用项目（禁止重新引入）

- **KeyboardKit**（作者：Daniel Saidi，`https://github.com/KeyboardKit/KeyboardKit`，MIT）：
  - OpenLess 最早期原型曾引入过 `KeyboardKit`，但已在后续迭代中**彻底删除**（并加过构建校验禁止依赖回流）。
  - 放弃原因：纯 SwiftUI 按键树在键盘扩展中存在触摸延迟、内存开销高、与 iOS 26 原生键面实测几何偏差等问题。
  - **硬性约束**：重写时**不要**重新引入 `KeyboardKit`，统一采用 **Dictus iOS（UIKit 键面 + SwiftUI 顶栏/覆盖层）** 架构。

---

## 2. 给后续 AI 的重写蓝图：这个键盘要写什么、怎么写

### 2.1 总体架构分层

```mermaid
flowchart TB
  KVC["KeyboardViewController\n(UIInputViewController 唯一生命周期总控)"]

  subgraph UIKitPlane["键面层 — 必须纯 UIKit (对标 Dictus / Giella)"]
    GV["KeyPlaneView (UICollectionView / 直接 UITouch)"]
    KV["KeyCell & KeyPopupOverlay (按键 / 气泡放大 / 长按变体)"]
    TC["TrackpadCursor (空格触控板光标，对标 anomalyco/hex)"]
  end

  subgraph ChromeLayer["顶栏与状态覆层 — 52pt 固定高度 + 非侵入式状态切换"]
    TB["ToolbarView (剪贴板 / 候选词条 / 风格与翻译胶囊 / 麦克风胶囊)"]
    REC["RecordingOverlay (取消 × / 30 柱实时波形 / 计时 / 确认 ✓)"]
    CLIP["ClipboardPanel (本地剪贴板历史 / 搜索 / 预览)"]
    ARC["TranslationArcView (长按弧形翻译目标语言选择器)"]
  end

  subgraph EngineLayer["离线输入与预测层 (零网络依赖)"]
    RIME["RimeSession (ObjC++ -> libOpenLessRime.a + rime-ice)"]
    PRED["PredictionEngine (只读 SQLite: SymSpell + rime-ice)"]
    LEX["UILexiconBridge (系统通讯录/文本替换，仅内存)"]
  end

  subgraph VoiceIPC["语音与宿主协同层 (严格控内存 & 事务化插入)"]
    CAP["AudioCapture / HostIPC (App Group Mailbox + 事务认领)"]
  end

  KVC --> UIKitPlane
  KVC --> ChromeLayer
  KVC --> EngineLayer
  KVC --> VoiceIPC
```

### 2.2 必须与之前键盘保持一致的视觉与几何参数（Dictus iOS 26 实测基准）

1. **键面高度与网格尺寸（`KeyPlaneGeometry`）**
   - 4 行主键盘，左右对称，键距 `keyGap = 6pt`，水平内边距 `sideInset = 6.5pt`（小屏横屏 `72pt`，标准/大屏横屏 `4pt`）：
     - Small Portrait（长边 `< 700pt`）：`keyHeight = 42`, `rowPitch = 54`, `bottomInset = 4` → 总高 `216pt`
     - Standard Portrait（`700 <= 长边 < 900pt`，含 iPhone 18 Pro）：`keyHeight = 43`, `rowPitch = 54`, `bottomInset = 3` → 总高 `216pt`
     - Large Portrait（长边 `>= 900pt`，Pro Max）：`keyHeight = 45`, `rowPitch = 56`, `bottomInset = 5.5` → 总高 `224pt`
     - Landscape：Small `170pt`，Standard/Large `175pt`
     - iPad：Portrait `318pt`，Landscape `398pt`
   - 顶栏高度：固定 **`52pt`**（不随候选词有无而跳动整体键盘高度）。
   - 用户自定义高度缩放：由 `KeyboardSizing` 合法区间缩放后取整。

2. **主题色板与圆角（兼容 iOS 26 Liquid Glass 与旧系统降级）**
   - 按键圆角：iOS 26+ 为 **`10pt`**（旧系统 `5pt`），弹窗圆角 **`12pt`**。
   - 浅色模式：常规键 `#FFFFFF`、iOS 26 功能键 `#FFFFFF`（旧系统 `rgb(171,177,186)`）、按下态 `rgb(231,232,236)`、长按选中蓝 `rgb(0,136,255)`、文字 `#000000`。
   - 深色模式：iOS 26 常规/功能键 `rgb(61,61,61)`、弹层 `rgb(83,83,83)`、按下态 `rgb(38,38,38)`、长按选中蓝 `rgb(0,145,255)`、文字 `#FFFFFF`。
   - 品牌与语音色（Dictus 语义色）：
     - 语音主蓝 `#3D7EFF`、高亮蓝 `#6BA3FF`、渐变 `#6BA3FF -> #2563EB`
     - 录音红 `#EF4444`、确认绿 `#22C55E`
   - 玻璃胶囊：iOS 26+ 使用 `.glassEffect(.regular, in: Capsule())`，低版本降级 `.regularMaterial`。

3. **4 页键位与底行动态排布**
   - **页面**：`normal`（小写 QWERTY）、`shifted` / `capslock`（大写 QWERTY）、`symbols1`（数字 + 常用标点，中英文区分全角/半角标点）、`symbols2`（进阶符号，中英文区分 `【】《》—·` 与 `[]<>•`）。
   - **行比例**：
     - 第 1 行：10 键（等宽 `1.0`）
     - 第 2 行：`0.5` spacer + 9 键 + `0.5` spacer
     - 第 3 行：`1.5` Shift（或 `#+=` / `123`） + 7 字母键（或 5 × `1.4` 标点键） + `1.5` Backspace
     - 第 4 行（总宽 `10.0`）：根据 `needsGlobe`（无刘海/非 Face ID 设备显示地球键，Face ID 设备由系统底部自带地球键）与 `voiceButtonPlacement`（顶栏胶囊 / 右下角独立语音键 / 空格长按）动态分配：
       - 无底行麦克风、无地球：`123 (1.25)` + `中/EN (1.25)` + `space (5.0)` + `return (2.5)`
       - 无底行麦克风、有地球：`123 (1.15)` + `🌐 (1.05)` + `中/EN (1.15)` + `space (4.45)` + `return (2.2)`
       - 有底行麦克风、无地球：`123 (1.25)` + `中/EN (1.15)` + `space (3.9)` + `🎤 (1.5)` + `return (2.2)`
       - 有底行麦克风、有地球：`123 (1.15)` + `🌐 (1.0)` + `中/EN (1.05)` + `space (3.5)` + `🎤 (1.35)` + `return (1.95)`
   - **长按变体**：支持拉丁重音字母（`a/e/i/o/u/c/n/s/y/z`）及 `- / $ ¥ & " ' ? ! . , 0` 常用符号变体。

### 2.3 必须实现的交互与业务功能清单

1. **核心按键交互（UIKit 直连 `UITouch`）**
   - **触下即触发**（降低体感延迟）：`shift`、`backspace`、`symbols`、`shiftSymbols`。
   - **抬起触发**（支持滑离取消与长按变体）：普通字符、空格、回车、切语言、语音键。
   - **Shift 状态机**：单击切单字大写、双击锁定 CapsLock、输入字符后自动回落小写、句首自动大写（英文模式下）。
   - **Backspace 连删**：按住 `0.5s` 开始以 `0.1s` 间隔连删，连续删满 `20` 个字符后切换为 `0.35s` 整词删除模式。
   - **空格键双职责无冲突**：
     - 当未启用“长按空格录音”时：按住 `0.35s`（移动容差 `10pt`）进入 `TrackpadCursor` 触控板光标模式，按速度曲线（`maxGain = 4`）移动光标，贴边 `40pt` 内按 `0.1s` 节拍连续滚动。
     - 当启用“长按空格录音”时：长按空格直接触发按住说话（上滑取消），明确禁止与触控板光标手势同时竞争。
   - **按键音效与触感**：通过 `UIInputViewAudioFeedback`（`enableInputClicksWhenVisible = true`）配合 `UIDevice.current.playInputClick()`，严格遵循系统静音与用户开关。
   - **Globe 键**：绑定 `UIInputViewController.handleInputModeList(from:with:)` 完整支持轻点切换与长按弹出系统输入法列表。
   - **回车键动态外观**：根据 `textDocumentProxy.returnKeyType` 与 `hasText` 同步显示搜索/发送/前往/换行蓝色高亮（注意兼容微信等宿主语音插字后 `hasText` 滞后问题）。

2. **中文拼音与英文预测（纯离线、零网络）**
   - **中文**：`RimeSession` 严格只在主线程调用；`default.yaml` 配置 `pinyin_simp`、`page_size: 30`；支持用户词典增量同步（App Group 快照变更时异步/延迟重部署，不阻塞首帧出键）。
   - **英文**：离线 SQLite `lexicon.sqlite3` 查词 + 二元上下文联想 + 常见缩写规范化（如 `im -> I'm`、`dont -> don't`）+ `UILexicon` 内存补充词条（上限 2048 条，绝不写入磁盘）。
   - **候选词栏**：输入拼音或英文前缀时，52pt 顶栏切为单行水平候选条 + 右侧展开箭头（展开多行网格候选抽屉）；单个候选词**禁止折行或被压成省略号**，横向滚动流畅，滑动手势绝不能误触上屏。

3. **顶栏工具条、剪贴板与翻译**
   - **空闲顶栏（52pt）**：左侧剪贴板图标（仅 `hasFullAccess` 且非密码/验证码框显示）+ 语音插入后的“撤销”胶囊/状态提示；右侧风格与翻译模式菜单胶囊 + 56×36pt 蓝色麦克风胶囊（仅当语音入口设在顶栏时显示）。
   - **语音麦克风胶囊**：同时支持**单击切换录音**与**长按松手完成 / 上滑取消**，有清晰的按压弹簧反馈与状态颜色切换。
   - **剪贴板面板**：展示本地 App Group 剪贴板历史，支持点击插入、长按/进入预览、单条删除、清空确认，以及点击搜索框后在面板下方直接用当前键盘键入关键词检索。
   - **翻译目标选择**：支持快速切换已配置的翻译目标语言（支持分页与明确取消区域），切换后即时反映在顶栏模式胶囊中。

4. **语音录音、识别与文本插入（最关键的稳定性边界）**
   - **录音覆盖层**：显示左侧 `×`（56×36 玻璃胶囊）、中间 30 柱 `CADisplayLink` 实时电平波形 + 等宽计时器 `MM:SS` + 状态文案、右侧 `✓`（56×36 绿色图标玻璃胶囊）。
   - **语音通道与扩展内存红线**：
     - iOS 键盘扩展的硬性 JetSam 内存上限通常在 **50–70 MB** 左右；加载 Rime 词典 + SQLite 联想 + SwiftUI 视图后剩余预算极紧。
     - **严禁**在扩展内无界缓存 PCM 音频、严禁常驻重型 `WKWebView` 进程且未在 `viewWillDisappear` / `didReceiveMemoryWarning` 立即释放。
     - 键盘扩展内所有音频采集、分片写入与 IPC 通信必须经过 **真机与模拟器内存峰值实测（Memory Footprint 监控）**，确认从开始录音 -> 持续录制 -> 点击 `✓` 识别 -> 润色/翻译 -> 文本上屏 -> 再次录音循环 10 次以上零 OOM、零闪退。
   - **事务化插入契约**：
     - 每次语音会话绑定唯一 `sessionID` 与输入框锚点（`InputTarget`）；插入前先认领并核对当前输入框是否变化，插入后立即 ACK，杜绝重复上屏或切走输入框后的误插。

---

## 3. 前版键盘暴露的交互与崩溃雷区（重写时必须逐项根除）

前版键盘已被实测证实在以下方面存在严重问题，重写时必须作为 P0 验收项逐一消灭：

1. **点击 `✓` 后“正在识别语音”直接闪退回苹果官方键盘**
   - **现象**：录音阶段正常，点击完成 `✓` 后提示“正在识别语音”，随后整个键盘扩展进程崩溃，系统切回自带键盘。
   - **根因方向**：键盘扩展内叠加 Rime + `WKWebView` 录音 + 停止排空写文件 + IPC 通知/冷拉起宿主的瞬间峰值内存超限（JetSam）或主线程/跨进程状态竞态异常。
   - **重写要求**：先确定极简、低内存、单职责的语音采集与宿主交接协议，**必须用 Xcode / Simulator 实际录、停、识、插全链路跑通并监测内存峰值**，不得纸上谈兵。
2. **浮层与菜单手势冲突 / 触摸劫持**
   - **现象**：工具栏菜单、剪贴板入口、候选词条与底层 `GiellaKeyboardView` 之间反复出现点击失效、动画卡死、未展开透明层拦截底层点击等问题。
   - **重写要求**：严格落实正交层级分离；隐藏/空闲态覆层必须卸载或禁用命中测试（`allowsHitTesting(false)` / `isUserInteractionEnabled = false`），禁止把 SwiftUI 复杂手势叠在 UIKit 键面之上。
3. **候选词条排版与滑动误触**
   - **现象**：候选词在紧凑宽度下出现折行压缩，或横向滚动候选词时误触发点击上屏。
   - **重写要求**：候选单元使用固有宽度 + `fixedSize(horizontal: true, vertical: false)`，滚动容器与点击判定清晰分离。
4. **“只靠静态检查和云端编译，未在模拟器上跑过就交付”**
   - **重写铁律**：每个阶段（空壳键盘出键 -> Rime 中文 -> 英文联想 -> 剪贴板/模式菜单 -> 语音录音识别全链路）**必须在本机 `iPhone 18 Pro`（iOS 27.2，兼容 iOS 26 API）模拟器中实际安装、打开输入框拉起键盘、逐项交互截图核对并确认零崩溃后，才能进入下一阶段**。

---

## 4. Git 历史参考索引（如需查阅旧实现算法）

旧代码已从工作树彻底清除，但所有历史实现仍完整保存在 Git 历史中。后续 AI 如需参考**纯算法或构建脚本**（例如 `build-rime.sh` 的交叉编译参数、`build-predictions.py` 的词典哈希与 SQLite 建表、`OLRimeSession.mm` 的 Rime API 调用、`TrackpadCursor.swift` 的数学公式），请使用只读命令按需查阅，切勿整块复制旧 UI 或旧状态机：

- **本轮重构前的旧基线提交**：`1f3418ae`（`docs(design): add iOS architecture cleanup plan, dataflow diagram, and frontend/backend PRDs`）
- **清理前的最后快照提交**：`3c61552c`（`fix(ios-ui): mark heroSlide illustration @escaping and restore .aoci baseline`）

常用只读查阅示例：

```bash
# 查看 Rime 静态库与词典构建脚本
git show 1f3418ae:openless-all/ios/scripts/bootstrap.sh
git show 1f3418ae:openless-all/ios/scripts/build-rime.sh
git show 1f3418ae:openless-all/ios/scripts/build-predictions.py

# 查看 Rime ObjC++ 封装与 Dictus 键位/触控板参考实现
git show 1f3418ae:openless-all/ios/RimeBridge/OLRimeSession.mm
git show 1f3418ae:openless-all/ios/PlatformShared/SharedKeyboardModels.swift
git show 1f3418ae:openless-all/ios/Keyboard/DictusEngine/TrackpadCursor.swift
```
