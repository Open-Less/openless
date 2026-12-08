# PR #1276 — Pass 3：视觉、文案与 CI 收口

## 变更

- **P1-1**：Index 的持久 Stack 背景独占整窗底色/天蓝渐变并延伸系统安全区；仅前景 Column 应用一次 top / max(bottom, navBar) inset。AppShell 透明，路由、二级页返回及主题前景淡出不再替换安全区背景。根页/二级页/返回连续性有结构回归；尚未完成新包真机截图验收。
- **P1-2**：三个首页 Hero 使用原创 SVG，而非文字条模拟键盘。键盘按最终原型 real-kb-shell 构图，包含 26 个独立键帽、Shift/退格/数字/地球/空格/蓝色回车、工具栏与嵌套语音光环；另有润色/翻译、词典/加密同步插画。浅深各三份，字形也是路径，不依赖字体或位图。`generate-home-illustrations.mjs --check` 检查可复现性。
- **P2-4**：补 chevron_right、edit、square_grid_2x2、delete、help。more 使用 SDK 存在的 `sys.symbol.more_fill` 三点省略号，不使用消息气泡（该 SDK 无 `sys.symbol.ellipsis`）。回归遍历生产 ETS 的全部字面量图标 ID，执行真实 symbolOf，禁止回落 circle。
- **P2-5**：音量均衡/去混响使用原生 Select；增益 −50…50 dB、VAD −100…0 dB 使用原生 Slider，步长 1 dB，与 Core normalization 范围一致。显示当前值、单位、范围和原生拖动提示；只提交 End/Click，不逐帧写入。保留 revision、busy、失败不伪造状态及 Core 确认后更新。
- **P2-6**：详情、帮助与隐私统一说明历史文本按所选同步范围 E2EE 同步、录音文件仅留本机；清空本机不影响云端快照。简中/英文/日语齐全。

## CI 根因

按要求运行 `gh run view 48045555628 --repo Open-Less/openless --log-failed`，并通过 jobs logs API 取得失败日志。Frontend & Contracts 唯一失败文件为 platform-directory-layout.test.mjs；其余平台/打包 job 成功，CI Gate 连带失败。

该 contract 仍引用已移除 egui、旧 CPAL vendor 路径、旧 Windows 镜像工作目录和过期测试数量；更新为实际 host/web Cargo workspace、GTK/Qt CMake 入口及 live contract discovery。继续逐层执行发现 DMG layout 的 retinaBackground 仍是迁移前路径，修为当前 macos/dmg 路径。未删除路径/资产存在性校验。全量 frontend suite 在 npm ci 后通过；第一次本地执行发现 node_modules 缺少 lockfile 已有的 qrcode-generator，用 npm ci 恢复依赖，无依赖文件改动。

## 门禁

| 项目 | 结果 |
| --- | --- |
| 全量鸿蒙 Node | 251 passed / 0 failed（新增 5 项 Pass 3 测试） |
| Frontend & Contracts 完整 runner | exit 0 |
| npm run build | 成功 |
| Core + Harmony Rust | 2574 passed / 0 failed / 14 ignored，56 个结果块 |
| devecocli check lint 全量 ETS | 0 errors / 135 warnings；未禁规则 |
| Rust/Rime/N-API/ArkTS + App Pack | 成功 |
| staging 官方 devecocli build | BUILD SUCCESSFUL |
| 最终签名前资源 ID 门禁 | 53 references match restool |
| 最终 Release HAP 验签 | signature verified；2.0.4 / 244 |
| 原生产物 provenance | 本次 CARGO_TARGET_DIR 的 Rust allocated sections 匹配；N-API 匹配本次 staging 输出 |
| IPC / 原型快捷图标 / SVG reproducibility / diff whitespace | 通过 |

保持调用方 CARGO_TARGET_DIR；未运行 AOCI；未修改 PanelLayout.ets / KeyHoldGesture.ets / SymbolGesture.ets、构建脚本或签名前资源门禁；没有 AttributeModifier 动画调用。SDK 声明及本地 Slider/Select 文档确认新用基础接口 API 7/8 起可用，现有 expandSafeArea 为 API 10；最低兼容版本保持 API 23。Linux `devecocli check compat versions` 不支持，不冒称官方兼容性扫描或 API 23 真机测试通过。

## 设备限制与产物

对指定 MatePad 执行最终 Release HAP 覆盖安装，仍被设备拒绝：`9568322: signature verification failed due to not trusted app source`。未卸载/清数据或绕过信任校验，未将旧包启动当作新包验收。因此新包根页/二级页/返回的真机视觉验证仍受签名分发条件阻塞；需获批同 ACL/数据组的 Debug Profile 或商店分发。

日志与签名材料均不提交。证据目录：`/data-win/openless-cache/agent/scratch/pass3/`。
最终包：`openless-pass3-release-signed.hap`。
SHA-256：`855eb496a5d969adbf478abe2273b649e3c0a84b920b881ce23d573477ff1a1a`。
