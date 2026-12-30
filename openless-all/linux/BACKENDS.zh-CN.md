# Linux 后端选择

先从托盘退出正在运行的 OpenLess，再在终端启动新进程。以下示例用于支持 `--backend` 的桌面版；可用 `openless --help` 确认。已经运行的单实例不会因为第二次启动而改变后端。

```sh
# 优先通过 Fcitx5 写入，不能使用时先试 AT-SPI；悬浮条优先用普通 Wayland 窗口
openless --backend insertion=fcitx5,atSpi --backend overlay=waylandXdgToplevel

# 只影响这次启动，不修改用户偏好
OPENLESS_LINUX_BACKEND_INSERTION=ibus OPENLESS_LINUX_BACKEND_MUTE=pactl openless

# 同一组的命令行值覆盖环境变量。--minimized 保留原有启动行为
OPENLESS_LINUX_BACKEND_INSERTION=ibus openless --minimized --backend insertion=atSpi
```

参数可重复，格式为 `--backend 组名=标识[,标识]` 或 `--backend=组名=标识`。标识区分大小写。每组单独选择：最后一次命令行指定优先，其次是该组环境变量，然后是已保存的排列（前四组），最后是内置顺序。只写一个标识是优先尝试，不是禁用其他后端。重复标识只保留第一次；空值或未知标识会报错，退出状态为 2。优先级不写回偏好，不会让缺少的组件或系统权限自动可用。

## 可选择的七组

| 组名 | 环境变量 | 可用标识及缺省顺序 |
| --- | --- | --- |
| `insertion` 文字插入 | `OPENLESS_LINUX_BACKEND_INSERTION` | `fcitx5,atSpi,ibus,remoteDesktop,syntheticCtrlV` |
| `active_app` 当前应用 | `OPENLESS_LINUX_BACKEND_ACTIVE_APP` | `fcitx5,atSpi2,compositor,foreignToplevel` |
| `selection` 选区 | `OPENLESS_LINUX_BACKEND_SELECTION` | `fcitx5,atSpi2,primary` |
| `overlay` 悬浮窗 | `OPENLESS_LINUX_BACKEND_OVERLAY` | `waylandLayerShell,waylandXdgToplevel,x11Popup` |
| `clipboard` 剪贴板备用工具链 | `OPENLESS_LINUX_BACKEND_CLIPBOARD` | `wl-copy,xclip,xsel,fcitx5,native`，按当前显示协议和工具可用性选择 |
| `mute` 录音时输出静音 | `OPENLESS_LINUX_BACKEND_MUTE` | `wpctl,pactl`；只在开启录音静音时使用 |
| `device_watch` 音频设备变化 | `OPENLESS_LINUX_BACKEND_DEVICE_WATCH` | `pw-metadata,pactl`；指定订阅启动顺序，可同时监听，不切换录音设备 |

这里的默认值按直接操作能力、可核验性和桌面兼容性取舍，并不表示在每台机器上速度相同。已保存的完整顺序不会被新版默认值替换。

- 插入优先用 Fcitx5 的目标绑定，再尝试 AT-SPI 可编辑文本和已选中的 IBus 引擎。`remoteDesktop` 是桌面门户的模拟键入，不是手机连接。`syntheticCtrlV` 还要求显式设置 `OPENLESS_LINUX_ALLOW_SYNTHETIC_PASTE=1` 并排在首位。已送出但未确认的文字不会换通道再发。
- 当前应用优先采用焦点证据，其次询问窗口管理器。`foreignToplevel` 只能在候选窗口唯一时辅助判断。选区 `primary` 只能读取，不能替换；不希望丢失原位替换时不要将它排第一。
- Wayland 优先用 Layer Shell，不支持时用普通顶层窗口。`x11Popup` 只用于原生 X11，不能借 XWayland 强行启用。
- `clipboard` 只调整备用文本复制与适用的主选区读取工具，不改变素材会话、所有权保护或远程剪贴板策略。`wl-copy` 对应读取工具为 `wl-paste`。系统静音与 MPRIS 播放器暂停是两种操作，MPRIS 不是 `mute` 的备选值。

## 不参与排序的功能

快捷键监听可由 Fcitx5、Wayland GlobalShortcuts 门户或原生 X11 XGrabKey 提供，按桌面和注册情况工作，避免重复触发。录音和回放走 CPAL；文件选择使用 XDG FileChooser，窗口激活使用 xdg-activation。托盘、通知、自启动、单实例、凭据存储均由各自的平台能力决定，不能把它们当成可互相替换的后端。手机输入和远程麦克风各自按连接状态工作；语音唤醒、更新检查、锁屏与休眠不在优先级配置中。没有活动会话不等同于用户拒绝授权。

## 从构建目录验收，无须安装

在构建时设置过 `CARGO_TARGET_DIR` 的终端中运行下列命令。若没有设置，请将 `bin` 改成构建日志所示的可执行文件绝对路径。调试版本把 `release` 改成 `debug`。不要直接调用 PATH 中的 `openless`，那可能仍是已安装的旧版本。

```sh
bin="${CARGO_TARGET_DIR:?请设置构建目标目录}/release/openless"
test -x "$bin" || exit 1
"$bin" --version
"$bin" --help
```

图形验收应在独立测试桌面中进行。下面的命令使用新的数据目录和会话总线，不读写日常偏好与历史；它本身不会创建独立显示器。若已有日常实例，不要为测试强制结束它。测试只使用合成数据，完成后退出测试实例。

```sh
profile=$(mktemp -d) || exit 1
env HOME="$profile" XDG_CONFIG_HOME="$profile/config" XDG_DATA_HOME="$profile/data" \
    XDG_CACHE_HOME="$profile/cache" XDG_STATE_HOME="$profile/state" \
    dbus-run-session -- "$bin" --backend insertion=fcitx5,atSpi
```

确认打开的是本次构建、界面能够响应，分别检查设置、历史滚动、悬浮条与投递状态。直接启动主程序不会替换系统已经加载的 Fcitx5 插件，不能据此判定新版插件已生效。打包后可再将包解到独立临时目录，用 `cmp` 比较其中主程序与 `bin`，无须覆盖安装。
