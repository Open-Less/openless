# 审核打回修复：批次 A（11 项 P1）

审查基线：`2af6c7324db2941077e5f1ba1b8062ac4cc3f212`。
报告：`/home/aeoform/.gemini/antigravity/brain/c4bac585-7f4b-4c81-b594-2d3b99eb18b6/.system_generated/steps/249/output.txt`（347 行）。
以下行号是该原始报告的行号，不是随修复移动的源码行号。

| 报告定位 | 根因消除方式 | 回归测试 |
| --- | --- | --- |
| 1.1，25–33 行 | `FloatingMainDock` 的选择背景改为各底座独立映射、淡出/淡入，并裁剪在所属底座内；不再在全局坐标中跨底座插值。打断时保留各背景的几何和透明度。 | `FloatingMainDockGeometryTest.everyMorphFrameKeepsSeparateLensesAndMovingScaledIconsInsideTheirOwnBases`、`groupMorphAndInterruptedReverseRetainOneContinuousLens` |
| 1.2，35–43 行 | 快照按两个底座分别裁剪、平移、等比收拢缩放；移动基于当前动画底座的中心和宽度，而不是全宽快照原地淡化。正反向逐帧检查所有可见图标中心不落入间隙。 | 同上逐帧测试，另保留稳态、改宽和大字号几何测试 |
| 1.3，45–54 行 | `MainActivity.updateClearance` 在 dock 隐藏且键盘关闭时仍保留 navigationBars/system bottom inset；键盘打开时由 body 消费 IME inset，不重复添加。 | `NativeMainActivityTest.settingsSubpageKeepsNavigationBarClearanceWithAndWithoutKeyboard`、既有键盘 inset 测试 |
| 1.4，56–68 行 | 初始化和主题更新均按实际画布亮度同步 `isAppearanceLightStatusBars`，不依赖系统主题或初始 XML；重复 system 模式也能重新同步。 | `forcedDarkThemeUsesLightStatusIconsOnASystemLightDevice`、`forcedLightThemeUsesDarkStatusIconsAndSystemModeRestoresNightContrast` |
| 2.1，74–88 行 | `NativeMainRecording` 启动窗口取消使用全身份元组 `cancel_admission`，而不是拒绝已绑定会话的 abandon；已提升的资源保留观察，直到 released/unbound-retired。迟到的启动响应、完成事件不能复活取消会话，释放失败不能放行新录音。 | `NativeMainRecordingTest.cancellationDuringHiddenCoreBindingUsesExactAdmissionAndWaitsForRelease`、`cancellationTransportFailureCannotFalselyReleaseOrAllowAnotherRecorder`、`cancellationBeforeServicePromotionRetiresOnlyThatAdmission` |
| 2.2，90–102 行 | `NativeImeProducerBridge` 目的地写入失败时取消精确 admission、丢弃待发送停止操作，保持观察至资源释放再终结。取消失败仍保持所有权，可显式重试取消，不继续提交转写结果。 | `NativeImeProducerBridgeTest.failedCloudDestinationCancelsAdmissionBeforeTerminalErrorAndNeverFinishes`、`failedDestinationCancellationRemainsOwnedAndCanBeExplicitlyRetried` |
| 4.1，150–164 行 | 共享保存失败后，Back/外部取消的 dismiss 路径也执行重新读取并清除不确定写入闸门；旧弹窗不能重发，新弹窗按新状态/revision 发起显式操作。 | `NativeMainActivityTest.failedVocabularySaveDismissedByBackOrOutsideRefreshesAndAllowsNextExplicitSave`、`failedSettingsSaveDismissedByBackReloadsRevisionBeforeAnotherSave` |
| 5.1，184–192 行 | `NativeStyleDetailView` 的本地激活只依赖已核实的安装身份，不依赖远程详情；新安装仍要求详情成功。不确定安装状态和重复/迟到按钮仍不能提交操作。 | `NativeMainActivityTest.installedMarketStyleCanActivateOfflineAndDisabledLocalStyleCanBeReenabled`（包括重复和已移除按钮） |
| 5.2，194–202 行 | “我的风格”非当前项均可显式激活，包括已停用、无市场来源的本地项，由 Core 的激活流程重新启用。 | 同上（先激活 disabled `style1`，再检查 Core 返回的启用/使用状态） |
| 6.5 第一项，280–290 行 | 新增只读 `get_native_account_status`，读取 Marketplace/OAuth 凭据状态而非 E2EE authState；轮询成功保留公开账户结果，刷新/重新进入重新读取真实状态。独立 GitHub 退出入口正确撤销 OAuth；有官方同步会话时同时走安全退出，自建同步身份不被混同。 | `NativeAccountSettingsViewTest.githubPollRefreshReentryAndLogoutUseOAuthAuthorityNotE2eeAuth`、`existingProtocolEligibilityAllowsReadOnlyBackupCheckButGithubLogoutLeavesCustomIdentityAlone`；Rust `native_account_status_and_logout_use_oauth_credential_without_authenticating_sync` |
| 6.5 第二项，292–300 行 | Host 按 Core 的 metadata-only 协议 consent 条件投影 `canCheckBackupMetadata`；没有所需前置状态的新连接不呈现可执行的备份检查，给出明确说明，不隐式同意协议或启用同步。 | `NativeAccountSettingsViewTest.newCustomSessionGatesBackupChecksAndNeverEnablesSyncOrClaimsGithubLogin`、既有协议资格用例；Rust `backup_metadata_capability_respects_cores_explicit_protocol_consent_gate` |

## 验证范围与命令

- Android：在 `openless-all/android` 执行 `./gradlew :app:testDebugUnitTest --no-daemon`。
- Rust：在 `openless-all/android/rust` 执行 `cargo test`，包含真实 Host/凭据边界测试及 capture reservation 集成测试。
- Android 构建使用 scratch 中的完整 Temurin JDK 21、现有 SDK 和 Gradle 缓存；没有提交机器路径配置。
- 最终 Android 结果：`BUILD SUCCESSFUL`，63 个测试套件，525 项测试，0 失败、0 错误、0 跳过。
- 最终 Rust 结果：147 项单元测试、3 项 capture reservation 集成测试通过；0 失败，doc-tests 0 项。
- 完整日志归档：`/data-win/openless-cache/agent/scratch/android-p1-batch-a/`。

本批只修 P1。原报告的 10 项 P2、尚未移植的 iOS 能力、真机截图/动画帧、TalkBack、真实 GitHub/自建服务器/麦克风验收不属于已完成结论，不能据此宣称整个应用 `ALL_CLEAN`。
