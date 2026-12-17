# Dock / 翻译真机反馈修复

## 根因与修复

1. **Dock 首次合成变深**：原实现挂载时创建 API 26 `ImmersiveMaterial`（设备日志确认 active），透明底板和系统材质/阴影依赖后续合成；API 23 路径也叠加半透明渐变与 backdrop blur。移除两条依赖背后内容的合成路径，两处底板统一使用浅深色不透明原生渐变和固定阴影，没有延迟切材质、透明度或整栏动画。新路径仅使用 API 23 已支持的 ArkUI 属性。
2. **二级页返回滑块横扫**：Dock 保留挂载，隐藏时仍按 `Nav.rootOf(secondary)` 更新选中；返回原 Tab 时 `selected` Watch 把路由恢复误认作用户切 Tab。现在二级页按 `Nav.backTarget` 定位；滑块额外监听 route key，仅当新旧都是主 Tab 时显式动画。返回时直接定位，且目标由 route key 推导，不依赖多个 Prop 的 Watch 执行顺序。首次测量、重新测量与零宽恢复均直接定位。没有隐式 `.animation()`。
3. **翻译 get_native_translation_config 报错**：ArkTS `Api.translationConfig` → `HarmonyApi.invokeAsync` → C++ `invokeAsync` → Rust `openless_invoke/dispatch` 的命令、JSON 参数和响应封装一致；保存命令为 `update_setting_fields`，带 revision。实际故障在交付链：环境设置了 `CARGO_TARGET_DIR=/data-win/openless-cache/other-target`，Rust 编译遵循该值，而打包脚本始终从 `$CACHE_ROOT/harmony/rust-target` 取旧库。统一导出并使用同一个目录取库，复制后校验字节一致；新增自定义目录新库/默认目录旧库的行为回归。重新构建后实机翻译页正常回显简体中文。Rust release 优化会把命令匹配编成分段比较，不能用 `strings` 是否包含完整命令判定命令存在性。
4. **铅笔变圆形**：`symbolOf` 没有 `edit` 分支，会落到默认 `sys.symbol.circle`。翻译按钮改为原生 Image 加载已有浅深色 `style_edit.svg` 铅笔资源，编辑完成仍用 check 系统符号；实机截图已确认铅笔轮廓。

另：本机工具链更新到 26.0.1 后，原项目固定 `compileSdkVersion: 26.0.0` 导致构建失败。移除该可选锁定项，遵循 Hvigor 使用当前 SDK 的建议；最低版本仍为 `6.1.0(23)`，没有提高运行门槛。

## 验证记录

- `node --test openless-all/app/scripts/harmony-*.test.mjs`：137/137 通过。覆盖所有返回 Tab、两种 Prop 更新顺序、零宽/重新测量、减少动效、自定义 Cargo target staging、浅深底板不透明及铅笔资源。
- `cargo test --locked --manifest-path openless-all/app/Cargo.toml -p openless-harmony-host`：15/15 通过，含语言目录、canonical 语言名、revision 冲突、保存/清空、重建 Host 后持久化回读。未修改 Rust/C++。
- `devecocli check lint openless-all/harmony/entry/src/main/ets`：0 errors / 107 warnings，未关闭规则。
- `audit-harmony-ipc.mjs --check` 与 `git diff --check`：通过。
- 官方 `devecocli build --product default --modules entry@default --build-mode debug`：staging 工程构建成功。
- `build-harmony-app.sh`：Rust arm64 release、N-API、ArkTS 构建与本地测试签名成功；`verify-harmony-hap.sh`：签名与内容验证通过。
- 使用指定 hdc 设备 `192.168.1.3:38563` 覆盖安装成功，无卸载/清数据；`aa start` 成功，PID 3646，日志 `core ready`。
- 真机翻译页：加载成功、已有目标简体中文正常回显、右上角显示铅笔。截图和节点树保存在 `/data-win/openless-cache/agent/scratch/harmony-four-bugs/translation-loaded.{jpeg,json}`。
- **尚未完成的实机项**：设备持续切回其他应用，`devecocli ui click --id translation-default-language` 因目标节点已不在前台而失败，未继续按坐标盲点。翻译保存后重新打开、Dock 首帧连续观测与加号二级页返回的视觉验收，须在设备空闲且保持 OpenLess 前台时补跑；不把安装/启动及单张截图当作全部实机验收通过。
- API 23：本次新增路径无高版本接口，最低版本未变；当前设备为 API 26，未声称完成 API 23 实机测试。`devecocli check compat versions` 在 Linux 返回 `compat only supports macOS and Windows`，不能记录为兼容性扫描通过。

完整构建、Rust/Node 测试和 lint 日志位于 `/data-win/openless-cache/agent/scratch/harmony-four-bugs/`。

## 交付

签名包：`/data-win/openless-cache/harmony/openless-project/entry/build/default/outputs/default/entry-default-signed.hap`（2.0.4 / 152）。

保持原生 ArkUI；没有在 AttributeModifier 中调用 `instance.animation()`；未修改 `PanelLayout.ets`、`KeyHoldGesture.ets`、`SymbolGesture.ets`。仅本地提交，不推送 origin。
