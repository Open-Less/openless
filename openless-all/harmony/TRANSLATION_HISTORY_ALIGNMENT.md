# Translation / History 真机反馈对齐记录

分支：`harmony-ime-alignment`；原生 ArkUI，不使用 WebView。

## 参考与取舍

先核对 `docs/design/mobile-ui-wireframe.html`，再核对已验收 Android worktree
`/opt/openless-harmony/.agents/worktrees/android-native-main-ui`：

- 原型 `renderNav2HistoryCardHTML`（10400 附近）、History L2 / 底部搜索（11205 附近）、
  `addLang` Sheet（11628）、`renderNav2CornerMenu`（11834）、默认语言浮层（16373）。
- Android `NativeTranslationView.kt`、`NativeTranslationLanguageSheet.kt`、
  `NativeMarketSearchBar.kt`、`NativeHistoryCard.kt`、`NativeHistoryListView.kt`。
- Android HistoryCard 仍是较早版本（完整日期、时长和录音 footer，无快捷操作），与本次明确要求和权威 HTML 不同；
  本次历史卡片以 HTML 的 time/style/duration + copy/delete 结构为准，不复制 Android 的旧缺项。
- Android 的搜索关闭钮一直显示，而 HTML L2 以展开状态决定关闭钮；鸿蒙采用 HTML 的展开/收起语义，复用已验收 MarketSearchBar。

## 九项实现

1. 添加语言：独立底部双列 Sheet，54vp 勾选 tile、10vp 间隔、16vp tile 圆角、22vp 圆形勾选、居中标题与左侧关闭。
   立即持久化本机 shortlist，Sheet 保持打开以连续多选；至少保留一个（Sheet 内）。列表编辑允许移除最后一个并关闭 Core 默认。
   使用真实 Core catalog；默认 shortlist 为 Android 同样的四种语言与 catalog 的交集，始终补入真实 Core 默认。
2. 默认输出语言：独立 192vp / 22vp 圆角原生浮层，40vp 行，仅列出 shortlist；当前项蓝色及尾部勾选。
   默认修改仍使用 revision CAS，失败不伪造成功，不自动重试覆盖其他页设置。
3. 模型：分组标题「模型」+ 单行卡片「翻译模型 / 真实模型 ID（或渠道名称、尚未配置）/ chevron」。
   从启用的真实 LLM channel 读取非密钥模型字段；点击进入原生模型与服务配置。
4. 历史右上角：从原型 `more` 路径生成浅深色 SVG，替换错误的 `ellipsis_message` 系统符号。
5. 点击：右上角打开锚定浮层（选择记录 / 按日期筛选 / 清空历史）；卡片单击进入对应详情；
   原生长按上下文菜单提供复制、选择和删除。卡片按压 0.98、图标按压 0.88，不调用 modifier.animation。
   选择模式不打开详情，批量删除确认固定目标 IDs，部分失败只移除已获 Core 确认的项。
6. 时长：移到卡片头部时间和风格右侧，显示真实 durationMs；0 显示 0秒。
   缺失、非法历史数据明确显示「时长未知」，不捏造录音长度。
7. 风格：通过记录自己的 stylePackId 关联真实 style pack 名称，不用当前设置替代历史风格。
   对已被删除且 Core 未存名称的 pack 显示「已移除的风格」，无法从 ID 凭空恢复原名称。
8. 快捷操作：头部右对齐复制与删除。复制调用真实 Api.copyText；失败通知。原生 Button 与物理键事件隔离，
   不同时打开父卡片；删除复用固定 ID 的原生确认与 Core 成功后的淡出/折叠动画，取消不写入。
9. 底部搜索：使用原生 MarketSearchBar，聚焦展开、即时过滤、场内清除、独立关闭。
   关闭清空 query/appliedQuery 并 clearFocus；搜索包含结果、原文、风格名、日期；
   保持列表独立滚动、搜索位于底部，继承 Index 已有 RESIZE 和实时系统 inset 避让，不额外叠加键盘高度。

## 验证

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：139 passed / 0 failed。
  执行真实 controller 方法的回归覆盖 shortlist 持久化、CAS 失败/过期/重复提交、卸载页面后的异步结果，
  历史即时搜索/清空/关闭/复制失败、固定 ID 删除、批量部分失败、Core-first 动画和播放器生命周期。
- `devecocli check lint entry/src/main/ets`：0 errors / 115 warnings；不以关闭规则隐藏现存性能/多设备建议。
- staging 上 `devecocli build --product default --modules entry@default --build-mode debug` 成功。
  当前 CLI 没有独立 test 子命令；全量行为回归由上述 Node 套件执行，实际 ArkTS 类型校验由原生构建完成。
- 最终 `build-harmony-app.sh` 明确重新编译 `openless-harmony-host` release，再生成 N-API / ArkTS 并签名。
  实际继承的 CARGO_TARGET_DIR 是 `/data-win/openless-cache/other-target`，不是默认 rust-target。
  已验证 built Rust == staged Rust；HAP == stripped native artifacts；编译库与 HAP 的 Rust/N-API `.text` 一致。
- HAP 验证：签名有效，无 ArkWeb assets，Rust/N-API/Rime 齐全。版本 2.0.4 / code 152。
- 使用指定 hdc `-t 192.168.1.3:38563 install -r` 成功；`aa start -a EntryAbility -b openless.hm.com` 成功；
  最终启动 PID 30823，进程日志有 `core ready`，未发现 `Method not implemented` / ArkTS 未捕获异常。
  有系统 AceTransform 可选扩展库缺失日志，未阻止应用启动。
- 真机为 API 26，不是 API 23。新增 UI 使用 API 23 前已存在的原生 Popup/Sheet/Menu/Grid/Preferences 能力；
  Linux 上 `devecocli check compat versions --format json` 明确不支持（仅 macOS / Windows），不记录为兼容扫描通过。
  API 23 设备实测与逐像素人工验收仍须在对应设备上补充；不能把安装成功等同于九项人工验收全部通过。
- 未修改 PanelLayout.ets / KeyHoldGesture.ets / SymbolGesture.ets，未加入任何 AttributeModifier 内的 animation 调用。

日志、lint JSON、库/HAP 哈希：`/data-win/openless-cache/agent/scratch/translation-history-alignment/`。
最终 HAP 已另存，避免后续共享 staging 构建覆盖：
`/data-win/openless-cache/agent/scratch/translation-history-alignment/openless-translation-history-signed.hap`。
SHA-256：`1e061c37a6a2bd1402ffdf85fbfdb6e8db7d7dcd30d2d4aad9a66bcb8533048b`。

## 第二轮真机反馈：圆角与详情导航（本轮交付替代上述 HAP）

1. 语言勾选节点 `border` 显式携带 11vp radius 并 clip；语言卡片 `border` 显式携带 16vp radius 并 clip。
   GridItem 同样 16vp clip，Sheet 内容容器为 28vp clip。避免仅设置 borderRadius 后又被 border 默认半径覆盖。
   保留原型 54vp 卡片 / 22vp 圆形勾选尺寸；Android 对应为 rounded(16) 与 rounded(11)。
2. 历史详情不再自行叠加第二条返回栏；AppShell 保持与其他二级页相同的唯一 PageBackBar，Index 仍是系统安全区唯一所有者。
   详情自身仅显示 52vp 文档标题行与正文，与 Translation 等页的标题结构一致，不追加状态栏留白。
3. AppShell 的详情返回文字为「历史」，图标直接复用规范 PageBackBar 的 chevron_left。
   保留 Nav.back 原有顺序：第一次仅清空 detailId 返回列表，第二次才返回历史页的来源页面。
4. 删除 HistoryDetail 顶栏删除按钮及 onDelete 回调/旧详情删除入口；列表删除确认和动画不受影响。

验证：全量 Harmony 回归 141/141；新增真实 Nav.back + AppShell.backLabel 行为测试与显式圆角/裁切契约。
`devecocli check lint` 0 errors / 115 warnings；`devecocli build` 成功；原生构建、签名验证、IPC 与图标检查通过。
首次 Rust 构建因主机高负载超时，恢复临时 app 版本修改后重新完整构建；成功记录明确包含 Rust release 重编译。
核对了四个修改视图的源码/staging 一致性、Rust built/staged 字节一致，以及 Rust/N-API 编译库与 HAP `.text` 一致。

指定 hdc 设备已覆盖安装并启动成功，PID 38343，进程日志显示 `core ready`，未见 `Method not implemented`。
仍需用户逐项真机视觉复验；API 23 静态声明路径未引入新 API，API 26 真机不替代 API 23 实测，Linux compat 工具限制同前。
三个禁改 IME 文件未修改，AttributeModifier 未新增 animation 调用。

日志目录：`/data-win/openless-cache/agent/scratch/harmony-detail-rounding/`。
最终 HAP：`/data-win/openless-cache/agent/scratch/harmony-detail-rounding/openless-detail-rounding-signed.hap`。
SHA-256：`a1c037a7f6d1b46b2e0f73a80231c2aa46270636ab17f72ff4ade4c63c715e94`。
