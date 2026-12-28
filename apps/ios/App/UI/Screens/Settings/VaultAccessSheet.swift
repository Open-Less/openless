import SwiftUI

enum VaultSheet: String, Identifiable {
  case custom = "自建 WebDAV", create = "创建同步库", pair = "与可信设备配对"
  case enroll = "用签名回执加入", recover = "使用恢复词恢复", unlock = "解锁同步库"
  case passphrase = "更改本机口令", approve = "批准新设备", devices = "设备与密钥"
  case scopes = "同步内容", conflicts = "逐项处理冲突"
  var id: String { rawValue }
}

struct VaultAccessSheet: View {
  @ObservedObject var account: AccountSyncUseCase
  let page: VaultSheet
  @Environment(\.dismiss) private var dismiss
  @Environment(\.scenePhase) private var phase
  @State private var url = ""
  @State private var username = ""
  @State private var password = ""
  @State private var bearer = false
  @State private var tested = false
  @State private var passphrase = ""
  @State private var repeatPass = ""
  @State private var oldPass = ""
  @State private var recovery = ""
  @State private var createdPhrase: String?
  @State private var confirmed = false
  @State private var address = ""
  @State private var pin = ""
  @State private var request = ""
  @State private var fingerprint = ""
  @State private var receipt = ""
  @State private var pairing: PairingRequest?
  @State private var devices: [String] = []
  @State private var revoke: String?
  @State private var scopes: Set<SyncScope> = [.core]
  @State private var selection: SyncConflict?
  @State private var choice: String?

  var body: some View {
    NavigationStack {
      Form {
        if let phrase = createdPhrase {
          Section {
            Text("恢复词只显示一次。请按顺序抄在纸上，存放在安全处。")
            Text(verbatim: phrase).font(.body.monospaced()).privacySensitive().textSelection(.disabled)
            Toggle("我已离线保存恢复词", isOn: $confirmed)
            Button("完成") { createdPhrase = nil; dismiss() }.disabled(!confirmed)
          }
        } else {
          Group {
            switch page {
            case .custom: custom
            case .create, .recover, .unlock, .passphrase, .enroll: access
            case .pair: pair
            case .approve: approve
            case .devices: deviceList
            case .scopes: scopeList
            case .conflicts: conflictList
            }
          }.disabled(account.busy)
          if account.busy {
            ProgressView()
            Button("取消同步") { Task { await account.cancelSync() } }
          }
          if let message = account.error { Text(message).foregroundStyle(.red) }
        }
      }
      .textInputAutocapitalization(.never)
      .autocorrectionDisabled()
      .privacySensitive()
      .opacity(phase == .active ? 1 : 0)
      .navigationTitle(Text(LocalizedStringKey(page.rawValue)))
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        if createdPhrase == nil {
          ToolbarItem(placement: .cancellationAction) { Button("关闭") { dismiss() }.disabled(account.busy) }
        }
      }
      .task {
        scopes = Set(account.sync.scopes)
        if page == .devices { await refreshDevices() }
        if page == .conflicts { try? await account.loadConflicts() }
      }
      .onDisappear { if page == .conflicts { account.endReview() } }
      .onChange(of: account.sync.state) { state in
        if [.devices, .conflicts, .approve, .scopes].contains(page), [.locked, .revoked, .needsRecovery].contains(state) {
          dismiss()
        }
      }
    }
    .interactiveDismissDisabled(account.busy || createdPhrase != nil)
  }

  private var custom: some View {
    Section {
      TextField("HTTPS WebDAV 父目录", text: $url).keyboardType(.URL)
      Toggle("使用 Bearer 令牌", isOn: $bearer)
      if !bearer { TextField("用户名", text: $username) }
      SecureField(bearer ? "Bearer 令牌" : "密码", text: $password)
      let valid = url.lowercased().hasPrefix("https://") && !password.isEmpty && (bearer || !username.isEmpty)
      Button("测试连接") {
        Task {
          tested = false
          let result = try? await account.probe(dav)
          tested = result == .passed
        }
      }.disabled(!valid)
      if tested { Label("连接测试通过", systemImage: "checkmark.circle") }
      Button("连接") { submit(.custom(dav)) }
        .disabled(!valid)
    }
    .onChange(of: [url, username, password, String(bearer)]) { _ in tested = false }
  }

  private var dav: AccountSyncUseCase.WebDAVLogin { .init(url: url, username: bearer ? "" : username, password: password) }

  @ViewBuilder private var access: some View {
    if page == .recover {
      Section {
        SecureField("恢复词", text: $recovery)
        SecureField("签名回执（可选）", text: $receipt)
        if receipt.isEmpty {
          Text(AccountSyncErrorCatalog.message(for: "recovery_without_anchor")).foregroundStyle(.orange)
          Toggle("我了解旧版本风险", isOn: $confirmed)
        }
      }
    } else if page == .enroll {
      Section { SecureField("签名回执", text: $receipt) }
    }
    if page == .unlock {
      Section {
        if account.sync.passphraseRequired { SecureField("本机口令", text: $oldPass) }
        Button("解锁同步库") { submit(.unlock(oldPass)) }
      }
    } else {
      Section {
        if page == .passphrase && account.sync.passphraseRequired {
          SecureField("当前本机口令", text: $oldPass)
        }
        SecureField("本机口令（可选）", text: $passphrase)
        if !passphrase.isEmpty { SecureField("再次输入本机口令", text: $repeatPass) }
        Button(LocalizedStringKey(page.rawValue)) { finishAccess() }
          .disabled(!validAccess)
      } footer: {
        Text("口令只保护这台设备。留空表示不设额外口令。设置时需 12–512 个 UTF-8 字节。")
      }
    }
  }

  private var validAccess: Bool {
    if !passphrase.isEmpty && (!(12...512).contains(passphrase.utf8.count) || passphrase.utf8.elementsEqual(repeatPass.utf8) == false) { return false }
    if page == .enroll { return !receipt.isEmpty }
    if page == .recover { return !recovery.isEmpty && (!receipt.isEmpty || confirmed) }
    return page != .passphrase || !account.sync.passphraseRequired || !oldPass.isEmpty
  }

  private func finishAccess() {
    let pass: String? = passphrase.isEmpty ? nil : passphrase
    switch page {
    case .create:
      Task {
        if let phrase = try? await account.create(passphrase: pass) {
          passphrase = ""
          repeatPass = ""
          createdPhrase = phrase
        }
      }
    case .recover:
      let anchor: String? = receipt.isEmpty ? nil : receipt
      submit(.recover(phrase: recovery, receipt: anchor, passphrase: pass))
    case .enroll: submit(.enroll(receipt: receipt, passphrase: pass))
    case .passphrase:
      let old: String? = oldPass.isEmpty ? nil : oldPass
      submit(.changePassphrase(old: old, new: pass))
    default: break
    }
  }

  private func submit(_ action: AccountSyncUseCase.VaultAction) {
    Task {
      do {
        try await account.perform(action)
        dismiss()
      } catch { return }
    }
  }

  @ViewBuilder private var pair: some View {
    Section {
      SecureField("同步库地址 JSON", text: $address)
      SecureField("远端锚点 JSON", text: $pin)
      Button("生成配对请求") {
        Task {
          pairing = try? await account.pair(address: address, pin: pin)
        }
      }.disabled(address.isEmpty || pin.isEmpty)
    }
    if let pairing {
      Section {
        output(pairing.deviceFingerprint)
        output(pairing.requestJson)
        SecureField("签名回执", text: $receipt)
        SecureField("本机口令（可选）", text: $passphrase)
        if !passphrase.isEmpty { SecureField("再次输入本机口令", text: $repeatPass) }
        Button("用签名回执加入") {
          let pass: String? = passphrase.isEmpty ? nil : passphrase
          submit(.enroll(receipt: receipt, passphrase: pass))
        }.disabled(receipt.isEmpty || !validAccess)
      } header: { Text("将请求交给可信设备，并通过其他渠道核对完整指纹。") }
    }
  }

  @ViewBuilder private var approve: some View {
    Section {
      if let address = account.sync.vaultAddress { output(address) }
      if let pin = account.sync.remotePin { output(pin) }
    } header: { Text("按顺序将地址和锚点交给新设备。") }
    Section {
      SecureField("配对请求 JSON", text: $request)
      TextField("独立核对的完整设备指纹", text: $fingerprint)
      Toggle("我已通过其他渠道核对完整指纹", isOn: $confirmed)
      Button("批准新设备") {
        Task {
          receipt = (try? await account.approve(requestJson: request, verifiedFingerprint: fingerprint)) ?? ""
        }
      }.disabled(request.isEmpty || fingerprint.isEmpty || !confirmed)
    }
    .onChange(of: [request, fingerprint]) { _ in confirmed = false; receipt = "" }
    receiptSection
  }

  private func output(_ value: String) -> some View {
    Text(verbatim: value).font(.footnote.monospaced()).textSelection(.enabled)
  }

  @ViewBuilder private var receiptSection: some View {
    if !receipt.isEmpty {
      Section { output(receipt) } header: { Text("将签名回执原样交给新设备。") }
    }
  }

  private func refreshDevices() async {
    devices = (try? await account.devices()) ?? []
  }

  @ViewBuilder private var deviceList: some View {
    if let fingerprint = account.sync.vaultFingerprint {
      Section { output(fingerprint) } header: { Text("同步库指纹") }
    }
    ForEach(devices, id: \.self) { id in
      Section {
        output(id)
        if account.sync.deviceId == id { Text("本机") }
        Button("重新签发回执") {
          Task { receipt = (try? await account.receipt(for: id)) ?? "" }
        }
        if account.sync.deviceId != id {
          Button("撤销设备", role: .destructive) { revoke = id }
        }
      }
    }
    receiptSection
    Section {
      Button("轮换密钥") { submit(.rotate) }
      Button("创建检查点") { submit(.checkpoint) }
        .disabled(Set(account.sync.scopes) != Set(SyncScope.allCases) || account.sync.pendingChanges != 0 || account.sync.conflictCount != 0)
      Button("清理旧数据") { submit(.collectGarbage) }
    }
    .confirmationDialog("撤销后将轮换密钥，已交付的内容无法收回。", isPresented: Binding(
      get: { revoke != nil }, set: { if !$0 { revoke = nil } }
    ), titleVisibility: .visible, presenting: revoke) { id in
      Button("撤销设备", role: .destructive) {
        Task {
          do {
            try await account.perform(.revoke(id))
            receipt = ""
            await refreshDevices()
          } catch { return }
        }
      }
    } message: { id in Text(verbatim: id) }
  }

  private var scopeList: some View {
    Section {
      Toggle("词典、预设、纠错和风格", isOn: .constant(true)).disabled(true)
      Toggle("历史文本和活动统计", isOn: selected(.history))
      Toggle("渠道和服务密钥", isOn: selected(.credentials))
      Button("保存并同步") {
        submit(.setScopes(scopes))
      }
    } footer: { Text("关闭后仍保留已同步的副本。设备录音、模型和登录令牌不会上传。") }
  }

  private func selected(_ scope: SyncScope) -> Binding<Bool> {
    Binding(get: { scopes.contains(scope) }, set: { enabled in
      if enabled { scopes.insert(scope) } else { scopes.remove(scope) }
    })
  }

  @ViewBuilder private var conflictList: some View {
    if account.conflicts.isEmpty {
      if account.busy { ProgressView() } else { Text("暂无待处理冲突") }
    }
    ForEach(account.conflicts) { item in
      Section {
        if item.scope == .credentials { Text("以下是凭据指纹，仅供核对。") }
        ForEach(item.reviewedVersions.indices, id: \.self) { index in
          let value = item.reviewedVersions[index]
          Button {
            choice = value
            selection = item
          } label: {
            if let value { Text(verbatim: value) } else { Text("删除此项").foregroundStyle(.red) }
          }
        }
      } header: { Text(verbatim: item.id).textCase(nil) }
    }
    .confirmationDialog("采用这个版本？", isPresented: Binding(
      get: { selection != nil }, set: { if !$0 { selection = nil } }
    ), titleVisibility: .visible, presenting: selection) { item in
      Button("确认") { Task { try? await account.resolve(item, choice: choice) } }
    } message: { _ in
      if let choice { Text(verbatim: choice) } else { Text("删除此项") }
    }
  }
}
