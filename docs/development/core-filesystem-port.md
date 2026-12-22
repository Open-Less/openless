# 文件系统端口

[应用层](../../crates/application/src/filesystem.rs)定义文件句柄、元数据、锁和发布契约。[存储适配器](../../crates/adapters-storage/src/filesystem.rs)实现本地文件操作，包括独占创建、原子替换、目录持久化和 Unix 私有权限。桌面和移动宿主在打开数据仓库前调用 `filesystem::install()`，同进程只能成功安装一次。

Core 的[文件操作入口](../../crates/core/src/fs_ops.rs)将请求交给已安装的端口。生产构建和集成测试在没有端口时均返回 `NotConnected`。Core 内部单元测试使用开发依赖装配相同的本地实现。虚拟文件系统契约单独注入内存实现，验证发布失败不会当作成功。

## 验证

- 在仓库根运行 `node scripts/filesystem-native-crosscheck.mjs --host-only`，检查本机适配器、缺失注入、锁与持久化行为。去掉 `--host-only` 后，Cargo 还会检查 macOS、iOS、Linux、Windows、Android、鸿蒙六个 Rust 目标的适配器，需先安装对应目标标准库。跨目标检查不覆盖真机文件权限与文件系统行为。
- `cargo test --locked -p openless-core --test platform_boundary_source_contract` 检查原生文件类型和系统调用边界。
- `./build check arch` 检查应用层、领域层、适配器和组装根的依赖方向，`./build check contracts` 覆盖各宿主启动入口与构建影响范围。
