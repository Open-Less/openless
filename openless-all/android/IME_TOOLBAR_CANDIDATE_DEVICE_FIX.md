# IME 工具栏与候选展开槽真机反馈修复

## 修复范围与原因

仅修改 IME 渲染和 IME 测试，不涉及主应用页面。

- `ImeKeyboardHeader.kt`：原快捷项全部使用 `width=0 + weight`，图标随剩余宽度拉伸；右侧关闭按钮实际上没有创建。改为固定尺寸的四个快捷项（普通图标正方形、语音独立胶囊），仅外层快捷项容器使用 weight，右侧独立固定宽关闭按钮调用既有 `onHide`。候选/打字态关闭按钮为 GONE，退出后恢复。
- 测量期更新相对边距时，同时更新已解析的物理左边距，防止工具栏刷新、窄屏或重新测量后保留旧边距而溢出。
- `ImeCandidateStrip.kt`：保留已有横向 LinearLayout 的 weighted 滚动区 + 44dp 独立展开槽，开启父容器及滚动区的子项/内边距裁剪，明确候选绘制不能进入右侧槽位，不采用遮盖文字的浮层。
- 新增两项 Robolectric 回归：多宽度/主题/排序及刷新后的工具栏尺寸、边界与回调；候选滚动到不同位置的原生像素绘制、槽位边界和真实触摸分流。更新五组旧测试的“永远没有关闭按钮”预期，保留打字态隐藏要求。

## 验证

```sh
cd openless-all/android
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
./gradlew :app:testDebugUnitTest :app:assembleDebug \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG
```

- BUILD SUCCESSFUL；151 suites，1235 tests：1164 passed、71 skipped、0 failures、0 errors。新增 2 项均通过；跳过项不计入通过数。
- 全量日志：`/tmp/ime-layout-full.log`；专项日志：`/tmp/ime-layout-targeted.log`。
- APK：`/data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk`。
- APK SHA-256：`180b0ecbf44639a437845e0726dae326abea1ea6e6eefb1fd8a6ab641bd30e6b`。
- `apksigner verify --print-certs` 通过，原 Android Debug 证书 SHA-256：`25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`。
- 沿用既有 native stage，仍为 local debug acceptance 包，不声称生产发布就绪。

## 真机覆盖安装

```sh
adb -s 192.168.1.24:5555 install -r \
  /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

安装后：`versionCode=244`，`versionName=2.0.4-Beta.1-local-debug-acceptance`，`firstInstallTime=2026-12-01 09:33:54` 保持不变，`lastUpdateTime=2026-12-12 09:52:18`。

未将 APK 拷贝到 `/data/`；未覆写 `CARGO_TARGET_DIR`，未运行 AOCI，未执行 git push。安装成功不代表已完成人工真机视觉复测。
