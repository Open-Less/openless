import { common } from '@kit.AbilityKit';
import { MODEL_COPY } from './ModelCopy';
import { preferences } from '@kit.ArkData';

interface Translation { zh: string; en: string; ja: string; }

// Product copy, not backend identifiers. Persist only after the native store acknowledges flush.
const COPY: Translation[] = [
  { zh: '历史文本按所选同步范围端到端加密同步；录音文件仅保存在本机。', en: 'History text is end-to-end encrypted and synced according to the selected sync scope. Audio recordings stay on this device only.', ja: '履歴のテキストは選択した同期範囲に従ってエンドツーエンド暗号化で同期されます。録音ファイルはこの端末にのみ保存されます。' },
  { zh: '启用同步后，历史文本按所选同步范围端到端加密同步；录音文件仅保存在本机，密钥不上传。', en: 'When sync is enabled, history text is end-to-end encrypted and synced within the selected scope. Recordings stay on this device; keys are not uploaded.', ja: '同期を有効にすると、履歴のテキストは選択した範囲でエンドツーエンド暗号化して同期されます。録音はこの端末にのみ保存され、鍵はアップロードされません。' },
  { zh: '历史文本按所选同步范围端到端加密同步；录音文件仅保存在本机。清空仅删除本机数据，不影响云端快照，且不可撤销。', en: 'History text is end-to-end encrypted and synced according to the selected scope. Recordings stay on this device only. Clearing deletes local data irreversibly without affecting cloud snapshots.', ja: '履歴のテキストは選択した範囲でエンドツーエンド暗号化して同期されます。録音はこの端末にのみ保存されます。消去はローカルデータのみが対象で、クラウドのスナップショットには影響せず、取り消せません。' },
  { zh: '4. 账户与云同步', en: '4. Account & Cloud Sync', ja: '4. アカウントとクラウド同期' },
  { zh: '概览', en: 'Home', ja: 'ホーム' },
  { zh: '历史', en: 'History', ja: '履歴' },
  { zh: '词典', en: 'Vocabulary', ja: '辞書' },
  { zh: '风格', en: 'Styles', ja: 'スタイル' },
  { zh: '设置', en: 'Settings', ja: '設定' },
  { zh: '账户', en: 'Account', ja: 'アカウント' },
  { zh: '账户与云同步', en: 'Account & Cloud Sync', ja: 'アカウントとクラウド同期' },
  { zh: '输入与语音', en: 'Input & Voice', ja: '入力と音声' },
  { zh: '通用', en: 'General', ja: '一般' },
  { zh: '帮助与关于', en: 'Help & About', ja: 'ヘルプと情報' },
  { zh: '语音设置', en: 'Voice Settings', ja: '音声設定' },
  { zh: '键盘设置', en: 'Keyboard Settings', ja: 'キーボード設定' },
  { zh: '输入方案与词库', en: 'Input Schemes & Dictionaries', ja: '入力方式と辞書' },
  { zh: '外观与布局', en: 'Appearance & Layout', ja: '外観とレイアウト' },
  { zh: '按键反馈与手势', en: 'Key Feedback & Gestures', ja: 'キーの反応とジェスチャー' },
  { zh: '智能辅助与快捷', en: 'Assistance & Shortcuts', ja: '入力アシストとショートカット' },
  { zh: '跨端与实验能力', en: 'Cross-device & Experiments', ja: 'デバイス連携と試験機能' },
  { zh: '界面语言与外观', en: 'Language & Appearance', ja: '言語と外観' },
  { zh: '平板与 PC', en: 'Tablet & PC', ja: 'タブレットと PC' },
  { zh: '帮助中心', en: 'Help Center', ja: 'ヘルプセンター' },
  { zh: '版本说明', en: 'Release Notes', ja: 'リリースノート' },
  { zh: '隐私与数据', en: 'Privacy & Data', ja: 'プライバシーとデータ' },
  { zh: '开源许可', en: 'Open Source Licenses', ja: 'オープンソースライセンス' },
  { zh: '开发者模式', en: 'Developer Mode', ja: '開発者モード' },
  { zh: '外观模式', en: 'Appearance', ja: '外観モード' },
  { zh: '主题颜色', en: 'Theme Color', ja: 'テーマカラー' },
  { zh: '强调色', en: 'Accent Color', ja: 'アクセントカラー' },
  { zh: '浅色背景底布', en: 'Light Canvas Style', ja: 'ライト背景スタイル' },
  { zh: '语言', en: 'Language', ja: '言語' },
  { zh: '界面语言', en: 'Interface Language', ja: 'インターフェース言語' },
  { zh: '跟随系统', en: 'System', ja: 'システムに従う' },
  { zh: '浅色', en: 'Light', ja: 'ライト' },
  { zh: '深色', en: 'Dark', ja: 'ダーク' },
  { zh: '天蓝渐变', en: 'Sky Gradient', ja: 'スカイグラデーション' },
  { zh: '纯净灰白', en: 'Plain Neutral', ja: 'プレーン' },
  { zh: 'OpenLess 蓝', en: 'OpenLess Blue', ja: 'OpenLess ブルー' },
  { zh: '天空蓝', en: 'Sky Blue', ja: 'スカイブルー' },
  { zh: '青碧', en: 'Cyan', ja: 'シアン' },
  { zh: '靛紫', en: 'Indigo', ja: 'インディゴ' },
  { zh: '翡翠', en: 'Emerald', ja: 'エメラルド' },
  { zh: '搜索设置项…', en: 'Search settings…', ja: '設定を検索…' },
  { zh: '关闭', en: 'Close', ja: '閉じる' },
  { zh: '完成', en: 'Done', ja: '完了' },
  { zh: '取消', en: 'Cancel', ja: 'キャンセル' },
  { zh: '删除', en: 'Delete', ja: '削除' },
  { zh: '方案与本地资产', en: 'Schemes & Local Assets', ja: '入力方式とローカル資産' },
  { zh: '中文输入方案', en: 'Chinese Input Scheme', ja: '中国語入力方式' },
  { zh: '输入方案', en: 'Input Scheme', ja: '入力方式' },
  { zh: '繁体输出', en: 'Traditional Chinese Output', ja: '繁体字出力' },
  { zh: '九宫格 T9', en: 'T9 Keypad', ja: 'T9 キーパッド' },
  { zh: '万象 LTS 模型', en: 'Wanxiang LTS Model', ja: '万象 LTS モデル' },
  { zh: '公式计算器', en: 'Calculator', ja: '数式電卓' },
  { zh: '模糊音 · 10 组', en: 'Fuzzy Pinyin · 10 Groups', ja: 'あいまい拼音 · 10 組' },
  { zh: '键盘形态', en: 'Keyboard Layout', ja: 'キーボードの形態' },
  { zh: '单手键盘靠左', en: 'Left-handed Keyboard', ja: '左手用キーボード' },
  { zh: '候选与手写外观', en: 'Candidates & Handwriting', ja: '候補と手書きの外観' },
  { zh: '显示数字行', en: 'Number Row', ja: '数字行を表示' },
  { zh: '拼音显示在候选栏', en: 'Pinyin in Candidate Bar', ja: '候補バーに拼音を表示' },
  { zh: '候选字号', en: 'Candidate Text Size', ja: '候補の文字サイズ' },
  { zh: '手写笔锋粗细', en: 'Handwriting Stroke Width', ja: '手書きの線幅' },
  { zh: '手写颜色', en: 'Handwriting Color', ja: '手書きの色' },
  { zh: '笔迹渐隐', en: 'Fade Handwriting', ja: '筆跡をフェードアウト' },
  { zh: '主手势模式', en: 'Primary Gesture', ja: 'メインジェスチャー' },
  { zh: '手写识别', en: 'Handwriting Recognition', ja: '手書き認識' },
  { zh: '上滑输入副符号', en: 'Swipe Up for Symbols', ja: '上スワイプで記号入力' },
  { zh: '长按延迟', en: 'Long-press Delay', ja: '長押しの遅延' },
  { zh: '上滑距离', en: 'Swipe Distance', ja: 'スワイプ距離' },
  { zh: '显示与反馈', en: 'Display & Feedback', ja: '表示とフィードバック' },
  { zh: '按键气泡', en: 'Key Popups', ja: 'キーポップアップ' },
  { zh: '按键提示音', en: 'Key Sounds', ja: 'キー操作音' },
  { zh: '副符号预览', en: 'Secondary Symbol Preview', ja: 'サブ記号のプレビュー' },
  { zh: '推荐与学习', en: 'Suggestions & Learning', ja: '候補と学習' },
  { zh: '统一剪贴板推荐', en: 'Clipboard Suggestions', ja: 'クリップボード候補' },
  { zh: '自动推荐剪贴板', en: 'Suggest Saved Clipboard', ja: '保存したクリップボードを提案' },
  { zh: '本机候选学习', en: 'Local Candidate Learning', ja: 'ローカル候補学習' },
  { zh: 'Emoji 联想', en: 'Emoji Suggestions', ja: '絵文字候補' },
  { zh: '日期 / 时间模板', en: 'Date / Time Templates', ja: '日付・時刻テンプレート' },
  { zh: '常用语前缀匹配', en: 'Phrase Prefix Matching', ja: '定型文の前方一致' },
  { zh: '统一 AI 面板', en: 'AI Panel', ja: 'AI パネル' },
  { zh: '翻译输入', en: 'Translation Input', ja: '翻訳入力' },
  { zh: '翻译使用已配置 LLM', en: 'Translate with Configured LLM', ja: '設定済み LLM で翻訳' },
  { zh: '原文确认触控校准', en: 'Confirmed-text Touch Calibration', ja: '確定テキストによるタッチ補正' },
  { zh: '双空格句号', en: 'Double-space Period', ja: 'スペース 2 回で句点' },
  { zh: '字母间自动空格', en: 'Auto-space Letters', ja: '英字間の自動スペース' },
  { zh: '数字间自动空格', en: 'Auto-space Digits', ja: '数字間の自動スペース' },
  { zh: '常用语管理', en: 'Phrases', ja: '定型文管理' },
  { zh: '新增常用语', en: 'Add Phrase', ja: '定型文を追加' },
  { zh: '编辑常用语', en: 'Edit Phrase', ja: '定型文を編集' },
  { zh: '保存常用语', en: 'Save Phrase', ja: '定型文を保存' },
  { zh: '删除此常用语', en: 'Delete Phrase', ja: '定型文を削除' },
  { zh: '置顶常用语', en: 'Pin Phrase', ja: '定型文を固定' },
  { zh: '联系人本地词库', en: 'Local Contact Dictionary', ja: '連絡先のローカル辞書' },
  { zh: '授权并整组导入姓名', en: 'Authorize & Import Names', ja: '許可して名前を一括取り込み' },
  { zh: '删除联系人来源组', en: 'Remove Contact Source', ja: '連絡先の取り込みデータを削除' },
  { zh: '实验输入与安全', en: 'Experimental Input & Safety', ja: '試験的な入力と安全性' },
  { zh: '实验灰度总开关', en: 'Enable Experimental Input', ja: '試験的な入力を有効にする' },
  { zh: '实验语音草稿', en: 'Experimental Voice Draft', ja: '試験的な音声下書き' },
  { zh: '主输入模式', en: 'Primary Input Mode', ja: 'メイン入力モード' },
  { zh: '跨端连接', en: 'Device Connections', ja: 'デバイス連携' },
  { zh: 'LAN 远程麦克风配对', en: 'Pair LAN Microphone', ja: 'LAN マイクをペアリング' },
  { zh: '翻译输出', en: 'Translation Output', ja: '翻訳出力' },
  { zh: '翻译输出语言', en: 'Translation Language', ja: '翻訳先の言語' },
  { zh: '词库与纠错', en: 'Vocabulary & Corrections', ja: '辞書と修正' },
  { zh: '自动学习词库', en: 'Learn Vocabulary', ja: '単語を自動学習' },
  { zh: '纠错规则', en: 'Correction Rules', ja: '修正ルール' },
  { zh: '输入方案、模糊音、常用语与联系人', en: 'Schemes, fuzzy pinyin, phrases and contacts', ja: '入力方式・あいまい拼音・定型文・連絡先' },
  { zh: '键盘形态、候选字号与手写外观', en: 'Layout, candidate size and handwriting style', ja: 'キーボード形態・候補サイズ・手書きの外観' },
  { zh: '按键声音、气泡、长按与滑动', en: 'Sounds, popups, long press and swipes', ja: '操作音・ポップアップ・長押し・スワイプ' },
  { zh: '推荐、学习、翻译与纠错', en: 'Suggestions, learning, translation and corrections', ja: '候補・学習・翻訳・修正' },
  { zh: '实验输入、安全与远程麦克风', en: 'Experimental input, safety and remote microphone', ja: '試験的な入力・安全性・リモートマイク' },
  { zh: '全拼', en: 'Full Pinyin', ja: 'フル拼音' },
  { zh: '小鹤双拼', en: 'Flypy Double Pinyin', ja: '小鶴双拼' },
  { zh: '自然码双拼', en: 'Natural Double Pinyin', ja: '自然碼双拼' },
  { zh: '微软双拼', en: 'Microsoft Double Pinyin', ja: 'Microsoft 双拼' },
  { zh: '搜狗双拼', en: 'Sogou Double Pinyin', ja: '搜狗双拼' },
  { zh: '智能 ABC 双拼', en: 'ABC Double Pinyin', ja: '智能 ABC 双拼' },
  { zh: '拼音加加双拼', en: 'Pinyin Jiajia Double Pinyin', ja: '拼音加加双拼' },
  { zh: '紫光双拼', en: 'Ziguang Double Pinyin', ja: '紫光双拼' },
  { zh: '五笔 86', en: 'Wubi 86', ja: '五筆 86' },
  { zh: '五笔 98', en: 'Wubi 98', ja: '五筆 98' },
  { zh: '自动适配', en: 'Adaptive', ja: '自動調整' },
  { zh: '拇指分离', en: 'Split', ja: '分割' },
  { zh: '悬浮', en: 'Floating', ja: 'フローティング' },
  { zh: '单手', en: 'One-handed', ja: '片手' },
  { zh: '普通点按', en: 'Tap', ja: '通常のタップ' },
  { zh: '滑行输入', en: 'Glide Typing', ja: 'グライド入力' },
  { zh: '叠加手写', en: 'Overlay Handwriting', ja: '重ね書き入力' },
  { zh: '滑动光标', en: 'Swipe Cursor', ja: 'スワイプでカーソル移動' },
  { zh: '文字', en: 'Text', ja: 'テキスト' },
  { zh: '语音', en: 'Voice', ja: '音声' },
  { zh: '小', en: 'Small', ja: '小' },
  { zh: '标准', en: 'Standard', ja: '標準' },
  { zh: '大', en: 'Large', ja: '大' },
  { zh: '蓝', en: 'Blue', ja: '青' },
  { zh: '黑', en: 'Black', ja: '黒' },
  { zh: '红', en: 'Red', ja: '赤' },
  { zh: '风格市场', en: 'Style Market', ja: 'マーケット' },
  { zh: '翻译', en: 'Translation', ja: '翻訳' },
  { zh: '仅删除本机数据，无法撤销。', en: 'Deletes local data only. This cannot be undone.', ja: 'ローカルデータのみを削除します。この操作は取り消せません。' },
  { zh: '已内置', en: 'Included', ja: '搭載済み' },
  { zh: '未接入', en: 'Unavailable', ja: '未対応' },
  { zh: '未登录', en: 'Signed Out', ja: '未ログイン' },
  { zh: '已登录', en: 'Signed In', ja: 'ログイン済み' },
  { zh: '设置总览', en: 'Settings Overview', ja: '設定一覧' },
  { zh: '键盘与输入', en: 'Keyboard & Input', ja: 'キーボードと入力' },
  { zh: '跨沙箱语音配置', en: 'Shared Voice Configuration', ja: '音声設定の共有' },
  { zh: '剪贴板', en: 'Clipboard', ja: 'クリップボード' },
  { zh: '按需粘贴', en: 'Paste on Demand', ja: '必要なときに貼り付け' },
  { zh: '自动同步', en: 'Automatic Sync', ja: '自動同期' }
];

export class I18n {
  static t(text: string, language: string = AppStorage.get<string>('uiLanguage') ?? 'zh-CN'): string {
    if (language === 'zh-CN') return text;
    for (let index = 0; index < COPY.length; index++) {
      if (COPY[index].zh === text) return language === 'ja' ? COPY[index].ja : COPY[index].en;
    }
    for (const copy of MODEL_COPY) {
      if (copy.zh === text) return language === 'ja' ? copy.ja : copy.en;
    }
    return text;
  }

  static languageName(code: string): string {
    return code === 'ja' ? '日本語' : code === 'en' ? 'English' : '简体中文';
  }

  static async load(context: common.UIAbilityContext): Promise<void> {
    const store = await preferences.getPreferences(context, { name: 'appearance' });
    const code = await store.get('uiLanguage', 'zh-CN');
    AppStorage.setOrCreate<string>('uiLanguage', code === 'en' || code === 'ja' ? code : 'zh-CN');
  }

  static async save(context: common.UIAbilityContext, code: string): Promise<void> {
    if (code !== 'zh-CN' && code !== 'en' && code !== 'ja') throw new Error('Unsupported interface language');
    const store = await preferences.getPreferences(context, { name: 'appearance' });
    await store.put('uiLanguage', code);
    await store.flush();
    AppStorage.setOrCreate<string>('uiLanguage', code);
  }
}
