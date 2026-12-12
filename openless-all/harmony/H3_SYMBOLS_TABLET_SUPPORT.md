# PR #1276 H3：系统图标、宽屏入口与支持文档

## 实现

- Dock/侧栏、首页快捷入口、设置/账户、风格列表/详情、翻译编辑使用系统 SymbolGlyph；市场点赞用系统 heart/heart_fill，保留产品标志、GitHub 品牌标志和首页介绍插画（非操作图标）。所有新增符号引用均在本机官方 SDK sysResource 表解析成功。
- 安装/市场风格的详情入口、词典/纠错条目、录音控件、历史日期入口及采集方式选项使用原生 Button，移除对应人工键盘激活，避免原生按钮重复激活。
- Nav.available 统一判定宽屏键盘入口；首页引导/快捷入口、设置搜索与索引共同过滤。拦截宽屏启动链接和导航，清理已保存的键盘路径与返回栈；旋转遇到模态框时等待其释放租约再返回设置。手机入口不变。
- 四个独立原生页面：帮助中心、版本说明、隐私协议、服务条款。正文使用分节卡片、完整换行，不使用列表截断或 WebView；帮助中的手机键盘指导在宽屏隐藏。
- 版本标题来自本机 bundle versionName；更新日志明确为 2.0.5 开发线而非捏造公开发布日期。源清单保持原值，打包脚本继续按 package.json/package-revision 临时盖章。
- 隐私说明区分端侧识别与云端文字处理、普通手动备份与可选 E2EE、本机删除与云端副本、历史文字与录音；包含第三方政策、用户导出诊断及凭据保护说明。

## 最终验证

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：357 passed，0 failed / skipped。日志 `/tmp/h3-node-delivery.log`。新增四组 H3 行为回归，覆盖手机/宽屏导航、保存路径、模态租约后的旋转、文档和系统符号入口。
- `devecocli check lint openless-all/harmony/entry/src/main/ets --format json`：0 errors，136 warnings（未关闭规则）。日志 `/tmp/h3-lint-delivery.log`。
- 完整 `build-harmony-app.sh`：Rime + Rust release + 原生 assembleHap 成功，assembleHap 43 s 489 ms；本地 debug 签名成功。日志 `/tmp/h3-build.log`。未覆写调用环境的 CARGO_TARGET_DIR。
- 输出：`/data-win/openless-cache/agent/scratch/h3-project/entry/build/default/outputs/default/entry-default-signed.hap`。
- 签名前原有资源 ID 门禁运行成功；再次独立校验，76 个语义颜色引用与 restool 一致。最终 ArkTS 源目录与构建副本逐文件一致。
- `git diff --check` 通过；PanelLayout.ets / KeyHoldGesture.ets / SymbolGesture.ets 未修改。未运行 AOCI，未执行 git push。
- `hdc list targets` 返回 Empty，因此没有声称完成真机安装、交互或截图验收。设备上的宽屏/手机切换、字号与读屏仍需协调者安装上述 HAP 验收。

兼容声明保持项目 API 23 基线，使用现有原生组件及官方系统符号；完整构建使用当前已安装的官方 SDK。构建存在既有弃用/设备能力警告，不等于无警告构建。
