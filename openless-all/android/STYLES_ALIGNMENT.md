# Android Dock 透明交互与风格页重写

依据 `docs/design/mobile-ui-wireframe.html` 的 `.nav2-capsule / .nav2-tab / .nav2-indicator`、`renderNav2StylesBody`、风格长按菜单、详情/内容页及 `mobile-ui-interaction-audit.md` 的实际正文复制与状态同步要求重写。

## Dock 的真实样式

HTML 的 `.nav2-tab` 为 `background: transparent`，选中仅改变图标/文字颜色；只有一个 `.nav2-indicator` 使用 `--dock-sel`。本轮删除所有 Dock 项的 Android ripple 背景，主题切换时也不恢复 ripple；不增加系统 elevation、按压投影或第二层暗色蒙层。

保留原型必要的单层选中底色：浅色 `rgba(120,120,128,0.14)`，深色 `rgba(255,255,255,0.14)`。修正旧深色分支偏深的灰色覆盖。胶囊外壳的静态玻璃材质、340ms 滑动、内部按压/释放反馈、4dp 裁剪边界及 navigationBars inset + 10dp 间距继续保留。

## 风格页结构与原生交互

- 用 `NativeStyleLibraryView` 和 `NativeStyleCard` 替代普通摘要行与“整行点击确认使用”的旧页面。
- 根页为风格大标题，右上编辑/完成与系统 ZIP 导入；风格市场仍从全局 `+` 菜单进入，空态另提供浏览市场/导入按钮。
- 卡片使用 36dp 星形图标、16sp 单行名称、13sp 单行省略简介、24dp 圆角和固定操作槽；普通字号下最小高度 74dp。`使用 / 使用中` 的可见胶囊为 32dp、触控区域 48dp，切换不改变卡片几何。当前生效样式使用强调色描边和选中按钮，不把“已安装”冒充“使用中”。
- 编辑态原位切换操作槽：可移除的导入包显示红色 ×，内置包显示内置标记。内置包不能被前端绕过 Core 删除。
- 卡片正文进入已安装风格详情，Dock 隐藏；详情有简介、提示词/示例入口、版本/基础模式/作者及操作组。内容页支持提示词/示例分段和右上复制，复制实际完整正文而非原型占位文字。
- 长按菜单保留使用、启用/停用、详情、复制提示词及可移除包的删除入口。原文包不提供无意义的停用入口；停用当前风格后的回退完全服从 Core 返回的状态。
- 内置风格“恢复默认”和导入风格“移除”均先确认；根列表只在 Core 回执或只读核对确认后原位更新。单次更新最多接受一个 enabled 的 active 项。丢失回执不重发写命令，只重新读取核对。
- 详情往返保留同一个根卡片实例；页面身份、分段和编辑状态可跨 Activity 重建恢复。外部 Core 事件合并为组件内读取，不重建整个风格页。

## 真实宿主接口与导入边界

Android Rust host 新增：`get_native_styles_snapshot`、`get_native_style_detail`、`set_native_style_enabled`、`reset_native_style_pack`、`remove_native_style_pack`、`import_native_style_pack`；保留已有 `activate_native_style` 返回契约供市场等旧调用方使用。

状态快照与这些设置写入口加入现有 host preferences gate。实际校验、持久化、启用/停用后的回退、默认恢复及 ZIP 解析全部调用共享 Core，不在 Views 中实现磁盘状态机。这里不声称该 host gate 可锁住所有跨平台生产者。

导入通过 Android `ACTION_OPEN_DOCUMENT`，不触发隐藏浏览器。URI 流在 worker 上读取，限制为非空、最大 4 MiB；Base64 请求在宿主再次限长和解码，随后交给 Core 完整 ZIP 校验。普通文本或仅含 `PK\x03\x04` 的损坏包不得成功。Core 为导入包分配独立身份；不覆盖内置包，也不宣称改变 Core 现有重复导入策略。

文件选择器期间的 Activity 生命周期由待处理 URI 与新页面作用域衔接；已离开的页面不能重放已派发操作。未提交 archive、prompt、examples 或密钥不会写入 Activity saved-state Bundle；Bundle 只存必要页面身份/状态。

## 自动验证

- 独立原生工程：`./gradlew :app:testDebugUnitTest --no-daemon`，**582 项通过，0 失败、0 错误**。
- Android Rust：`cargo test --locked`，**150 项单元测试 + 3 项集成测试通过**。
- `git diff --check` 通过。
- 回归覆盖 Dock 透明项/单层色值、卡片普通字号几何、回执前不改选中状态、回执丢失只读核对、启用/停用不伪造生效、实际 prompt/examples 复制、移除/恢复确认、无效导入、离页取消、系统文件选择器，以及详情隐藏 Dock/返回/Activity 重建。

没有修改 `readyForDistribution=false`、生产 APK/AAB 发布门禁、凭据存储或统一 CI 路由。最新 APK 只走本地 debug acceptance 脚本、验证后替换指定产物并以 `adb install -r` 覆盖安装，不卸载、不清数据、不额外授权。自动布局/状态验证不等于所有 OEM、字体和材质效果均完成像素级实机验收。
