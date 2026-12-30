# OpenLess Android

[English](README.md)

Android 应用和键盘使用独立的原生 Gradle 项目。[Rust 宿主](rust/Cargo.toml)运行 OpenLess Core。macOS、Windows、Linux 和 iOS 的默认构建不包含 Android。

## 已知限制

[原生桥接](rust/src/lib.rs)尚未接通键盘的识别来源统计、剪贴板词条管理、部分学词建议和旧版服务配置导入。录音会话使用独立的原生入口。

## 构建与验证

宿主声明 `readyForDistribution=false`。当前源码可运行 Rust 和 JVM 测试，Gradle 会拒绝使用此宿主组装 APK。测试命令、原生载荷暂存要求、签名和原地升级见 [Android 构建与升级指南](../../docs/development/future-platforms.md#android)。

词典行为和隐私设置见[移动端 Rime](../mobile-ime/README.zh.md)。
