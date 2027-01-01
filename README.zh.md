<p align="center">
  <img src="shared/assets/desktop/128x128@2x.png" alt="OpenLess" width="128" height="128" />
</p>

<h1 align="center">OpenLess</h1>

<p align="center">开源语音输入工具。说出一条消息，或把一次需求讨论整理成长提示词，插入光标所在位置。</p>

<p align="center">
  <a href="https://openless.top"><strong>官网</strong></a>
  &nbsp;·&nbsp;
  <a href="https://openless.top/zh/docs/"><strong>在线文档</strong></a>
  &nbsp;·&nbsp;
  <a href="https://github.com/Open-Less/openless/releases/latest"><strong>下载</strong></a>
  &nbsp;·&nbsp;
  <a href="USAGE.zh.md"><strong>使用指南</strong></a>
  &nbsp;·&nbsp;
  <a href="scripts/cicd/lib/arch.mjs"><strong>架构检查</strong></a>
  &nbsp;·&nbsp;
  <a href="README.md">English</a>
  &nbsp;/&nbsp;
  <a href="README.zh.md">中文</a>
</p>

<p align="center">
  <a href="https://github.com/Open-Less/openless/releases/latest"><img alt="Release" src="https://img.shields.io/github/v/release/Open-Less/openless?style=flat-square&color=2c5282" /></a>
  <a href="https://github.com/Open-Less/openless/releases" title="仅统计 GitHub Releases 下载量，未包含其他渠道"><img alt="GitHub Releases 下载量" src="https://img.shields.io/github/downloads/Open-Less/openless/total?label=GitHub%20Release%20downloads&style=flat-square&color=c05621" /></a>
  <a href="LICENSE"><img alt="License" src="https://img.shields.io/github/license/Open-Less/openless?style=flat-square&color=2f855a" /></a>
  <a href="https://github.com/Open-Less/openless"><img alt="Stars" src="https://img.shields.io/github/stars/Open-Less/openless?style=flat-square&color=805ad5" /></a>
</p>

## 开始听写

1. 从 [GitHub Releases](https://github.com/Open-Less/openless/releases/latest) 下载 macOS、Windows 或 Linux 安装包。按[使用指南](USAGE.zh.md)安装并授权。macOS 也可以用 [Homebrew](docs/guides/homebrew.md)。
2. 按[首次配置指引](docs/guides/first-time-setup.zh.md)选择本地引擎或云端供应商。OpenLess 本身免费，供应商可能收费。
3. 在空白文档里试说一句。默认按一次快捷键开始，再按一次结束。选「按住说话」时，按住录音，松开结束。确认文字出现在光标处。上一段还在处理时就可以开始下一段。

在 Windows 平板上，可以用 [OpenLess Dock 触屏听写、退格或回车](USAGE.zh.md#windows-触屏听写)。

iOS 16 及以上版本可使用主应用和键盘扩展，安装前需要签名。Android 和 HarmonyOS 暂停分发。参见[各平台安装说明](USAGE.zh.md)和[移动端升级须知](docs/development/future-platforms.md)。

## 把口述需求整理成提示词

假如你要调整首页六个视频的顺序。说到一半才想起有两个视频必须点击才会加载，最后又补充说要严格按新顺序排列。选择「专为构建而生」风格，让模型把目标、现状、预期行为和限制分开写。发送前，对照识别原文检查顺序和限制。

![历史记录中的识别原文](https://openless.top/assets/docs/media/structured-prompt-before.png)
![润色后按目标、问题、预期行为和限制分段的提示词](https://openless.top/assets/docs/media/structured-prompt-after.png)

查看[听写演示](https://openless.top/zh/docs/voice-input/)和[润色样例](docs/references/polish-reference-examples.sample.jsonl)。

## 日常使用与隐私

- 给聊天工具和代码编辑器指定不同的风格。可以自建风格包，也可以从风格市场安装。
- 在词典中添加人名和术语，用[纠正规则](docs/guides/correction-rules.zh.md)修正常见错误。还可以翻译听写内容，或预览并替换选中的文字。
- 在同一局域网内，可用[手机浏览器给电脑输入](docs/guides/remote-input.md)。信任证书前先核对完整指纹。
- 使用云端识别时，供应商会收到音频。云端润色可能发送识别原文、词典术语和光标附近的文字。桌面端默认开启光标上下文。录制敏感内容前，按[使用指南](USAGE.zh.md)检查渠道、学习、历史记录和可选的加密同步设置。

## 参与项目

[仓库文档](docs/index.md) · [构建指南](docs/development/building.zh.md) · [工作区](Cargo.toml) · [贡献指南](CONTRIBUTING.md) · [跨会话风格记忆讨论](https://github.com/Open-Less/openless/issues/46)

QQ 一群 1078960553，二群 1095794054。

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

活动卡片、密码框眼睛动效、通知和「随便问」输入框改编自 Rare UI。Copyright (c) 2026 Swami Malode。[MIT + Commons Clause + Attribution](shared/licenses/rare-ui-LICENSE.txt)。完整清单见[第三方署名](docs/ATTRIBUTION.md)或「设置 → 关于与更新 → 组件来源」。

OpenLess 2.0 采用 [AGPL-3.0-only](LICENSE) 许可证。已发布的 1.x 版本保留原有的 MIT 许可证。
