# PR #1276：官方 Search 样式与剩余选择控件收口

## 改动

- 保留官方 ArkUI `Search`。核查主应用全部 Search 入口：`SearchField` 用于词典、规则、市场宽布局和设置的 `PinnedSearchBar`；`MarketSearchBar` 复用于市场、历史和翻译。
- 两处 Search 统一为 48vp 高、24vp 圆角、正文/占位文字同字号、20vp 搜索/清除图标。显式清零主题默认外边距与外层 padding，页面容器独占 gutter；设置最小宽度为零，避免窄窗口撑开布局。保留原生文本及清除行为，不叠放自绘图标。
- 占位文字和两侧图标使用 `Palette.text2()`，背景继续使用浅色/暗黑资源适配的 card/cardAlt；浮动搜索保留 card 阴影，内嵌搜索使用 cardAlt，避免平面背景丢失层次。
- 浮动搜索仅在展开时分配 48vp 关闭按钮槽位，关闭按钮不收缩，搜索输入分配剩余宽度。不再在收起时留下右侧空洞。
- 历史多选卡片以原生 `Checkbox` 替换 Unicode 勾选符号。选中状态来自页面，onChange 仅对有效用户变更通知 owner；子控件消耗点击并隔离按键，避免和卡片重复激活。
- 词典多选以原生圆形 `Checkbox` 替换 Text + 背景 + 描边手绘控件。整行原生 Button 保持唯一选择入口，子 Checkbox 不抢触摸、焦点或无障碍节点，行保留 accessibilitySelected。
- 检查现有系统组件使用：共享开关为 Toggle、选项为 Select/SegmentButton/ChipGroup、分组为 SubHeader、加载为 LoadingProgress、上下文操作为原生 Menu。没有将普通状态标签、导航标记和业务专用交互机械替换为不匹配的组件。

## 最终验证

- `node --test openless-all/app/scripts/harmony*.test.*`：**341 passed / 0 failed / 0 skipped**。新增搜索尺寸/边距/圆角/槽位约束，以及历史 Checkbox owner 写入、禁用状态和词典单一入口回归。
- `devecocli check lint openless-all/harmony/entry/src/main/ets --format json`：**0 errors / 128 warnings**；未关闭 lint 规则。
- staging `/data-win/openless-cache/agent/scratch/b1-1592462`：清除 `entry/build`、`build`、`.hvigor`，完整替换 ETS 后执行原生 `assembleHap --no-daemon`：**BUILD SUCCESSFUL，34 executed / 0 up-to-date**。复用已有 Rust/Rime 资产并设置其 OPENLESS_RIME_PREFIX，没有设置或覆写 CARGO_TARGET_DIR。构建后比对 **93 个 ETS 文件全部一致**。
- `verify-harmony-resource-ids.py`：**75 references match restool**；原有构建脚本签名前资源门禁没有修改。
- `git diff --check` 通过；三个禁改文件 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets` 无改动。没有新增 AttributeModifier 动画调用，所用样式/Checkbox API 均为 API 23 已有能力。
- 验证日志：`/data-win/openless-cache/agent/scratch/harmony-search-closeout/`。

本轮不运行 AOCI、不执行 git push。HAP 未签名；没有进行安装、真机浅色/暗黑/窄屏视觉验收，不能将源码与编译验证等同于设备视觉验收。
