# 审核打回修复：批次 B（10 项 P2）

修复基线：批次 A 完成版本 `8721dd48a`；开始时工作区干净。
原报告：`/home/aeoform/.gemini/antigravity/brain/c4bac585-7f4b-4c81-b594-2d3b99eb18b6/.system_generated/steps/249/output.txt`（已完整重新读取，347 行）。以下行号均指原报告。

| 原报告定位 | 根因消除方式 | 回归证据 |
| --- | --- | --- |
| 3.1，110–126 行 | `NativeHistoryRecord` 保留可空 `asrTranscript`，`original` 仅在缺失/null 时退回 `rawTranscript`，不将明确的空 ASR 改成纠正文本。详情展示、复制原文、分享原文统一使用它，保留完整 Unicode 文本。 | `NativeScreenDataTest.historyOriginalPreservesAsrAndFallsBackOnlyForMissingOrNullAsr`；`NativeHistoryDetailViewTest.trueAsrOriginalIsDisplayedCopiedAndSharedWithoutCorrectedRawOrPreviewTruncation` |
| 3.2，128–134 行 | 详情顶部复用 `NativeHistoryFormatting.error()` 展示识别、润色、录音失败和取消状态；未知错误只显示人类可读兜底，不暴露原始错误码。重新绑定正常记录会清除旧提示。 | `NativeHistoryDetailViewTest.failureAndCancellationReasonsRemainVisibleAndUnknownCodesAreSanitized` |
| 3.3，136–144 行 | 详情及分享标题复用列表的本地化时间/时区格式；坏时间显示“时间未知”，不回显接口原始值。 | `NativeHistoryDetailViewTest.detailUsesTheSameLocalizedTimeZoneFormattingAsTheListAndNeverEchoesInvalidTime`；既有详情完整分享集成测试 |
| 4.2，167–178 行 | 词典搜索增加 250ms 防抖。新输入立即关闭旧查询 Scope，尚未派发的工作被取消，已经派发的读取不得回写。筛选使用自己的查询快照，离页/重建取消定时器与查询；旧目录仍使用缓存做本地筛选。 | `NativeMainActivityTest.vocabularyDebouncesInputCancelsObsoleteQueuedQueriesAndCancelsOnNavigation`、`dispatchedVocabularyResultIsSuppressedWhenTypingReplacesItsScope`、`detachedSearchCallbacksCannotCancelTheQueryOwnedByANewRenderOfTheSameScreen`、既有分页/来源/旧接口搜索测试 |
| 5.3，202–210 行 | 风格详情将安装核对提示与成功确认区分；安装状态重读成功时清除旧错误/“正在核对”，但不清除远程详情错误或成功操作确认。 | `NativeMainActivityTest.installationStatusRetryAndMutationReconciliationClearOnlyObsoleteStatusNotices`；保留批次 A 离线激活/重复操作测试 |
| 6.2 下载源，224–230 行 | Android Host 根据实际 Core catalog 的 selector 和 ModelScope 元数据逐模型提供 `supportedMirrors`。每个模型独立选择下载源；提交时 Host 再校验，并为不兼容的已保存默认源选择可用源。普通仓库模型不再提供/接受 GitHub Releases，固定 GitHub 发布包仍可使用自己的下载地址。 | `NativeLocalModelsViewTest.downloadSourcesBelongToTheirModelAndUnsupportedGithubIsNeverOfferedForRepositoryModels`；DTO 兼容测试；Rust `repository_models_never_advertise_or_accept_github_release_mirrors`、`every_sherpa_catalog_entry_advertises_only_its_real_transport_sources` |
| 6.2 容量，232–242 行 | 新增公共 `NativeModelFormatting.bytes`，数值和单位从 B 同步递进，现代进度和两个旧目录入口复用；覆盖 KiB/MiB/GiB/TiB 及 Long 上限，不再出现单位偏移。 | `NativeModelFormattingTest.binaryUnitsMatchTheirNumericValuesAtEveryBoundaryIncludingVeryLargeModels`；两个旧目录入口集成测试 |
| 6.4 Shizuku，253–262 行 | 新增只读工作线程诊断器，只传应用 Context；最多一个在途读取和一个合并刷新，不在主线程等待跨进程 ping。旧结果被新刷新淘汰，close 立即释放 UI 回调并丢弃 queued/posted 结果。显式“检查状态”在实际结果返回后提示，不再立即提示旧文本。授权/恢复仍需用户手动确认。 | `NativeShizukuDiagnosticsTest` 的阻塞读主队列可用、合并刷新、生命周期和失败恢复 4 项测试；既有恢复确认测试 |
| 6.4 悬浮球事件，264–276 行 | `android:overlay-state` 加入 `NativeCoreEvents` 允许类型，沿现有 Application→主线程分发→Activity 刷新链路工作；保留负载上限、未知事件过滤、取消订阅和不重放语义。 | `NativeCoreEventsTest` 2 项测试；`NativeMainActivityTest.overlayStateEventRefreshesTheLivePageButNeverTheDisposedPage` |
| 6.6，304–315 行 | 高级页在旧接口环境明确显示“查看模型目录”；`NativeLocalModelsView` 在缺少管理接口时读取 `list_local_models`，展示真实只读状态、正确容量及可重试错误，不提供假下载/删除/切换控件，也不调用不支持的管理命令。 | `NativeLocalModelsViewTest` 的旧目录/重试/关闭测试；`NativeMainActivityTest.legacyModelCatalogIsReachableFromAdvancedAndUsesTheSameCorrectSizesAsChannels` |

## 验证命令与边界

- Android：在 `openless-all/android` 执行 `./gradlew :app:testDebugUnitTest --no-daemon`，包含批次 A 的所有回归用例。
- Rust：在 `openless-all/android/rust` 执行 `cargo test`，覆盖 Host、Core catalog 镜像投影及 capture reservation 集成测试。
- 最终 Android 结果：`BUILD SUCCESSFUL`；67 个测试套件，546 项测试，0 失败、0 错误、0 跳过。
- 最终 Rust 结果：149 项单元测试、3 项集成测试通过，0 失败；doc-tests 0 项。
- 完整日志及 Android XML 结果：`/data-win/openless-cache/agent/scratch/android-p2-batch-b/`。
- 无真实下载、真实 Shizuku/Binder、麦克风、GitHub 登录或真机 UI 验收；工作线程阻塞由可控测试读模拟，不把单测替代真机结论。
- 本批不实现原报告列出的 iOS 迁移差异，不能据此声称完整 iOS 功能对齐或运行态 `ALL_CLEAN`。
