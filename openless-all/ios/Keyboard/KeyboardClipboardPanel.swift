import Combine
import OpenLessShared
import SwiftUI

@MainActor
final class KeyboardClipboardPanelModel: ObservableObject {
  enum Page: Equatable {
    case list
    case preview(KeyboardClipboardEntry)
    case confirmClear
  }

  @Published var history = KeyboardClipboardHistory()
  @Published var query = ""
  @Published var preedit = ""
  @Published var candidates: [String] = []
  @Published var page: Page = .list
  @Published var feedback: String?

  var onClose: () -> Void = {}
  var onSearch: () -> Void = {}
  var onSearchDone: () -> Void = {}
  var onClearQuery: () -> Void = {}
  var onCandidate: (Int) -> Void = { _ in }
  var onImport: ([String]) -> Void = { _ in }
  var onInsert: (KeyboardClipboardEntry) -> Void = { _ in }
  var onDelete: (UUID) -> Void = { _ in }
  var onClearHistory: () -> Void = {}

  func reset() {
    history = KeyboardClipboardHistory()
    query = ""
    preedit = ""
    candidates = []
    page = .list
    feedback = nil
  }
}

struct KeyboardClipboardPanel: View {
  @ObservedObject var model: KeyboardClipboardPanelModel
  let localizer: InterfaceLocalizer

  var body: some View {
    VStack(spacing: 4) {
      header
      if let feedback = model.feedback {
        Text(verbatim: localizer.text(feedback))
          .font(.caption)
          .foregroundStyle(.secondary)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(.horizontal, 6)
      }
      switch model.page {
      case .list: historyList
      case .preview(let entry): preview(entry)
      case .confirmClear: clearConfirmation
      }
    }
    .padding(.horizontal, 12)
    .padding(.vertical, 4)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
    .environment(\.locale, localizer.language.locale)
  }

  private var header: some View {
    HStack(spacing: 6) {
      if model.page == .list {
        ClipboardIconButton("xmark", title: localizer.text("关闭"), id: "keyboardClipboardClose", action: model.onClose)
      } else {
        ClipboardIconButton("chevron.backward", title: localizer.text("返回"), id: "keyboardClipboardBack") {
          model.page = .list
        }
      }
      Text(verbatim: localizer.text("剪贴板历史"))
        .font(.subheadline.weight(.semibold))
        .accessibilityAddTraits(.isHeader)
      Spacer(minLength: 2)
      if model.page == .list {
        PasteButton(payloadType: String.self) { items in model.onImport(items) }
          .labelStyle(.iconOnly)
          .tint(.dictusAccent)
          .frame(minWidth: 44, minHeight: 44)
          .accessibilityLabel(Text(verbatim: localizer.text("保存当前剪贴板")))
          .accessibilityIdentifier("keyboardClipboardImport")
        Menu {
          Button(role: .destructive) {
            model.feedback = nil
            model.page = .confirmClear
          } label: {
            Label(localizer.text("清空剪贴板历史"), systemImage: "trash")
          }
          .disabled(model.history.entries.isEmpty)
        } label: {
          ClipboardIcon("ellipsis")
        }
        .accessibilityLabel(Text(verbatim: localizer.text("更多操作")))
      }
    }
    .frame(minHeight: 44)
  }

  private var historyList: some View {
    VStack(spacing: 6) {
      HStack(spacing: 4) {
        Button(action: model.onSearch) {
          Label {
            Text(verbatim: model.query.isEmpty ? localizer.text("搜索剪贴板") : model.query)
              .lineLimit(1)
          } icon: {
            Image(systemName: "magnifyingglass")
          }
          .font(.subheadline)
          .foregroundStyle(model.query.isEmpty ? .secondary : .primary)
          .padding(.horizontal, 12)
          .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
          .contentShape(Capsule())
          .dictusGlass(in: Capsule())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("keyboardClipboardSearch")
        if !model.query.isEmpty {
          ClipboardIconButton("xmark", title: localizer.text("清除搜索"), id: "keyboardClipboardClearSearch",
                              action: model.onClearQuery)
        }
      }

      let entries = model.history.matching(model.query)
      if entries.isEmpty {
        emptyMessage(model.history.entries.isEmpty ? "点按粘贴按钮保存当前剪贴板文字" : "未找到匹配的剪贴板记录")
      } else {
        ScrollView {
          VStack(spacing: 1) {
            ForEach(entries) { entry in
              entryRow(entry)
              if entry.id != entries.last?.id { Divider() }
            }
          }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .top)
        .accessibilityIdentifier("keyboardClipboardResults")
      }
    }
  }

  private func entryRow(_ entry: KeyboardClipboardEntry) -> some View {
    HStack(spacing: 4) {
      Button { model.onInsert(entry) } label: {
        VStack(alignment: .leading, spacing: 3) {
          Text(verbatim: entry.text)
            .font(.subheadline)
            .lineLimit(2)
            .multilineTextAlignment(.leading)
          Text(entry.savedAt, format: .dateTime.month().day().hour().minute())
            .font(.caption2)
            .foregroundStyle(.secondary)
        }
        .padding(.vertical, 7)
        .padding(.leading, 8)
        .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
        .contentShape(Rectangle())
      }
      .buttonStyle(.plain)
      .accessibilityHint(Text(verbatim: localizer.text("插入到输入框")))
      .accessibilityIdentifier("keyboardClipboardEntry")

      Menu {
        Button {
          model.feedback = nil
          model.page = .preview(entry)
        } label: {
          Label(localizer.text("查看全文"), systemImage: "doc.text")
        }
        Button(role: .destructive) { model.onDelete(entry.id) } label: {
          Label(localizer.text("删除"), systemImage: "trash")
        }
      } label: {
        Image(systemName: "ellipsis")
          .frame(width: 44, height: 44)
          .contentShape(Rectangle())
      }
      .accessibilityLabel(Text(verbatim: localizer.text("更多操作")))
    }
  }

  private func preview(_ entry: KeyboardClipboardEntry) -> some View {
    VStack(spacing: 4) {
      ScrollView {
        Text(verbatim: entry.text)
          .font(.body)
          .frame(maxWidth: .infinity, alignment: .leading)
          .padding(.horizontal, 6)
      }
      Button(localizer.text("插入到输入框")) { model.onInsert(entry) }
        .font(.subheadline.weight(.semibold))
        .frame(minHeight: 44)
    }
    .frame(maxHeight: .infinity)
  }

  private var clearConfirmation: some View {
    VStack(spacing: 4) {
      emptyMessage("清空剪贴板历史？")
      HStack(spacing: 14) {
        Button(localizer.text("取消")) { model.page = .list }
        Button(localizer.text("清空剪贴板历史"), role: .destructive, action: model.onClearHistory)
      }
      .buttonStyle(.bordered)
      .controlSize(.regular)
    }
    .frame(maxHeight: .infinity)
  }

  private func emptyMessage(_ text: String) -> some View {
    Text(verbatim: localizer.text(text))
      .font(.footnote)
      .foregroundStyle(.secondary)
      .multilineTextAlignment(.center)
      .frame(maxWidth: .infinity, maxHeight: .infinity)
  }
}

struct KeyboardClipboardSearchBar: View {
  static let candidateHeight: CGFloat = 36
  @ObservedObject var model: KeyboardClipboardPanelModel
  let localizer: InterfaceLocalizer

  var body: some View {
    VStack(spacing: 0) {
      HStack(spacing: 6) {
        ClipboardIconButton("chevron.backward", title: localizer.text("返回"), id: "keyboardClipboardSearchBack",
                            action: model.onSearchDone)
        Text(verbatim: model.query.isEmpty && model.preedit.isEmpty ? localizer.text("搜索剪贴板") : model.query + model.preedit)
          .font(.subheadline)
          .foregroundStyle(model.query.isEmpty && model.preedit.isEmpty ? .secondary : .primary)
          .lineLimit(1)
          .truncationMode(.head)
          .padding(.horizontal, 12)
          .frame(maxWidth: .infinity, minHeight: 40, alignment: .leading)
          .dictusGlass(in: Capsule())
          .accessibilityIdentifier("keyboardClipboardQuery")
        ClipboardIconButton("checkmark", title: localizer.text("搜索"), id: "keyboardClipboardSearchDone",
                            action: model.onSearchDone)
      }
      .frame(height: OpenLessToolbarView.toolbarHeight)

      ScrollView(.horizontal, showsIndicators: false) {
        HStack(spacing: 0) {
          ForEach(Array(model.candidates.prefix(18).enumerated()), id: \.offset) { index, text in
            Button { model.onCandidate(index) } label: {
              Text(verbatim: text)
                .font(.subheadline)
                .padding(.horizontal, 12)
                .frame(minWidth: 44, minHeight: Self.candidateHeight)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
          }
        }
      }
      .frame(height: Self.candidateHeight)
    }
    .padding(.horizontal, 12)
  }
}

struct ClipboardIcon: View {
  let symbol: String
  init(_ symbol: String) { self.symbol = symbol }

  var body: some View {
    Image(systemName: symbol)
      .font(.system(size: 15, weight: .semibold))
      .foregroundStyle(.primary)
      .frame(width: 34, height: 34)
      .dictusGlass(in: Circle())
      .frame(width: 44, height: 44)
      .contentShape(Rectangle())
  }
}

struct ClipboardIconButton: View {
  let symbol: String
  let title: String
  let id: String
  let action: () -> Void

  init(_ symbol: String, title: String, id: String, action: @escaping () -> Void) {
    self.symbol = symbol
    self.title = title
    self.id = id
    self.action = action
  }

  var body: some View {
    Button(action: action) { ClipboardIcon(symbol) }
      .buttonStyle(.plain)
      .accessibilityLabel(Text(verbatim: title))
      .accessibilityIdentifier(id)
  }
}
