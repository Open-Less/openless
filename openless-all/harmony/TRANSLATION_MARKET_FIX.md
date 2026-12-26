# Translation / Style Market 验收修正

## Android 对照与明确覆盖项

对照工作树：`/opt/openless-harmony/.agents/worktrees/android-native-main-ui`。

实际读取：
- `openless-all/android/app/src/main/java/com/openless/app/mainui/screens/NativeMainScreen.kt`：`translation()` / `translationPicker()`。
- 同目录 `NativeScreenData.kt`：`translationConfig` / `translationPatch` / `translationSaved`。
- `NativeMainActivityTest.kt`：目标语言 revision 写入、只读目标和返回路径测试。
- Android Rust `get_native_translation_config` 及对应持久化测试。

该 Android 源码是单目标设置页，**没有右上角编辑按钮、添加按钮或底部搜索**。因此不能声称两端像素级完全相同。本次保留用户明确要求的鸿蒙编辑、添加及已有底部搜索布局，但以 Android 的单目标、原生选择弹层、取消/保存、语言目录和 revision 写入作为业务规范。

| 项目 | 修复后 |
| --- | --- |
| 编辑入口 | 编辑图标，点击直接进入编辑模式；完成图标直接退出。没有菜单 |
| 默认输出语言 | 原生 Button 打开目标选择 Sheet，不再是无点击处理的 Row |
| 语言目录 | Rust 从共享 `app/contract/language-catalog.json` 读取，与 Android 同源；不再硬编码四种语言 |
| 已添加列表 | 仅显示 Core 保存的唯一目标；不把整个语言目录伪装成已添加语言 |
| 添加语言 | 原生强调色浅底胶囊按钮，打开同一选择 Sheet；即使目标为空/搜索无匹配，入口仍可用 |
| 保存 | 选择只修改草稿；显式保存携带 expectedRevision；校验返回 revision 和实际目标；不改变润色模式 |
| 取消/返回 | 不写入；保存时防重复、防关闭；离开页面后忽略迟到的 UI 更新 |
| 关闭翻译 | Sheet 中“关闭翻译目标”+ 显式保存，不额外增加“启用翻译目标”开关 |
| 并发/失败 | 过期 revision 拒绝写入；失败后读取实际配置核对，不静默重试 |
| 生效提示 | 目标与唯一工作语言一致时，显示 Core 的 translation_effective 提示 |
| 模型 | 对齐 Android 的“翻译模型 / 文字处理渠道 / 配置文字模型”及凭据配置状态；配置路径继续使用鸿蒙原生渠道页 |
| 冗余区块 | 移除“启用翻译目标”和“当前翻译配置” |

## Style Market 调用链与根因边界

完整请求路径：

`StylePage.reloadMarket → await Api.marketplace → await Api.value → HarmonyApi.invokeAsync → nativeHost.invokeAsync → napi_queue_async_work → ExecuteAsync → openless_invoke → Rust Runtime.block_on(MarketplaceApi::list) → reqwest.send().await / bounded body read`

- 没有发现市场 HTTP 请求漏 await 或调用同步 N-API `invoke`。Rust `block_on` 在 N-API worker 内，不在 ArkUI 主线程。HOST Mutex 只用于 clone Host，不跨 HTTP 请求持有。
- Core 网络本身使用 async reqwest / Tokio，原有连接级退避是 Tokio sleep，不是 ArkTS 阻塞；本次没有把 Core 的所有网络重试冒称为已移除。
- **确认的耦合缺陷**：此前所有市场只读请求都进入 `HarmonyApi.nativeQueue`；HTTP 已成功，仍须等待 `__credential_writes → AssetStore 持久化 → revision 通知 → publishVoiceConfiguration` 才能返回。任一无关后处理失败都会将成功 HTTP 结果改成 `{ok:false}`。慢写入也会阻塞市场请求的派发。这是异步队列的队头阻塞和错误传播耦合，不是“同步 HTTP”。
- **确认的首屏时序缺陷**：拿到目录后仍 await 账户状态，再赋值 marketPacks；账户服务一直 pending 时目录一直不显示。
- 修复：目录、详情、账户状态只读请求直接走异步 N-API，不进入写入/AssetStore 队列；目录先提交 UI，账户状态独立更新且带页面/generation 校验。
- 删除 ArkTS 700ms 静默重试和“重新连接”状态；真实失败立即显示原始原因并记录日志，不再一律覆盖成“网络中断”。保留用户主动重试/下拉刷新。
- 没有分类、热门/最新排序入口；连旧布局中的排序控件也已移除，不发送隐藏的 popular 排序。滚动到 Edge.Bottom 主动请求下一批，保留“加载更多”按钮；原有 loading / 去重 / 服务端封顶 / 500 条上限门控保留。
- 回归已通过可控故障注入复现上述耦合，证明市场不再受慢写入、AssetStore 抛错和 pending 账户状态影响。**没有抓到用户原先那一次首次失败的异常日志，因此不能断言那一次一定是 AssetStore，而非真实网络故障。**
- 应用 boot / IME 内另有同步 `initBackend`，不属于市场拉取；主应用在 ready 前不挂载市场页面，故不能把它无证据归为此次首次请求失败。该既有启动实现未在本次跨范围重写。

## 验证与交付

- Harmony Node 回归：`node --test openless-all/app/scripts/harmony-*.test.mjs`，134/134 通过。
- Rust Host：`cargo test --locked --manifest-path openless-all/app/Cargo.toml -p openless-harmony-host`，15/15 通过；含 canonical target、revision 冲突、落盘后重建 Host 回显、关闭目标测试。
- 官方 CLI：`DEVECO_CLI_CLT_PATH=/home/aeoform/.local/share/harmony/current`，`/home/aeoform/.nvm/versions/node/v26.13.1/bin/devecocli check lint ...`；0 errors / 105 warnings（建议性警告未禁用）。
- 实际 ArkTS / Native CLI build 通过；签名及 `verify-harmony-hap.sh` 通过。
- 工具链已有版本差异：仓库 compileSdkVersion=26.0.0，本机 CLT=26.0.1.450。标准脚本已准备 Rust/Rime/工程，但在版本检查处停止；仅 staging 工程 compileSdkVersion 改为 26.0.1 后执行官方 CLI build。源码 API 23 最低兼容与 target 不变；未声称原始脚本无调整直接通过。
- HAP：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`，versionName=2.0.4 / versionCode=152。
- SHA-256：`482feefa0512bf1c3f6905f2eac86948cef804e356d9c75ffa5012fa36ad3616`。
- `hdc -t 192.168.1.3:38563 install -r ...` 覆盖安装成功，`aa start -a EntryAbility -b openless.hm.com` 成功；最终包进程 PID=39953，进程级 hilog 有 `[OpenLess Native] core ready`，未见 `Method not implemented` 崩溃。
- 真机在线且未报锁屏错误；设备为 API 26，不是 API 23 实机。最终设备前台切到其他应用，停止坐标操作，**尚未完成最终版翻译弹层保存与市场首请求的交互式真机复验**。不以安装/存活替代页面验收。
- 新使用的 bindSheet / SheetDismiss / shouldDismiss 自 API 11 可用；按钮、输入框、Scroll、SymbolGlyph 均为原生 ArkUI。Linux 官方 compat 不支持，不能将 lint 当作 API 23 真机验证。
- 未改 `PanelLayout.ets` / `KeyHoldGesture.ets` / `SymbolGesture.ets`；未在 AttributeModifier 中加入 animation。
