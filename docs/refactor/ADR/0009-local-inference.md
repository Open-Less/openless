# 0009 桌面本地推理进程

原生推理驱动可能长时间阻塞，异步超时只能结束调用方等待。桌面入口在初始化单实例和 UI 前识别子进程请求，按引擎独立持有模型、推理句柄和音频流。子进程从有长度上限的管道读控制帧与 PCM，不创建网络监听。

- `openless-asr-supervisor` 负责进程、帧边界、请求顺序、截止时间与空闲回收。阻塞工作不占用进程锁。取消正在传输的请求会丢弃未读完的管道和对应进程，等待队列中的取消不杀死正在工作的请求。新请求撤销旧回收计时器。
- Windows Foundry、macOS 原生模型与 Linux、Windows 共用的 Sherpa 客户端各自掌握模型与会话语义。流式识别已发布片段后禁止透明重放。TextStream 的 Python 进程保留独立 PCM 协议。
- 不假设同一套回退适用于所有硬件。Apple Silicon 上 Gemma 阅读器纯 CPU 曾返回非有限值，禁用 GPU 时允许该组件使用神经网络引擎，其余组件使用 CPU。非有限输出拒绝提交。

运行 `cargo test -p openless-asr-supervisor --test worker_lifetime` 验证真实进程超时、退出、重用和取消。需要真实模型的宿主测试使用同一目标和 profile 下的桌面可执行文件，先构建 `openless-desktop` 或 `openless-linux-desktop`。驱动挂起、GPU 资源释放和系统调度仍需对应硬件实测。
