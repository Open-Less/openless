# 0010 · 桌面文件、播放和录音的归属

已采纳。GPUI 与 Linux 命令行曾分别解释排版、引导和录音路径。命令行写入完成标记时可能覆盖其余引导字段。桌面播放同一份源码又经由跨目录模块编译。

## 决策

- [应用层](../../../crates/application/src/desktop_files.rs)统一读取上限、文档格式、原子发布和失败语义。先读取再合并引导进度和排版扩展字段。文件损坏时不覆盖原件。主程序注入[存储适配器](../../../crates/adapters-storage/src/filesystem.rs)。
- [播放请求](../../../crates/application/src/playback.rs)区分归档路径和内置教程音频。桌面三端共用[一个播放实现](../../../crates/desktop-audio/src/playback.rs)。主机管理租约。教程在内存循环播放，无需临时 WAV。文件管理器与物理修饰键交给主机，原生窗口及辅助功能桥接限制在各自模块。
- [历史归档](../../../crates/core/src/recording_retention/archive.rs)校验目录、普通文件和归属。现有历史行可读取旧版安全标识的录音。自动清理只处理规范 UUID，数据库写入失败或结果不确定时不删除对应音频。清空历史保留速记。移除单条历史时以 SQLite 实际删行数为准，缺失的记录不触发文件清理。
- iPhone 的[临时录音恢复](../../../apps/ios/App/Application/StagedAudioRecovery.swift)独立于已归档历史。只保存有界元数据，重试结果只写入历史，避免跨进程恢复时向旧输入框写入。损坏或暂不可读的索引不允许被空列表覆盖。

## 验证

`./build check arch --structural-only` 检查依赖方向及视图内直接访问磁盘、启动进程与原生调用。运行 `cargo test --locked -p openless-ui --test desktop_documents` 核验本地配置兼容。录音回归见 [Core 历史重转写](../../../crates/core/tests/history_retranscription.rs) 与 [iOS 用例](../../../apps/ios/AppTests/VoiceSessionUseCaseTests.swift)。
