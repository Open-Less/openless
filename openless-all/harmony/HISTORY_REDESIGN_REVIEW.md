# 原生历史记录页重写验收

## 界面与行为

- 列表按本地日历日期分组（今天、昨天、具体日期），新记录优先；条目仅显示时间、来源、正文预览、低强调状态与录音时长。
- 保留底部搜索及 250ms 防抖，支持最终文本、原始转写、纠错文本和应用名；新增全部 / 有录音 / 待处理筛选，日期范围仍由原生 DatePicker 选择。
- 无历史与无匹配结果分别展示空态；搜索和筛选可一键重置。宽窗口保留列表 / 详情双栏。
- 详情采用固定返回与删除操作栏、摘要卡、原始录音播放条、可选择与复制的最终文本。重复原文不再全文堆叠；原始转写和独立纠错结果按当前记录 ID 展开比较。
- 保留重新转写、重新润色、结果复制及速记草稿。新润色结果单独展示，不冒充覆盖持久化成功。
- 单条删除与清空均使用共享原生 `ConfirmDialog`。确认前固定目标，取消 / 系统返回不提交，重复提交与过期目标被拒绝。
- 只有 Core 成功后才淡出、收拢稳定 ID 的行；失败保留原条目。减少动效时直接移除；过期读取不能复活已删除记录。

## 红线

- 100% 原生 ArkUI，未新增 Web / ArkWeb 承载。
- 未修改最低兼容 `6.1.0(23)`；新增 UI 使用现有原生组件与 API 23 之前已提供的 UIContext / TransitionEffect / CustomDialogController 能力。
- 未修改 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`。
- 未在 AttributeModifier 中新增 `instance.animation()`；删除动画只由 UIContext 管理。

## 已执行门禁

使用 `DEVECO_CLI_CLT_PATH=/home/aeoform/.local/share/harmony/current` 和
`/home/aeoform/.nvm/versions/node/v26.13.1/bin/devecocli`。

| 检查 | 结果 |
| --- | --- |
| `node --test openless-all/app/scripts/harmony-*.test.mjs` | 125 通过，0 失败 |
| `devecocli check lint entry/src/main/ets` | 0 errors / 104 warnings；未禁用规则 |
| IPC audit `--check` | 通过 |
| `git diff --check` | 通过 |
| staging `devecocli build --product default --modules entry@default --build-mode debug` | 通过，真实 ArkTS 编译 |
| `verify-harmony-hap.sh` | 包元数据与签名校验通过 |
| 指定 HDC 真机覆盖安装 | 成功 |
| 真机启动 / 存活 / 页面视觉验收 | **受锁屏阻塞，未通过验收** |
| CLI API compat 扫描 | **Linux 不支持，不能记为通过** |

### 本机构建环境差异

仓库声明 compileSdkVersion `26.0.0`，本机 current 工具链要求 `26.0.1`，首次仓库构建脚本因此失败。
Rust / Rime / staging 准备已完成；仅在 `/data-win/openless-cache/harmony/openless-project/build-profile.json5`
将 compileSdkVersion 调整为 `26.0.1`，然后同步最终修改文件并运行上述官方 CLI build、仓库签名脚本和验包脚本。
源码 build-profile 与 API 23 最低兼容没有改动。重新执行完整 staging 脚本后需再次应用此本地工具链适配。

产物：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`
（versionName 2.0.4 / versionCode 152，本地测试签名）。

### 真机限制与后续步骤

设备 `192.168.1.3:38563` 在线，报告 API 26，安装返回成功。
`aa start -a EntryAbility -b openless.hm.com` 返回 `10106102`（设备锁屏），未取得应用 PID。
Faultlogger 可列举，但已有历史崩溃条目，不能据此宣称本次运行无 fault。

请解锁设备并保持亮屏后重新启动，检查 PID、进程级 hilog 与新增 fault 条目；
再验收历史列表、单条详情、播放、展开对比、取消删除与确认删除、旋转 / 宽窗口。
API 23 真机回归与 macOS / Windows compat 扫描仍需后续补验。
