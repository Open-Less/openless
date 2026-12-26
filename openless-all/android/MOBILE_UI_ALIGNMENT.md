# Android 原生 UI 对齐检查（2026-12-02）

## 基线与结论

- 分支：`android-native-main-ui`；本轮开始时工作区干净。
- 合入 `origin/beta` 的 `3ae4ba20e`，合并提交 `3b4bfb0e6`。
- 唯一冲突是 `.github/workflows/android-apk.yml` 的修改/删除：采用上游删除，不恢复旧流程。小项 C 已将 `.github/workflows/build.yml`、`ci.yml` 经 `scripts/cicd/lib/platforms/android.mjs` 切换到原生 `android/app` 与 `android/rust`，不再生成或构建旧 Android Tauri 工程。CI 覆盖原生 JVM/Rust 测试与 JNI 交叉检查；生产打包仍受 `readyForDistribution=false` 安全门阻断，不能将工具链切换视为后端已可发布。
- 独立原生工程使用 `openless-all/android/gradlew`（工程根为 `openless-all/android`）和 `openless-all/android/rust/Cargo.toml` 的 Rust host。无 JNI payload 的编译/JVM 检查与本地可安装包是两条不同入口；后者仅通过 `scripts/build-native-debug-acceptance.sh --accept-incomplete-native-debug` 的显式本地 debug 例外构建。完整命令和两条链路边界见 [NATIVE_MAIN_UI.md](NATIVE_MAIN_UI.md#build-entry-points-legacy-unified-ci-vs-standalone-native)。生产 APK/AAB 必须继续拒绝 `readyForDistribution=false`，debug acceptance 不是生产发布或统一 CI 的替代品。
- 导航以 `docs/design/mobile-design-summary.md`、原型最终 `P01–P16` / 动效标记及 iOS `RootShellView.swift` 为准。盘点清单前部仍有旧的历史 Tab / 双底栏描述，不据此恢复旧设计。
- 同时参考交互审查的 **2026-12-02 复核**（而非把初审缺陷全部当作仍未修复）。原型审查不等于原生或真机验收。
- **本轮完成基础壳层及若干真实交互修复，不代表全部设计缺口已经补齐。** 当前宿主仍保持 `readyForDistribution=false`；未改发布门禁、安装 APK、授予权限或改动实机数据。

## 最新风格市场专项

市场卡片、底部搜索及右侧图标、下拉刷新、移动版详情/内容页、安装/本地使用与返回状态，以 [MARKET_ALIGNMENT.md](MARKET_ALIGNMENT.md) 为当前实现记录。

## 最新风格页与 Dock 透明交互专项

当前风格卡片、编辑/详情/内容分段、ZIP 导入、启用/停用/默认恢复，以及 Dock 去除 ripple/动态阴影层，以 [STYLES_ALIGNMENT.md](STYLES_ALIGNMENT.md) 为准；不再使用早期风格摘要行。

## 最新删除重排与 Dock 动画专项

以 [MOTION_ALIGNMENT.md](MOTION_ALIGNMENT.md) 为当前实现：删除成功原位渐隐/高度收缩/重排，Core 回声只做组件差量核对；Dock 采用 340ms 阻尼落位与独立按压/释放/取消反馈。

## 最新真机精修

当前 Dock 间距/裁剪、Hero 循环与指示点、词典顶部和弹层/清空管理以 [INTERACTION_POLISH.md](INTERACTION_POLISH.md) 为准。旧批次的零额外偏移、普通非循环 Hero 和通用词条弹窗描述不代表当前实现。

## 竖屏实测后续整改

概览、词典多选与底栏以 [PORTRAIT_UI_ALIGNMENT.md](PORTRAIT_UI_ALIGNMENT.md) 为当前实现记录：三张横滚 Hero、三列账本统计、Android 2×2 快捷卡片、独立录音页、词条直接编辑与跨分页批量管理。底栏按用户最新要求仅避让实际 navigationBars，不再增加额外底部偏移；此前 104dp 描述保留其历史时点。

## 设置页后续专项

设置 L1/L2 的后续对齐以 [SETTINGS_ALIGNMENT.md](SETTINGS_ALIGNMENT.md) 为准：已补首页分组与顶栏搜索、独立翻译/关于/Shizuku 入口、真实来源返回、原位管线与系统状态更新；保留 Android 专属能力及宿主边界。下列最初批次记录保留其测试时点，不代表后续设置页仍停留在该状态。

## 已实现的修复

1. 固定四项根 Dock：概览 / 词典 / 风格 / 设置；不再进入风格后变为旧的 1+3 分组。
2. 独立 `+` 全局菜单：所有根页统一提供市场 / 翻译 / 历史。菜单使用独立 PopupWindow 防卡片裁切，打开时左侧 Dock 不重排，按钮旋转并支持外点、返回、隐藏与销毁时关闭。
3. 历史、市场、翻译成为隐藏 Dock 的二级页；设置详情同样隐藏 Dock。根 Tab 切换不积累 Tab 返回历史，二级页恢复来源路由；恢复路由时保留设置子页身份。
4. 主列表使用 34sp 大标题、固定顶栏和连续滚动淡入的居中标题；二级页有固定返回按钮。标题、顶栏与列表不重建于滚动事件。
5. 单一 Activity 层左缘滑返仲裁：跟手位移、位移/速度判断、只返回一层、纵向滚动和非左缘触摸让行、CANCEL 不返回；输入法、模态框与繁忙操作期间不接管。
6. 根页至少保留 104dp Dock 净空并加实际系统导航栏 inset；IME 显示时隐藏 Dock，避免重复计算键盘 inset。Android 使用实际系统安全区，不硬编码 iPhone 的 54pt。
7. Toast 移到实际顶部安全区 + 56dp，非点击、非焦点控件，保留 TalkBack live region；替换旧通知而不是叠加，不遮挡返回区域。
8. 深色画布改为 `#000000`、卡片保持 `#1C1C1E`，去除 Dock 深色渐变洗色和高光凸起；浅色底布统一中性灰白。
9. 外观选择即派发 Core CAS 保存；成功确认后应用主题并反馈，不再要求手动保存。繁忙时冻结选项，失败不自动重复提交。
10. 市场详情返回保留同一个搜索框、卡片和滚动页面，只原位更新安装/当前使用徽标，不重新读取市场列表。
11. 提供商配置显式填入新建默认地址/模型；拒绝空地址/模型及无效地址，再发送任何写命令。密钥支持显隐，仍不进入 saved state，不回显已有密钥。
12. 词条编辑读取完整现有词条集合，在提交前拦截忽略大小写的重复项；显示 Unicode 字符计数，新词限制 20 字符（不是 UTF-16 长度）。已有长词不截断，未改原词仍可编辑备注。读取失败不假定词库为空。此检查不声称替代 Core 的跨生产者原子唯一性保证。
13. 从主设置恢复现有 Android 键盘布局/高度/震动/拼音/学习词库配置页入口，以及系统输入法切换器入口；继续复用真实 Android 键盘能力，不复制 iOS 专属引擎示意图。

## 按设计标记的覆盖与剩余缺口

| 标记 | 本轮后状态 |
| --- | --- |
| BG-01 | 根背景独立，实际安全区与内容分离；截图/转场边界仍待真机逐帧检查。 |
| BG-02 | 已统一纯黑深色；浅色天蓝氛围层未实现。 |
| NAV-01 | 已补大标题与滚动标题渐变；尚不是原型的可变强度背景模糊。 |
| NAV-02 | 已补单一滑返仲裁和取消测试；回弹、预测性返回和 OEM 手势冲突需实机检查。 |
| TOAST-01 | 已补安全位置和非阻塞反馈；统一撤销事务尚未实现。 |
| DOCK-01 / FAB-01 | 已补固定 4+1 与独立菜单；尚不是原型的真实 Metaball 液态分离。 |
| HERO-01 | 竖屏整改已补三张横滚 Hero 与原生场景画报，见专项记录。 |
| HOME-01 | 竖屏整改已补三列累计统计与 Android 2×2 快捷卡片，历史通过统计卡和菜单进入。 |
| HIST-01 / HIST-02 | 二级路由已修复；底部搜索及角标形变菜单尚未实现。 |
| HIST-03 | 全屏详情及来源几何保留；现有缩放淡入不等于纯几何 Container Transform。 |
| HIST-04 / HIST-05 / HIST-06 | 双阶段多选、Peel、日期筛选尚未实现。 |
| VOC-01 | 已补轻量输入的计数、重复与长度校验；弹层几何与顶栏 ✓/× 仍未完整对齐。 |
| VOC-02 / VOC-03 / VOC-04 | 竖屏整改已补添加/更多双按钮、跨分页多选/全选/批量删除与选择操作栏；连续框选、精确液态形变与同步分享不在本轮宣称范围。 |
| STY-01 / STY-02 | 风格专项已补原生卡片、当前生效标识、编辑移除、真实详情/提示词/示例复制、系统 ZIP 导入及 Core 启停/恢复接口；完整几何 Container Transform 和 3D Peel 不在当前宣称完成范围。 |
| MKT-01 | 市场专项已补底部搜索、单一取消安全下拉刷新、原位卡片状态和详情往返；真实查询/分页/离线使用与缓存保留。 |
| TRN-01 / TRN-02 | 当前 Core 接口只提供单个翻译目标，不支持 iOS 多目标列表、排序或滑动删除；保留真实能力边界，不伪造列表。 |
| SET-01 / SET-02 | 根页/子页 Dock、固定顶栏已补；后续设置专项已补顶栏搜索与真实来源返回。完整堆栈协同动画仍待完善。 |
| SET-03 | 真实渠道/本地模型与检查能力保留；iOS Apple Speech 不照搬到 Android。语音增强完整分层 UI 尚未对齐。 |
| SET-04 | 恢复真实 Android 键盘设置入口；未在主壳层内重构实时预览及四档滑块。 |
| SET-05 | 外观选择自动保存与深浅色已补；界面语言、强调色等仍需宿主偏好契约及本地化工作。 |
| DEV-01 / DEV-02 | 真实管线、渠道、模型与密钥配置保留，补了空字段校验与显隐；后续设置专项已补管线原位分组过渡，高配置弹层尚未完整重构。 |
| ACT-01 | 删除仍经真实确认和 Core；跨页面撤销事务、Peel 与三轨重排未实现。 |
| 账户与云同步 | 真实设备码授权/状态和部分加密操作已存在；完整同步及恢复仍受 Android Vault 快照/独占恢复能力限制，未用模拟成功代替。 |

以上未完成项意味着不能把本轮交付称为“全部 UI 已与 iOS 对齐”。尤其数据恢复、导入、批量删除与撤销需要完整的 Core/宿主事务边界，而非仅添加按钮。

## 自动测试

完整 JDK（系统 `/usr/lib/jvm/java-21-openjdk-amd64` 只有运行时，缺少 javac）：

```sh
cd openless-all/android
JAVA_HOME=/data-win/openless-cache/agent/scratch/android-ime-ui-rewrite-tools/jdk-21.0.13.1+2 \
ANDROID_HOME=/data-win/openless-cache/mobile-rime/android-sdk \
GRADLE_USER_HOME=/data-win/openless-cache/gradle \
./gradlew :app:testDebugUnitTest --no-daemon
```

- 最终运行 `BUILD SUCCESSFUL`，JUnit **542 项、0 失败、0 错误**。
- 更新旧 Dock 契约测试，新增/扩展菜单生命周期、二级页返回、窄屏/大字体、Toast 位置、滑返取消、词条 Unicode/重复校验、模型空值/非法地址、键盘入口、市场同实例返回、主题自动 CAS 保存等回归。
- Android Rust：在 `openless-all/android/rust` 执行 `cargo test --locked`，**149 单元测试 + 3 集成测试通过**。
- 合并包含共享 Core Rust 自动合并，额外执行 `cargo test --manifest-path openless-all/app/crates/openless-core/Cargo.toml --lib --locked`，**1798 通过、12 忽略、0 失败**。忽略项包含显式 opt-in 的外网/付费服务测试。
- Rust 使用外置 `CARGO_HOME=/data-win/openless-cache/cargo`、`CARGO_TARGET_DIR=/data-win/openless-cache/android-target`，未向仓库写入编译产物。
- `git diff --check` 通过；工具链/弃用警告未当作真机验收。

## 实机测试重点（未执行）

- 三键/手势导航、横屏、刘海、320dp 宽度、大字体：顶栏、Toast、Dock 与最末行可达性。
- 所有根页 `+` 菜单的边界、遮挡、返回和连续点击；市场安装后返回是否保留搜索与滚动。
- 左缘滑返的提交/取消/系统抢占，模态与忙操作期间禁止跨层返回。
- 键盘设置页、真实高度预览、系统输入法选择与返回后的权限状态。
- 麦克风授权后不自动开始录音，切页/详情/后台不取消全局录音，不重放操作。
- 真密钥、设备码授权、模型下载、音频输出和 OEM 后台限制；不以 Robolectric 代替这些验收。
