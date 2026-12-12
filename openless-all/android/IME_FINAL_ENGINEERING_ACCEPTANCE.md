# Android IME 最后五项工程收尾验收

## 范围与红线

仅修改 Android IME Kotlin、IME 单测和本验收记录。不改非 IME 主应用页面，不恢复已删除的“常用语”与展开面板“常用符号”，不改变定稿键盘布局。

未运行 AOCI，未覆写 `CARGO_TARGET_DIR`，未执行 git push。APK 未拷贝至 `/data/`；沿用原 debug keystore，使用指定设备 `adb install -r` 直接覆盖安装，无卸载、清数据或额外授权。

## 五项落地

1. **F10/F16 字素编辑**
   - `ImeSelectionPolicy` 以 Android ICU extended grapheme BreakIterator 统一移动、边界检查、向外归整策略，保持 UTF-16 editor offset 合同。
   - 本地草稿方向键、Shift 选择、前后删除、code-point/UTF-16 删除入口与选区替换复用该策略；垂直/首尾移动后的选区归整，删除手势也不切开字素。
   - 回归覆盖家庭 ZWJ、肤色及职业 ZWJ、旗帜、组合音标、keycap、CRLF、中文和 ASCII。未知或字素内部的外部选择不猜测扩展。
2. **F09 慢初始化背压**
   - Rime 输入操作（包括候选删除）使用共享 **256** 容量 admission，容量含运行中的输入；维护及 teardown 保留同一串行 lane，避免满额后无法销毁旧会话。
   - 满额返回未接收，并通过状态与通知明确提示重试，不静默丢键，也不抢占最后一个已接收操作的发布序号。
   - clear/切 editor 立即撤销旧 generation、移除该 owner 排队任务并释放容量；初始化返回后再次检查授权，旧 editor 不回放。执行、异常和取消均恰好一次释放容量/完成回调。
3. **F19 副字符无障碍等效操作**
   - KeyCapView 暴露带说明的标准长按动作，直接打开同一备选泡，不依赖手势；备选项可聚焦、可点击、可读屏。
   - 选择/关闭恢复原键焦点；键盘 spec、几何、可见性、取消或 detach 变化后旧回调不可执行。沿用原弹泡，不增加常驻布局。
4. **F28 物理键盘与分层 Esc**
   - 文字、空格、退格、回车复用现有输入入口；左右键编辑 composition cursor，上下键移动候选焦点，数字/回车选择通过当前显示 Item 的原授权回调。
   - Ctrl/Alt/Meta 宿主快捷键直接放行，不转成文字；消费的 key-up 与 key-down 配对。
   - Esc 按预览/副字符泡、展开候选、预编辑工具、composition、独立草稿、隐藏键盘逐层处理；重复 Esc 不级联关闭。
   - 清 composing 前复核实际 span 与原 preedit 匹配。宿主已确认或移除 span 时只 finish，不用空 composing 写入误删已确认正文/选区。
5. **F25 长剪贴板预览确认**
   - 超过 **120 UTF-16 单位**或含换行/段落分隔符的条目，先在面板内滚动显示完整原文，明确“取消 / 确认粘贴”；历史、最近项和显式系统粘贴均走统一入口。
   - 短单行文本保留快捷路径。确认重验 epoch、connection identity、完整正文、选区、composing span、editor revision 与敏感/锁定状态；无完整证据则拒绝粘贴。
   - 回调单次使用；切框、重渲染、禁用或取消后旧确认失效。URL 参数/转义、前导零、空白和换行不解析、不 trim、不重写。

## 测试与构建

新增 `ImeFinalEngineeringTest` **41 项全部通过**，更新原选择策略 ZWJ 预期；专项选择/竞态/工程回归合计 **63 项全部通过**。

最终完整执行（不带 `--tests` 过滤）：

```sh
cd openless-all/android
ANDROID_USER_HOME=/data-win/openless-cache/android-user \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
./gradlew :app:testDebugUnitTest :app:assembleDebug \
  -PopenlessNativeStage=/data-win/openless-cache/agent/scratch/android-debug-acceptance.s2OFRMCS/stage \
  -PopenlessLocalDebugAcceptance=I_ACCEPT_INCOMPLETE_NATIVE_DEBUG
```

**BUILD SUCCESSFUL**（2m 41s）：150 suites，1233 tests，**1162 passed、71 skipped、0 failures、0 errors**。条件跳过不计为通过。

- 全量日志：`/tmp/ime-final5-full.log`
- 专项日志：`/tmp/ime-final5-focused2.log`
- 单测报告：`/data-win/openless-cache/android-native/6b0958d469f45711/app/reports/tests/testDebugUnitTest/index.html`
- APK：`/data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk`
- APK SHA-256：`abc18d526fc7da68aba30398068dfca8e5af3223284984b8deccd114adc8835c`
- `apksigner verify` 成功；证书 SHA-256：`25d40d1f5e5a657ad02d6d98b96f7eb9530334088963e2fcf94bed7ee1c77888`，与原 debug keystore 一致。

复用既有 native stage，产物仍明确为 **local debug acceptance**，`readyForDistribution=false`，不是生产发布包或后端完整升级证明。

## 真机直装

```sh
adb -s 192.168.1.24:5555 install -r \
  /data-win/openless-cache/android-native/6b0958d469f45711/app/outputs/apk/debug/app-debug.apk
# Performing Streamed Install
# Success
```

安装后设备（API 29）回报：

- `versionCode=244`
- `versionName=2.0.4-Beta.1-local-debug-acceptance`
- `firstInstallTime=2026-12-01 09:33:54`（保持原值）
- `lastUpdateTime=2026-12-12 00:34:52`

本次完成单测、构建、签名核验与真机覆盖安装；没有执行外接键盘实物或 TalkBack 人工验收、全 OEM/Unicode 版本矩阵或性能基准，不将安装成功表述为这些人工验收通过。
