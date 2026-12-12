# Android IME 前端 Batch 3 验收记录

## 范围与设计输入

- 仅修改 Android IME 绘制、候选、生命周期及其测试；未修改非 IME 主应用页面。
- 已阅读 `w2-04-frontend-rendering.md`、`w2-05-frontend-touch-ux.md`。
- 指定的 `docs/architecture/android-technology-standard.md` 在本工作区及检查过的主仓库位置不存在，不能声称已经阅读该文件。
- 未运行 AOCI，未修改 `CARGO_TARGET_DIR`，未复制 APK，未执行 git push。

## 实现

### 静态与瞬态隔离

`ImeRenderState.kt` 定义 GeometryStamp、StyleStamp、Transient；`ImeTypingPanel` 不再因相同键盘快照刷新全键。相同 key spec 不重绑元数据，按压只 invalidate 对应键，并复用既有拟合字形数据。保留平台 View/display-list 后端，没有引入未经真机验证的全盘 Bitmap。

### 有界测量与滚动窗口

- 每候选组件拥有自然宽 LRU：最多 512 项 / 256 KiB（估算 key、UTF-16 文本及对象开销，不代表精确堆大小）。超大文本跳过缓存。
- key 包含实际文本、typeface、字号、scale/skew、letter spacing、locale、font features、flags 和文字方向；使用 Android Layout shaping 测宽。字体、候选字号、缩放或 locale 变化使缓存失效；主题随 renderer/palette 实例重建隔离。
- 横栏保留最多 128 个预览槽，超出提供“更多”入口，完整候选仍可通过展开视口访问。
- 展开内容首次使用才创建；滚动复用视口与 overscan 所需槽，最多 128 项，不测量千级不可见候选。行高度固定、四列固定 cell，长词省略但完整无障碍 label 保留。此处明确采用固定列宽以支持不测量前缀的随机定位，未保留旧版长词 2/4 列 span。
- 保留连续滚动与引擎末端加载，不增加上一页/下一页按钮。过滤索引按数据代缓存，保留 Unicode code point 单字语义。

### 交互展示租约

DOWN 固定当前展示；触摸与滚动期间只保留一份最新 pending 快照。UP/CANCEL 后检查滚动位置连续两帧稳定，再在帧边界应用最新展示。不以动画/计时器授权提交；已有 DOWN 回调捕获与引擎 revision 验证继续承担提交安全。source/editor 变化撤销交互权限，detach 清理回调与 pending。

这是触摸/滚动期间的展示租约，不声称能够预测手指尚未接触屏幕时的意图，也未引入同 composition 全曝光周期永久固定排序策略。

### 语义主题、懒创建与释放

- `ImeSemanticTokens` 作为浅深色统一解析入口，兼容现有 ImePalette 与组件；不是外部皮肤解析器。
- 新增 `ImeLazyInkOverlay`，常规 typing 仅持有轻壳，非空手写内容或实际手势才创建画板。表情、剪贴板、符号等继续沿用现有按路由/激活创建机制。
- `onWindowHidden` 清 transient UI、测量缓存和可重建画板；`onTrimMemory` 按压力分级释放重内容。活动候选租约中不重绑槽位；不销毁输入模型/引擎事务。

### 观测

固定容量 128 的数值环记录 draw 工作时间、触摸阶段、按压、租约延期/应用、缓存清理与面板 ready，不存候选、剪贴板、宿主文字或坐标。IME window 的 FrameMetrics 记录 TOTAL_DURATION 与回调丢帧数，show 时注册、hide/destroy 时移除；draw CPU 时间和整帧时间分开记录。日志快照可供单测读取；不是完整的坐标轨迹回放器。

## 验证

新增 `ImeBatchThreeRenderingTest` 8 项测试：LRU 双上限及淘汰、shaping key 隔离、lease latest-wins/cancel、ring 时序、重复渲染/按压缓存稳定、千候选滚动窗口可达性、触摸异步刷新与 detach、语义主题与懒画板释放。既有分页测试改为滚动后验证不可见候选物化，保留无翻页按钮、滚动锚点与加载去重断言。

完整命令（工作目录 `openless-all/android`）：

```sh
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
./gradlew :app:testDebugUnitTest
```

结果：**BUILD SUCCESSFUL**，1043 tests，0 failures，0 errors，68 skipped（975 实际通过）；本次执行 2m30s。跳过项属于测试报告中的已有 skip，不等同已通过。系统默认 JRE 缺少 javac，因此使用现有完整 JDK，仅为该命令设置环境，没有修改仓库构建配置。

报告：`/data-win/openless-cache/android-native/6b0958d469f45711/app/reports/tests/testDebugUnitTest/index.html`。

未进行真机 Perfetto、GPU/120Hz deadline、P95/P99 或 OEM 窗口回调验证；不把单测成功描述成已达到真机帧预算。
