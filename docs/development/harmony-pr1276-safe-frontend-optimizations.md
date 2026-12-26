# PR #1276：三项安全前端优化（本地验收）

## 实现

- `InputSession.ets`：基础 Rime 操作、直接编辑和候选翻页共享 32 个未完成操作容量；满额明确提示本次事件未接收，不吞掉已接收的 FIFO 操作。连删至多保留一个未完成 repeat，执行时复验按压代次；Up、Cancel、滑出、前端失效与新 Down 撤销旧凭据。普通 tap/无障碍单击不要求长按凭据。实验控制器也限制 repeat，并在异步读取后复验。
- `FrontendPolicy.ts` / `ImeLiveController.ts`：草稿显示、移动、显式定位和退格共用代码点字素边界；CRLF、ZWJ emoji、扩展组合音标区和现代/扩展韩文 Jamo 保持整簇。退格向 `edit_composition` 发送实际整簇代码点数，而不是固定 1。外部编辑器仍由原生事务/系统客户端负责，不新增不可靠的富文本范围替换。
- `InputMethodPanel.ets` / `InputSession.ets`：历史记录超过 120 UTF-16 单元或含 CR/LF 时先显示未截断全文的原生滚动预览，取消不写编辑器也不更新历史使用时间。确认固定历史 ID、原文、输入连接、安全模式与队列凭据；一次性预览代次防止旧确认/取消回调消费新预览。切框、撤权、密码/未验证字段、写入繁忙和历史被替换均拒绝旧确认。系统剪贴板读取仍保留 PasteButton 授权路径。

## 最终门禁

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：**316 passed / 0 failed / 0 skipped**。新增执行真实生产方法的队列上限、repeat 撤销/新按压、全文取消/单次确认/切框/旧回调/隐私门控及整簇删除测试；原有触摸和安全组件约束保留。
- `devecocli check lint openless-all/harmony/entry/src/main/ets`：**0 errors / 134 warnings**，37 files；未屏蔽规则。
- 清理 staging 的 `entry/build`、`build`、`.hvigor`，同步当前完整 ETS 源后原生 `assembleHap --no-daemon`：**BUILD SUCCESSFUL**，34 tasks executed / 0 up-to-date。
- `verify-harmony-resource-ids.py`：**75 references match restool**。签名前资源 ID 门禁脚本未修改、未跳过。
- IPC audit `--check`、`git diff --check` 通过；三个禁改文件无差异。

原生预览仅使用 API 23 已可用的 Text / Scroll / Button / Column / Row；`onDisAppear` 本地 SDK 声明自 API 7。没有 AttributeModifier 动画、新增 Web UI 或提高最低 API。Linux 未进行 DevEco compat 扫描；未进行实机/性能验收，不将编译成功冒充设备验证。本轮复用已有 Rust/Rime 产物，没有运行 AOCI、没有设置或覆写 CARGO_TARGET_DIR、没有重新签名或推送。
