import { Labels } from '../common/Labels';
import { Layout } from '../common/Theme';
import { AdaptiveColumns } from '../components/AdaptiveLayout';
import { SettingsSection } from '../components/settings/SettingsSection';
import { Banner, ErrorNote, Group, PageScaffold, RowItem, SettingSwitch, notify } from '../components/Kit';
import { SystemSpeechCard } from '../components/models/SystemSpeechCard';
import { Nav } from '../components/Nav';
import { Api, DictationRouting } from '../data/Api';
import { PlatformCapabilities, SettingsSnapshot, UserPreferences } from '../data/Types';

/** System speech trials are independent of the main dictation pipeline. */
@Component
export struct LocalAsrPage {
  @StorageLink('bp') bp: string = Layout.SM;
  @StorageLink('phoneLayout') phoneLayout: boolean = true;
  @State private capabilities: PlatformCapabilities = { platform: 'harmony' };
  @State private prefs: UserPreferences = {};
  @State private settingsRevision: number = -1;
  @State private dictation: DictationRouting = { pipelineMode: '', speech: '读取中…' };
  @State private error: string = '';
  @State private busy: boolean = false;

  aboutToAppear(): void {
    this.reload();
  }

  private async reload(): Promise<void> {
    try {
      this.dictation = await Api.activeDictation();
      this.capabilities = await Api.platformCapabilities();
      const settings: SettingsSnapshot = await Api.settings();
      this.prefs = settings.preferences;
      this.settingsRevision = settings.revision;
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
    }
  }

  private async enableLocalFallback(value: boolean): Promise<void> {
    if (this.busy || this.settingsRevision < 0 || this.capabilities.supportsLocalAsr !== true) return;
    this.busy = true;
    try {
      const settings: SettingsSnapshot = await Api.writeBool('/localAsrFallbackEnabled', value, this.settingsRevision);
      this.prefs = settings.preferences;
      this.settingsRevision = settings.revision;
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
    } finally {
      this.busy = false;
    }
  }

  build() {
    PageScaffold({ title: '系统语音试用', subtitle: '试用本机离线识别，不改变主听写配置',
      actionLabel: '刷新', actionSymbol: 'refresh', onAction: () => this.reload() }) {
      if (this.error.length > 0) {
        ErrorNote({ message: this.error, onRetry: () => this.reload() })
      }
      AdaptiveColumns({ bp: this.bp, singleColumn: this.phoneLayout, secondaryWidth: 280,
        primary: () => { this.trialContent() }, secondary: () => { this.engineContent() } })
    }
  }

  @Builder
  trialContent() {
    SystemSpeechCard({ onCopy: (text: string): void => {
      Api.copyText(text).then((): void => {
        notify('已复制识别结果');
      }).catch((): void => {
        notify('复制失败，请重试');
      });
    } })
    Banner({ title: '试用结果只在本页显示',
      text: '不会写入听写历史、自动上屏或发送给润色服务。需要时可手动复制。', tone: 'neutral' })
  }

  @Builder
  engineContent() {
    SettingsSection({ title: '当前主听写' }) {
      RowItem({ symbol: 'localasr', title: '主听写使用的语音服务', value: Labels.pipeline(this.dictation.pipelineMode),
        subtitle: this.dictation.speech })
      RowItem({ symbol: 'settings', title: '模型与服务配置', subtitle: '更改听写管线或当前渠道',
        showDivider: false, showChevron: true, onTap: () => Nav.go(Nav.CREDENTIALS) })
    }
    if (this.capabilities.supportsLocalAsr === true) {
      SettingsSection({ title: '本地回退' }) {
        SettingSwitch({ label: '本地转写回退', hint: '这是主听写设置，与系统语音试用无关。',
          checked: this.prefs.localAsrFallbackEnabled === true,
          onToggle: (value: boolean) => this.enableLocalFallback(value) })
          .enabled(!this.busy)
        RowItem({ title: '当前端侧模型', value: this.prefs.localAsrModel ?? '未安装', showDivider: false })
      }
    }
  }
}
