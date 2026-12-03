# OpenLess Agent Instructions

## 构建与验证

- **iOS 本地构建与模拟器调试（已授权）**：允许在本机构建 `openless-all/ios`（含主应用与键盘扩展）并安装到本机 iOS Simulator（默认 `iPhone 18 Pro`，当前已装 `iOS 27.2` Runtime，代码保持兼容 `iOS 26` API）进行实机界面渲染、交互与内存/崩溃验证。
- **本机磁盘安全红线**：每次本地构建与调试结束后，必须确保系统盘可用空间 **≥ 50 GB**；如构建缓存（`DerivedData`、`.build`、Rust `target`、Rime 中间产物等）导致剩余空间接近红线，必须立即清理中间缓存。
- **非 iOS 平台（桌面端等）与发布安装包**：禁止在本地工作区构建非 iOS 平台目标或正式发布包；跨平台与发布构建仍走项目 CI。源码审查和静态检查可在本地完成。
