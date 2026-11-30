import Combine
import OpenLessShared
import SwiftUI
import UIKit

/// My Account subpage (S24). Uses DialogAPI for sign-out confirmation and removes
/// unavailable placeholder sections.
struct AccountSettingsView: View {
  let core: CoreBridge?
  let isBusy: Bool
  @Environment(\.scenePhase) private var scenePhase
  @Environment(\.openURL) private var openURL
  @EnvironmentObject private var interfacePreferences: InterfacePreferences
  @ObservedObject private var dialogAPI = DialogAPI.shared
  @StateObject private var account: AccountSettings
  @State private var visible = false
  private let timer = Timer.publish(every: 1, on: .main, in: .common).autoconnect()

  init(core: CoreBridge?, isBusy: Bool) {
    self.core = core
    self.isBusy = isBusy
    _account = StateObject(wrappedValue: AccountSettings(core: core))
  }

  var body: some View {
    VStack(spacing: 0) {
      LiquidGlassSubpageNavBar(title: "我的主页") {
        LiquidGlassCircleButton(
          icon: .refresh,
          size: 38,
          iconSize: 17,
          disabled: account.blocked,
          label: "刷新账户状态",
          identifier: "accountRefresh"
        ) {
          Task { await account.load() }
        }
      }

      ScrollView {
        VStack(alignment: .leading, spacing: 20) {
          AccountProfileHeader(status: account.status)

          if !account.ready {
            Text("账户暂时无法载入。")
              .font(.footnote)
              .foregroundStyle(AppDesign.ink2)
              .frame(maxWidth: .infinity, alignment: .leading)
              .productCard(padding: 14)
              .accessibilityIdentifier("accountUnavailable")
          }

          SettingsCard(title: "GitHub") {
            authenticationRow

            if let code = account.userCode {
              Divider().padding(.leading, 16)
              VStack(alignment: .leading, spacing: 10) {
                HStack {
                  Text(verbatim: code)
                    .font(.title3.monospaced().weight(.bold))
                    .textSelection(.enabled)
                    .accessibilityLabel("GitHub 登录代码：" + code)
                    .accessibilityIdentifier("accountUserCode")
                  Spacer()
                  Button {
                    UIPasteboard.general.string = code
                    dialogAPI.showTransientNotice("已复制登录代码")
                  } label: {
                    KubaiIconView(.copy, size: 17, strokeWidth: 1.9, color: AppDesign.accent)
                      .frame(width: 34, height: 34)
                  }
                  .buttonStyle(PressFeedbackStyle())
                  .accessibilityLabel("复制登录代码")
                  .accessibilityIdentifier("accountCopyCode")
                }
                Text(interfacePreferences.localizer.deviceLoginTiming(remaining: account.secondsRemaining, interval: account.pollingInterval))
                  .font(.caption)
                  .monospacedDigit()
                  .foregroundStyle(AppDesign.ink2)
                HStack {
                  Button("打开 GitHub 授权网页") {
                    if let url = URL(string: AccountAuthorization.trustedVerificationURL) { openURL(url) }
                  }
                  .font(.subheadline.weight(.medium))
                  .foregroundStyle(AppDesign.accent)
                  .accessibilityIdentifier("accountOpenGitHub")
                  Spacer()
                  if account.hasFlow {
                    Button("取消登录") { Task { await account.cancelSignIn() } }
                      .font(.subheadline)
                      .foregroundStyle(AppDesign.ink2)
                      .disabled(!account.canCancel)
                      .accessibilityIdentifier("accountCancelSignIn")
                  }
                }
              }
              .padding(16)
              .background(AppDesign.surface2.opacity(0.6))
            }

            if account.hasFlow {
              if account.pollingPaused {
                Divider().padding(.leading, 16)
                Text("登录检查已暂停。")
                  .font(.footnote)
                  .foregroundStyle(AppDesign.ink2)
                  .padding(.horizontal, 16)
                  .padding(.vertical, 10)
                  .accessibilityIdentifier("accountPollingPaused")
              }
              if account.needsPollRetry {
                Divider().padding(.leading, 16)
                Button("重试登录检查") { account.retryPolling() }
                  .foregroundStyle(AppDesign.accent)
                  .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
                  .padding(.horizontal, 16)
                  .disabled(account.blocked)
                  .accessibilityIdentifier("accountRetryPoll")
              }
              if account.userCode == nil {
                Divider().padding(.leading, 16)
                Button("取消登录") { Task { await account.cancelSignIn() } }
                  .foregroundStyle(AppDesign.ink2)
                  .frame(maxWidth: .infinity, minHeight: 46, alignment: .leading)
                  .padding(.horizontal, 16)
                  .disabled(!account.canCancel)
                  .accessibilityIdentifier("accountCancelSignIn")
              }
            } else if account.status?.profileLogin == nil {
              Divider().padding(.leading, 16)
              Button {
                Task { await account.beginSignIn() }
              } label: {
                Text("登录 GitHub")
                  .foregroundStyle(AppDesign.accent)
                  .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                  .padding(.horizontal, 16)
                  .contentShape(Rectangle())
              }
              .buttonStyle(.plain)
              .disabled(account.blocked)
              .accessibilityIdentifier("accountBeginSignIn")
            }
          }

          if account.operation != nil || account.cancelRequested || account.signOutRequested || isBusy || account.error != nil || account.notice != nil {
            VStack(alignment: .leading, spacing: 8) {
              if let operation = account.operation {
                ProgressView(LocalizedStringKey(operationTitle(operation)))
                  .accessibilityIdentifier("accountWorking")
              }
              if isBusy {
                Text("当前任务完成后即可继续。").font(.footnote).foregroundStyle(AppDesign.ink2)
              }
              if account.cancelRequested || account.signOutRequested {
                Text("正在等待当前操作结束…").font(.footnote).foregroundStyle(AppDesign.ink2)
              }
              if account.error != nil {
                Text("暂时未能完成，请稍后重试。")
                  .font(.footnote)
                  .foregroundStyle(AppDesign.ink2)
                  .accessibilityIdentifier("accountError")
              }
              if let notice = account.notice {
                Text(LocalizedStringKey(notice))
                  .font(.footnote)
                  .foregroundStyle(AppDesign.ink2)
                  .accessibilityIdentifier("accountNotice")
              }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .productCard(padding: 14)
          }

          if account.hasFlow || account.status?.authentication == .unverified || account.status?.profileLogin != nil {
            Button(role: .destructive) {
              confirmSignOut()
            } label: {
              Text("退出账户")
                .foregroundStyle(AppDesign.danger)
                .frame(maxWidth: .infinity, minHeight: 48, alignment: .leading)
                .padding(.horizontal, 16)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .groupedInsetCard()
            .disabled(!account.ready || account.activityBusy || account.signOutRequested)
            .accessibilityIdentifier("accountSignOut")
          }
        }
        .padding(.horizontal, AppDesign.Space.page)
        .padding(.top, 8)
        .padding(.bottom, 32)
      }
    }
    .background(AppDesign.canvas)
    .background(InteractivePopEnabler().frame(width: 0, height: 0))
    .navigationBarBackButtonHidden(true)
    .toolbar(.hidden, for: .navigationBar)
    .task(id: core.map(ObjectIdentifier.init)) {
      account.connect(core)
      account.setActivityBusy(isBusy)
      account.setLifecycle(visible: visible, foreground: scenePhase == .active)
      await account.load()
    }
    .onAppear { visible = true; account.setLifecycle(visible: true, foreground: scenePhase == .active) }
    .onDisappear { visible = false; account.setLifecycle(visible: false, foreground: false) }
    .onChange(of: scenePhase) { phase in account.setLifecycle(visible: visible, foreground: phase == .active) }
    .onChange(of: isBusy) { busy in account.setActivityBusy(busy) }
    .onReceive(timer) { _ in
      guard visible, scenePhase == .active else { return }
      Task { await account.tick() }
    }
  }

  private var authenticationRow: some View {
    HStack(spacing: 10) {
      if let status = account.status {
        switch status.authentication {
        case .signedOut:
          KubaiIconView(.person, size: 18, strokeWidth: 1.85, color: AppDesign.ink2)
          Text("未登录").accessibilityIdentifier("accountSignedOut")
        case .unverified:
          KubaiIconView(.help, size: 18, strokeWidth: 1.85, color: AppDesign.ink2)
          Text("点击登录以继续").accessibilityIdentifier("accountUnverified")
        case .verifiedLogin(let login):
          KubaiIconView(.checkCircle, size: 18, strokeWidth: 1.85, color: AppDesign.success)
          Text(String(format: interfacePreferences.localizer.text("已登录 · %@"), login)).accessibilityIdentifier("accountVerifiedLogin")
        case .unsupported:
          KubaiIconView(.help, size: 18, strokeWidth: 1.85, color: AppDesign.ink2)
          Text("账户暂时不可用").accessibilityIdentifier("accountUnsupported")
        }
      } else {
        Text("正在载入…").foregroundStyle(AppDesign.ink2).accessibilityIdentifier("accountNotLoaded")
      }
      Spacer()
    }
    .padding(.horizontal, 16)
    .frame(minHeight: 48)
  }

  private func confirmSignOut() {
    Task { @MainActor in
      let accepted = await dialogAPI.confirm(
        "account.signOut",
        title: "退出 GitHub 账户？",
        message: "本地词典、历史和设置会保留。",
        confirmTitle: "退出账户",
        destructive: true
      )
      if accepted {
        await account.confirmSignOut()
      }
    }
  }

  private func operationTitle(_ operation: AccountSettings.Operation) -> String {
    switch operation {
    case .loading: "正在读取账户状态…"
    case .starting: "正在准备 GitHub 登录…"
    case .polling: "正在检查 GitHub 授权…"
    case .cancelling: "正在取消登录…"
    case .signingOut: "正在退出账户…"
    }
  }
}
