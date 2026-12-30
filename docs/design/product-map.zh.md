# OpenLess 页面与功能清单

基于 2.0.5-Beta.5 工作区源码（06001870 及本地改动）。按用户可见操作归类，相同界面只展开一次。平台条件、迁移状态和未确认入口在对应条目中说明。未经各平台实机逐项验证。

[用交互地图浏览](product-map.zh.html) · [桌面端](#desktop) · [设置](#settings) · [窗口与浮层](#surfaces) · [iOS 与键盘](#ios) · [迁移中的端](#migration) · [跨页任务](#journeys) · [设计 Token 与组件](#tokens) · [完整目录](#index)

<a id="home"></a>

## 桌面端页面速查

主窗口 12 个路由包括 9 个编号入口、设置、用量和引导。风格与工具是折叠分组。按 ⌘ / Ctrl ＋数字直达对应入口。

| 入口 | 页面 | 主要功能 |
| --- | --- | --- |
| 首次或重开 | [入门引导](#guide) | 欢迎、权限、选择方式、配置层、快捷键、三段教程、完成与退出 |
| 侧栏 1 | [概览](#overview) | 今日概览、服务入口、活动趋势、最近识别、年度热力图、应用排行 |
| 侧栏 2 | [历史](#history) | 搜索、原文与结果、回放、导出、重转录、重新润色、修正学习、删除与清空 |
| 侧栏 3 | [词典](#vocab) | 词库管理、添加、预设、编辑、搜索、筛选、导入、多选与删除 |
| 风格 4 | [润色模式](#styles) | 录音与选区风格、激活、新建、编辑提示词、导入导出、图标、删除 |
| 风格 5 | [风格市场](#market) | 搜索、预览、点赞、安装、下载、上传、审核、更新、撤回 |
| 风格 6 | [自动风格](#routing) | 已有映射、搜索添加、应用成员页、清理应用记录 |
| 工具 7 | [纠正规则](#rules) | 字面、数字通配、正则、启停、自动收集与删除 |
| 工具 8 | [翻译](#translate) | 多选工作语言、目标语言、继承风格、翻译触发条件 |
| 工具 9 | [速记](#notes) | 独立录音、搜索、回放、导出、重处理、应用新版本、保存目录 |
| 侧栏底部 | [设置](#settings) | 8 个一级分类、搜索、通知、帮助与发布日志 |
| 侧栏底部 | [用量](#usage) | 概览、用途、服务、缓存与账本清除 |

### 设置速查

目录跨平台合计 8 个分类、21 个子入口。按构建目录计，macOS 有 19 个子入口，Windows 和 Linux 各 20 个。具体页签还会因所选管线与设备能力变化。

| 一级分类 | 子入口与主要功能 |
| --- | --- |
| [通用](#general) | [麦克风与录音](#mic) · [录音翻译](#shift) · [录音胶囊](#capsulestyle) · [文字插入](#insert) · [手机与远程输入](#phone) |
| [快捷键](#shortcuts) | 可录制命令、跳过自动风格、风格直达、录制弹窗、只读与失败 |
| [AI 与模型](#services) | [LLM 模型（润色）](#llm) · [ASR 语音（转写）](#asr) · [多模态模型](#omni) · [DeepSeek 大统一](#deepseek) · [添加与编辑渠道](#channel) · [ChatGPT 与 Codex 登录](#account) · [模型设置](#models) · [网络](#network) |
| [云服务](#cloud) | [设置保险库](#vault) · [可信设备与同步冲突](#devices) · [本地恢复](#recovery) · [GitHub 与扩展市场](#github) |
| [外观与语言](#appearance) | 主题、滚动条、概览内容、字体系列、界面大小、阅读宽度、界面语言 |
| [权限与数据](#privacy) | 麦克风、快捷键与辅助功能、Windows、Linux、网络、历史保留天数、历史条数上限、对话上下文窗口 |
| [高级功能](#advanced) | [实验性本地语音模型](#macmodels) · [感知](#context) · [听写素材](#materials) · [语音增强与播放抑制](#audio) · [智能麦克风](#smart) · [文字插入](#live) · [润色策略](#policy) · [Web Search](#web) · [启动诊断](#startup) · [调试工具](#debug) |
| [关于与更新](#about) | 资源、版本渠道、安装更新 |

<a id="index"></a>

## 完整目录

- [桌面端](#desktop)
  - [入门引导](#guide)
  - [概览](#overview)
  - [历史](#history)
    - [记录详情与录音操作](#record)
    - [修正并学习](#learn)
  - [词典](#vocab)
    - [批量导入](#import)
  - [风格](#style)
    - [润色模式](#styles)
    - [风格编辑器](#editor)
    - [风格市场](#market)
    - [市场详情](#marketdetail)
    - [自动风格](#routing)
  - [工具](#tools)
    - [纠正规则](#rules)
    - [翻译](#translate)
    - [速记](#notes)
  - [用量](#usage)
- [设置](#settings)
  - [通用](#general)
    - [麦克风与录音](#mic)
    - [录音翻译](#shift)
    - [录音胶囊](#capsulestyle)
    - [文字插入](#insert)
    - [手机与远程输入](#phone)
  - [快捷键](#shortcuts)
  - [AI 与模型](#services)
    - [LLM 模型（润色）](#llm)
    - [ASR 语音（转写）](#asr)
    - [多模态模型](#omni)
    - [DeepSeek 大统一](#deepseek)
    - [添加与编辑渠道](#channel)
    - [ChatGPT 与 Codex 登录](#account)
    - [模型设置](#models)
    - [网络](#network)
  - [云服务](#cloud)
    - [设置保险库](#vault)
    - [可信设备与同步冲突](#devices)
    - [本地恢复](#recovery)
    - [GitHub 与扩展市场](#github)
  - [外观与语言](#appearance)
  - [权限与数据](#privacy)
  - [高级功能](#advanced)
    - [实验性本地语音模型](#macmodels)（Beta）
    - [感知](#context)（Beta）
    - [听写素材](#materials)（Beta）
    - [语音增强与播放抑制](#audio)（Beta）
      - [语音增强设置](#dsp)
    - [智能麦克风](#smart)（Beta）
    - [文字插入](#live)（Beta）
    - [润色策略](#policy)（Beta）
    - [Web Search](#web)
    - [启动诊断](#startup)
    - [调试工具](#debug)
  - [关于与更新](#about)
- [窗口与浮层](#surfaces)
  - [菜单栏与托盘](#tray)
  - [通知中心与即时提示](#notices)
  - [录音胶囊浮窗](#capsule)
  - [选区润色预览](#selection)
  - [OpenLess 回答](#answer)
  - [学词、回退与未存档提醒](#cards)
  - [远程输入网页](#remote)
- [iOS 与键盘](#ios)
  - [概览](#ioshome)
  - [历史与记录详情](#ioshistory)
  - [词典](#iosvocab)
    - [纠错规则](#iosrules)
  - [风格与本地详情](#iosstyles)
  - [风格市场与详情](#iosmarket)
  - [翻译目标](#iostranslate)
  - [设置](#iossettings)
    - [账户与同步](#iosaccount)
    - [语音识别](#iosvoice)
    - [键盘](#ioskeyboard)
      - [添加键盘](#iosinstall)
      - [试用键盘](#iostrial)
    - [默认打字布局](#iostyping)
    - [界面语言与外观](#iosappearance)
    - [开发者模式](#iosdev)
    - [关于与帮助](#ioshelp)
  - [键盘扩展](#keyboard)
- [迁移中的端](#migration)
  - [Android 原生主界面](#android)
  - [Android 原生辅助界面](#androidtools)
  - [鸿蒙宿主与输入法](#harmony)
- [跨页任务](#journeys)
  - [第一次把语音写入其他应用](#first)
  - [找回一条没写好的听写](#recoverflow)
  - [让某个应用始终使用指定风格](#autoflow)
  - [开启一次录音翻译](#translateflow)
  - [只改写选中的文字](#selectflow)
  - [用手机给电脑输入](#phoneflow)
  - [第一次用 iOS 键盘听写](#keyflow)
- [设计 Token 与组件](#tokens)
  - [组件库与动效调试](#gallery)
  - [iOS 与网页样式](#iostokens)
  - [重构时要一起核对的界面](#patterns)

<a id="desktop"></a>

## 桌面端

主窗口

引导与 11 个常驻导航目的地。按 ⌘ / Ctrl ＋ 1–9 依次进入概览、历史、词典、润色模式、风格市场、自动风格、纠正规则、翻译、速记。

**下级入口**　[入门引导](#guide) · [概览](#overview) · [历史](#history) · [词典](#vocab) · [风格](#style) · [工具](#tools) · [用量](#usage)

- **导航**　点品牌回概览。侧栏「风格」「工具」可折叠，底部进设置或用量，铃铛在主界面和设置都可用。
- **快捷操作**　⌘ / Ctrl ＋ U 打开用量，K 或 F 在有搜索框的页面聚焦搜索，N 在词典、风格、渠道页按当前对象新建。Esc 优先退出当前菜单、预览、弹窗或子层。
- **启动**　首次配置、权限恢复、版本教程可能先进入引导。正常启动落到概览。静默启动还要考虑菜单栏或托盘入口。

**关联**　[设置](#settings) · [窗口与浮层](#surfaces) · [用量](#usage) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/shell.rs](../../crates/desktop-ui/src/shell.rs) · [crates/desktop-ui/src/actions.rs](../../crates/desktop-ui/src/actions.rs)

<a id="guide"></a>

### 入门引导

[桌面端](#desktop) → 分步页 · Guide

启动条件触发，或从「设置 → 权限与数据」重开。最长 11 步，按平台、管线和进度裁剪。

- **欢迎**　选界面语言或跟随系统，可填称呼，开始、先去看看，或打开「从云端恢复」配置层。支持按步骤打开帮助中心。
- **权限**　检查麦克风 → 请求或打开系统设置 → 返回复查。macOS 追加辅助功能或系统与 App 保护覆盖。区分没有设备、未授权和待检查。
- **选择方式**　传统模式分开配语音识别和文字润色，多模态只配音频模型。引导里的 DeepSeek 服务预设与正式设置里的「大统一」管线要分开理解。
- **配置层**　进入识别或润色 → 选服务并填凭据 → 保存、手动验证、修改或关闭。可稍后配置。继续时检查就绪状态，缺配置会提示。
- **快捷键**　使用现有录音键，或点键帽重新录制。未分配时引导设置，Esc 取消录制。
- **三段教程**　看录音操作、选区与自动风格、素材与连续听写。视频加载失败可重试。版本教程可只显示这三步和完成页。
- **完成与退出**　上一步、继续、稍后配置、跳过或完成。完成页汇总未完成项，进入主界面。记录进度，权限恢复可跳到缺失步骤。

**关联**　[权限与数据](#privacy) · [AI 与模型](#services) · [云服务](#cloud) · [快捷键](#shortcuts) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/guide/mod.rs](../../crates/desktop-ui/src/guide/mod.rs) · [crates/desktop-ui/src/guide/stage.rs](../../crates/desktop-ui/src/guide/stage.rs) · [crates/desktop-ui/src/guide/setup.rs](../../crates/desktop-ui/src/guide/setup.rs) · [crates/desktop-ui/src/guide/video.rs](../../crates/desktop-ui/src/guide/video.rs)

<a id="overview"></a>

### 概览

[桌面端](#desktop) → 页面 · Overview

侧栏第 1 项。查看今天用了多少、最近写了什么、哪条服务还没配好。

- **今日概览**　今日字数与段数、总时长与听写次数、平均时长、累计记录。累计记录是当前本机记录量，受保留上限影响。
- **服务入口**　按管线显示识别、文字处理或多模态配置状态。悬停解释，点击直达对应服务设置。
- **活动趋势**　近 7 天 / 30 天 × 条数 / 字数 / 时长。查看逐日值和日均，区分暂无活动与加载失败。没有记录时可查看快捷键。
- **最近识别**　读摘要与元信息，直接复制，点记录定位到详情，点「全部记录」进历史。加载失败可重试。
- **年度热力图**　受「外观与语言」控制。查看今年每日听写次数、活跃天数、单日最多和日均，数据可单独加载或重试。
- **应用排行**　看语音输入次数最多的软件、应用图标和次数，展开或收起排行。与自动风格里的应用映射分开管理。

**关联**　[历史](#history) · [AI 与模型](#services) · [外观与语言](#appearance) · [快捷键](#shortcuts) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/overview.rs](../../crates/desktop-ui/src/overview.rs) · [crates/desktop-ui/src/overview/calendar.rs](../../crates/desktop-ui/src/overview/calendar.rs)

<a id="history"></a>

### 历史

[桌面端](#desktop) → 页面 · History

侧栏第 2 项，或从概览最近识别、失败提示、处理完成通知进入。

**下级入口**　[记录详情与录音操作](#record) · [修正并学习](#learn)

- **列表**　检索转写内容，看时间、摘要、类型和处理状态。宽窗左右浏览，窄窗点入详情再返回。历史与速记分别记住搜索和选中项。
- **状态**　录音中、待处理、无语音、中断、取消、识别失败、未配模型、润色失败保留原文、插入失败或未确认。失败条目可保留文字或可恢复录音。
- **找不到记录**　区分尚无记录、搜索无匹配、未选择和记录已消失。分别给出听写快捷键、清除搜索或返回列表。
- **清空确认**　仅清空普通历史，尝试删除关联录音。保留速记、累计活动和独立用量账本。已同步文本可能跨设备删除。录音中先停止。

**关联**　[记录详情与录音操作](#record) · [速记](#notes) · [权限与数据](#privacy) · [用量](#usage) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/history/mod.rs](../../crates/desktop-ui/src/history/mod.rs) · [crates/desktop-ui/src/history/audio.rs](../../crates/desktop-ui/src/history/audio.rs)

<a id="record"></a>

#### 记录详情与录音操作

[桌面端](#desktop) → [历史](#history) → 共享详情

点选一条记录，历史和速记复用详情。操作菜单随记录类型、原文、录音文件及处理状态变化。

- **内容页签**　看最终结果、不同于结果的原文、重润色版本和重新转录稿。只有原文时合并重复标签。复制当前文本，支持选择原文、全选或复制选中片段。
- **处理详情**　展开或收起识别与润色步骤，查看服务商、模型、耗时、插入结果。无可用模型时可去配置。插入未确认时先核对目标，避免重复。
- **有录音时**　录音操作 → 播放、暂停、点击进度条定位、关闭播放器，或导出录音 → 系统保存位置 → 完成后显示文件。没有可用录音时隐藏或禁用相关操作。
- **重新转录**　选有录音的条目 → 重新转录 → 等待连接与识别 → 查看转录页签、复制。可离开页面等待完成通知，失败看详情并重试。
- **重新润色**　需可用原文。选风格包 → 生成 → 对比结果版本、复制或清除结果。无可选包时去管理，超时、空结果或失败可重试。速记多一步「应用到速记」。
- **素材**　查看复制的文字或图片，删除图片需确认，删除后只留编号占位。
- **删除确认**　只删除当前记录并尝试清理音频，取消则保留。已同步文本可能连带删除，录音中的记录受保护。

**关联**　[速记](#notes) · [修正并学习](#learn) · [润色模式](#styles) · [AI 与模型](#services) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/history/detail.rs](../../crates/desktop-ui/src/history/detail.rs) · [crates/desktop-ui/src/history/audio.rs](../../crates/desktop-ui/src/history/audio.rs) · [crates/desktop-ui/src/history/feedback.rs](../../crates/desktop-ui/src/history/feedback.rs)

<a id="learn"></a>

#### 修正并学习

[桌面端](#desktop) → [历史](#history) → 条件弹窗

普通历史 → 符合学习条件的记录 → 录音操作。速记没有这个菜单项。

- **修正**　对照原结果 → 填修正后的文字 → 检查修正。可能仅记录表达反馈、无需学习，或产生候选词。
- **确认**　对候选词选「加入词库」或「忽略」，保存失败可重试。与系统在输入框中观察手改后弹出的建议卡是两个入口。

**关联**　[词典](#vocab) · [感知](#context) · [学词、回退与未存档提醒](#cards) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/history/feedback.rs](../../crates/desktop-ui/src/history/feedback.rs) · [crates/desktop-ui/src/history/detail.rs](../../crates/desktop-ui/src/history/detail.rs)

<a id="vocab"></a>

### 词典

[桌面端](#desktop) → 页面 · Vocab

侧栏第 3 项。管理名称、产品名和术语。词条给支持的识别服务和润色提供词汇提示。

**下级入口**　[批量导入](#import)

- **词库**　切换默认或自建词库。新建时输入名称和词单。自建库可改名、编辑或确认删除，删除会连带移除其中的自定义词汇。
- **查找**　按当前词库、全部 / 确认收集 / 手动添加筛选，搜索词语，查看收集数量和有命中的词频。无结果时清除搜索或筛选。
- **新增弹窗**　点添加或 ⌘ / Ctrl ＋ N → 输入词、按回车或从预设模板导入 → 检查空值 → 提示新增和跳过数。
- **单词操作**　点词卡或铅笔打开编辑框并保存。删除按钮先确认，已同步词条可能随之跨设备删除。
- **批量操作**　更多 → 选择或选择所有结果 → 点选、Shift 连选 → 底栏看数量 → 删除已选并确认，或完成 / Esc 退出。另有清理已确认收集词条的入口。

**关联**　[批量导入](#import) · [纠正规则](#rules) · [感知](#context) · [修正并学习](#learn) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/vocabulary/mod.rs](../../crates/desktop-ui/src/vocabulary/mod.rs) · [crates/desktop-ui/src/vocabulary/selection_bar.rs](../../crates/desktop-ui/src/vocabulary/selection_bar.rs) · [crates/desktop-ui/src/vocabulary/removal.rs](../../crates/desktop-ui/src/vocabulary/removal.rs)

<a id="import"></a>

#### 批量导入

[桌面端](#desktop) → [词典](#vocab) → 弹窗与文件选择器

词典 → 更多 → 批量导入，先明确目标词库。

- **粘贴**　一行一词、JSON 字符串数组或单列名单。格式不合规时保留输入并提示。
- **表格**　选 CSV / XLSX，最大 10 MB → 选工作表与列 → 可跳过表头 → 确认导入。读取失败可换文件，完成显示新增与跳过数量。

**关联**　[词典](#vocab) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/vocabulary/import.rs](../../crates/desktop-ui/src/vocabulary/import.rs) · [crates/desktop-ui/src/vocabulary/mod.rs](../../crates/desktop-ui/src/vocabulary/mod.rs)

<a id="style"></a>

### 风格

[桌面端](#desktop) → 导航分组

三件事分别是挑选本地风格、获取社区风格、按应用自动选择。

**下级入口**　[润色模式](#styles) · [风格编辑器](#editor) · [风格市场](#market) · [市场详情](#marketdetail) · [自动风格](#routing)

**关联**　[润色模式](#styles) · [风格市场](#market) · [自动风格](#routing) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/shell.rs](../../crates/desktop-ui/src/shell.rs) · [crates/desktop-ui/src/styles/mod.rs](../../crates/desktop-ui/src/styles/mod.rs)

<a id="styles"></a>

#### 润色模式

[桌面端](#desktop) → [风格](#style) → 页面 · Styles

风格 → 润色模式。分别决定「录音 / ASR」和「选区润色」当前用哪个风格。

- **模式与卡片**　录音可直接用原文，或用轻度、结构化、正式等内置及导入风格。选区用书面润色，不显示原文直出。看当前标记、来源、衍生作者、标签，展开或收起说明。
- **激活**　非当前风格可「激活」或「用于选区」。切换中避免重复提交。选区选择独立于录音风格。
- **本地管理**　新建空白包、编辑、导出 ZIP、删除并确认。内置包的编辑按钮禁用且不提供删除。删本地包不会撤回市场发布。
- **图标**　在支持的卡片上点图标 → 选不含外部资源的 SVG，最大 256 KB。可恢复默认，格式错误有提示。
- **导入**　选 ZIP → 导入中 → 成功后可立即使用，失败显示反馈。与市场安装汇入同一份本地列表。

**关联**　[风格编辑器](#editor) · [风格市场](#market) · [自动风格](#routing) · [选区润色预览](#selection) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/styles/cards.rs](../../crates/desktop-ui/src/styles/cards.rs) · [crates/desktop-ui/src/styles/files.rs](../../crates/desktop-ui/src/styles/files.rs) · [crates/desktop-ui/src/styles/mod.rs](../../crates/desktop-ui/src/styles/mod.rs)

<a id="editor"></a>

#### 风格编辑器

[桌面端](#desktop) → [风格](#style) → 编辑面板

润色模式 → 新建或编辑，或在该页按 ⌘ / Ctrl ＋ N。

- **基本信息**　名称、作者、版本、标签、描述、推荐模型、兼容版本。推荐模型仅作说明。查看来源、基础模式、更新时间和生效状态。
- **提示词**　录音 / ASR、选区书面润色、选区语音编辑 EditPlan 分别编辑。可看字符数、只读运行时附加指令与预览，留空项有回退规则。
- **效果示例**　添加示例，编辑标题、输入和输出，删除示例。示例随风格包导出。
- **保存与冲突**　保存、撤销、激活或用于选区。脏稿关闭前确认放弃，外部改动冲突时保留草稿并提示先备份再还原。
- **分发**　导出、保存并导出，或发布到市场、更新市场版本。受是否已保存及登录状态限制。

**关联**　[润色模式](#styles) · [风格市场](#market) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/styles/editor.rs](../../crates/desktop-ui/src/styles/editor.rs) · [crates/desktop-ui/src/styles/editor/view.rs](../../crates/desktop-ui/src/styles/editor/view.rs) · [crates/desktop-ui/src/styles/files.rs](../../crates/desktop-ui/src/styles/files.rs)

<a id="market"></a>

#### 风格市场

[桌面端](#desktop) → [风格](#style) → 页面 · Marketplace

风格 → 风格市场。访客可浏览，个人收藏和发布依赖 GitHub 身份。

- **列表**　按热度、最新、我赞过的、我的发布切换。按名称、描述、标签搜索。已安装有标记，自己的包显示审核中、已上架或未通过。
- **分支**　未登录提示登录。无匹配可清空搜索，无收藏可看热门，无发布可上传。加载失败可重试。
- **上传弹窗**　登录 → 选择本地可上传包 → 确认身份和内容 → 提交审核。没有可上传包则前往新建。自己的版本可更新或撤回。

**关联**　[市场详情](#marketdetail) · [GitHub 与扩展市场](#github) · [润色模式](#styles) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/styles/marketplace.rs](../../crates/desktop-ui/src/styles/marketplace.rs)

<a id="marketdetail"></a>

#### 市场详情

[桌面端](#desktop) → [风格](#style) → 预览浮层

从市场卡片展开，先显示摘要，详情加载后补齐，关闭返回原列表。

- **预览与获取**　核对作者、版本、介绍及包内容。点赞 / 取消、安装到本地或下载 ZIP。安装中防重入，成功可立即使用，失败重试。
- **管理发布**　自己的包可更新版本或确认撤回，已安装副本保留。与删除本地包的影响不同。

**关联**　[润色模式](#styles) · [风格市场](#market) · [GitHub 与扩展市场](#github) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/styles/marketplace.rs](../../crates/desktop-ui/src/styles/marketplace.rs)

<a id="routing"></a>

#### 自动风格

[桌面端](#desktop) → [风格](#style) → 页面 · Rules

风格 → 自动风格。听写按「指定应用 → 应用分类 → 当前手选」依次匹配。

- **已有映射**　查看当前默认、指定应用与分类映射。切换范围，选风格、跟随分类或恢复手选。原包不可用会标记。移除映射需确认。
- **搜索添加**　搜索应用或分类，按分类选择，展开剩余候选。没有应用可先在目标应用听写。分类目录加载失败可重试或暂用缓存。
- **应用成员页**　点分类 → 搜索其应用 → 勾选成员、查看已选数、移动到其他分类 → 返回自动风格。单独指定应用优先。
- **清理应用记录**　确认后清除从听写发现的应用记录，已有风格配置及相关应用继续保留。

**关联**　[润色模式](#styles) · [快捷键](#shortcuts) · [录音胶囊浮窗](#capsule) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/styles/routing.rs](../../crates/desktop-ui/src/styles/routing.rs)

<a id="tools"></a>

### 工具

[桌面端](#desktop) → 导航分组

纠错、跨语言输出和独立保存的语音笔记。

**下级入口**　[纠正规则](#rules) · [翻译](#translate) · [速记](#notes)

**关联**　[纠正规则](#rules) · [翻译](#translate) · [速记](#notes) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/shell.rs](../../crates/desktop-ui/src/shell.rs)

<a id="rules"></a>

#### 纠正规则

[桌面端](#desktop) → [工具](#tools) → 页面 · Corrections

工具 → 纠正规则。明确指定误识别写法如何替换，与词典提供提示的作用不同。

- **新建与编辑**　填误识别写法、目标写法 → 添加。编辑时回填表单，保存或取消。单条规则可启停。
- **匹配方式**　默认字面匹配，或用一个 {num} 占位数字。开启正则可用 $1、${name} 引用捕获组和 $$ 表示美元符。格式错误显示原因。
- **清理**　查看自动收集标记和数量，可只看自动收集、删除全部自动收集或删除单条。删除前显示目标与同步影响。

**关联**　[词典](#vocab) · [感知](#context) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/vocabulary/rules.rs](../../crates/desktop-ui/src/vocabulary/rules.rs)

<a id="translate"></a>

#### 翻译

[桌面端](#desktop) → [工具](#tools) → 页面 · Translation

工具 → 翻译。界面语言、工作语言和翻译目标分别设置。

- **工作语言**　搜索并多选日常语言，查看本地名称、显示名、勾选数和保存状态。无匹配可清除搜索。
- **目标语言**　从可搜索列表选单个目标或不启用。若目标等于唯一工作语言，按翻译键仍走普通润色。换目标或增加工作语言即可解除。
- **实际使用**　查看启用状态、继承的风格和按当前录音模式生成的操作说明。聚焦输入框 → 开始录音 → 触发翻译 → 结束 → 插入目标语言结果。

**关联**　[录音翻译](#shift) · [快捷键](#shortcuts) · [润色模式](#styles) · [录音胶囊浮窗](#capsule) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/translation.rs](../../crates/desktop-ui/src/translation.rs)

<a id="notes"></a>

#### 速记

[桌面端](#desktop) → [工具](#tools) → 页面 · QuickNote

工具 → 速记。由速记快捷键创建，单独保留音频，普通历史清空时保留。

- **记录与检索**　用速记键记下想法 → 列表搜索、选择 → 读转写、复制、回放、导出、重新转录。空列表提示速记快捷键，缺录音时操作受限。
- **专属操作**　重新润色 → 选择结果 → 应用到速记。录音操作里可设置、更改转写文件保存位置，或恢复默认目录。
- **删除边界**　可确认删除单条，录音进行中受保护。没有普通历史的清空按钮或「修正并学习」。

**关联**　[记录详情与录音操作](#record) · [快捷键](#shortcuts) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/history/mod.rs](../../crates/desktop-ui/src/history/mod.rs) · [crates/desktop-ui/src/history/detail.rs](../../crates/desktop-ui/src/history/detail.rs) · [crates/desktop-ui/src/history/audio.rs](../../crates/desktop-ui/src/history/audio.rs) · [crates/desktop-ui/src/history/feedback.rs](../../crates/desktop-ui/src/history/feedback.rs)

<a id="usage"></a>

### 用量

[桌面端](#desktop) → 页面 · Usage

侧栏底部或 ⌘ / Ctrl ＋ U。按最近 7 天或 30 天看本机服务调用，支持按用途筛选。

- **概览**　输入和输出 Token、缓存命中率、录音时长、每日记录趋势、日均和峰值。看缓存读写、样本覆盖和命中率说明。
- **用途**　全部或搜索用途，查看听写、后处理、翻译、选区、问答、速记、语音编辑、云笔记、其他等分类。分类存在不等于有同名页面。
- **服务**　按服务和模型看识别、文字处理、多模态、TTS 等用量与缓存。未报告、仅写入、分母不明、零命中、覆盖不全分别呈现。
- **清除与异常**　仅「用途」页出现清除已记录 Token，确认后清空本机账本，听写历史和累计活动保留。缺失写入显示条数，账本不可用可重试。

**关联**　[历史](#history) · [概览](#overview) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/usage.rs](../../crates/desktop-ui/src/usage.rs) · [crates/desktop-ui/assets/usage.json](../../crates/desktop-ui/assets/usage.json)

<a id="settings"></a>

## 设置

桌面 · Settings

从主侧栏底部进入，默认到通用。目录合并 macOS、Windows、Linux 的 8 个分类和 21 个子入口。AI 子入口包含页签与管线表单。

**下级入口**　[通用](#general) · [快捷键](#shortcuts) · [AI 与模型](#services) · [云服务](#cloud) · [外观与语言](#appearance) · [权限与数据](#privacy) · [高级功能](#advanced) · [关于与更新](#about)

- **查找设置**　侧栏搜索名称、上级分类、其他语言标题和关键词，支持多词。方向键在结果间循环，回车或点击进入。无结果可清空。这里搜索的是目录目标，未必能搜到每个开关。
- **侧栏外链**　底部帮助中心打开官网文档，发布日志打开 GitHub Releases。两项不计入 8 个一级分类。
- **返回逻辑**　侧栏返回直接离开设置。Esc 或内容区返回优先清搜索，再退出音频细调、渠道编辑或子页，最后回到开启设置前的页面。编辑中可能要等待保存或确认放弃。
- **保存反馈**　一般开关与选择即时写入。渠道编辑显示待保存、保存中、已保存或失败。数值输入、脚本、搜索服务等另有确认按钮。离开麦克风页停止预览，离开调试页停止探测。

**关联**　[桌面端](#desktop) · [入门引导](#guide) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/mod.rs](../../crates/desktop-ui/src/settings/mod.rs) · [crates/desktop-ui/assets/settings.json](../../crates/desktop-ui/assets/settings.json) · [crates/desktop-ui/build.rs](../../crates/desktop-ui/build.rs)

<a id="general"></a>

### 通用

[设置](#settings) → 一级分类 · `general`

按录音、翻译触发、胶囊、写入和远程设备分成五个子页。

**下级入口**　[麦克风与录音](#mic) · [录音翻译](#shift) · [录音胶囊](#capsulestyle) · [文字插入](#insert) · [手机与远程输入](#phone)

- **采集与反馈**　录音设备、按键方式、自动结束、提示音在「麦克风与录音」。录音中的屏幕反馈在「录音胶囊」。
- **文字与启动**　「文字插入」同时承载选区润色、剪贴板、开机启动和自动检查更新。远程输入另开本机服务。

**关联**　[快捷键](#shortcuts) · [高级功能](#advanced) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/general.rs](../../crates/desktop-ui/src/settings/general.rs) · [crates/desktop-ui/src/settings/mod.rs](../../crates/desktop-ui/src/settings/mod.rs)

<a id="mic"></a>

#### 麦克风与录音

[设置](#settings) → [通用](#general) → 设置子页 · `general/recording`

通用 → 麦克风与录音。录音方式决定停止条件，平台决定低延迟与唤醒选项。

- **设备与电平**　单麦 / 智能麦克风。选系统默认或具体首选设备，查看电平、当前收音、设备断开和回退。找不到设备、列表失败或权限不足时可刷新、重试或授权。macOS 可开系统麦克风模式。
- **参与设备**　智能模式勾选参与的麦克风，显示当前和上次收音设备及回退原因，可进「管理智能麦克风」。
- **录音快捷键**　点键帽录制，和快捷键页共享。方式可选切换式、按住说话、自动。自动按短按切换和长按松开区分。
- **仅切换式**　显示「按 Enter 结束录音」「静音后自动停止」。开启静音停止再选 1 / 1.5 / 2 / 3 / 4 / 5 秒。检测到说话后才计静音，一直无语音时 10 秒取消。普通 Enter 受系统权限和后端限制。
- **监听与识别**　稳定模式先录音后识别。Windows 支持低延迟待机预热，Linux 在触发时提前采集，macOS 此页不显示该开关。
- **语音唤醒**　Windows 本地 Zipformer 条件下可启用。可联动录音热键暂停或开始监听，分别启停、编辑开始与完成口令，开关超时并设 5–300 秒。Linux 只显示即将支持。
- **声音反馈**　开关录音时系统静音、录音提示音。可独立试听，胶囊隐藏时提示音仍可用。

**关联**　[智能麦克风](#smart) · [快捷键](#shortcuts) · [权限与数据](#privacy) · [实验性本地语音模型](#macmodels) · [模型设置](#models) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/microphone.rs](../../crates/desktop-ui/src/settings/microphone.rs) · [crates/desktop-ui/src/settings/general.rs](../../crates/desktop-ui/src/settings/general.rs)

<a id="shift"></a>

#### 录音翻译

[设置](#settings) → [通用](#general) → 设置子页 · `general/translation`

通用 → 录音翻译。只管录音中的 Shift 连按次数。

- **次数**　选 1、2、3 次或保留已存的其他次数。录音时独立短按相同次数可开关翻译。
- **条件**　需使用默认 Shift 翻译触发，Shift 作为录音键时不生效。要更改目标去工具 → 翻译，要改触发键去快捷键。

**关联**　[翻译](#translate) · [快捷键](#shortcuts) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/general.rs](../../crates/desktop-ui/src/settings/general.rs) · [crates/desktop-ui/src/translation.rs](../../crates/desktop-ui/src/translation.rs)

<a id="capsulestyle"></a>

#### 录音胶囊

[设置](#settings) → [通用](#general) → 设置子页 · `general/capsule`

通用 → 录音胶囊（原始目录文案为「胶囊样式」，构建时替换）。这里有录音胶囊预览，可以直接检查字幕和样式。

- **显示位置**　录音胶囊总开关。macOS 与 Windows 可选鼠标屏或所有屏，Windows 还可选主屏或前台窗口屏。Linux 隐藏多屏选项。
- **外观与预览**　默认风格 / 流光 Siri 风格，实时预览。流式原文关闭时显示音频条，开启后显示识别文本，非流式渠道等结果返回。
- **字幕条件项**　开启流式原文后选默认 / 极光样式、原文字号 12 / 14 / 16 / 18 / 20 px。

**关联**　[录音胶囊浮窗](#capsule) · [麦克风与录音](#mic) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/general.rs](../../crates/desktop-ui/src/settings/general.rs) · [crates/desktop-ui/src/capsule/mod.rs](../../crates/desktop-ui/src/capsule/mod.rs) · [crates/desktop-ui/build.rs](../../crates/desktop-ui/build.rs)

<a id="insert"></a>

#### 文字插入

[设置](#settings) → [通用](#general) → 设置子页 · 最终写入 · `general/textInput`

通用 → 文字插入。此页还包含选区润色、剪贴板和启动偏好。

- **选区润色**　支持语音编辑能力的平台显示触发键录制和结果处理方式，选直接覆盖或预览确认。独立于麦克风与识别渠道。
- **目标与剪贴板**　平台支持时可开启「不检测之前所在的输入框」，改用当前光标。另有「插入后恢复剪贴板」。Windows / Linux 可设 Ctrl+V 或 Ctrl+Shift+V。
- **Windows**　选 TSF 输入法、SendInput 逐字模拟或剪贴板粘贴。纯文本模式锁定 Shift+Insert。可允许非 TSF 兜底。SendInput 或流式输入时另选 Enter、Shift+Enter、CR+LF 换行。
- **macOS**　换行选择自动、Shift+Return、Line Feed 或 Return。自动模式区分已知终端和普通应用。
- **自动发送**　整段成功写入后可加发 Enter。打开后设 0–1000 毫秒延时。焦点变化、有新操作、流式、复制回退、失败等跳过发送。
- **流式输出**　「流式输入」和「同步到剪贴板」分别开关。录音时临时组合文本另见高级功能。
- **启动**　开机自启、启动时静默运行、自动检查更新。Linux 的静默仅影响自启，手动打开仍显示主窗口。

**关联**　[文字插入](#live) · [选区润色预览](#selection) · [快捷键](#shortcuts) · [关于与更新](#about) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/general.rs](../../crates/desktop-ui/src/settings/general.rs)

<a id="phone"></a>

#### 手机与远程输入

[设置](#settings) → [通用](#general) → 设置子页 · 电脑端 · `general/phone`

通用 → 手机与远程输入。手机通过浏览器连接电脑，与安装 iOS 键盘或云同步配对相互独立。

- **开启服务**　开关远程输入，弹窗设监听端口 1024–65535，设默认点击切换 / 按住说话。查看启动中、上次地址可能过期、未启动、服务失败并重试或重启服务。
- **连接材料**　查看并复制本机根证书完整 SHA-256、访问网址、iPhone 证书链接，查看六位配对码和指纹不可用警告。配对成功或每 5 分钟换码，已配对设备保持连接。
- **管理设备**　「移除所有配对设备」→ 确认断开所有手机和平板并停止远程录音 → 再次使用需新码。失败通知可跳回本页。

**关联**　[远程输入网页](#remote) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/remote.rs](../../crates/desktop-ui/src/settings/remote.rs) · [shared/assets/remote-input/index.html](../../shared/assets/remote-input/index.html)

<a id="shortcuts"></a>

### 快捷键

[设置](#settings) → 一级分类 · `shortcuts`

按命令或按键搜索。用「全部 / 语音与文本 / 风格 / 系统」和分配状态筛选，空结果可清除筛选。

- **可录制命令**　开始 / 停止录音、翻译、跳过自动风格（非 Linux）、速记、选区润色、切换到上一个风格、打开 OpenLess，以及各个风格直达键。
- **跳过自动风格**　支持时可另开「按下时选择输出风格」，决定临时跳过规则时是否出现风格选择。
- **风格直达**　添加风格快捷键 → 选包 → 录制 → 直达。切换到停用包会启用它。已配快捷键可从菜单修改、移除。
- **录制弹窗**　点键帽 → 录制修饰键或组合键，Windows 录音支持鼠标侧键 → 校验冲突 → 保存或 Esc 取消。命令菜单按可用性显示重置、停用或移除。重置后可在提示条撤销。
- **只读与失败**　Esc 取消本次录音。macOS 另列胶囊确认插入。注册失败或部分失败可检查权限、重试或改绑。其他应用占用无法完全预检。

**关联**　[麦克风与录音](#mic) · [文字插入](#insert) · [翻译](#translate) · [自动风格](#routing) · [速记](#notes) · [权限与数据](#privacy) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/shortcuts.rs](../../crates/desktop-ui/src/settings/shortcuts.rs) · [crates/desktop-ui/src/actions.rs](../../crates/desktop-ui/src/actions.rs)

<a id="services"></a>

### AI 与模型

[设置](#settings) → 一级分类 · `services`

先选识别管线。传统由 ASR 和可选 LLM 组成，多模态用一个音频模型，大统一用 DeepSeek 专属表单。三套配置分别保留。

**下级入口**　[LLM 模型（润色）](#llm) · [ASR 语音（转写）](#asr) · [多模态模型](#omni) · [DeepSeek 大统一](#deepseek) · [添加与编辑渠道](#channel) · [ChatGPT 与 Codex 登录](#account) · [模型设置](#models) · [网络](#network)

- **入口变化**　传统默认到 LLM，允许切到 ASR。多模态默认到多模态表单。大统一直接显示专属配置，隐藏常规页签。点搜索结果仍会按当前管线校正目标。
- **渠道列表**　ASR / LLM 分开管理。第一条启用渠道处理请求，停用的移到末尾。可添加、启停、拖动或方向键排序、编辑、验证、删除。显示当前、已下架、未配置、模型、验证结果和时间。
- **备用渠道**　有合适主渠道与候选时展开。分别勾选识别与润色备用项，只在本机生效，按序尝试。前者可能发送完整录音，后者发送原文与允许的上下文并一次性输出。
- **失败与删除**　空状态引导添加，加载失败可重试。删除确认会指出渠道、凭据和跨设备同步影响。验证必须手动发起，可能产生调用费用。

**关联**　[添加与编辑渠道](#channel) · [实验性本地语音模型](#macmodels) · [用量](#usage) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/services/mod.rs](../../crates/desktop-ui/src/settings/services/mod.rs) · [crates/desktop-ui/src/settings/services/list.rs](../../crates/desktop-ui/src/settings/services/list.rs) · [crates/domain/src/channel/catalog.rs](../../crates/domain/src/channel/catalog.rs)

<a id="llm"></a>

#### LLM 模型（润色）

[设置](#settings) → [AI 与模型](#services) → 传统模式 · `services/llm`

AI 与模型 → LLM。管理文字处理渠道和润色参数。

- **预设与协议**　方舟、DeepSeek、硅基流动、AtlasCloud、OpenAI、Gemini、Codex OAuth、ChatGPT、MiMo、CometAPI、OpenRouter Free、Requesty、API Route、OrcaRouter、阿里 Coding、Coding Plan X、MiniMax、阶跃、OpenCode、腾讯 TokenHub、LM Studio 及自定义 Chat Completions / Responses / Messages。
- **请求参数**　按渠道显示请求格式、方舟低延迟、OpenAI Fast、思考开关、思考方式（自适应或固定预算）、最大输出与思考预算、温度 0–2、额外请求头 JSON。固定预算至少 1024 且小于最大输出。
- **历史窗口**　继承全局、0 关闭、自定义 1–60 分钟。实际取渠道和全局较小值，全局为 0 时不发送历史。页面提示受限后的实际值。

**关联**　[添加与编辑渠道](#channel) · [ChatGPT 与 Codex 登录](#account) · [权限与数据](#privacy) · [润色模式](#styles) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/services/form/advanced.rs](../../crates/desktop-ui/src/settings/services/form/advanced.rs) · [crates/desktop-ui/src/settings/services/account.rs](../../crates/desktop-ui/src/settings/services/account.rs) · [crates/domain/src/channel/catalog.rs](../../crates/domain/src/channel/catalog.rs)

<a id="asr"></a>

#### ASR 语音（转写）

[设置](#settings) → [AI 与模型](#services) → 传统模式 · `services/asr`

AI 与模型 → ASR。语音识别渠道把音频转成原文，支持项按供应商与平台变化。

- **云端预设**　火山、ElevenLabs、百炼、硅基流动、阶跃、智谱、MiniMax、Groq、Whisper、DeepSeek、OpenRouter、OrcaRouter、ZenMux、OpenAI 兼容、小米 MiMo、讯飞、腾讯云、Gemini。旧版和实验性协议不全在新增列表中。
- **火山**　普通服务 / Agent Plan，旧版 APP ID ＋ Access Token 或新版 API Key、Resource ID、语义顺滑、二遍识别。账户套餐影响凭据类型。
- **其他渠道**　百炼按模型显示接口类型、热词 Vocabulary ID 和数字归一化等。讯飞填 AppID 与 API Key，腾讯云填 AppID、SecretID、SecretKey。兼容接口可有分段指标、分片时长或高级 JSON。
- **渠道限制**　不同模型提示批量上传、流式、时长、热词支持差异。验证通过后仍需用真实短录音检查效果。
- **本机分支**　macOS Apple 系统语音展示资源进度与回退。Windows Foundry、非 macOS 的 sherpa 等依能力选择已下载模型或前往管理。实验性渠道从模型页注册。

**关联**　[添加与编辑渠道](#channel) · [模型设置](#models) · [实验性本地语音模型](#macmodels) · [词典](#vocab) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/services/form/advanced.rs](../../crates/desktop-ui/src/settings/services/form/advanced.rs) · [crates/desktop-ui/src/settings/services/form/connection.rs](../../crates/desktop-ui/src/settings/services/form/connection.rs) · [crates/desktop-ui/src/settings/services/mod.rs](../../crates/desktop-ui/src/settings/services/mod.rs) · [crates/domain/src/channel/catalog.rs](../../crates/domain/src/channel/catalog.rs)

<a id="omni"></a>

#### 多模态模型

[设置](#settings) → [AI 与模型](#services) → 多模态模式 · `services/omni`

AI 与模型 → 多模态。选择音频模型后直接配置，不复用传统的两张渠道列表。

- **提供商**　OpenAI、OpenAI Realtime、百炼 Realtime 新版和旧版、Gemini、DashScope Omni、自定义。按协议显示模型、地址、密钥及说明。
- **高级设置**　按能力出现 Realtime 鉴权方式、推理等级、none 被拒时回退 low、思考、Realtime 选项 JSON。读取异常可重读或重置高级项。
- **验证边界**　实时协议只查连接和配置，部分模型仅作文本验证。成功后仍需短录音验证。部分纯文字任务沿用另配的文字渠道。

**关联**　[添加与编辑渠道](#channel) · [LLM 模型（润色）](#llm) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/services/form/connection.rs](../../crates/desktop-ui/src/settings/services/form/connection.rs) · [crates/desktop-ui/src/settings/services/form/advanced.rs](../../crates/desktop-ui/src/settings/services/form/advanced.rs) · [crates/domain/src/channel/catalog.rs](../../crates/domain/src/channel/catalog.rs)

<a id="deepseek"></a>

#### DeepSeek 大统一

[设置](#settings) → [AI 与模型](#services) → 专属管线 · `services/deepseek`

在管线选择器中切到大统一，常规渠道栏收起。

- **配置**　填写 DeepSeek API 密钥，选择朗读音色「海星 · 女声」或「暗潮 · 男声」。同一管线组合语音、文本、搜索和朗读能力。
- **切换**　更改后保留该管线配置，切回传统或多模态时恢复对应设置。

**关联**　[AI 与模型](#services) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/services/mod.rs](../../crates/desktop-ui/src/settings/services/mod.rs) · [crates/desktop-ui/src/settings/services/form/connection.rs](../../crates/desktop-ui/src/settings/services/form/connection.rs)

<a id="channel"></a>

#### 添加与编辑渠道

[设置](#settings) → [AI 与模型](#services) → 编辑页 · 多处复用

列表添加 / 编辑，或 ⌘ / Ctrl ＋ N。引导也复用服务表单。下列字段按提供商显示。

- **选提供商**　查看预设与能力提示。切换时未改默认值可跟随新预设，自填内容需要复核。配置指南、供应商官方文档或控制台可外跳。
- **连接表单**　可选渠道名，接口地址预设 / 自定义 / 还原默认，按协议填密钥或账户信息。选择或输入模型、拉取模型列表，区分无模型、拉取失败和成功。
- **高级与测试**　展开该供应商的高级字段。手动测试连接，区分不支持、验证中、通过、失败。接口、请求头、预算和 JSON 有单独校验。
- **保存与退出**　新建时保存，已有配置显示自动保存进度。完成、返回、⌘ / Ctrl ＋ S 或换页需处理未保存内容。失败可重试或确认放弃，避免覆盖草稿。

**关联**　[LLM 模型（润色）](#llm) · [ASR 语音（转写）](#asr) · [多模态模型](#omni) · [ChatGPT 与 Codex 登录](#account) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/services/editor.rs](../../crates/desktop-ui/src/settings/services/editor.rs) · [crates/desktop-ui/src/settings/services/form.rs](../../crates/desktop-ui/src/settings/services/form.rs) · [crates/desktop-ui/src/settings/services/form/connection.rs](../../crates/desktop-ui/src/settings/services/form/connection.rs) · [crates/desktop-ui/src/settings/services/form/advanced.rs](../../crates/desktop-ui/src/settings/services/form/advanced.rs) · [crates/desktop-ui/src/settings/services/form/help.rs](../../crates/desktop-ui/src/settings/services/form/help.rs) · [crates/desktop-ui/src/settings/services/removal.rs](../../crates/desktop-ui/src/settings/services/removal.rs)

<a id="account"></a>

#### ChatGPT 与 Codex 登录

[设置](#settings) → [AI 与模型](#services) → LLM 条件表单

LLM 渠道 → 选对应身份类型。与风格市场的 GitHub 登录独立。

- **ChatGPT**　浏览器授权 → 返回查看账号或工作区。支持添加、选择、授权或重试计划用量、重新授权、断开连接，取消登录需确认。远端撤销未确认会提示。
- **影响范围**　符合条件的文字润色和翻译使用该计划或积分，识别仍走 ASR。计划不足不会自动改用 API Key。
- **Codex OAuth**　使用本机已有登录状态，该分支不要求在应用里另填 API Key 和接口地址。

**关联**　[LLM 模型（润色）](#llm) · [GitHub 与扩展市场](#github) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/services/account.rs](../../crates/desktop-ui/src/settings/services/account.rs) · [crates/desktop-ui/src/settings/services/form/connection.rs](../../crates/desktop-ui/src/settings/services/form/connection.rs)

<a id="models"></a>

#### 模型设置

[设置](#settings) → [AI 与模型](#services) → Windows / Linux · 条件入口 · `services/models`

支持本地 ASR 时显示。通常从传统模式进入，Windows 启用语音唤醒时有额外入口。macOS 入口转到高级功能。

- **模型目录**　看全部、当前、已下载、未下载、模型详情与大小。按平台显示引擎、运行组件和模型，设备不支持时可转云端配置。
- **下载与删除**　选镜像源和运行组件源 → 下载 / 续传 → 校验、解压、加载 → 测试。可取消、重试、清理未完成文件、打开目录、确认删除模型或支持库。进度与失败可在通知中查看。
- **引擎管理**　选识别引擎、默认模型、识别语言、内存保持时长，立即加载 / 释放 / 取消准备。加载并测试可看原文、音频时长、加载与推理耗时、后端。
- **存储**　打开模型总目录，选择父目录迁移或恢复默认。迁移前确认，会取消下载、释放模型，部分运行组件变更需要重启。
- **离线兜底**　有合适下载模型时可配置「云端识别失败时用本地模型」。普通下载完成与当前实际启用的识别渠道要分开看。

**关联**　[ASR 语音（转写）](#asr) · [实验性本地语音模型](#macmodels) · [麦克风与录音](#mic) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/models/catalog.rs](../../crates/desktop-ui/src/settings/models/catalog.rs) · [crates/desktop-ui/src/settings/models/library.rs](../../crates/desktop-ui/src/settings/models/library.rs) · [crates/desktop-ui/src/settings/models/mod.rs](../../crates/desktop-ui/src/settings/models/mod.rs)

<a id="network"></a>

#### 网络

[设置](#settings) → [AI 与模型](#services) → 传统 / 多模态 · `services/connections`

AI 与模型 → 网络。

- **系统代理**　开启跟随系统代理，关闭则直连。页面说明实时语音流与 Less Computer 例外。与权限页的市场连通性检查是不同功能。

**关联**　[权限与数据](#privacy) · [云服务](#cloud) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/services/mod.rs](../../crates/desktop-ui/src/settings/services/mod.rs)

<a id="cloud"></a>

### 云服务

[设置](#settings) → 一级分类 · `cloudServices`

云端同步和扩展市场账户在同一页。页面按未连接、待设置、待保存密钥、已连接、被阻止或清理未完成切换。

**下级入口**　[设置保险库](#vault) · [可信设备与同步冲突](#devices) · [本地恢复](#recovery) · [GitHub 与扩展市场](#github)

- **选择同步方式**　官方云同步通过 GitHub 授权。自建 WebDAV 输入 HTTPS 地址、用户名与密码或 Bearer 令牌，先测试再连接。可返回、更换方式、取消或重试。
- **状态**　显示同步方式、上次同步、后台同步中或已开启、锁定、授权过期、权限撤销、冲突与失败。通知可直达处理，需要时重新登录、解锁、重新加入或重试断开。
- **同步内容**　进入管理状态后词典、风格、核心设置始终同步。文本历史和活动、服务凭据分别可选。录音留在本机，关闭某类同步保留已有副本。
- **高级详情**　看服务来源、本机完整设备码、锁定、更改本机密码、轮换密钥、设备详情及扩展市场账户。轮换和断开需确认。断开本机保留本地数据、远端库与市场登录。

**关联**　[设置保险库](#vault) · [可信设备与同步冲突](#devices) · [本地恢复](#recovery) · [GitHub 与扩展市场](#github) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/cloud/surface.rs](../../crates/desktop-ui/src/settings/cloud/surface.rs) · [crates/desktop-ui/src/settings/cloud/setup.rs](../../crates/desktop-ui/src/settings/cloud/setup.rs) · [crates/desktop-ui/src/settings/cloud/events.rs](../../crates/desktop-ui/src/settings/cloud/events.rs)

<a id="vault"></a>

#### 设置保险库

[设置](#settings) → [云服务](#cloud) → 表单与确认页

连接服务后选择创建、配对已有库或使用恢复密钥，避免把新设备误作新库。

- **新建**　创建新保险库 → 可设 12–512 字节本机保护密码 → 复制并另存一次性展示的恢复密钥 → 勾选已保存 → 开启后台同步。云端未确认时先保存密钥再重试。
- **解锁与改密**　输入当前本机密码解锁。改密时填现有与新密码，新密码留空移除本机额外保护。
- **恢复**　用恢复密钥和可选批准回执恢复。已连接时先核对密钥再断开，连回同一服务继续。没有回执时页面提示无法判断旧副本。
- **忘记凭据**　失去恢复密钥时可确认断开本机同步并重新开始。远端旧保险库与本机资料保留，其他设备需重新配对。

**关联**　[可信设备与同步冲突](#devices) · [本地恢复](#recovery) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/cloud/setup.rs](../../crates/desktop-ui/src/settings/cloud/setup.rs) · [crates/desktop-ui/src/settings/cloud/forms.rs](../../crates/desktop-ui/src/settings/cloud/forms.rs) · [crates/desktop-ui/src/settings/cloud/recovery.rs](../../crates/desktop-ui/src/settings/cloud/recovery.rs)

<a id="devices"></a>

#### 可信设备与同步冲突

[设置](#settings) → [云服务](#cloud) → 展开区与弹窗

「连接其他设备」在可信设备操作，「配对新设备」在新设备操作。

- **配对**　可信端复制保险库码与核对码 → 新端粘贴并生成配对请求 → 可信端收请求，双方核对完整设备码 → 批准并复制回执 → 新端粘贴加入。
- **设备管理**　区分本机和其他设备，复制完整设备码、重新签发回执、确认撤销权限。已有副本不会被远程删除。
- **逐项冲突**　展开冲突 → 比对版本 → 确认某版本或删除。服务密钥仅提示本机指纹。数据完整性异常时提示停止更改。

**关联**　[设置保险库](#vault) · [账户与同步](#iosaccount) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/cloud/devices.rs](../../crates/desktop-ui/src/settings/cloud/devices.rs) · [crates/desktop-ui/src/settings/cloud/conflicts.rs](../../crates/desktop-ui/src/settings/cloud/conflicts.rs) · [crates/desktop-ui/src/settings/cloud/forms.rs](../../crates/desktop-ui/src/settings/cloud/forms.rs)

<a id="recovery"></a>

#### 本地恢复

[设置](#settings) → [云服务](#cloud) → 异常状态卡

云服务可能优先显示本地恢复卡。与忘记同步密码后的恢复密钥流程不同。

- **异常入口**　未完成恢复、日志不完整、设备标识异常或同步状态损坏。显示本地听写、编辑是否可用，云同步是否已暂停。
- **安全重试**　先重试本地恢复。若仍无法确认，阅读范围并勾选确认 → 隔离异常资料 → 本地恢复可用，云同步继续暂停。
- **隔离摘要**　看原始日志、快照、缓存、提交阶段、恢复前后数量与当前资料匹配。确认采用当前本机资料后解除暂停，后续重新审阅云端。

**关联**　[设置保险库](#vault) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/cloud/local_recovery.rs](../../crates/desktop-ui/src/settings/cloud/local_recovery.rs) · [crates/desktop-ui/src/settings/cloud/state.rs](../../crates/desktop-ui/src/settings/cloud/state.rs)

<a id="github"></a>

#### GitHub 与扩展市场

[设置](#settings) → [云服务](#cloud) → 共用登录弹窗

市场登录、点赞、上传，或云服务 → 高级详情 → 扩展市场。官方同步也可发起设备授权。

- **设备授权**　生成验证码 → 复制代码 → 打开浏览器 → 等待授权和倒计时 → 成功后显示账号。过期或被拒可重新获取。取消时确认终止或继续。
- **账户**　查看登录名与头像，退出市场登录。登录市场不会自动完成保险库的创建或配对。

**关联**　[风格市场](#market) · [云服务](#cloud) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/cloud/account.rs](../../crates/desktop-ui/src/settings/cloud/account.rs) · [crates/desktop-ui/src/styles/marketplace.rs](../../crates/desktop-ui/src/styles/marketplace.rs)

<a id="appearance"></a>

### 外观与语言

[设置](#settings) → 一级分类 · `appearance`

包含 7 项用户偏好。界面缩放和阅读宽度也影响控件排列与换行。

- **主题**　跟随系统、浅色、深色。
- **滚动条**　跟随系统、滚动时显示、始终显示、隐藏。
- **概览内容**　开关概览年度活动热力图。
- **字体系列**　系统默认、Avenir Next / Aptos、苹方 / 微软雅黑、New York / Georgia、宋体 / SimSun、SF Mono / Cascadia Code、Menlo / Consolas。仅使用已装字体，缺失回退。
- **界面大小**　90%、100%、110%。空间不足时选项控件会从分段切换为选择器。
- **阅读宽度**　聚焦、舒适、宽阔。
- **界面语言**　跟随系统，或简中、繁中、英、日、韩、西、法、德。保存失败提示本次会话继续使用选择，外部更新可重新载入。

**关联**　[概览](#overview) · [设计 Token 与组件](#tokens) · [翻译](#translate) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/appearance.rs](../../crates/desktop-ui/src/settings/appearance.rs) · [crates/desktop-ui/src/locale.rs](../../crates/desktop-ui/src/locale.rs)

<a id="privacy"></a>

### 权限与数据

[设置](#settings) → 一级分类 · `privacy`

查看系统能力、连接与本机保留策略，也可重新打开入门引导。

- **麦克风**　查看检查中、未确定、已授权、未授权、无设备等状态，按状态请求、去系统设置或返回复查。
- **快捷键与辅助功能**　看监听后端和授权。macOS 视系统显示辅助功能、App 控制权限及输入监控相关入口。可检查、重试、改键，在监听仍报拒绝时重启。
- **Windows**　看低层键盘监听、输入法后端已安装、未安装或注册损坏提示，关联 TSF 及回退方案。
- **Linux**　检查 Fcitx5 插件和守护进程，授权或切换桌面全局快捷键、辅助功能文本目标、IBus 引擎和 Portal 键盘。区分已注册待选择、仅当前会话，支持停用并忘记授权。
- **网络**　检查 OpenLess 扩展市场连接、失败重试。结果只代表该连接，各模型渠道在 AI 页分别测。
- **历史保留天数**　0–365 天，0 不按时间清理。新记录写入时清理过期历史。
- **历史条数上限**　5–200 条，可留空恢复 200。与调试录音文件上限分别设置。
- **对话上下文窗口**　0–60 分钟，0 关闭。控制最近的润色历史，不等同于当前光标附近文字。三项存储数字均支持弹窗输入与范围校验。

**关联**　[入门引导](#guide) · [快捷键](#shortcuts) · [网络](#network) · [调试工具](#debug) · [感知](#context) · [LLM 模型（润色）](#llm) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/privacy.rs](../../crates/desktop-ui/src/settings/privacy.rs)

<a id="advanced"></a>

### 高级功能

[设置](#settings) → 一级分类 · `advanced`

跨平台合计 10 个目录目标，各桌面系统显示其中 9 个。macOS 有实验性本地模型，Windows 和 Linux 有实时原文插入。

**下级入口**　[实验性本地语音模型](#macmodels) · [感知](#context) · [听写素材](#materials) · [语音增强与播放抑制](#audio) · [智能麦克风](#smart) · [文字插入](#live) · [润色策略](#policy) · [Web Search](#web) · [启动诊断](#startup) · [调试工具](#debug)

- **实验功能**　目录带 Beta 标记的有本地语音模型、感知、听写素材、语音增强与播放抑制、智能麦克风、实时文字插入、润色策略。
- **其他入口**　Web Search、启动诊断、调试工具。语音增强内还嵌套细调面板，不能只数目录条目。

**关联**　[通用](#general) · [AI 与模型](#services) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/mod.rs](../../crates/desktop-ui/src/settings/advanced/mod.rs) · [crates/desktop-ui/assets/settings.json](../../crates/desktop-ui/assets/settings.json)

<a id="macmodels"></a>

#### 实验性本地语音模型

[设置](#settings) → [高级功能](#advanced) → macOS · Beta · `advanced/localModels`

高级功能 → 实验性本地语音模型。AI 与模型中的模型入口也可跳到这里。

- **模型卡**　按设备展示 SenseVoice、EmbeddingGemma、TextStream 与支持库状态。启停、下载进度、校验、就绪、不支持或失败重试，关闭且有文件时可确认删除。
- **启用链路**　开启下载 → 注册渠道 → 就绪卡选稍后或前往 AI 设置 → 传统管线 → 启用对应 ASR 并拖到最上方。下载完成本身不切换当前识别服务。

**关联**　[ASR 语音（转写）](#asr) · [模型设置](#models) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/models/experimental.rs](../../crates/desktop-ui/src/settings/models/experimental.rs) · [crates/desktop-ui/src/settings/models/mod.rs](../../crates/desktop-ui/src/settings/models/mod.rs) · [crates/desktop-ui/src/settings/models/library.rs](../../crates/desktop-ui/src/settings/models/library.rs)

<a id="context"></a>

#### 感知

[设置](#settings) → [高级功能](#advanced) → 设置子页 · Beta · `advanced/cursorContext`

高级功能 → 感知。这里同时配置光标上下文、短句跳过润色、手改学词和表达习惯。

- **光标上下文**　开关润色时是否提供光标附近文字。读取能力和目标限制可到调试工具探测。与历史时间窗口相互独立。
- **短句跳过润色**　设最大字数 0–50，0 关闭。不计空白，未超过时输出原文，翻译仍走处理。
- **手改学词**　开关学习，设置观察时间 10–60 秒、建议展示 5–60 秒、词长上限 2–32 字。Windows 可选靠近输入位置或固定右下角。恢复默认参数后可撤销。
- **表达习惯**　开关学习分行与标点，查看已形成的稳定偏好数量与标记。读取失败重试，确认清除习惯保留听写历史。

**关联**　[学词、回退与未存档提醒](#cards) · [修正并学习](#learn) · [词典](#vocab) · [润色策略](#policy) · [权限与数据](#privacy) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/mod.rs](../../crates/desktop-ui/src/settings/advanced/mod.rs) · [crates/desktop-ui/src/capsule/cards.rs](../../crates/desktop-ui/src/capsule/cards.rs)

<a id="materials"></a>

#### 听写素材

[设置](#settings) → [高级功能](#advanced) → 设置子页 · Beta · `advanced/dictationReferences`

高级功能 → 听写素材。

- **听写中插入素材**　开启后录音期间可收集剪贴板中的文字或图片。文字供模型结合语义和时机判断位置。胶囊提示素材数量、过大或未收集，结果可在记录详情核对。

**关联**　[录音胶囊浮窗](#capsule) · [记录详情与录音操作](#record) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/mod.rs](../../crates/desktop-ui/src/settings/advanced/mod.rs) · [apps/desktop/src/dictation_references.rs](../../apps/desktop/src/dictation_references.rs)

<a id="audio"></a>

#### 语音增强与播放抑制

[设置](#settings) → [高级功能](#advanced) → 设置子页 · Beta · `advanced/voiceEnhancement`

高级功能 → 语音增强与播放抑制。总开关和细调分两层。

**下级入口**　[语音增强设置](#dsp)

- **播放回声抑制**　使用本机播放参考，降低系统声音进入录音的影响，下次录音生效。
- **语音增强**　开关背景降噪和自动音量处理，下次录音生效。进入「语音增强设置」调整处理参数。

**关联**　[语音增强设置](#dsp) · [麦克风与录音](#mic) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/dsp.rs](../../crates/desktop-ui/src/settings/advanced/dsp.rs)

<a id="dsp"></a>

##### 语音增强设置

[设置](#settings) → [高级功能](#advanced) → [语音增强与播放抑制](#audio) → 嵌套细调页

点击增强设置进入，返回先回到两个总开关。

- **回声与降噪**　系统回声消除选关、轻量或模型。降噪选关、RNNoise、PureVox 6 或频谱，开启后调强度 0–100%。
- **音量**　增益 −50 至 50 dB。自动增益展开目标 0–100%、起效与衰减 1–100。语音门限开关展开阈值 −100 至 0 dB。
- **音色与房间**　去混响 0–100%。打开均衡器可选预设、调前置放大 −20 至 20 dB 及 31 Hz 至 16 kHz 十个频段，各 −15 至 15 dB。
- **顺序与重置**　上移 / 下移回声消除、降噪、去混响、均衡器、增益、自动增益、语音门限。可重置配置，提示条支持撤销。

**关联**　[语音增强与播放抑制](#audio) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/dsp.rs](../../crates/desktop-ui/src/settings/advanced/dsp.rs) · [crates/core/src/equalizer.json](../../crates/core/src/equalizer.json)

<a id="smart"></a>

#### 智能麦克风

[设置](#settings) → [高级功能](#advanced) → 设置子页 · Beta · `advanced/smartMicrophone`

来自高级功能或通用录音页。两页共用设备、模式和参与列表。

- **选麦**　切换单麦 / 智能、设置首选、勾选参与设备，查看当前、上次、可用和参与数量，说明采集范围与隐私。
- **回退**　区分未授权、关闭、仅一台、部分设备启动失败、中途断开、退回单麦、全部断开等状态。

**关联**　[麦克风与录音](#mic) · [录音胶囊浮窗](#capsule) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/smart_mic.rs](../../crates/desktop-ui/src/settings/advanced/smart_mic.rs) · [crates/desktop-ui/src/settings/microphone.rs](../../crates/desktop-ui/src/settings/microphone.rs)

<a id="live"></a>

#### 文字插入

[设置](#settings) → [高级功能](#advanced) → Windows / Linux · Beta · 实时原文 · `advanced/liveInput`

高级功能 → 文字插入。名称与通用页重复，控制录音尚未结束时的临时文字。

- **实时原文显示在输入框**　以组合文本呈现临时识别结果，结束后替换为最终文本。Windows 非 TSF 插入模式时开关禁用。Linux 也有此目录项，实际行为依赖输入后端。

**关联**　[文字插入](#insert) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/mod.rs](../../crates/desktop-ui/src/settings/advanced/mod.rs) · [crates/desktop-ui/src/settings/general.rs](../../crates/desktop-ui/src/settings/general.rs)

<a id="policy"></a>

#### 润色策略

[设置](#settings) → [高级功能](#advanced) → 设置子页 · Beta · `advanced/polishStrategy`

高级功能 → 润色策略。与「感知」中的短句阈值分开。

- **自定义策略**　启用后在 ASR 后执行本地受限策略，异常回退默认规则。可复制 Agent 编写说明。
- **脚本编辑弹窗**　修改 → 编辑脚本 → 校验 UTF-8 字节上限 → 保存。关闭有未保存内容时提示放弃。

**关联**　[感知](#context) · [润色模式](#styles) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/mod.rs](../../crates/desktop-ui/src/settings/advanced/mod.rs) · [crates/core/src/polish_strategy/editor.txt](../../crates/core/src/polish_strategy/editor.txt)

<a id="web"></a>

#### Web Search

[设置](#settings) → [高级功能](#advanced) → 设置子页 · `advanced/webSearch`

高级功能 → Web Search。为追问选择搜索来源。

- **服务**　免费聚合、免费＋DeepSeek、FreeSerp、Bing RSS、Tavily、Brave Search、SearXNG 或关闭。
- **条件字段**　混合、Tavily 和 Brave 输入可显隐 API Key，SearXNG 填搜索端点。混合模式展示计费与官方说明。
- **保存**　显式保存，检查缺失凭据或地址。读取失败重试，外部变更保留未保存输入，必要时暂停写入。可放弃草稿载入有效新值。

**关联**　[OpenLess 回答](#answer) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/search.rs](../../crates/desktop-ui/src/settings/advanced/search.rs)

<a id="startup"></a>

#### 启动诊断

[设置](#settings) → [高级功能](#advanced) → 只读报告 · `advanced/startupDiagnostics`

高级功能 → 启动诊断。

- **启动时间线**　查看从进程启动到本地存储、窗口初始化、首帧、核心就绪、数据就绪的耗时，复制报告。数据加载与窗口初始化可能并行。

**关联**　[调试工具](#debug) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/diagnostics.rs](../../crates/desktop-ui/src/settings/advanced/diagnostics.rs) · [crates/desktop-ui/src/startup.rs](../../crates/desktop-ui/src/startup.rs)

<a id="debug"></a>

#### 调试工具

[设置](#settings) → [高级功能](#advanced) → 设置子页 · `advanced/debug`

高级功能 → 调试工具。诊断录音、上下文与词汇传递。

- **调试录音**　开关保留录音，分别选择处理后音频和原始音频。两者都关闭时总开关联动关闭。保留数量 1–200，默认上限 200。
- **光标上下文探针**　点探测 → 5 秒内切到目标输入框 → 看应用、读取状态、原因和耗时，仅做一次本地读取。
- **热词发送记录**　开始记录 → 在支持的火山或 Whisper 兼容接口发起听写 → 看实际字段和热词 → 停止并清空。最多 20 条，5 分钟自动停止，离页清空。
- **错误日志**　导出本次会话运行日志到本地。

**关联**　[感知](#context) · [权限与数据](#privacy) · [记录详情与录音操作](#record) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/advanced/diagnostics.rs](../../crates/desktop-ui/src/settings/advanced/diagnostics.rs)

<a id="about"></a>

### 关于与更新

[设置](#settings) → 一级分类 · `about`

产品标识、当前版本、支持资源和更新渠道。

- **资源**　官网、官网文档、GitHub 源码、Issues、QQ 社区和组件来源链接。
- **版本渠道**　开关 Beta，未明确选择时依据构建版本决定。自动检查开关位于通用 → 文字插入 → 启动。
- **安装更新**　macOS / Windows 可分别手动检查正式和 Beta，查看检查中、最新、下载量、进度与失败重试。下载验证后可重启安装，录音或保存中需等待。不能直接装时打开 Releases，Linux 走发布页。

**关联**　[文字插入](#insert) · [通知中心与即时提示](#notices) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/about.rs](../../crates/desktop-ui/src/settings/about.rs) · [crates/desktop-ui/src/updates.rs](../../crates/desktop-ui/src/updates.rs)

<a id="surfaces"></a>

## 窗口与浮层

桌面 · 主窗口之外

从启动、托盘、系统输入框和后台任务进入。这些界面没有对应的常驻侧栏页。

**下级入口**　[菜单栏与托盘](#tray) · [通知中心与即时提示](#notices) · [录音胶囊浮窗](#capsule) · [选区润色预览](#selection) · [OpenLess 回答](#answer) · [学词、回退与未存档提醒](#cards) · [远程输入网页](#remote)

- **关闭主窗口**　先处理弹窗、引导配置和未保存渠道。非 macOS 在托盘可用时可隐藏主窗并保留后台，托盘的退出另行结束应用。
- **启动窗口**　初始化时显示应用标识、载入或等待钥匙串。可取消退出，启动失败显示错误页并提供关闭。
- **公共弹窗**　输入表单、危险操作确认、未保存更改二次确认，分别处理可提交、禁用、执行中、失败重试、取消和焦点恢复。轻量删除有就地确认气泡。
- **系统界面**　文件导入、目录选择、另存、显示文件、打开外链、系统授权与重启都可能离开当前窗口。返回时按页面刷新权限、设备、市场或云状态。

**关联**　[桌面端](#desktop) · [设置](#settings) · [跨页任务](#journeys) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/lib.rs](../../crates/desktop-ui/src/lib.rs) · [crates/desktop-ui/src/shell.rs](../../crates/desktop-ui/src/shell.rs) · [crates/desktop-ui/src/actions.rs](../../crates/desktop-ui/src/actions.rs)

<a id="tray"></a>

### 菜单栏与托盘

[窗口与浮层](#surfaces) → 系统菜单

不打开主窗口也能切换输入设备与风格。

- **macOS / Windows**　显示主窗口、输出风格子菜单、麦克风子菜单、设置、退出。勾选当前项，麦克风可跟随系统，显示扫描中、无权限或无设备。
- **Linux**　原生托盘菜单含显示主窗口、上一个风格、风格和麦克风子菜单、退出。入口由 Linux 宿主实现。

**关联**　[麦克风与录音](#mic) · [润色模式](#styles) · [设置](#settings) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/tray.rs](../../crates/desktop-ui/src/tray.rs) · [platforms/linux/host/src/tray/menu.rs](../../platforms/linux/host/src/tray/menu.rs) · [crates/desktop-ui/src/startup.rs](../../crates/desktop-ui/src/startup.rs)

<a id="notices"></a>

### 通知中心与即时提示

[窗口与浮层](#surfaces) → 铃铛、浮卡和提示条

主侧栏或设置侧栏 → 铃铛。可从后台事件进入相应处理页面。

- **通知中心**　看未读数、总数、时间与严重程度。普通通知可点为已读、全部已读、单条关闭或全部清除。需要处理的提醒保留到问题解决。
- **即时操作**　屏幕浮卡可关闭或执行主次操作，例如复制、查看记录、重试、打开云服务、模型或远程输入。标为已读与完成业务操作分别处理。
- **提示条**　保存成功、操作失败、复制反馈、可撤销的重置或删除。依据具体动作提供立即使用、显示文件、撤销等短时入口。

**关联**　[学词、回退与未存档提醒](#cards) · [云服务](#cloud) · [关于与更新](#about) · [手机与远程输入](#phone) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/notifications.rs](../../crates/desktop-ui/src/notifications.rs) · [crates/desktop-ui/src/toast.rs](../../crates/desktop-ui/src/toast.rs) · [crates/desktop-ui/src/shell.rs](../../crates/desktop-ui/src/shell.rs)

<a id="capsule"></a>

### 录音胶囊浮窗

[窗口与浮层](#surfaces) → 悬浮窗口

聚焦外部输入框 → 录音热键 → 采集 → 确认结束或取消 → 转写 / 润色 → 写入或回退。

- **录音中**　预热、音量波形或流式原文。显示输出风格、翻译目标、智能选麦和素材徽标。当前会话可用时点取消或确认，防止重复结束。
- **选择器**　在支持的会话和平台打开风格或翻译语言菜单，选值、关闭。切换失败提示重选，录音结束或会话变更后旧菜单失效。
- **状态回执**　识别、润色、翻译、连接慢、无语音、处理中、已插入、已替换、取消和失败。普通处理区点击不会隐式取消。
- **返回路径**　正常写回原输入目标。目标变更、权限不足、复制回退或插入未确认时查看提示和历史。连续录音可在上一段处理期间开始下一段。

**关联**　[麦克风与录音](#mic) · [录音胶囊](#capsulestyle) · [文字插入](#insert) · [翻译](#translate) · [听写素材](#materials) · [学词、回退与未存档提醒](#cards) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/capsule/panel.rs](../../crates/desktop-ui/src/capsule/panel.rs) · [crates/desktop-ui/src/capsule/panel/picker.rs](../../crates/desktop-ui/src/capsule/panel/picker.rs) · [crates/desktop-ui/src/capsule/rail.rs](../../crates/desktop-ui/src/capsule/rail.rs) · [crates/desktop-ui/src/capsule/siri.rs](../../crates/desktop-ui/src/capsule/siri.rs) · [crates/desktop-ui/src/capsule/control.rs](../../crates/desktop-ui/src/capsule/control.rs)

<a id="selection"></a>

### 选区润色预览

[窗口与浮层](#surfaces) → 独立可编辑窗口

在其他应用选中文字 → 按选区润色快捷键 → 使用独立书面风格。直接覆盖模式跳过预览。

- **预览**　对照原文和润色结果，直接编辑文本。输入修改要求后回车或点发送，可看上一版、下一版，生成中暂时限制操作。
- **提交**　确认并替换 → 关闭预览归还焦点 → 校验原选区再写入。取消则放弃。空结果、空指令、目标失效、无权限或请求失败分别提示。
- **失败恢复**　可恢复的确认失败会重新显示草稿。无法确认写入时提醒先检查目标。已存结果可通过提醒打开历史。

**关联**　[文字插入](#insert) · [快捷键](#shortcuts) · [润色模式](#styles) · [记录详情与录音操作](#record) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/selection_voice.rs](../../crates/desktop-ui/src/selection_voice.rs) · [crates/desktop-ui/src/capsule/selection.rs](../../crates/desktop-ui/src/capsule/selection.rs) · [crates/desktop-ui/src/capsule/auxiliary.rs](../../crates/desktop-ui/src/capsule/auxiliary.rs)

<a id="answer"></a>

### OpenLess 回答

[窗口与浮层](#surfaces) → 条件窗口 · 入口待核实

问答状态事件可驱动独立回答窗口。当前桌面侧栏与快捷键列表中没有确认到「随便问」常驻入口。

- **窗口行为**　展示当前轮流式回答、滚动阅读和关闭。胶囊关闭、预览、录音、反馈卡或选区窗口占用时不展示该回答层。
- **核对边界**　核心包含提问、编辑、撰写意图。本清单不把后台支持的意图、附件处理或旧文案当作已接通的独立聊天页面。

**关联**　[Web Search](#web) · [选区润色预览](#selection) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/capsule/answer.rs](../../crates/desktop-ui/src/capsule/answer.rs) · [crates/desktop-ui/src/settings/shortcuts.rs](../../crates/desktop-ui/src/settings/shortcuts.rs) · [crates/core/src/selection/intent.rs](../../crates/core/src/selection/intent.rs)

<a id="cards"></a>

### 学词、回退与未存档提醒

[窗口与浮层](#surfaces) → 条件卡片

手改、写入失败、存档失败有不同的后续动作。

- **学词建议**　已开启手改学词 → 对比原应用中的修改 → 记住或不用 → 保存失败可重试，未处理可超时收起。
- **写入回退**　查看未写入内容，复制、关闭。已提示写入状态不明时先检查输入框。
- **未存档**　历史保存无法确认时可复制成稿或原文。提示仅保留最近 4 条、最长 10 分钟，退出清除。此处不能假设历史一定有副本。

**关联**　[感知](#context) · [修正并学习](#learn) · [历史](#history) · [通知中心与即时提示](#notices) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/capsule/cards.rs](../../crates/desktop-ui/src/capsule/cards.rs) · [crates/desktop-ui/src/notifications.rs](../../crates/desktop-ui/src/notifications.rs)

<a id="remote"></a>

### 远程输入网页

[窗口与浮层](#surfaces) → 手机浏览器 · 3 个画面

先在电脑端启用远程输入，打开电脑显示的网址。

- **配对屏**　展开首次设置信任说明，按设备查看证书或描述文件入口、复制链接并核对电脑指纹。输入 6 位码 → 连接或看错误。这里描述产品界面，不代替设备的信任判断。
- **录音屏**　点按 / 按住模式，开始、停止，查看电平、连接状态和识别结果，复制结果。可开关「录音时保持亮屏」和「电脑落字」。手机已存模式优先于电脑默认值。
- **离线屏**　中断显示断开原因，点重新连接。配对失效时回配对屏。

**关联**　[手机与远程输入](#phone) · [回到目录](#index)

**实现**　[shared/assets/remote-input/index.html](../../shared/assets/remote-input/index.html) · [shared/assets/remote-input/app.js](../../shared/assets/remote-input/app.js)

<a id="ios"></a>

## iOS 与键盘

iPhone / iPad

4 个主标签，路由枚举另有 19 个目的地。快捷入口与模态层单列，两个有实现但未找到正常跳转的路由单独标记。

**下级入口**　[概览](#ioshome) · [历史与记录详情](#ioshistory) · [词典](#iosvocab) · [风格与本地详情](#iosstyles) · [风格市场与详情](#iosmarket) · [翻译目标](#iostranslate) · [设置](#iossettings) · [键盘扩展](#keyboard)

- **主导航**　概览、词典、风格、设置。窄屏分层进入详情，宽屏可用侧栏与目录详情分栏。返回时保留对应标签的上下文。
- **快捷入口**　展开或收起浮动菜单 → 风格市场、翻译、历史。词典页额外提供添加新词，风格页额外提供导入风格包。选择模式改为已选数量和批量删除。
- **公共反馈**　确认框、词条编辑浮层、顶部提示、带进度和结果的通知卡、撤销胶囊。可取消、关闭或打开处理结果，按任务能力变化。

**关联**　[概览](#ioshome) · [设置](#iossettings) · [键盘扩展](#keyboard) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Shell/RootShellView.swift](../../apps/ios/App/UI/Shell/RootShellView.swift) · [apps/ios/App/UI/Shell/AppRouteView.swift](../../apps/ios/App/UI/Shell/AppRouteView.swift) · [apps/ios/App/UI/Dialog/DialogAPI.swift](../../apps/ios/App/UI/Dialog/DialogAPI.swift)

<a id="ioshome"></a>

### 概览

[iOS 与键盘](#ios) → 主标签 · home · `home`

首页主要是使用引导和设置快捷入口。

- **轮播**　滑动三个介绍页。语音输入卡进入添加键盘，风格与翻译卡进入目标语言，账户卡进入账户与同步。
- **快捷卡**　语音设置、键盘设置、打字设置、添加键盘。历史从浮动快捷菜单进入。

**关联**　[添加键盘](#iosinstall) · [翻译目标](#iostranslate) · [账户与同步](#iosaccount) · [语音识别](#iosvoice) · [键盘](#ioskeyboard) · [默认打字布局](#iostyping) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Home/HomeScreen.swift](../../apps/ios/App/UI/Screens/Home/HomeScreen.swift)

<a id="ioshistory"></a>

### 历史与记录详情

[iOS 与键盘](#ios) → 快捷菜单 · history / historyDetail · `history / historyDetail`

打开快捷入口 → 历史，按日期浏览，点记录查看详情。

- **列表与筛选**　搜索、起止日期筛选、不限或清除，按今天 / 昨天等分组。快捷操作有复制、重新润色、看详情、单删可撤销，另有多选删除和清空本机历史确认。
- **详情**　查看处理结果、当前风格、识别原文、录音与播放进度、状态、失败原因、日期、时长、识别引擎和润色模型。可复制、播放或停止、重新润色、确认删除。
- **待恢复录音**　未归档的听写 / 翻译可重试或确认删除。语音任务进行中需等待，过期不可用会提示。重试成功只保存至历史，避免向旧输入框再次写入。

**关联**　[风格与本地详情](#iosstyles) · [语音识别](#iosvoice) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/History/HistoryScreen.swift](../../apps/ios/App/UI/Screens/History/HistoryScreen.swift) · [apps/ios/App/UI/Dialog/DialogAPI.swift](../../apps/ios/App/UI/Dialog/DialogAPI.swift)

<a id="iosvocab"></a>

### 词典

[iOS 与键盘](#ios) → 主标签 · vocab · `vocab`

切换词典、按来源和关键词找词，查看启停与使用次数。

**下级入口**　[纠错规则](#iosrules)

- **管理词典**　默认库、新建、编辑、删除，填写名称、选择预设词库和编辑词表。另有清空词库确认，注意与删除自建分组区分。
- **管理词条**　快捷入口添加，点词进入浮层编辑。支持启停、删除、保存和取消，空值、重复、超过 20 字符或保存失败给出反馈。
- **筛选与批量**　清除来源、清除搜索、关闭搜索。进入选择模式 → 多选 → 查看数量 → 确认删选中词条或退出。

**关联**　[纠错规则](#iosrules) · [键盘扩展](#keyboard) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Vocabulary/VocabularyScreen.swift](../../apps/ios/App/UI/Screens/Vocabulary/VocabularyScreen.swift) · [apps/ios/App/UI/Dialog/DialogAPI.swift](../../apps/ios/App/UI/Dialog/DialogAPI.swift)

<a id="iosrules"></a>

#### 纠错规则

[iOS 与键盘](#ios) → [词典](#iosvocab) → 弹层与编辑表单

词典管理 → 纠错规则。

- **规则列表**　查看自动添加和正则标志、开关、编辑、确认删除。空态可添加，完成关闭。
- **表单**　填匹配内容与替换值，开关正则和启用状态，保存或取消。支持字面、单个 {num} 和正则捕获。离线键盘仅用字面规则，完整处理由核心执行。

**关联**　[纠正规则](#rules) · [键盘扩展](#keyboard) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Vocabulary/CorrectionRulesSheet.swift](../../apps/ios/App/UI/Screens/Vocabulary/CorrectionRulesSheet.swift)

<a id="iosstyles"></a>

### 风格与本地详情

[iOS 与键盘](#ios) → 主标签 · styles / styleDetail · `styles / styleDetail`

选择原文或已安装的风格。头部进入市场，快捷菜单导入本地包。

- **列表**　选为当前、查看更多、打开详情，允许移除时可单删或多选移除并确认。无包时引导去市场或本地导入。
- **导入**　文件选择 → 导入进度 → 成功或失败通知。结果回到已安装列表。
- **详情与编辑页**　看版本、基础模式、模型、作者、标签与提示词。可设当前。允许编辑时打开表单改名称、提示词并保存或取消，可移除的包提供确认入口。

**关联**　[风格市场与详情](#iosmarket) · [键盘扩展](#keyboard) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Styles/StylesScreen.swift](../../apps/ios/App/UI/Screens/Styles/StylesScreen.swift) · [apps/ios/App/StyleArchiveImport.swift](../../apps/ios/App/StyleArchiveImport.swift)

<a id="iosmarket"></a>

### 风格市场与详情

[iOS 与键盘](#ios) → 快捷入口 · styleMarket / styleMarketDetail · `styleMarket / styleMarketDetail`

从快捷入口或风格页进入。

- **市场**　搜索、浏览、点赞或取消、安装、查看已安装状态、打开详情。未匹配、加载失败和点赞未保存分别反馈。
- **详情**　看版本和提示词，标注提示词是展示文本。安装后回本地风格使用。此页未见桌面端的投稿和撤回管理。

**关联**　[风格与本地详情](#iosstyles) · [账户与同步](#iosaccount) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Styles/StyleMarketScreen.swift](../../apps/ios/App/UI/Screens/Styles/StyleMarketScreen.swift)

<a id="iostranslate"></a>

### 翻译目标

[iOS 与键盘](#ios) → 快捷入口 · translation · `translation`

首页轮播或快捷菜单 → 翻译。这里管理多个常用目标。

- **目标列表**　查看和设定默认目标、删除目标。空状态提示右上角添加。
- **添加弹层**　点加号 → 搜索语言 → 选择后保存或取消。候选目标供键盘翻译选择器使用。

**关联**　[键盘扩展](#keyboard) · [翻译](#translate) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Styles/TranslationScreen.swift](../../apps/ios/App/UI/Screens/Styles/TranslationScreen.swift)

<a id="iossettings"></a>

### 设置

[iOS 与键盘](#ios) → 主标签 · settings · `settings`

账户卡、输入与文字、界面偏好、关于和条件开发者入口。

**下级入口**　[账户与同步](#iosaccount) · [语音识别](#iosvoice) · [键盘](#ioskeyboard) · [默认打字布局](#iostyping) · [界面语言与外观](#iosappearance) · [开发者模式](#iosdev) · [关于与帮助](#ioshelp)

- **搜索**　按标题或中英文关键词筛选，清空或关闭，空结果提示换词。设置摘要显示引擎、键盘高度、布局、外观或管线。
- **条件入口**　连续轻点底部版本号三次 → 确认开启或退出开发者模式。只有开启后才出现提供商配置入口。
- **布局**　窄屏推入设置详情，宽屏可并列目录与详情。禁用开发者模式后收回其详情。

**关联**　[账户与同步](#iosaccount) · [语音识别](#iosvoice) · [键盘](#ioskeyboard) · [默认打字布局](#iostyping) · [界面语言与外观](#iosappearance) · [开发者模式](#iosdev) · [关于与帮助](#ioshelp) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/SettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/SettingsScreen.swift) · [apps/ios/App/UI/Shell/AppRouteView.swift](../../apps/ios/App/UI/Shell/AppRouteView.swift)

<a id="iosaccount"></a>

#### 账户与同步

[iOS 与键盘](#ios) → [设置](#iossettings) → 设置详情 · account · `account`

从设置账户卡或概览进入。

- **状态与登录**　本机恢复提示、同步方式、上次同步、待同步数和冲突。GitHub 登录、开验证页、取消、续期、确认退出。可取消任务、重试、断开同步或重试断开。
- **配置与保护**　官方 / 自建 WebDAV，自建填 HTTPS 目录、用户名与密码或 Bearer，测试后连接。创建库、确认离线保存恢复词、锁定、解锁、改本机口令。可选口令 12–512 字节，需重复核对。
- **设备与恢复弹层**　地址与远端锚点 → 生成配对请求 → 独立核对指纹 → 批准 → 回执加入。恢复词可配签名回执，缺失时需了解旧版本风险。
- **管理**　选择历史与活动、渠道与服务密钥，基础项固定。保存并同步、逐项解决冲突、补发回执、撤销设备、轮换密钥、创建检查点、清理旧数据。
- **本地恢复**　查看听写、编辑、同步状态，安全重试、隔离异常记录、查看摘要、确认采用本机资料并解除暂停。

**关联**　[可信设备与同步冲突](#devices) · [本地恢复](#recovery) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/AccountSettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/AccountSettingsScreen.swift) · [apps/ios/App/UI/Screens/Settings/VaultAccessSheet.swift](../../apps/ios/App/UI/Screens/Settings/VaultAccessSheet.swift) · [apps/ios/App/UI/Screens/Settings/LocalRecoveryConfirmSheet.swift](../../apps/ios/App/UI/Screens/Settings/LocalRecoveryConfirmSheet.swift)

<a id="iosvoice"></a>

#### 语音识别

[iOS 与键盘](#ios) → [设置](#iossettings) → 设置详情 · speechSettings · `speechSettings / audioEnhancement`

设置或概览快捷卡 → 语音识别。

- **引擎**　苹果系统语音或本地离线模型。模型查看大小、下载进度与预计时间，可取消、重试、切换或确认删除。
- **系统权限**　麦克风与按引擎所需的语音识别权限分列。请求、跳系统设置，区分已拒绝、系统受限、暂不可用和无需该权限。
- **语言与资源**　按引擎选择中英混合、简繁中文、英、日、韩等识别语言或简繁输出倾向。看运行状态，准备或下载所需系统资源。
- **采集与后台**　选择自动、仅键盘、仅画中画。启用 / 停止画中画，开关退后台自动保活。
- **声音**　直接开关人声降噪。另有 audioEnhancement 路由实现同一开关，未找到独立跳转按钮。

**关联**　[开发者模式](#iosdev) · [键盘](#ioskeyboard) · [键盘扩展](#keyboard) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/VoiceSettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/VoiceSettingsScreen.swift) · [apps/ios/App/UI/Dialog/SpeechAssetProgress.swift](../../apps/ios/App/UI/Dialog/SpeechAssetProgress.swift)

<a id="ioskeyboard"></a>

#### 键盘

[iOS 与键盘](#ios) → [设置](#iossettings) → 设置详情 · keyboardSettings · `keyboardSettings`

看缩略预览，调整高度、语音位置、手势与触感。

**下级入口**　[添加键盘](#iosinstall) · [试用键盘](#iostrial)

- **键盘高度**　90%、100%、110%、120% 四档，实时预览，可重置。
- **语音**　按钮放顶部工具栏、底部按键行或仅长按空格。空格长按行为可选按住录音或移动光标。
- **反馈与安装**　震动强度关闭 / 轻柔 / 标准 / 强劲。查看共享状态、进入添加与切换说明或试用键盘。

**关联**　[添加键盘](#iosinstall) · [试用键盘](#iostrial) · [默认打字布局](#iostyping) · [键盘扩展](#keyboard) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/KeyboardSettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/KeyboardSettingsScreen.swift)

<a id="iosinstall"></a>

##### 添加键盘

[iOS 与键盘](#ios) → [设置](#iossettings) → [键盘](#ioskeyboard) → 步骤页 · keyboardInstallation · `keyboardInstallation`

概览、键盘设置、帮助中心均可进入。

- **安装说明**　打开系统设置 → 通用 → 键盘 → 添加 OpenLess → 按需开启完全访问 → 回到输入框长按地球键切换。
- **状态检查**　共享容器与完全访问分列，显示未就绪、未开启、待键盘确认或最近已确认。基础打字与共享偏好、语音控制的要求不同。

**关联**　[试用键盘](#iostrial) · [键盘扩展](#keyboard) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/KeyboardSettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/KeyboardSettingsScreen.swift)

<a id="iostrial"></a>

##### 试用键盘

[iOS 与键盘](#ios) → [设置](#iossettings) → [键盘](#ioskeyboard) → 试用页 · keyboardTrial · `keyboardTrial`

键盘设置 → 试用键盘。

- **试用**　输入文字、切换键盘，使用语音按钮点按开始、再次点按结束，观察录音反馈与文本结果。

**关联**　[键盘扩展](#keyboard) · [语音识别](#iosvoice) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/KeyboardSettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/KeyboardSettingsScreen.swift)

<a id="iostyping"></a>

#### 默认打字布局

[iOS 与键盘](#ios) → [设置](#iossettings) → 设置详情 · typingSettings · `typingSettings`

设置或概览的打字设置快捷卡。

- **布局与反馈**　中文全拼 / 英文键盘，震动强度四档、按键声音。震动强度也能从键盘页修改。
- **智能输入**　句首自动大写、智能标点、英文联想与自动纠错、模糊拼音。

**关联**　[键盘](#ioskeyboard) · [键盘扩展](#keyboard) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/TypingSettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/TypingSettingsScreen.swift)

<a id="iosappearance"></a>

#### 界面语言与外观

[iOS 与键盘](#ios) → [设置](#iossettings) → 设置详情 · interfacePreferences · `interfacePreferences`

改显示偏好，不改变语音识别语言、翻译目标或键盘布局。

- **语言与主题**　跟随系统 / 简体中文 / English。应用外观跟随系统 / 浅色 / 深色。
- **强调色**　晴空蓝、靛蓝、青绿、翠绿、活力橙、莓果粉、石墨灰。同步到键盘失败可重试。

**关联**　[iOS 与网页样式](#iostokens) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/InterfacePreferencesScreen.swift](../../apps/ios/App/UI/Screens/Settings/InterfacePreferencesScreen.swift) · [apps/ios/App/InterfacePreferences.swift](../../apps/ios/App/InterfacePreferences.swift)

<a id="iosdev"></a>

#### 开发者模式

[iOS 与键盘](#ios) → [设置](#iossettings) → 隐藏设置 · developerMode · `developerMode`

设置底部三击版本号并确认后进入，退出有确认。

- **管线**　传统处理 / 全模态。传统可开关大模型润色后处理。分组配置本地与云端识别、文字润色或全模态提供商。
- **提供商列表**　添加、选择、编辑、测试连接、下载离线模型、删除提供商与密钥。查看已选、本地、实时、下载或未配置状态。
- **配置表单**　选提供商、协议、名称、地址和模型，支持获取列表或重试。历史上限继承、关闭、自定义 1–60 分钟。密钥粘贴、显隐、清空或留空保留，可存后设当前并同步键盘配置。

**关联**　[语音识别](#iosvoice) · [AI 与模型](#services) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/DeveloperSettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/DeveloperSettingsScreen.swift) · [apps/ios/App/UI/Screens/Settings/SettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/SettingsScreen.swift)

<a id="ioshelp"></a>

#### 关于与帮助

[iOS 与键盘](#ios) → [设置](#iossettings) → 设置详情 · 3 个可见入口 · `help / releaseNotes / privacy / licenses`

设置 → 关于。帮助、数据与认证、开源许可共用内容模板。

- **帮助中心**　添加与切换键盘说明、系统限制和添加键盘跳转。
- **数据与认证**　说明录音触发、密钥保存、键盘本地处理与提供商处理。
- **开源许可**　查看许可文件和内容。
- **版本说明**　releaseNotes 路由和内容存在，当前设置列表中未找到跳转。版本号三击是开发者开关。

**关联**　[添加键盘](#iosinstall) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/HelpAboutScreen.swift](../../apps/ios/App/UI/Screens/Settings/HelpAboutScreen.swift) · [apps/ios/App/UI/Screens/Settings/SettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/SettingsScreen.swift)

<a id="keyboard"></a>

### 键盘扩展

[iOS 与键盘](#ios) → 外部 App 内

在系统输入框切换到 OpenLess 键盘。基础打字、剪贴板与语音控制是不同的使用路径。

- **键面**　中英文、数字与符号切换，大小写、候选条展开收起、联想纠错、长按和滑动选字、退格、换行、切换输入法，支持空格触控板移动光标。
- **语音**　工具栏、底部或空格按住说话 → 录音浮层 → 松开结束或滑动取消 → 插入结果。根据权限和采集方式使用本机、主应用或画中画路径。
- **润色与翻译**　选风格或原文。翻译可上滑选语言、上一组 / 下一组、松开翻译或取消。润色失败可重试或插入原文，提供撤销入口。
- **剪贴板面板**　读取或保存当前系统剪贴板，查看本地历史、预览、插入、置顶 / 取消置顶、删除、确认清空本地历史。关闭返回键面，系统剪贴板不随之清空。

**关联**　[添加键盘](#iosinstall) · [语音识别](#iosvoice) · [键盘](#ioskeyboard) · [默认打字布局](#iostyping) · [翻译目标](#iostranslate) · [回到目录](#index)

**实现**　[apps/ios/Keyboard/KeyboardViewController.swift](../../apps/ios/Keyboard/KeyboardViewController.swift) · [apps/ios/Keyboard/DictusChrome.swift](../../apps/ios/Keyboard/DictusChrome.swift) · [apps/ios/Keyboard/Application/KeyboardVoiceCoordinator.swift](../../apps/ios/Keyboard/Application/KeyboardVoiceCoordinator.swift) · [apps/ios/Keyboard/TranslationArcView.swift](../../apps/ios/Keyboard/TranslationArcView.swift) · [apps/ios/Keyboard/KeyboardClipboardPanel.swift](../../apps/ios/Keyboard/KeyboardClipboardPanel.swift)

<a id="migration"></a>

## 迁移中的端

Android / HarmonyOS

本节记录仓库内有代码的界面和接入边界。不能据此判断已发版本或真机可用范围。

**下级入口**　[Android 原生主界面](#android) · [Android 原生辅助界面](#androidtools) · [鸿蒙宿主与输入法](#harmony)

- **分发边界**　Android 原生宿主标记尚不可分发。鸿蒙主 Web 内容依赖单独提供的构建产物，仓库内可核实外壳、云同步和输入法。未把历史安装包、演示稿或命令行作为当前页面计数。

**关联**　[Android 原生主界面](#android) · [鸿蒙宿主与输入法](#harmony) · [回到目录](#index)

**实现**　[docs/development/future-platforms.md](../../docs/development/future-platforms.md) · [platforms/android/README.zh.md](../../platforms/android/README.zh.md) · [platforms/harmony/README.zh.md](../../platforms/harmony/README.zh.md)

<a id="android"></a>

### Android 原生主界面

[迁移中的端](#migration) → 迁移中 · 数据预览

主壳有概览、历史、词典、设置、风格分区。连接失败可重试，尚未接入的操作显示提示。

- **概览与录音卡**　当前保留记录、今日次数与字符、时长、输入法及悬浮窗状态。按能力显示麦克风解释与授权，授权后再点开始，停止 / 取消 → 看原文与结果 → 复制。未接入时明确提示，主卡不自动写入外部输入框。
- **历史**　分页加载更多 → 记录弹窗对照原文与结果、录音状态、复制、完成。播放、导出和重处理仍在迁移。
- **词典**　看词条、启停状态，新增或编辑词和备注，确认启停或删除。写入受宿主能力限制，保存结果不确定时关闭刷新核对。
- **风格**　我的风格只读预览，市场与翻译目标显示迁移说明。编辑、启用、导入和翻译写入未接全。
- **设置**　外观、保留天数与调试录音、ASR / LLM 渠道与凭据配置状态、云同步。按能力可改保留策略、设首选、启停、改名、删除渠道及凭据。受账户绑定限制，密钥编辑、测试和部分系统入口未接入。

**关联**　[Android 原生辅助界面](#androidtools) · [回到目录](#index)

**实现**　[platforms/android/app/src/main/java/com/openless/app/MainActivity.kt](../../platforms/android/app/src/main/java/com/openless/app/MainActivity.kt) · [platforms/android/app/src/main/java/com/openless/app/mainui/screens/NativeMainScreen.kt](../../platforms/android/app/src/main/java/com/openless/app/mainui/screens/NativeMainScreen.kt) · [platforms/android/app/src/main/java/com/openless/app/mainui/capture/MainRecordingCard.kt](../../platforms/android/app/src/main/java/com/openless/app/mainui/capture/MainRecordingCard.kt) · [platforms/android/rust/src/lib.rs](../../platforms/android/rust/src/lib.rs)

<a id="androidtools"></a>

### Android 原生辅助界面

[迁移中的端](#migration) → 独立 Activity 与输入法

清单中有独立窗口或模块，主界面未必逐一接通。

- **键盘设置**　按键区高度、底部抬高、1∶1 预览和恢复默认。按键震动、强度和时长，Google 拼音云候选、公共词库周更、模糊音、英文单词提示。
- **调试与个性数据**　后台活动授权、进程重启与恢复统计、笔画调频、联想学习、拼音词典数量、分项导入导出键盘数据、云笔记提交地址和令牌、识别来源、构建信息。
- **输入法与授权**　打字、候选、笔画、草稿、语音、剪贴板和模式栏，含悬浮服务以及麦克风、悬浮窗、Shizuku 权限界面。选区语音编辑仍有迁移提示。
- **云同步**　状态、立即同步 / 取消、范围、GitHub、官方或自建 WebDAV、测试、创建与锁定、改口令、配对审批与回执、设备撤销、冲突选择、恢复词、检查点与清理、本地恢复、断开与退出。
- **本地配置迁移**　导出脱敏或个人 .omb，可选凭据密码。导入 .omb 或旧 JSON → 预览 → 合并 / 替换 → 逐条选冲突 → 确认应用。历史、统计和系统权限不随之替换。

**关联**　[Android 原生主界面](#android) · [回到目录](#index)

**实现**　[platforms/android/app/src/main/AndroidManifest.xml](../../platforms/android/app/src/main/AndroidManifest.xml) · [platforms/android/kotlin/OpenLessKeyboardSettingsActivity.kt](../../platforms/android/kotlin/OpenLessKeyboardSettingsActivity.kt) · [platforms/android/kotlin/OpenLessCloudSyncActivity.kt](../../platforms/android/kotlin/OpenLessCloudSyncActivity.kt) · [platforms/android/kotlin/OpenLessLocalMigrationActivity.kt](../../platforms/android/kotlin/OpenLessLocalMigrationActivity.kt) · [platforms/android/kotlin/OpenLessImeService.kt](../../platforms/android/kotlin/OpenLessImeService.kt) · [platforms/android/kotlin/OpenLessOverlayService.kt](../../platforms/android/kotlin/OpenLessOverlayService.kt)

<a id="harmony"></a>

### 鸿蒙宿主与输入法

[迁移中的端](#migration) → 原生外壳 · 内容有缺口

主应用启动本地服务，成功后加载独立 Web 内容，失败可展开错误详情和重试。

- **云同步页**　GitHub 与官方 / 自建 WebDAV、范围、连接测试、创建与本机口令、锁定 / 解锁、配对与批准、回执加入、恢复词输入、设备与冲突、密钥轮换、检查点与旧数据清理、本地恢复、断开与退出。
- **输入法面板**　中英文、符号和长按预览，候选展开、空格长按语音、润色模式、待提交时确认已写入 / 重试 / 取消，快捷工具位长按编辑、字号、浮动键盘拖动与缩放、恢复固定。
- **输入法工具**　打开应用设置、切换系统输入法、云候选、公共词库更新、按键音，以及剪贴板授权、刷新、粘贴和清空记录。
- **内容边界**　Index 引用 web/index.html，独立 Web 包未作为当前仓库的可核实主应用源码提供。手机远程输入网页是另一条产品路径。

**关联**　[远程输入网页](#remote) · [回到目录](#index)

**实现**　[platforms/harmony/entry/src/main/ets/pages/Index.ets](../../platforms/harmony/entry/src/main/ets/pages/Index.ets) · [platforms/harmony/entry/src/main/ets/pages/CloudSync.ets](../../platforms/harmony/entry/src/main/ets/pages/CloudSync.ets) · [platforms/harmony/entry/src/main/ets/pages/InputMethodPanel.ets](../../platforms/harmony/entry/src/main/ets/pages/InputMethodPanel.ets) · [docs/development/future-platforms.md](../../docs/development/future-platforms.md)

<a id="journeys"></a>

## 跨页任务

按用户目标追踪

同一功能可能同时用到设置、外部输入框、悬浮窗和历史。每条路线包含正常结束和常见恢复分支。

**下级入口**　[第一次把语音写入其他应用](#first) · [找回一条没写好的听写](#recoverflow) · [让某个应用始终使用指定风格](#autoflow) · [开启一次录音翻译](#translateflow) · [只改写选中的文字](#selectflow) · [用手机给电脑输入](#phoneflow) · [第一次用 iOS 键盘听写](#keyflow)

- **导航说明**　下面按任务串联不同页面。页面清单记录每个地方能做什么，这里关注完成一件事要经过哪些入口。

**关联**　[桌面端](#desktop) · [窗口与浮层](#surfaces) · [iOS 与键盘](#ios) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/shell.rs](../../crates/desktop-ui/src/shell.rs) · [crates/desktop-ui/src/settings/mod.rs](../../crates/desktop-ui/src/settings/mod.rs)

<a id="first"></a>

### 第一次把语音写入其他应用

[跨页任务](#journeys) → 桌面 · 首次与日常

主应用做配置，真正的听写通常发生在其他应用。

- **01　准备**　启动 → 引导选语言 → 允许麦克风 → macOS 检查辅助功能。缺授权到权限与数据复查，监听仍失败时重试或重启。
- **02　连接**　选传统 → 配置 ASR → 按需配置 LLM，或选多模态配音频模型。手动验证，录制快捷键，进入概览。跳过时从服务状态入口补配。
- **03　采集**　在外部应用点输入框 → 按热键开始 → 看胶囊电平或字幕 → 再按一次 / 松开结束，也可取消。按录音方式决定能否 Enter 或静音结束。
- **04　交付**　识别 → 纠错 → 按风格、策略和翻译状态处理 → 检查目标 → 写入。识别失败看录音是否可重转，润色失败先取原文，插入未确认先核对输入框再复制。

**关联**　[入门引导](#guide) · [权限与数据](#privacy) · [AI 与模型](#services) · [麦克风与录音](#mic) · [录音胶囊浮窗](#capsule) · [历史](#history) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/guide/mod.rs](../../crates/desktop-ui/src/guide/mod.rs) · [crates/desktop-ui/src/settings/general.rs](../../crates/desktop-ui/src/settings/general.rs) · [crates/desktop-ui/src/capsule/panel.rs](../../crates/desktop-ui/src/capsule/panel.rs) · [crates/desktop-ui/src/history/detail.rs](../../crates/desktop-ui/src/history/detail.rs)

<a id="recoverflow"></a>

### 找回一条没写好的听写

[跨页任务](#journeys) → 桌面 · 三条恢复路径

从概览最近识别、通知或历史进入。

- **识别有误**　选记录 → 有音频则播放定位 → 重新转录 → 查看并复制。无音频时只能处理已有文字。若是反复误识别，可转纠正规则或词典。
- **表达不对**　选记录 → 重新润色 → 选择风格 → 对比版本 → 复制，速记可直接应用。需要长期学习时，回到普通历史 → 修正并学习 → 检查修正 → 确认候选。
- **没有存入历史**　从未存档提醒先复制成稿或原文，再核对输入框。关闭应用或超过暂存期限后不能依赖该入口。

**关联**　[记录详情与录音操作](#record) · [修正并学习](#learn) · [学词、回退与未存档提醒](#cards) · [速记](#notes) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/history/detail.rs](../../crates/desktop-ui/src/history/detail.rs) · [crates/desktop-ui/src/history/feedback.rs](../../crates/desktop-ui/src/history/feedback.rs) · [crates/desktop-ui/src/capsule/cards.rs](../../crates/desktop-ui/src/capsule/cards.rs)

<a id="autoflow"></a>

### 让某个应用始终使用指定风格

[跨页任务](#journeys) → 桌面 · 风格分发与选择

从寻找风格走到下一次录音验证。

- **01　获取**　风格 → 风格市场 → 搜索 → 打开详情 → 安装。也可从润色模式新建或导入 ZIP。要作为全局默认才需要手动激活。
- **02　分配**　风格 → 自动风格 → 搜索目标应用 → 指定风格。未找到时先在该应用听写一次。要复用到一组应用则配置分类及成员。
- **03　验证**　回目标应用录音 → 看胶囊风格 → 核对历史结果。若与预期不符，按应用、分类、手选的顺序检查，临时绕过可用跳过快捷键。

**关联**　[风格市场](#market) · [润色模式](#styles) · [自动风格](#routing) · [快捷键](#shortcuts) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/styles/marketplace.rs](../../crates/desktop-ui/src/styles/marketplace.rs) · [crates/desktop-ui/src/styles/cards.rs](../../crates/desktop-ui/src/styles/cards.rs) · [crates/desktop-ui/src/styles/routing.rs](../../crates/desktop-ui/src/styles/routing.rs)

<a id="translateflow"></a>

### 开启一次录音翻译

[跨页任务](#journeys) → 桌面 · 三个设置位置

目标、触发方式和输出样式分别保存。

- **01　选语言**　工具 → 翻译 → 勾工作语言，选目标。目标不能与唯一工作语言相同。查看继承的当前风格。
- **02　选触发**　设置 → 快捷键确认翻译键。使用默认 Shift 时，再到通用 → 录音翻译设短按次数。
- **03　使用**　回输入框 → 开始录音 → 按规定次数触发 → 看胶囊目标语言 → 结束并检查写入。录音中再次触发可关。未生效先查目标和按键冲突。

**关联**　[翻译](#translate) · [录音翻译](#shift) · [快捷键](#shortcuts) · [润色模式](#styles) · [录音胶囊浮窗](#capsule) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/translation.rs](../../crates/desktop-ui/src/translation.rs) · [crates/desktop-ui/src/settings/general.rs](../../crates/desktop-ui/src/settings/general.rs) · [crates/desktop-ui/src/settings/shortcuts.rs](../../crates/desktop-ui/src/settings/shortcuts.rs)

<a id="selectflow"></a>

### 只改写选中的文字

[跨页任务](#journeys) → 桌面 · 无需录音

与听写使用不同的风格和输出策略。

- **01　配置**　风格 → 润色模式 → 选区润色 → 用于选区。设置 → 通用 → 文字插入 → 录制选区键，选择预览确认。
- **02　执行**　回外部应用选中文字 → 触发选区键 → 对照原文 → 直接改稿或发送修改要求 → 上一版 / 下一版 → 确认并替换。
- **03　退出**　取消不改选区。无选中文字、授权不足或写入不明看提醒。选直接覆盖时跳过预览步骤。

**关联**　[润色模式](#styles) · [文字插入](#insert) · [选区润色预览](#selection) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/general.rs](../../crates/desktop-ui/src/settings/general.rs) · [crates/desktop-ui/src/styles/cards.rs](../../crates/desktop-ui/src/styles/cards.rs) · [crates/desktop-ui/src/capsule/selection.rs](../../crates/desktop-ui/src/capsule/selection.rs)

<a id="phoneflow"></a>

### 用手机给电脑输入

[跨页任务](#journeys) → 手机浏览器与电脑

与 iOS 键盘向当前手机应用输入的路径区分。

- **01　电脑**　设置 → 通用 → 手机与远程输入 → 开启 → 确认服务状态与地址，保留指纹与配对码。
- **02　手机**　同一局域网打开网址 → 展开首次设置，核对证书信息 → 输入当前六位码 → 连接。无法核实时停止连接。
- **03　交付**　电脑聚焦目标 → 手机上开电脑落字 → 按住或点按录音 → 结束 → 核对电脑文字。关闭落字可在手机看结果并复制。断开时重连，移除配对后重新输入码。

**关联**　[手机与远程输入](#phone) · [远程输入网页](#remote) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/settings/remote.rs](../../crates/desktop-ui/src/settings/remote.rs) · [shared/assets/remote-input/app.js](../../shared/assets/remote-input/app.js)

<a id="keyflow"></a>

### 第一次用 iOS 键盘听写

[跨页任务](#journeys) → iOS · 跨应用

主应用 → 系统设置 → 第三方输入框 → 键盘扩展 → 结果或恢复。

- **01　安装**　概览 → 添加键盘 → 系统设置添加 OpenLess → 需要语音控制时开启完全访问 → 在输入框切换到该键盘后核对状态。
- **02　准备**　语音识别 → 选引擎 → 准备资源和必要权限 → 选采集方式。键盘设置 → 选按钮位置与空格行为 → 试用键盘。
- **03　输出**　在目标应用长按地球键切换 → 选风格或翻译目标 → 发起录音并结束 → 检查写入。润色未完成可插入原文或重试。待恢复录音从主应用历史处理。

**关联**　[添加键盘](#iosinstall) · [语音识别](#iosvoice) · [试用键盘](#iostrial) · [键盘扩展](#keyboard) · [历史与记录详情](#ioshistory) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Screens/Settings/KeyboardSettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/KeyboardSettingsScreen.swift) · [apps/ios/App/UI/Screens/Settings/VoiceSettingsScreen.swift](../../apps/ios/App/UI/Screens/Settings/VoiceSettingsScreen.swift) · [apps/ios/Keyboard/Application/KeyboardVoiceCoordinator.swift](../../apps/ios/Keyboard/Application/KeyboardVoiceCoordinator.swift)

<a id="tokens"></a>

## 设计 Token 与组件

前端重构参考

现有实现以桌面 GPUI、iOS SwiftUI 和远程网页三套为主。这里记录当前值与使用场景，不改设计值。

**下级入口**　[组件库与动效调试](#gallery) · [iOS 与网页样式](#iostokens) · [重构时要一起核对的界面](#patterns)

- **起点**　桌面端进入主窗口后按 ⌘ / Ctrl ＋ Shift ＋ G 可看组件展示，⌘ / Ctrl ＋ Shift ＋ M 可调动效。两者都不是设置目录项。
- **间距 space**　INSET 4、ITEM 8、CONTROL 12、GROUP 16、SECTION 24、PAGE 32、HERO 48。数值为设计点，分隔线与滚动条等另有逻辑像素。
- **字号 type_size**　CAPTION 11、SMALL 12、CONTROL 13、BODY 14、NAVIGATION 15、HEADING 18、SECTION 21、TITLE 26、DISPLAY 28。
- **尺寸**　控件高 COMPACT 28、DEFAULT 34、LARGE 40、ROW 44。图标 XS 12、SM 14、MD 16、LG 20。
- **圆角 radius**　MICRO 4、SM 8、MD 12、LG 16、XL 20、CARD_SM 24、CARD 28、DIALOG 32。嵌套圆角考虑父容器和内边距。定义在 widgets.rs。
- **颜色与层次**　Palette 负责浅深色、背景、卡片、侧栏、表面、文本和强调色。StatusTone 分中性、强调、成功、警告、危险、弱化。另有焦点环、次级与禁用、发丝线、浮层和阴影。
- **组件**　按钮有主、次、幽灵、危险和低强调五种，紧凑 / 默认 / 大三档。另有徽标、复选、单选、进度、键帽、分区标题。既有按钮、分段与布局还分布在 widgets.rs。

**关联**　[组件库与动效调试](#gallery) · [iOS 与网页样式](#iostokens) · [重构时要一起核对的界面](#patterns) · [外观与语言](#appearance) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/ui/design_tokens.rs](../../crates/desktop-ui/src/ui/design_tokens.rs) · [crates/desktop-ui/src/widgets.rs](../../crates/desktop-ui/src/widgets.rs) · [crates/desktop-ui/src/ui/components.rs](../../crates/desktop-ui/src/ui/components.rs)

<a id="gallery"></a>

### 组件库与动效调试

[设计 Token 与组件](#tokens) → 内部工具 · 桌面

可用现成面板对照真实控件，不能把面板计入普通产品导航。

- **组件库**　⌘ / Ctrl ＋ Shift ＋ G 打开或收起。Tokens 看色板与字号，Icons & Motion 看图标、数字和进度，Controls 看按钮、输入与选择，Feedback & Overlays 看提示条、弹窗与确认。Esc 可关闭。
- **动效面板**　⌘ / Ctrl ＋ Shift ＋ M 切换。调速度、菜单 / 子菜单、面板、预览、工具栏、工具提示、折叠、列表、提示条和转场参数，重放、按类重置、复制 Token 或关闭。
- **动效时间**　悬停 120 ms，小型进入 / 退出 180 / 120 ms，中型 200 / 140 ms，大型 220 / 140 ms。另有各场景偏移、错峰、透明度、缓动与减弱动效处理。

**关联**　[设计 Token 与组件](#tokens) · [重构时要一起核对的界面](#patterns) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/actions.rs](../../crates/desktop-ui/src/actions.rs) · [crates/desktop-ui/src/ui/gallery.rs](../../crates/desktop-ui/src/ui/gallery.rs) · [crates/desktop-ui/src/motion/tuning.rs](../../crates/desktop-ui/src/motion/tuning.rs) · [crates/desktop-ui/src/motion/timing.rs](../../crates/desktop-ui/src/motion/timing.rs)

<a id="iostokens"></a>

### iOS 与网页样式

[设计 Token 与组件](#tokens) → 跨端差异

不同端的同名尺寸有各自数值。

- **iOS 间距**　页面 16、分区 24、卡片 16、项目 12，底部 Dock 与搜索预留 104 / 84 pt。使用系统文字与自适应布局，考虑横竖屏和分栏。
- **iOS 圆角**　卡片 24、面板 20、Sheet 28、控件与方块 12、内层 8、标签 6 pt。动态前景、背景层级、分隔、成功、危险与用户强调色独立定义。
- **iOS 动效**　菜单、弹层、预览、背景退让、工具栏、折叠、列表各有曲线与时长。组件还要保留触感、动态字号和系统版本适配。
- **远程网页**　CSS 自定义属性管理浅深色、文字、表面和反馈，录音主按钮、电平、连接状态和系统安全区属于网页自有交互。

**关联**　[界面语言与外观](#iosappearance) · [远程输入网页](#remote) · [回到目录](#index)

**实现**　[apps/ios/App/UI/Design/AppDesign.swift](../../apps/ios/App/UI/Design/AppDesign.swift) · [apps/ios/App/UI/Design/AdaptiveLayout.swift](../../apps/ios/App/UI/Design/AdaptiveLayout.swift) · [apps/ios/App/UI/Design/LiquidGlassChrome.swift](../../apps/ios/App/UI/Design/LiquidGlassChrome.swift) · [apps/ios/App/UI/Design/MotionAndLoadingPrimitives.swift](../../apps/ios/App/UI/Design/MotionAndLoadingPrimitives.swift) · [shared/assets/remote-input/style.css](../../shared/assets/remote-input/style.css) · [shared/motion.css](../../shared/motion.css)

<a id="patterns"></a>

### 重构时要一起核对的界面

[设计 Token 与组件](#tokens) → 建议 · 非新增功能

从现有页面提取共用控件和状态，便于拆分设计任务。

- **导航与尺寸**　主侧栏宽 226、导航行 32，设置内容内缩 28、最大宽 1056。用概览、历史分栏、设置长表单核对窄窗、110% 缩放、长文案、滚动和键盘焦点。
- **选择与输入**　用录音页验证开关后展开、设备权限和电平。用渠道页验证排序、显隐密钥、校验、连接测试、外部更新冲突与离开保护。
- **列表与批量**　词典选择栏、市场卡片、历史列表覆盖全空、无匹配、加载、选中、批量、不可用、删除、撤销与不可撤销差异。
- **浮层与反馈**　确认气泡、全局表单、预览、提示条、通知中心、录音胶囊分别检查遮挡、焦点恢复、Esc、过期和后台完成。不能让自动消失的提示承载唯一恢复动作。
- **数据可视化**　概览看活动，用量看调用。分别验证无数据、未上报、部分覆盖、零值、极长数值与深色对比。
- **优先梳理**　录音 / 高级功能共用麦克风，通用 / 高级功能都有文字插入，翻译跨工具和两个设置位置。定义唯一偏好归属后，其余页面用明确的快捷入口。

**关联**　[概览](#overview) · [记录详情与录音操作](#record) · [添加与编辑渠道](#channel) · [通知中心与即时提示](#notices) · [录音胶囊浮窗](#capsule) · [回到目录](#index)

**实现**　[crates/desktop-ui/src/shell.rs](../../crates/desktop-ui/src/shell.rs) · [crates/desktop-ui/src/settings/mod.rs](../../crates/desktop-ui/src/settings/mod.rs) · [crates/desktop-ui/src/actions.rs](../../crates/desktop-ui/src/actions.rs) · [crates/desktop-ui/src/ui/popconfirm.rs](../../crates/desktop-ui/src/ui/popconfirm.rs) · [crates/desktop-ui/src/skeleton.rs](../../crates/desktop-ui/src/skeleton.rs)
