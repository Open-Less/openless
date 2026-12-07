# 真机全屏翠绿 / 紫蓝卡片：资源 ID 缓存错位修复

## 根因与实证

问题基线：`51896569c`。复查 `8a26fd1e`、`18c8eae5` 新增的天空、强调色与设置卡片颜色，资源文件本身使用正确的 ArkUI `#AARRGGBB`；不是把 CSS `#RRGGBBAA` 直接复制进资源。

真正原因：新增资源后，restool 按名称重排数字 ID；共享 staging 的 Hvigor 增量缓存复用了旧 `Theme.ts` / protoBin。源码虽然正确，HAP 的 `ets/modules.abc` 仍内联旧 ID。

| 旧编译调用 | 旧内联 ID | 新资源表实际含义 | 浅色值 / 后果 |
|---|---:|---|---|
| `Palette.bg()` | 16777229 / `0x0100000d` | `c_accent_emerald` | `#10B981`，全屏翠绿 |
| `Palette.card()` | 16777231 / `0x0100000f` | `c_accent_indigo` | `#5856D6`，卡片紫蓝 |
| `Palette.text1()` | 16777254 / `0x01000026` | `c_dock_surface_hi` | `#FFFFFF`，浅色模式白字难读 |

证据不仅来自中间缓存：对问题 signed HAP 提取 `ets/modules.abc`，用 SDK `ark_disasm` 反汇编，`Theme` 的 `bg` / `card` 函数确实携带上述旧 ID。真机修复前截图与映射一致。新增资源是触发条件，不应通过删除强调色或改动正确的语义色来掩盖打包错误。

## 修复

- `build-harmony-app.sh` 每次同步 staging 前删除该 staging 的 `entry/build`、`build`、`.hvigor`，强制 ArkTS、protoBin、资源表一起重建。保留 Cargo、sccache、Rime、oh_modules 缓存；不覆写外层 `CARGO_TARGET_DIR`。
- 新增签名前门禁 `verify-harmony-resource-ids.py`，逐项核对生产 Theme 的颜色引用、编译结果的数字 ID 与本次 `ResourceTable.txt`；缺失或错位均拒绝签名。问题旧缓存被该门禁准确拒绝。
- 新增 `harmony-color-integrity.test.mjs`，覆盖全部 77 个浅/深色 8 位资源的独立 RGB/alpha 合约、白色透明度、强调色 soft、画布/卡片中性配色，以及真实 staging 清理与旧 ID 负例。CI 原生 Harmony contracts 纳入此测试。
- 保留 HTML 设计对应的干净天空蓝白渐变、纯净灰白和深色纯黑/`#1C1C1E` 卡片，不改为绿色背景或紫色卡片；强调色仅由 accent/soft 角色读取。
- 合并 `fork/feat/ime-tx-foundation` 至 `1257ca68e`。保留原生入口，不恢复已删除的 ArkWeb frontend；将上游恢复缓存后的 Rime 源码完整性验证迁入原生入口。修复 workflow contract 对已删除入口的引用，并将过期的联系人 query 合约更新为当前已行为验证的用户主动 Picker（不恢复 READ_CONTACTS 权限）。
- 不修改 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`，不新增 ArkUI API 或 AttributeModifier 动画调用，不改最低 API 23 与仓库 SDK pins。

## 验证

日志与真机前后证据目录：`/data-win/openless-cache/agent/scratch/harmony-green-ui-fix/`。

- Harmony Node 全量：188 passed / 0 failed。
- 官方 `devecocli check lint`：0 errors / 132 warnings，未关闭规则。
- 原生 InputClient、Contacts Picker、隐私 bypass、VoiceClient、LAN 麦克风行为测试通过；跨宿主 wiring contracts 15 passed。
- Rime source integrity 4 passed、stage cache 2 passed；TS strict 与 N-API C++ 合约通过。
- Rust `openless-core` + `openless-harmony-host`：2477 passed / 0 failed / 14 ignored（排除被父套件重复覆盖的 filtered 隔离子进程摘要）。
- 真实 Rust C ABI + TS IME coordinator / speech-draft 集成测试通过。
- 使用本机已验证的完整 `26.0.0` 工具链（`ohos-sdk-26.0.0.821/installed-by-script`）完成 Rust → N-API/CMake → ArkTS → HAP 全量重编译，34 tasks 全部执行；无需改仓库 SDK pins 或 staging SDK 版本。48 个 Theme 颜色引用全部匹配本次资源表。
- 最终 signed HAP 再次反汇编验证：`bg=16777241 -> c_bg`、`card=16777244 -> c_card`、`text1=16777284 -> c_text_1`，不再引用强调色。Rust allocated ELF sections / N-API 来源核验、HAP 验签与无 ArkWeb 检查通过。

## 最终包与真机边界

- HAP：证据目录下 `project/entry/build/default/outputs/default/entry-default-signed.hap`，版本 `2.0.4 / 244`。
- SHA-256：`04af54ff47c7a34f4e23026815afba1ad71392eba8d84e082ed903d23fe81014`。
- 使用指定 `/home/aeoform/.local/share/harmony/current/sdk/default/openharmony/toolchains/hdc -t 192.168.1.3:38563 install -r`：明确返回 `install bundle successfully`，未卸载或清数据。
- 首次 `aa start` 返回成功，进程日志确认 secure credentials restored、core ready。首帧启动截图背景恢复中性白色；随后设备锁屏，后续启动返回 `10106102`。**尚不能把首帧截图等同于加载后天空/纯净/深色全部视觉验收通过**；已请求用户解锁补验。faultlogger 没有本次新增的 OpenLess crash 记录。

API 边界：本次没有修改 ArkUI 运行时代码或引入高版本 API，工程最低兼容保持 API 23。Linux 官方 compat 扫描不受支持，不能以 lint/编译或 API 26 真机替代 API 23 专机认证。
