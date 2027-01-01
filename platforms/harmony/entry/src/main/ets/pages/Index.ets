import { mainSync } from '../SyncRuntime';
import { CloudSync } from './CloudSync';
import { webview } from '@kit.ArkWeb';
import { common } from '@kit.AbilityKit';
import nativeHost from 'libopenless_harmony.so';

import { HarmonyApi } from '../HarmonyApi';

@Entry
@Component
struct Index {
  private controller: webview.WebviewController = new webview.WebviewController();

  private api: HarmonyApi = new HarmonyApi();
  @State private backendReady: boolean = false;
  @State private startupError: string = '';
  @State private cloudOpen: boolean = false;
  @State private detailsOpen: boolean = false;

  private initRuntime(): void {
    this.startupError = '';
    this.backendReady = false;
    try {
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
      console.info('[OpenLess Native] backend dataDir=' + context.filesDir + '/openless');
      this.api.configure(context, this.controller);
      const result = nativeHost.initBackend(context.filesDir + '/openless', context.cacheDir + '/openless');
      const response: Record<string, Object> = JSON.parse(result);
      if (response['ok'] !== true) {
        const detail = String(response['error'] ?? '');
        console.error('[OpenLess Native] startup failed: ' + detail);
        this.startupError = detail || 'unknown';
      } else {
        this.api.restoreCredentials().then(() => {
          this.backendReady = true;
          mainSync.attach((command: string, args: string): Promise<string> => this.api.cloud(command, args));
          console.info('[OpenLess Native] Rust core and secure vault ready');
        }).catch((error: Error) => {
          console.error('[OpenLess Native] restoreCredentials failed: ' + String(error));
          this.startupError = String(error);
        });
      }
    } catch (error) {
      console.error('[OpenLess Native] init exception: ' + String(error));
      this.startupError = String(error);
    }
  }

  aboutToAppear(): void {
    this.initRuntime();
  }

  aboutToDisappear(): void {
    mainSync.detach();
    this.api.release().catch(() => {});
  }

  onBackPress(): boolean {
    return this.cloudOpen;
  }

  onPageHide(): void {
    this.api.release().catch(() => {});
  }

  build() {
    Column() {
      if (this.startupError) {
        Column({ space: 12 }) {
          Text('无法启动 OpenLess 服务')
            .fontSize(17)
            .fontWeight(FontWeight.Medium)
            .textAlign(TextAlign.Center)
          Text('初始化本地服务时遇到问题，你的本地数据未丢失。')
            .fontSize(13)
            .fontColor('#71717a')
            .textAlign(TextAlign.Center)
          Button('重试')
            .onClick(() => { this.initRuntime(); })
          Button(this.detailsOpen ? '收起详情' : '查看详情')
            .type(ButtonType.Normal)
            .backgroundColor(Color.Transparent)
            .fontColor('#71717a')
            .fontSize(12)
            .onClick(() => { this.detailsOpen = !this.detailsOpen; })
          if (this.detailsOpen) {
            Text(this.startupError)
              .fontSize(11)
              .fontColor('#71717a')
              .padding(10)
              .width('100%')
          }
        }
        .width('100%')
        .height('100%')
        .padding({ left: 28, right: 28 })
        .justifyContent(FlexAlign.Center)
        .alignItems(HorizontalAlign.Center)
      } else if (!this.backendReady) {
        Column({ space: 12 }) {
          LoadingProgress().width(28).height(28)
          Text('正在启动本地服务…')
            .fontSize(13)
            .fontColor('#71717a')
        }
        .width('100%')
        .height('100%')
        .justifyContent(FlexAlign.Center)
        .alignItems(HorizontalAlign.Center)
      } else {
      if (this.cloudOpen) {
        CloudSync({ api: this.api, closePanel: () => { this.cloudOpen = false; } })
      } else {
        Button('云同步 · WebDAV').onClick(() => { this.cloudOpen = true; }).margin(8)
      }
      Web({ src: $rawfile('web/index.html'), controller: this.controller })
        .javaScriptProxy({ object: this.api, name: 'OpenLessHarmonyApi', methodList: ['invoke', 'request', 'takeResult'], controller: this.controller })
        .javaScriptAccess(true)
        .domStorageAccess(true)
        .width('100%')
        .layoutWeight(1)
        .visibility(this.cloudOpen ? Visibility.None : Visibility.Visible)
        .onLoadIntercept((event) => {
          if (event && event.data.isMainFrame()) {
            const url = event.data.getRequestUrl();
            if (/^https?:\/\//i.test(url)) {
              this.api.openExternal(url).catch((error: Error) => { console.error('[OpenLess External] ' + String(error)); });
              return true;
            }
          }
          return false;
        })
        .onWindowNew((event) => {
          if (event) this.api.openExternal(event.targetUrl).catch((error: Error) => { console.error('[OpenLess External] ' + String(error)); });
        })
        .onPageEnd(() => {
          this.controller.runJavaScript("JSON.stringify({url:location.href,root:!!document.getElementById('root'),children:document.getElementById('root')?.childElementCount,scripts:Array.from(document.scripts).map(s=>s.src)})")
            .then((result: string) => {
              console.error('[OpenLess Page] ' + result);
            });
        })
        .onErrorReceive((event) => {
          if (event) {
            console.error('[OpenLess Load] ' + event.request.getRequestUrl() + ' ' + event.error.getErrorInfo());
          }
        })
        .onConsole((event) => {
          if (event) {
            this.api.appendLog(event.message.getMessage());
            console.info('[OpenLess Web] ' + event.message.getMessage());
          }
          return false;
        })
      }
    }
    .width('100%')
    .height('100%')
  }
}
