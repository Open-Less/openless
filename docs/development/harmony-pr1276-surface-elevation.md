# PR #1276 — 主应用 / 设置表面层级补齐

基线：`fbeeb04cd`，分支 `harmony-ime-alignment`。

## 视觉对齐

对照 `docs/design/mobile-ui-wireframe.html` 的 surface-2、card-border、card-shadow 和暗色无阴影约定：

- 浅色普通底布从近白调整为 `#F0F2F6`，白色卡片保持不变；内嵌表面采用 HTML 的 `#E3E6EC`，形成底布 / 卡片 / 内嵌控件的层级。天空底布及五种强调色保持原样。
- Surface、Group 与首页轮播、指标、工具卡片补齐原生 `1px` 描边。新增 Palette.surfaceEdge 复用现有语义资源：浅色 8% 深色、暗色 8% 白色；分隔线仍使用原有独立令牌。
- 保留卡片原有柔和阴影与圆角。设置卡片继续使用 24vp 圆角，两种底布均采用 10vp / Y=2vp 的轻柔接触阴影；暗色资源仍为完全透明，依赖色阶及细边而非灰雾建立层级。
- 设置分组继续使用官方 SubHeader，以 primaryTitle 增强字重/主次关系；首页标题、列表主副文案及官方 ComposeListItem 保留。设置根列表组间留白由 14vp 增至 24vp，组内仍保持紧凑。
- 原有按钮、浮层专用阴影继续保留，没有将卡片阴影套用到 Dock 或叠加新的动画阴影。

## 最终验证

- `node --test openless-all/app/scripts/harmony*.test.*`：**344 passed / 0 failed / 0 skipped**。新增三个表面层级回归；更新明确改变的底布及设置标题/阴影预期，不放宽其他断言。
- `devecocli check lint openless-all/harmony/entry/src/main/ets --format json`：**0 errors / 128 warnings**，CLI 汇总 33 files；未屏蔽规则。
- staging `/data-win/openless-cache/agent/scratch/b1-1592462`：清除 `entry/build`、`build`、`.hvigor` 并完整替换 ETS 与 resources，复用既有 Rust/Rime 产物，原生 `assembleHap --no-daemon`：**BUILD SUCCESSFUL，34 executed / 0 up-to-date**。构建后核对当前 ETS/TS 与资源，**245 files identical**。
- `verify-harmony-resource-ids.py <staging>`：**76 references match restool**。增加一个语义资源 getter，因此较基线增加一个已校验引用。签名前门禁和构建/签名脚本均未修改。
- `git diff --check`：通过。
- 三个禁改文件相对基线无 diff；Dock 专用阴影及防闪烁实现、AttributeModifier 均未改。保留全部官方系统组件，仅使用既有 API 23 原生布局/描边/阴影接口。

未执行 AOCI，未设置或覆写 CARGO_TARGET_DIR，未执行 git push。本次 HAP 未签名，未进行真机浅/深色截图对比，不将编译和静态回归等同于真机视觉验收。最终提交仅保留本地，由协调者统一推送 PR #1276。
