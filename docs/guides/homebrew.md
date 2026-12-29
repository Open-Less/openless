# 通过 Homebrew 安装和更新 OpenLess

macOS 14 及以上用户可先安装 [Homebrew](https://brew.sh/)，然后添加一次 OpenLess 官方 Tap。

~~~sh
brew tap Open-Less/openless https://github.com/Open-Less/openless
~~~

若 Homebrew 提示 `untrusted tap`，先用 `brew tap-info open-less/openless` 确认来源为上面的仓库。确认后按需信任单个配方，正式版用 `brew trust --cask open-less/openless/openless`，Beta 用 `brew trust --cask open-less/openless/openless@beta`，再重试原命令。

| 操作 | 正式版 | Beta |
| --- | --- | --- |
| 安装 | `brew install --cask openless` | `brew install --cask openless@beta` |
| 仅下载到缓存 | `brew fetch --cask openless` | `brew fetch --cask openless@beta` |
| 查看缓存路径 | `brew --cache --cask openless` | `brew --cache --cask openless@beta` |
| 升级 | `brew update && brew upgrade --cask openless` | `brew update && brew upgrade --cask openless@beta` |

两种配方都安装 `OpenLess.app`。切换前先退出应用，用 `brew uninstall --cask openless` 或 `brew uninstall --cask openless@beta` 卸载已安装的通道，再安装目标通道。不要加 `--zap`，它会同时删除用户数据。

## 正式版更新提醒

如需本机提醒，在仓库根目录执行以下命令。

~~~sh
node platforms/macos/scripts/install-homebrew-openless-reminder.mjs
~~~

打开新终端后，`brew update`、`brew update-reset` 或 `brew upgrade` 成功时会检查 OpenLess。发现新版会在终端显示，同一个版本只发送一次系统通知。提醒不会自动安装应用。

确认要升级后执行 `brew upgrade --cask open-less/openless/openless`。手动安装的版本改由 Homebrew 管理前，先核对版本，避免把新版换成旧版。

卸载提醒时，从 `~/.zshrc` 移除 `OpenLess Homebrew update reminders` 标记块，再移除 `~/.local/share/openless/homebrew-openless-hook.zsh` 和 `~/.local/share/openless/homebrew-openless-notify.mjs`。
