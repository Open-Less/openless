# Android IME 前端 P2 验收

## 范围与交付

本轮仅修改 IME Kotlin、IME 测试和本验收记录，不修改非 IME 主应用页面。在 `f67b9221c` 的输入安全修复基础上落实复审报告中的 P2 懒创建、配方、过场及低敏观测。

- **语音懒创建**：语音 sheet、消息、波形、提示和取消控件仅在首次显示语音面板时创建；普通 idle/error render、背景颜色查询和语音回调不再隐式初始化它们。创建后复用，音量帧不重绑文本。
- **工具逐页懒创建**：首次打开工具入口才创建 pager；只预留轻量 viewport，实际页、行、tile 由工厂在首次进入该页时创建。创建次数有工具数上界；重开及 trim 不重复创建已有页。
- **原地复用**：快捷粘贴保留一个 chip，更新标签与当前回调，用可见性切换替代 remove/add；清除建议时撤销回调。filter tab 保留同一 GradientDrawable，原地更新选中、颜色和焦点描边。
- **语义配方**：Typography（包含三档候选 SP 字号）、Focus、Disabled、Reduced-Motion，接入工具、语音及候选控件；浅/深色 × 三字号 × 两 motion 设置共 12 种组合有测试。配方标签对比度 ≥4.5:1、焦点颜色对比度 ≥3:1，在 key/surface/auxiliary 三种表面验证；这不是对全部历史 IME 页面进行 WCAG 验收的声明。
- **过场闸门**：panel slide 和工具翻页先取消旧目标，再移动几何；动画期间由弱引用、ticket 所有权闸门拦截输入。过场中开始的触摸流即使动画先结束也持续消费到终结。程序切页会撤销按住的旧 tile，并阻止旧 UP 回滚页码；减少动态效果时保留相同取消和切页顺序，仅取消动画。
- **低敏观测**：有界数值环之外增加累计计数，覆盖 Service/typing/candidate 展示 offer/apply/replaced、受追踪 View 创建/移除、setText、根面板/展开网格 requestLayout、宽度缓存/键帽拟合命中与失效、repeat pending 0/1 采样，以及取消原因。计数不记录候选、正文、剪贴板或坐标；不同组件的 trace 分开计量，不能把它们相加当作独立端到端事件数。它们不是全进程分配或所有 Android View 调用的统计。

## 回归证据

新增 `ImeP2OptimizationTest` **10 项全部通过**，包含：

1. 未打开语音/工具不创建内容；开关、hide、severe trim **100 次**后复用相同实例，树大小及受追踪创建计数保持稳定。
2. 工具逐页工厂仅首次进入时执行，反复切页不重复创建。
3. 按住 tile 时程序切页：旧 UP 无点击、不回滚、无按压残影。
4. chip 与 filter drawable **100 次**更新保持身份，回调切换到最新建议，宽度缓存保持预算上界。
5. mailbox 100 次 offer 合并为一次 apply，累计计数不因数值环回绕丢失。
6. 测量 hit/miss/invalidation、View 移除与 requestLayout 计数。
7. 12 组语义配方、颜色对比与 reduced-motion 取消顺序。
8. 闸门对整条流的消费及旧 ticket 不得释放新闸门。

已有 IME 测试同步改为先打开/进入工具页、检查隐藏的复用 chip，以及按语音 View tag 查询，不再依赖 eager 字段或 eager 页实例。原按压拟合、音量帧、工具动作等回归仍保留。

## 最终构建与测试

```sh
cd openless-all/android
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
./gradlew :app:testDebugUnitTest :app:assembleDebug \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG
```

**BUILD SUCCESSFUL**。最终 XML：**144 suites、1135 tests、1067 passed、68 skipped、0 failures、0 errors**。68 项是现有条件跳过，不记为通过。构建暂存 Kotlin 与当前源码逐文件一致。

- 日志：`/tmp/ime-p2-verified.log`
- 报告：`/data-win/openless-cache/android-native/6b0958d469f45711/app/reports/tests/testDebugUnitTest/index.html`
- APK：`/data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk`
- APK SHA-256：`3df424595ea930c7be0b25a037e62da1c3fe7f0e061571396fcaee68d062f5b2`
- debug 证书 SHA-256：`25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`，与既有安装一致。

## 真机直接覆盖安装

```sh
adb -s 192.168.1.24:5555 install -r \
  /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

设备回报：`versionCode=244`、`versionName=2.0.4-Beta.1-local-debug-acceptance`，`lastUpdateTime=2026-12-11 22:28:10`；`firstInstallTime=2026-12-01 09:33:54` 保持。没有卸载、清数据或将 APK 拷贝到 `/data/`。

## 边界

复用已有 native stage，本轮没有重建 Rust/native，未覆写继承的 `CARGO_TARGET_DIR`。APK 仍为 **local UI acceptance debug**，不是生产分发包。100 次循环是 Robolectric 实例/资源上界验证，不冒充真机 PSS/分配曲线、Perfetto P95/P99、120Hz、TalkBack/OEM 全矩阵验收。未运行 AOCI；仅本地提交，未执行 git push。
