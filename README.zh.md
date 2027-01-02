<p align="center">
  <img src="shared/assets/desktop/128x128@2x.png" alt="OpenLess" width="128" height="128" />
</p>

<h1 align="center">OpenLess</h1>

<p align="center">开源语音输入工具。把日常口述变成干净文字，或把完整需求直接整理成结构化提示词并输入到光标处。</p>

<p align="center">
  <a href="https://openless.top"><strong>官网</strong></a>
  &nbsp;·&nbsp;
  <a href="https://openless.top/zh/docs/"><strong>在线文档</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Open-Less/openless/releases/latest"><strong>下载</strong></a>
  &nbsp;·&nbsp;
  <a href="docs/architecture/blueprint.md"><strong>架构蓝图</strong></a>
  &nbsp;·&nbsp;
  <a href="tools/check-architecture.py"><strong>架构检查</strong></a>
  &nbsp;·&nbsp;
  <a href="README.md">English</a>
  &nbsp;/&nbsp;
  <a href="README.zh.md">中文</a>
</p>

<p align="center">
  <a href="https://github.com/Open-Less/openless/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Open-Less/openless?style=flat-square&color=2c5282" /></a>
  <a href="https://github.com/Open-Less/openless/releases" title="仅统计 GitHub Releases 资产下载"><img alt="GitHub Releases Downloads" src="https://img.shields.io/github/downloads/Open-Less/openless/total?label=GitHub%20Release%20downloads&style=flat-square&color=c05621" /></a>
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/github/license/Open-Less/openless?style=flat-square&color=2f855a" /></a>
  <a href="https://github.com/Open-Less/openless"><img alt="Stars" src="https://img.shields.io/github/stars/Open-Less/openless?style=flat-square&color=805ad5" /></a>
</p>

## 开始听写

1. 前往 [GitHub Releases](https://github.com/Open-Less/openless/releases/latest) 下载桌面安装包，按[安装与权限指南](https://openless.top/zh/docs/installation/)完成授权。
2. 在[首次配置指南](https://openless.top/zh/docs/setup/)中选择本地离线识别引擎或云端服务商。OpenLess 本身免费开源，第三方云端 API 费用由对应服务商收取。
3. 在空白文档中试说一句：切换模式下按一次开始、再按一次结束；选择「按住说话」时按住录音、松开结束。确认文字出现在光标处，上一段还在处理时也可以继续开始下一段。

桌面端面向 macOS 14+、Windows 10+ 与 Linux，所有平台共享同一套 Rust 核心业务逻辑，为后续 iOS、Android 和 HarmonyOS 轻薄原生壳复用同一内核做好解耦。

## 把口述需求整理成提示词

假如你要调整首页六个视频的顺序。说到一半才想起有两个视频必须点击才会加载，最后又补充说要严格按新顺序排列。

选择「专为构建而生」风格，让模型把目标、现状、预期行为和限制分开写。发送前，对照识别原文检查顺序和限制。

![历史记录中的识别原文](https://openless.top/assets/docs/media/structured-prompt-before.png)
![润色后按目标、问题、预期行为和限制分段的提示词](https://openless.top/assets/docs/media/structured-prompt-after.png)

更多示例见[听写演示](https://openless.top/zh/docs/voice-input/)。

## 日常使用与隐私

- **风格包与自动路由**：给聊天工具、终端和代码编辑器指定不同的输出风格，可自建风格包或从社区风格市场一键安装。
- **词典、纠错与实时翻译**：在词典中添加人名和专业术语，用纠正规则自动修正常见识别偏差，支持边说边译以及选中屏幕文本后语音改写预览。
- **手机局域网远程输入**：在同一局域网内可用手机浏览器作为无线麦克风向电脑输入，信任证书前请先核对完整指纹。
- **隐私与可选端到端加密同步**：使用云端识别时服务商将收到音频；开启云端润色与光标上下文时可能发送识别原文、词典术语及附近上下文。可选云同步在本地采用 Epsilon+ 混合后量子端到端加密后再上传密文快照。录制敏感内容前，请先查阅[在线文档](https://openless.top/zh/docs/)检查渠道、学习、历史记录与同步设置。

## 架构与本地开发

OpenLess 采用严格三层解耦 + 依赖倒置的 Rust 工作区架构（由 [tools/check-architecture.py](tools/check-architecture.py) 静态门禁保证零循环依赖 `SCC = 0`）：

```text
crates/
  domain/*         # 纯领域模型、状态机与抽象端口（零 UI/数据库/HTTP/OS 依赖）
  application/     # 用例编排与唯一顶层 CoreFacade 门面
  adapters/*       # 本地存储与旧版无损迁移、系统钥匙串、云端/本地 ASR、E2EE 同步、风格市场、
                   # desktop-ui-kit（唯一第三方 UI/IME 封装层）、desktop-views、desktop-services、
                   # 以及三端原生系统适配器（os-macos / os-windows / os-linux）
apps/
  desktop/         # 桌面端装配入口与三端打包清单
shared/            # 跨平台静态资产（多语言词条、图标、提示词、许可声明与版本元数据）
```

在本地运行架构检查与工作区测试：

```bash
cargo metadata --format-version 1 --no-deps | python3 tools/check-architecture.py
cargo test --workspace --jobs 4
```

详细工程规则与模块划分见 [docs/architecture/blueprint.md](docs/architecture/blueprint.md)、[docs/architecture/base-reuse-audit.md](docs/architecture/base-reuse-audit.md) 与 [AGENTS.md](AGENTS.md)。

## 参与项目

[工作区配置](Cargo.toml) · [架构蓝图](docs/architecture/blueprint.md) · [工程规范](AGENTS.md) · [跨会话风格记忆讨论](https://github.com/Open-Less/openless/issues/46)

QQ 一群 `1078960553` · QQ 二群 `1095794054`

## 赞助商

<p align="center">
  <a href="https://www.mivra.dev/" target="_blank" rel="noopener">
    <img alt="Mivra" src="https://www.mivra.dev/web/mivra/assets/logo/site/header-logo.png" height="52" />
  </a>
  <br/>
  <a href="https://www.mivra.dev/" target="_blank" rel="noopener">Mivra (mivra.dev)</a>
</p>

Mivra 在香港和美国提供云服务器与裸金属服务器，也提供游戏云服务和按需配置。

## 开发者与贡献者

<table align="center">
  <tr>
    <td align="center" width="170">
      <img src="assets/people/tripmc.png" width="80" height="80" alt="TRIP" /><br/>
      <strong><a href="https://tripcode.top/" target="_blank" rel="noopener">TRIP</a></strong><br/>
      <sub>作者</sub>
    </td>
    <td align="center" width="170">
      <img src="assets/people/Chris233.png" width="80" height="80" alt="Chris233" /><br/>
      <strong><a href="https://github.com/H-Chris233" target="_blank" rel="noopener">Chris233</a></strong><br/>
      <sub>作者 / 维护者</sub>
    </td>
    <td align="center" width="170">
      <img src="https://image.bigsong.site/file/1787214963742_b40cd86b033a60bcc8562f7f053c4900.jpg" width="80" height="80" alt="bigsong" /><br/>
      <strong>bigsong</strong><br/>
      <sub>贡献者 / 测试</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="170">
      <img src="https://github.com/HKLHaoBin.png" width="80" height="80" alt="HKLHaoBin" /><br/>
      <strong><a href="https://github.com/HKLHaoBin" target="_blank" rel="noopener">HKLHaoBin</a></strong><br/>
      <sub>Android 端作者 / Android 维护者</sub>
    </td>
    <td align="center" width="170">
      <img src="assets/people/cooper.png" width="80" height="80" alt="Cooper" /><br/>
      <strong><a href="https://github.com/Cooper-X-Oak" target="_blank" rel="noopener">Cooper</a></strong><br/>
      <sub>贡献者</sub>
    </td>
    <td align="center" width="170">
      <img src="https://github.com/aeoform.png" width="80" height="80" alt="aeoform" /><br/>
      <strong><a href="https://github.com/aeoform" target="_blank" rel="noopener">aeoform</a></strong><br/>
      <sub>贡献者 / Linux 维护者</sub>
    </td>
  </tr>
</table>

## 致谢与许可

感谢赞助商、贡献者和 LinuxDo 社区提供建议与测试支持。

活动卡片、密码框眼睛动效、通知和「随便问」输入框改编自 Rare UI。Copyright (c) 2026 Swami Malode。[MIT + Commons Clause + Attribution](shared/licenses/rare-ui-LICENSE.txt)。更多第三方组件许可清单见 `shared/licenses/` 或应用内「设置 → 关于与更新」。

OpenLess 2.0 采用 [AGPL-3.0-only](LICENSE) 许可证。已发布的 1.x 版本保留原有的 MIT 许可证。
