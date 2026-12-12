# Android IME 前端独立复审闭环 Round 1

## 范围与实现

基线：`500bad9fc`。依据独立复审报告 F1–F4 及本轮明确列出的 P1 核心项；仅修改 Android IME 实现、IME 测试和本记录，未修改非 IME 主应用页面。

- **危险清空**：物理 DOWN 获取一次性许可；legacy 绑定 connection、session、编辑回调 revision、完整正文、选区及 composing 信息（含不可变 SpannedString），拒绝部分提取/非法选区及非自有 composing 全文清空；live 路径使用 Service 在 DOWN 同步读取的证据，避免 worker 延迟后重新取得许可。UP 在同一 actor 队列验证 focus、草稿和完整快照，写入沿用该快照并经过既有 claim；composing 优先清草稿。进入清空态明确显示预览；取消、隐藏、换编辑器、几何变化和越界不执行危险终结。
- **多指所有权**：视觉 owner 绑定 Capture 对象而非键对象；按压从各捕获的 visualActive 派生。suppressed 同键后来指只释放自己；无命中指仍进入 reducer；共同祖先的物理多指事实也传给 QWERTY，并在 T9 开始/多指到达时拒绝特殊手势。
- **Repeat**：保留 token/ordinal 单待确认背压。Rime worker 在实际 composing 变更前重验许可，finally 独立完成，不依赖可能被合并掉的候选展示。live 路径在 capture 后及实际主线程普通 DEL/host claim 点重验；关闭、隔离和拒绝排队出口也完成 ack。
- **展示 mailbox**：Service 和独立 panel 入口均使用容量一展示 mailbox，在 Candidate/Item 映射、预编辑 View 和绑定之前合并；generation 使旧 frame 无法消费新一代内容。Service 的 frame 可直接向下游交付，避免 Service→panel→strip 连续增加 VSync 延迟。输入队列、native 操作、syncPinyinComposingText 及宿主写入不参与 latest-wins。
- **ExposureLease**：显式区分 contentKey、source、presentationId、commitHandle；同 composition 已曝光顺序保留，迟到来源 append，不按同文本合并不同来源。提供者显式保留 presentationId 才刷新 handle；消失项保留视觉但撤销回调。横栏按 presentation identity 保存已布局宽度；新 composition 重置。Rime 选择仍携带 native session/generation/revision/index，失效由引擎拒绝。
- **几何**：布局继续复用 safeLocal 的已消费 inset 扣除规则；全部扩展 union 后，docked/floating 最终 touchableRegion 同时裁入窗口四向安全域及 SurfaceHost。尚未布局时保留 framework policy。部分可见 rect 保留裁剪偏移并由 screen 平移到 window；单手控件限高并按安全域居中。几何变化给所有页面内容派发 CANCEL，并撤销自定义 IME 交互。T9 使用转换到 body 的有界释放域并消费历史点，与 QWERTY 相同的上方 96dp 手势走廊，不再拿整屏当删除释放域。
- **字号/热路径**：候选用 SP，支持 fontScale，不随浮窗宽度静默缩成 PX；单/多字分类随 Item 缓存；静态 hit 使用保留 id 与索引循环，避免 MOVE 分配 Hit/迭代器，再由 id→Key 查询；普通按压不采集完整 glide path。预览几何移至 layout，普通按压用 INVISIBLE/VISIBLE 和 elevation，不再修改 layoutParams/bringToFront。

## 自动验证

新增 **29** 项测试，包括：

- Service + 真实 BaseInputConnection 的文本变化、选区变化、连接切换、编辑 revision、finishInputView 及正常清空幂等；
- 同键 popup 后来指先抬、owner 先抬、pointerId 重用、split gap 首指；
- 延迟 Rime worker 的 release 撤销、展示被 supersede、异常完成 exactly once；
- mailbox 100 offers/一帧一次 apply、取消 generation、重入新帧、panel detach；
- ExposureLease 晚到顺序/宽度、相同文本不同 source/handle、失效零回调；
- T9 远离 surface 和历史点超预算返回；普通按压不 requestLayout；fontScale 1.0/1.3/2.0；
- docked/floating 扩展 union 最终四向裁剪，以及非 typing 页面几何变化取消。

旧的同步展示测试改为等待呈现帧；T9 replay 使用实际布局及键内坐标，未删除原有行为断言。

最终同一轮执行：

```sh
cd openless-all/android
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
./gradlew :app:testDebugUnitTest :app:assembleDebug \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG
```

**BUILD SUCCESSFUL**。XML 汇总：**1125 tests，1057 passed，68 skipped，0 failures，0 errors**。68 项为既有条件跳过（包括需要 host JNI 环境的测试），不把 skipped 计作通过。未重新构建 Rust/native；复用上轮已验证 stage，APK 明确为 local-debug-acceptance，不是生产分发包。没有覆写继承的 `CARGO_TARGET_DIR`。

报告：`/data-win/openless-cache/android-native/6b0958d469f45711/app/reports/tests/testDebugUnitTest/index.html`。

## 真机直装

APK：`/data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk`。

- SHA-256：`8042767b1f68a554c4f98368e6cc89f8e38e663ec4e9095fb6807f0abb4810ff`
- 沿用既有 debug keystore，签名 SHA-256：`25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`

```sh
adb -s 192.168.1.24:5555 install -r \
  /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

设备回报 `versionCode=244`，`versionName=2.0.4-Beta.1-local-debug-acceptance`，`lastUpdateTime=2026-12-11 21:59:12`；`firstInstallTime=2026-12-01 09:33:54` 保持。没有卸载或清数据，没有将 APK 拷贝到 `/data/` 中转。

## 验收边界

本轮确认源码回归、构建、签名和指定设备覆盖安装；未声称完成真机多指人工全矩阵、OEM/横屏/TalkBack 全覆盖或 Perfetto P95/P99/120Hz 性能验收。报告 F6 的生产动态热区模型、完整 F8 紧凑菜单治理及 P2 项不冒充本轮成果；动态热区保留缺少有效先验时的静态回退。

未运行 AOCI；未执行 git push，仅做本地提交。
