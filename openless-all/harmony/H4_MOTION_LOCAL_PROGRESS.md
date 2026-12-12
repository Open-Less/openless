# H4 本地进度（部分完成，非最终验收）

## 本次改动

- Dock「+」通过 UIContext.animateTo 同步切换菜单状态与加号 45° 旋转，200 ms Friction 曲线。
- 菜单插入/移除使用组件 TransitionEffect：透明度与 10 vp 位移；减少动态效果时持续时间、位移均为零。
- 菜单动作同步关闭并立即导航，不等待动画完成，不添加定时器，不重建持久 Dock。
- 风格市场搜索展开及清除/关闭回调放入 180 ms Friction 显式动画，保留停止编辑与同步回调行为。
- 更新回归：完整执行含嵌套动画闭包的点击处理器，验证切换主标签不关闭菜单、显式动作关闭菜单、快速重复开关及减少动态效果；保留 Dock 几何/阴影节点不重建断言。

历史详情、卡片按压、设置子页在基线已有动效；本次没有完成这些路径的实机视觉验收，不能视作 H4 全面收口。

## 尚未完成：轻量离线模型

当前 `rust/src/lib.rs` capabilities 明确为 `supports_local_asr: false`；依赖从 `BackendDependencies::unsupported()` 开始装配，当前 Harmony Host 未提供 sherpa 本地模型下载/安装/推理路径。桌面端 `app/src/lib/localAsr.ts` 的下载契约为 `sherpa_onnx_asr_download_model({ modelAlias, mirror })`，默认流式模型别名为 `zipformer-bilingual-zh-en-streaming`。桌面命令的存在不代表鸿蒙支持。

本次没有新增仅修改界面状态的「下载成功/默认离线引擎」功能，没有伪造可用能力，也没有把鸿蒙系统语音标为应用本地 Zipformer。仍需完成 Harmony 原生推理运行时、模型包真实下载/校验/原子安装/失败恢复与持久状态、真实引擎路由及主应用/输入法沙箱可用性，再接设置 UI 并验证安装后离线听写。PR #1544 的鸿蒙适用契约尚未完成核验；本任务第 2 项未交付。

## 本地验证

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：357 passed，0 failed。日志 `/tmp/h4-node.log`。
- `devecocli check lint openless-all/harmony/entry/src/main/ets --format json`：0 errors / 136 warnings，未禁用规则。CLI 实际输出文本报告，保存于 `/tmp/h4-lint.json`。
- `bash openless-all/harmony/scripts/build-harmony-app.sh`：成功；包含真实 Rust/Rime/N-API、原生 assembleHap 及签名前资源门禁。日志 `/tmp/h4-build.log`；门禁 76 references match restool。
- `verify-harmony-hap.sh`：signature verified，日志 `/tmp/h4-verify.log`。
- Harmony IPC audit：112/210 wired，98 unimplemented（非全契约通过）。
- `git diff --check`：通过。

仅使用现有 API 23 以前可用的 animateTo、rotate、TransitionEffect 组合接口，未修改最低 SDK；未进行 API 23 真机测试或官方兼容性扫描，不将 SDK 编译当作上述认证。

未修改 PanelLayout.ets / KeyHoldGesture.ets / SymbolGesture.ets、构建脚本、签名前资源门禁；未在 AttributeModifier 中调用 animation；未运行 AOCI；沿用调用方 CARGO_TARGET_DIR。只做本地提交，未执行 git push。
