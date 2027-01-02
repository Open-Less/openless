import { Nav, SettingsDestination } from '../../components/Nav';

/**
 * One inset-grouped section, in iOS reading order.
 *
 * `keywords` mirror the iOS `matches("…")` strings: the pinned search bar filters
 * whole sections by matching the group title and every row title inside it, which
 * is exactly what `SettingsView.matches` does with its keyword blobs.
 */
interface SettingsGroupSpec {
  id: string;
  title: string;
  symbol: string;
  keywords: string;
}

const GROUP_SPECS: SettingsGroupSpec[] = [
  {
    id: 'models',
    title: '语音设置',
    symbol: 'mic',
    keywords: '模型与语音 模型与供应商 听写管线 语音 语音增强 音频处理 识别 转写 润色 全模态 凭据 密钥 渠道 引擎 ' +
      '当前听写管线 系统语音试用 端侧模型 麦克风电平 输入设备 测试 model speech credentials key channel engine microphone device level'
  },
  {
    id: 'account',
    title: '账户与同步',
    symbol: 'person',
    keywords: '账户与云备份 账户 账号 登录 云备份 云端 同步 上传 恢复 删除 快照 网络 ' +
      'account profile cloud sync backup login github e2ee'
  },
  {
    id: 'keyboard',
    title: '键盘与输入',
    symbol: 'square_grid_2x2',
    keywords: '键盘与输入 键盘 键盘扩展 输入 输入法 输入法接入 剪贴板 布局 外观 九键 双拼 五笔 模糊音 数字行 字号 候选 声音 震动 手势 长按 自动空格 反馈 翻译输出语言 词库学习 自动学习 纠错 typing translation vocabulary keyboard input ime clipboard'
  },
  { id: 'typing', title: '输入习惯', symbol: 'edit',
    keywords: '输入习惯 打字设置 打字 翻译输出语言 词库学习 自动学习 纠错 模糊拼音 模糊音 typing translation vocabulary fuzzy' },
  { id: 'audio', title: '语音增强', symbol: 'mic',
    keywords: '语音增强 音频处理 提示音 静音 audio enhancement mute cue' },
  { id: 'licenses', title: '开源许可', symbol: 'list', keywords: '开源 许可 协议 署名 license' },
  {
    id: 'shortcuts', title: '快捷键配置', symbol: 'square_grid_2x2',
    keywords: '快捷键配置 听写 开始 停止 切换 导航 标签页 ctrl meta keyboard shortcuts hotkey'
  },
  {
    id: 'appearance',
    title: '外观与语言',
    symbol: 'style',
    keywords: '外观与语言 外观 颜色模式 颜色 模式 主题 深色 浅色 跟随系统 语言 界面语言 ' +
      '减少动效 动画 appearance theme color language motion'
  },
  {
    id: 'privacy',
    title: '权限与数据',
    symbol: 'settings',
    keywords: '权限与数据 权限 数据 隐私 麦克风权限 历史 历史记录 清空 清空本机历史 录音 保留录音 ' +
      'permission privacy data history clear'
  },
  {
    id: 'help', title: '帮助中心', symbol: 'help', keywords: '帮助 使用指南 故障排查 反馈 help support troubleshooting'
  },
  {
    id: 'release', title: '版本说明', symbol: 'list', keywords: '关于 版本号 更新 检查更新 渠道 Beta 正式版 version update channel release'
  },
  {
    id: 'policy', title: '隐私协议', symbol: 'shield', keywords: '权限 录音 剪贴板 删除 数据保留 端到端加密 privacy policy data'
  },
  {
    id: 'terms', title: '服务条款', symbol: 'doc', keywords: '使用规则 第三方服务 开源许可 条款 terms agreement license'
  },
  {
    id: 'diagnostics', title: '诊断与平台信息', symbol: 'list',
    keywords: '诊断 日志 导出诊断日志 平台 契约 离线听写 diagnostics log platform contract offline'
  }
];

function keyboardKeywords(id: string): string {
  switch (id) {
    case 'settings-ime-schemes': return '九键 双拼 五笔 全拼 输入法 联系人 常用语 vocabulary';
    case 'settings-ime-layout': return '键盘外观 数字行 候选 手写 字号 字体 layout';
    case 'settings-ime-feedback': return '按键音 震动 振动 气泡 长按 滑动 触感 feedback';
    case 'settings-ime-assist': return '拍照输入 键盘内取景 相机权限 翻译输出语言 词库学习 自动学习 纠错 模糊音 自动空格 双击空格 剪贴板 typing translation fuzzy clipboard camera OCR';
    case 'settings-ime-experimental': return '隐私与安全 清除缓存 语音草稿 输入到电脑 配对 远程麦克风 remote';
    default: return '';
  }
}

function matchesDestination(entry: SettingsDestination, needle: string): boolean {
  if (needle.length === 0 || (entry.title + ' ' + entry.summary).toLowerCase().indexOf(needle) >= 0) return true;
  // The five IME pages share one renderer, not one search index.
  if (entry.id.startsWith('settings-ime-')) {
    return ('键盘 输入法 keyboard input ime ' + keyboardKeywords(entry.id)).includes(needle);
  }
  for (let index: number = 0; index < GROUP_SPECS.length; index++) {
    const spec: SettingsGroupSpec = GROUP_SPECS[index];
    if (entry.groups.indexOf(spec.id) >= 0 &&
      (spec.title + ' ' + spec.keywords).toLowerCase().indexOf(needle) >= 0) return true;
  }
  return false;
}

/** L1 search returns category entry points, never inline setting controls. */
export function settingsEntries(query: string, wide: boolean): SettingsDestination[] {
  const entries: SettingsDestination[] = Nav.settingsItems().filter((item: SettingsDestination) =>
    item.id !== 'settings-installation');
  const needle: string = query.trim().toLowerCase();
  return entries.filter((entry: SettingsDestination) => (entry.section.length > 0 ||
    (needle.length > 0 && entry.id === 'settings-diagnostics')) &&
    Nav.available(entry.id, wide) && matchesDestination(entry, needle));
}

/** L2 search is strictly scoped to its route; it cannot leak other groups. */
export function visibleSettingsGroups(route: string, detailQuery: string, wide: boolean): string[] {
  const selected: SettingsDestination | undefined = Nav.settingsPage(route);
  if (selected === undefined || !Nav.canDisplay(route, wide)) return [];
  const needle: string = detailQuery.trim().toLowerCase();
  if (needle.length === 0 || selected.title.toLowerCase().indexOf(needle) >= 0) return selected.groups;
  if (selected.id.startsWith('settings-ime-')) {
    if (!matchesDestination(selected, needle)) return [];
    if (selected.groups.includes('typing') && '翻译输出语言 translation'.includes(needle)) return ['typing'];
    return selected.groups;
  }
  const out: string[] = [];
  for (let index: number = 0; index < GROUP_SPECS.length; index++) {
    const spec: SettingsGroupSpec = GROUP_SPECS[index];
    if (selected.groups.indexOf(spec.id) >= 0 &&
      (spec.title + ' ' + spec.keywords).toLowerCase().indexOf(needle) >= 0) out.push(spec.id);
  }
  return out;
}
