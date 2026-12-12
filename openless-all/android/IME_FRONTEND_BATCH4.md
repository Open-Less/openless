# Android IME Frontend Batch 4

## 范围与默认策略

只修改 Android 输入法触摸、窗口、键盘设置及相关测试；不修改非 IME 主应用页面，不修改 Rust/鸿蒙。遵循 `w2-05-frontend-touch-ux.md` 与总蓝图。不执行 AOCI、不覆写 `CARGO_TARGET_DIR`、不 push、不把 APK 复制到 `/data/`。

动态命中默认 **Shadow**。本批交付算法、快照发布接口和设置开关，**不捏造下一字母概率、不打包未经评测的语言模型**。缺失/过期/非法先验在任何模式下都静态回退；现有产品未发布匹配先验时，Gap-only/Bounded 开关也不会擅自改字。不会把它描述成已验证的识别率收益。

## 实现

- `ImeTouchArbiter.kt`：纯 Kotlin reducer 统一 Pressed、Swipe、Popup、Cursor、DeletePreview、DeleteClear、Repeat、Voice、Suppressed。DOWN key 不因滑到邻键而改字；方向语义一旦取得不允许互抢，上滑回落不补 tap。长按移动预算不可通过返回原点重新获取。
- 每指独立 token，双拇指按真实 UP 顺序提交，第二指 DOWN **不再提前提交第一指**。整个多指周期禁止新启动特殊手势，已有独占语义的后来指针整段抑制；不会把余指提升为新 DOWN。面板禁止 Android 跨候选/键区拆分同一事件流，第一触点区域拥有整段流。
- Deadline 使用带 token 的状态检查；相等时间的 UP/MOVE 在 deadline 之前。Android adapter 消费历史 MOVE，并将计时器转换到该触摸流的 uptime 时间轴。CANCEL、切页、失焦、隐藏、detach、窗口或几何变化会撤销所有活动指针和回调。
- 空格/字母光标滑动在进入时设新锚点，后续保留像素小数残差；候选横滚保留原生 interception/fling/无障碍，只在 dispatch 前累计亚像素残差。触觉按 token + semantic event 去重，不在每个 MOVE/光标步振动。
- 删除首次动作在 UP 或 hold deadline，MOVE 拖删只预览；QWERTY 和 T9 删除共用 reducer。移除不可验证拖删退回逐词删除的危险 fallback。旧编辑器路径验证文本、连接与自身选区；事务输入路径新增只读 preview facade，最终 UP 再验证 focus + 完整编辑快照。CANCEL 不承诺撤销已经执行的 repeat。
- Repeat 采用 token + 单调 ordinal + ack，最多一个待确认副作用；UI release/CANCEL 撤销尚未执行动作的许可。事务输入在 worker 执行前再验证许可；Rime 旧路径等回报后才放行下一次 repeat，慢宿主不累积连删爆发。
- `ImeDynamicHitField.kt`：OFF → Shadow → Gap-only → Bounded，功能键优先、中心 60% 宽高核心不可侵占、原始 cell 和拓扑邻键有限竞争、允许 envelope 为当地键宽 8%，统一权重缩放约束邻边位移，raw 优先的确定性 tie-break。分离簇不互抢，域外无最近字母。先验 map 私有复制，layout/composition revision 对齐检查。
- `ImeTypingPanel`：每 DOWN 捕获不可变 field + spec + 原点，期间发布的 field 只影响下一 DOWN。读屏/非普通字母模式/没有可用普通输入权限时静态命中。Shadow 只在内存累计采样与分歧数量，不记录文本/触点串，不上传。
- 键盘保留 **4×2 翻页工具菜单**和底行 **符 → 123 → ， → 空格 → 。**；保留参考布局宽外沿（至少 5dp，窄屏限幅）、统一 3dp 键间距，原有浅深语义配色继续复用。Popup 容器先夹紧，再生成选项命中；长按默认项跟随实际 DOWN 锚点，越出取消带不提交。
- `ImeWindowGeometry` + `ImeGestureInsets` + `ImeFlexShell`：四向安全 frame，区分窗口原点/局部坐标，避免重复添加已经由 framework 消费的 inset；浮动 resize/drag/手位控件同用安全域。悬浮改为实际宽高重排，不再缩放整树文字与 popup；几何或模式变化统一 CANCEL，单一 shell 高度所有者不变，不新增根层 translation 动画。

## 验证约束

新增纯 reducer、热区密集网格、四向几何及 Robolectric 实际 MotionEvent 回放。更新旧回放中的两个有意变更契约：不再提前 rollover 提交；上滑锁不再被横滑抢走。光标测试显式覆盖进入后的位移，不能把 entry displacement 当作光标步。

本批没有声称完成竞品对比、触点训练/授权数据采集、误改率消融、Perfetto P95/P99、所有 OEM/横竖屏/手势导航人工全矩阵验收。单测窗口契约与指定设备 APK 安装不等同全机型“零错位”证明。

构建使用既有已验证 arm64 native stage（`android-debug-acceptance.s2OFRMCS/stage`），本批不重编/替换 Rust 库。遵守仓库 payload 校验，APK 为显式 local-debug-acceptance，不伪装为生产分发包。

## 最终执行结果

工作目录 `openless-all/android`：

```sh
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
./gradlew :app:testDebugUnitTest :app:assembleDebug \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG
```

- 完整最终源码执行 **BUILD SUCCESSFUL，2m25s**；共 **1096 项测试：1028 通过、0 failures、0 errors、68 既有条件跳过**。比 Batch 3 新增 53 项测试，新增项无跳过。测试报告：`/data-win/openless-cache/android-native/6b0958d469f45711/app/reports/tests/testDebugUnitTest/index.html`。
- 最后使用原验收签名环境重打包，**BUILD SUCCESSFUL，2s**（单测和编译 up-to-date）。首次默认 `~/.android` debug key 安装遭 `INSTALL_FAILED_UPDATE_INCOMPATIBLE`；没有卸载、没有清数据，改用既有 `ANDROID_USER_HOME` 的 debug key 后成功覆盖安装。未更改仓库签名配置。
- APK：`/data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk`，95,712,239 bytes。
- APK SHA-256：`c43d1c2623132170d9d3f3b0e5269f7dc8b51737eb3842a0036da07ff5e5f53d`。
- 签名 SHA-256：`25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`，与原本地验收 APK 一致。

```sh
adb -s 192.168.1.24:5555 install -r \
  /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

设备：Huawei LYA-AL00，API 29；安装后 package 回报 versionCode=244，versionName=`2.0.4-Beta.1-local-debug-acceptance`，lastUpdateTime=`2026-12-11 20:57:39`。没有把 APK 放入设备 `/data/` 中转目录，也没有改默认 IME/宿主正文。仅确认安装成功，不声称完成真机手工全场景验收。

`git diff --check` 通过；全部变更仅在 Android IME 模块、相关测试与本记录内。
