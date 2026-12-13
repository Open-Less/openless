# 鸿蒙随包离线语音模型

原生 `build-harmony-app.sh`（也供渠道打包脚本使用）默认打包 PR #1544
`ModelCatalog` 中的 `sherpa-onnx/zipformer-zh-14m-streaming`。四个模型文件共
30,975,688 字节；固定的上游版本、文件名、大小及 SHA-256 见
[`default-offline-model.json`](scripts/default-offline-model.json)。

构建优先使用 `$OPENLESS_CACHE_ROOT/harmony/models/sherpa-onnx/zipformer-zh-14m-streaming/`
（可用 `OPENLESS_HARMONY_OFFLINE_MODEL_CACHE` 指向其他本地目录），也兼容本机已有的
ASR 基准缓存；缺失或摘要不匹配时从固定上游版本下载并校验。权重、运行时校验清单和许可证只
进入构建副本的 `entry/src/main/resources/rawfile/models/`，不进入 Git。没有模型时打包失败，
而不是发布缺资源的 HAP。

主应用启动后异步校验默认 ModelStore 路径
`<filesDir>/openless/models/sherpa-onnx/zipformer-zh-14m-streaming/`。有效安装不重写；首次
预置逐文件校验、写入 `.openless-model-ready` 后通过同一父目录内的 rename 一次发布。若已有
非空但损坏的共享安装，不覆盖它，状态显示未预置。运行时不下载模型。

语音设置单独展示随包预置状态；本功能只准备模型资产，不启用 Sherpa 原生推理，也不改变系统
语音识别或自定义 API 的路由。
