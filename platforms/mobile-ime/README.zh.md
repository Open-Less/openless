# OpenLess 移动端 Rime

[English](README.md)

Android 和 HarmonyOS 共用 Rime 引擎和离线词库。[构建脚本](../../scripts/mobile/build-mobile-rime.py)固定 librime 和公共词库的版本。单独运行脚本时，依赖和产物存放在 `$OPENLESS_CACHE_ROOT/mobile-rime`。未设置该变量时，使用 `${XDG_CACHE_HOME:-$HOME/.cache}/openless/mobile-rime`。构建会下载公开源码和词库。

Android 暂存步骤见 [Android 构建指南](../../docs/development/future-platforms.md#stage-native-libraries-and-assemble-an-apk)。配置 HarmonyOS 工具链后，可在仓库根目录运行 `python3 scripts/mobile/build-mobile-rime.py harmony`，单独构建共享引擎。[HarmonyOS 打包流程](../../docs/development/future-platforms.md#harmonyos)会在缺少 Rime 依赖时构建 Rime。

## 词库和隐私

当前 [Android 宿主](../android/rust/src/lib.rs)的云拼音和公共词库更新接口会返回不支持。键盘会使用本地词库。下方联网行为适用于已接通相应接口的宿主。

普通输入的学习结果保存在设备上。Android 键盘设置支持导出和合并导入个人词典，也支持模糊音。更换设备前应单独导出个人词典。迁移文件和加密同步不包含个人词典。导入、导出或重新部署后，重新打开输入会话。

云候选默认关闭。开启后，请求只包含当前拼音和作为分隔符的单引号，并发送给 Google。上下文和个人词条保留在设备上。两个平台都不会在密码框或隐私状态未知的编辑框发出请求。Android 还会在编辑框禁止学习时停用请求。

公共词库默认自动更新。可以在 Android 键盘设置或 HarmonyOS 键盘工具中关闭自动更新。更新会下载公共词库和许可文件。关闭云候选后，仍可使用离线输入和本地学习。

## 许可

[`rime_levers_api.h`](rime_levers_api.h) 取自 librime 1.17.0，采用 BSD 许可。librime 安装过程会导出 `rime_api.h`。打包时应保留随 Rime 资源生成的许可文件，包括 `librime-LICENSE` 和各词库的许可文件。
