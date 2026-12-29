# OpenLess 移动端 Rime

[English](README.md) | [简体中文](README.zh.md)

构建使用 `scripts/mobile/build-mobile-rime.py`，依赖、词库、编译产物默认放在 `${OPENLESS_CACHE_ROOT:-/data-win/openless-cache}/mobile-rime`。引擎版本和输入资源修订固定在脚本中；开发构建不下载个人词库或上传按键数据。

首次构建：

```bash
python3 scripts/mobile/build-mobile-rime.py harmony
python3 scripts/mobile/build-mobile-rime.py android --ndk /path/to/android-ndk
```

Android 支持 `--abi arm64-v8a|armeabi-v7a|x86|x86_64`。`--stage` 需提供绝对路径和 `rime_deployer`。库写入 `jniLibs/`，词库写入 `generatedAssets/`，供原生 Gradle 打包前校验。
## 词库和隐私

普通输入的学习结果保存在本机。Android 键盘设置可以导出、合并导入个人词典和切换模糊音。词典不会随迁移文件或加密同步转移。更换设备前请单独备份。导入、导出或重新部署后需要重建输入会话。

云候选默认关闭。开启后会把当前拼音和分隔符发给 Google，不会发送上下文或个人词典。密码框、隐私属性未知或禁止学习的输入框不会查询。离线输入无需等待网络。

公共词库自动更新默认开启，可在键盘工具或设置中关闭。更新只下载公开字表和许可文件，不会上传按键或个人词条。关闭云候选后，本地学习和离线词库仍可用。

`rime_levers_api.h` 原样取自 librime 1.17.0，其安装步骤仅导出 `rime_api.h`。
