# IME 拼音透明命中与语音三区打磨验收

## 修复

- `getGlobalVisibleRect()` 返回根视图坐标，不是屏幕坐标。旧实现减去 screen/window 差值，在位于屏幕下方的 IME 窗口中会把 headroom 矩形错误上移，导致全宽透明区域未被减去。新增 `ImeVisibleGeometry`，分别从根视图坐标转换到窗口坐标（Insets）和屏幕坐标（语音 raw touch），保留裁剪结果。
- `onComputeInsets()` 继续使用 `TOUCHABLE_INSETS_REGION`，减去完整拼音透明带后仅加入可见拼音胶囊；不再把整行状态标签或不可见 resize grips 加回去。普通打字态命中区域为键盘本体加胶囊。拼音行容器无背景、不可点击、不可聚焦。
- 删除拼音编辑态四个右侧工具项及容器。编辑态同时隐藏清除按钮，整行留给可滚动、可点选光标的文字编辑区；非编辑态保留胶囊内清除操作。
- 语音三区改为覆盖拼音 headroom 与工具栏的大胶囊靶点，图标与标签分层；下方语音面板使用渐变背景、居中动态松手提示与实时声波。录音手势不改变键盘或原触摸流几何。
- 命中直接使用三个实际可见、缩放后的子视图屏幕矩形，不再根据整行三等分推算；靶点间隙和矩形外均为 NORMAL。选中靶点放大、高亮，取消/翻译/润色对应不同轻震语义，同一区域不重复震动。关闭系统动画时不缩放、不触发上滑选择震动，保留静态高亮。

## 测试

新增 `ImeTransparentPinyinVoicePolishTest` 五项回归，覆盖：

1. 真实 Service `onComputeInsets()`，1080px 宽、120px 胶囊，模拟窗口与屏幕 Y 坐标相差 700px：`contains(60, pinyinY) == true`、`contains(500, pinyinY) == false`，并逐像素检查整行；全宽状态标签不得重新截获透明区域；键盘本体仍可触摸。
2. 非零根视图 window/screen 原点的独立坐标转换，以及隐藏视图排除。
3. 展开后无四个右侧工具按钮，清除按钮隐藏，文字编辑占满可用宽度。
4. 三区实际矩形、放大高亮、左右/上下边界及间隙命中。
5. Reduced Motion 下保留选中状态而不缩放。

更新原有拼音工具及语音反馈测试以匹配新契约。专项 22 项全部通过。

最终完整 `:app:testDebugUnitTest`：**153 suites，1247 passed，0 failures，0 errors，0 skipped**。为实际运行 JNI 条件用例，使用继承的 `CARGO_TARGET_DIR` 编译当前 host JNI，并通过 `IME_LIVE_JNI_LIBRARY` 加载；66 项 LiveSession 与 6 项 SpeechDraft 均实际运行。

## 构建与安装

```sh
# 保留调用者 CARGO_TARGET_DIR，不覆盖它。
cargo build --locked --offline --manifest-path openless-all/android/rust/Cargo.toml -j 2

cd openless-all/android
IME_LIVE_JNI_LIBRARY="$CARGO_TARGET_DIR/debug/libopenless_lib.so" \
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
./gradlew :app:testDebugUnitTest \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG

# assembleDebug 使用相同 SDK/JDK、ANDROID_USER_HOME 与 native stage 参数：BUILD SUCCESSFUL。
adb -s 192.168.1.24:5555 install -r \
  /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

- APK SHA-256：`7f635e7e8752770047117f77f17b37e23a0cc03566ba92fcd055887dbe4fc45f`。
- `apksigner verify --print-certs` 通过；沿用原 Android Debug 证书 SHA-256：`25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`。
- 真机 `lastUpdateTime=2026-12-12 11:33:20`；`firstInstallTime=2026-12-01 09:33:54` 保持不变，未卸载或清数据；默认 IME 仍为 `com.openless.app/.OpenLessImeService`。
- 这是沿用既有 Android native stage 的本地 debug UI 验收包，不改变原生发布就绪状态。覆盖安装成功，不冒充人工真机视觉/点击复测。
- 日志：`/tmp/ime-polish-final-tests.log`、`/tmp/ime-polish-targeted.log`、`/tmp/ime-polish-assemble.log`、`/tmp/ime-polish-host-jni.log`。
- 仅修改 IME 实现、测试与本文档；未改非 IME 主应用页面，未运行 AOCI，未覆写 `CARGO_TARGET_DIR`，未将 APK 拷贝到 `/data/`，未执行 git push。
