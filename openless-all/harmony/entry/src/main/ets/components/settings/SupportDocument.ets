import { Leading, Palette, Space, Type } from '../../common/Theme';
import { SettingsSection } from './SettingsSection';

export interface SupportSection {
  title: string;
  items: string[];
  phoneOnly?: boolean;
}

export const HELP_SECTIONS: SupportSection[] = [
  { title: '开始听写', items: [
    '在「设置 → 语音设置」选择识别引擎。按提示安装端侧模型，或在「模型与供应商」配置并测试云端服务。端侧试用与主听写引擎是独立入口。',
    '开始听写时按系统提示授权麦克风。停止后先检查文字、标点和专有名词，再复制或插入；找回结果可前往「历史」。'
  ] },
  { title: '在其他应用输入（手机）', phoneOnly: true, items: [
    '在系统的「语言和输入法」中启用 OpenLess。打开普通文本框并切换到 OpenLess 键盘，再使用拼音或按住语音键说话。',
    '在系统无法确认光标位置等情况下，语音结果可能只显示预览；请确认内容后再提交。密码等敏感字段请使用系统提供的安全输入方式。'
  ] },
  { title: '让文字更好用', items: [
    '到「风格」选择或导入风格包；使用市场内容前先查看作者与说明。风格润色与翻译需要配置可用的文本模型。',
    '在「翻译」添加常用目标语言并选择输出语言。到「词典」添加人名、术语和缩写；到「纠错规则」维护常见错词的替换写法。',
    '「选取助手」只能处理在本应用内输入或主动粘贴的文字，不能直接读取其他应用的选区。'
  ] },
  { title: '遇到问题时', items: [
    '没有录音：检查麦克风授权和当前输入设备。云端报错：检查网络、端点、模型名称、密钥与服务额度，先运行连接测试。',
    '要迁移数据，先在「账户与云同步」核对备份范围和目标服务器，保存恢复凭据。不要把清空本机历史当作删除云端副本。',
    '反馈时说明设备、系统版本、应用版本及复现步骤。可按需导出诊断，但请先移除密钥、私有地址、转写内容与个人信息。'
  ] }
];

// Notes for this source line, not a fabricated GitHub release or publish date.
export const RELEASE_SECTIONS: SupportSection[] = [
  { title: '2.0.5 开发线 · 鸿蒙变更', items: [
    '主应用的导航、设置、首页快捷方式、风格和翻译编辑改用系统符号；风格卡片与词典条目可通过原生按钮打开。',
    '宽屏布局暂不提供输入法设置和安装引导，手机布局仍保留入口。设置新增独立帮助中心、隐私协议与服务条款。',
    '此前同一开发线修复了风格与词典的原生搜索、输入法设置开关，以及历史详情的内容显示。'
  ] },
  { title: '安装与升级', items: [
    '上方显示本机安装包版本；开发构建的版本号不代表已公开发布。检查更新会查询所选渠道；如有新版本，可前往发布页下载适用于鸿蒙的签名包。',
    '升级前建议备份词典、自定义风格和重要历史内容，并妥善保存加密同步凭据。切换更新渠道不会立即安装新版本。'
  ] }
];

export const PRIVACY_SECTIONS: SupportSection[] = [
  { title: '适用范围与权限', items: [
    '本协议说明 OpenLess 鸿蒙主应用与输入法扩展如何处理数据。使用系统识别、第三方模型、GitHub 或自建服务器时，相关服务还适用其各自的数据处理规则。',
    '应用在您主动使用听写或录音功能时使用麦克风；可在鸿蒙系统设置撤销授权。复制、粘贴、剪贴板历史和分享按您使用的功能及系统授权处理，不在后台轮询剪贴板。'
  ] },
  { title: '音频与文字发送到哪里', items: [
    '端侧模型在设备上识别；选用联网识别时，本次音频发往所选服务。即使语音在设备上识别，启用云端润色、翻译或问答仍会发送该操作所需的文字与模型参数。普通打字不作为云端模型请求发送。',
    '模型下载、连接测试、风格市场、登录、同步和检查更新会联网。所连接服务可能接收请求所需的标识及网络信息，并按其政策处理；请先核对服务地址、保留期限和数据存储地区。不要向未经信任的服务发送敏感内容。'
  ] },
  { title: '账户、备份与加密', items: [
    'GitHub 登录用于账户认证；手动云备份会将所选内容写入配置的服务器。手动快照不等同于端到端加密同步。',
    '单独开启端到端加密同步后，所选范围的数据会在设备上加密后同步。加密密钥不上传；如所选范围包括历史，仅同步历史文字等记录数据，不同步本机录音。请妥善保存同步密码或恢复凭据。'
  ] },
  { title: '保留期限、删除与反馈', items: [
    '可在「隐私与数据」设置本机历史保留期限、关闭后续录音留存或清空本机历史。关闭留存不会代替对已有记录的清理。清空本机历史不可撤销，不会删除云端快照或第三方副本。',
    '可通过「账户与云同步」管理相应云端快照；第三方留存请向该服务提出查询或删除请求。本机诊断不会自动上传，主动导出或反馈前请先检查并脱敏。',
    '如对 OpenLess 的数据处理有疑问，可经项目反馈入口联系维护者。公开反馈中不要提交账户凭据、录音、个人资料或其他敏感信息。'
  ] }
];

export const TERMS_SECTIONS: SupportSection[] = [
  { title: '1. 适用范围与许可', items: [
    '本条款适用于 OpenLess 鸿蒙版应用及与其配套的功能。软件代码依据 AGPL-3.0-only 提供，第三方组件依各自许可证使用；本条款不限制开源许可或适用法律授予您的权利。'
  ] },
  { title: '2. 合法使用与内容责任', items: [
    '请仅录制、处理或分享您有权使用的内容，并在法律要求时先取得他人同意。不得使用本应用侵犯他人隐私、知识产权，或开展违法活动。',
    '您保留对原内容依法享有的权利。选择分享、发布或发送到第三方时，请自行核实接收者、授权范围与内容。安装或再分发风格包前请查阅作者的许可说明。'
  ] },
  { title: '3. 第三方服务与账号安全', items: [
    '第三方服务的可用性、价格、限额和数据处理由其提供方决定。请自行核对端点和费用，保护访问密钥、账户和备份凭据；不要共享密钥或未经授权访问服务。'
  ] },
  { title: '4. 输出、可用性与数据保管', items: [
    '转写、翻译和模型生成内容可能出现遗漏或错误。请在发送或作出决定前核查，不要把输出当作专业意见或紧急服务。',
    '功能可能因系统、设备或服务变化而不可用。请备份重要数据。在适用法律允许的范围内，软件按开源许可约定提供，不对第三方服务持续可用或输出准确性作保证。'
  ] },
  { title: '5. 条款变更与联系', items: [
    '条款如有更新，可在新版应用内查阅。若不同意，可停止使用受影响的功能，并按需导出或删除数据。法律规定不得排除的消费者权利和责任不受本条款影响。',
    '使用问题或条款疑问可通过帮助中心的项目反馈入口联系维护者。'
  ] }
];

@Component
export struct SupportDocument {
  @Prop sections: SupportSection[] = [];
  @Prop wide: boolean = false;

  build() {
    Column({ space: Space.md }) {
      ForEach(this.sections.filter((section: SupportSection) => !section.phoneOnly || !this.wide),
        (section: SupportSection) => {
          SettingsSection({ title: section.title }) {
            Column({ space: Space.sm }) {
              ForEach(section.items, (item: string) => {
                Text(item).fontSize(Type.body).lineHeight(Leading.body).fontColor(Palette.text1())
                  .width('100%').textAlign(TextAlign.Start)
              }, (item: string) => item)
            }.width('100%').padding(Space.md).alignItems(HorizontalAlign.Start)
          }
        }, (section: SupportSection) => section.title)
    }.width('100%').alignItems(HorizontalAlign.Start)
  }
}
