import SwiftUI

/// L6/L7 dialog contract. Every confirmation, light input panel, toast and undo feedback is
/// raised programmatically through this single object; no screen owns presentation state.
@Observable public final class DialogAPI {
    public struct Confirmation: Identifiable {
        public let id = UUID()
        public var title: String
        public var message: String?
        public var confirmTitle: String
        public var destructive: Bool
        public var onConfirm: () -> Void

        public init(title: String, message: String? = nil, confirmTitle: String, destructive: Bool = true, onConfirm: @escaping () -> Void) {
            self.title = title
            self.message = message
            self.confirmTitle = confirmTitle
            self.destructive = destructive
            self.onConfirm = onConfirm
        }
    }

    public struct Prompt: Identifiable {
        public let id = UUID()
        public var title: String
        public var initial: String
        public var placeholder: String
        public var commitTitle: String
        public var validate: (String) -> String?
        public var onCommit: (String) -> Void

        public init(title: String, initial: String = "", placeholder: String = "", commitTitle: String = "保存",
                    validate: @escaping (String) -> String?, onCommit: @escaping (String) -> Void) {
            self.title = title
            self.initial = initial
            self.placeholder = placeholder
            self.commitTitle = commitTitle
            self.validate = validate
            self.onCommit = onCommit
        }
    }

    public struct Toast: Identifiable {
        public let id = UUID()
        public var text: String
    }

    public struct Undo: Identifiable {
        public let id = UUID()
        public var token: UUID
        public var onUndo: () -> Void
    }

    public var confirmation: Confirmation?
    public var prompt: Prompt?
    public var toast: Toast?
    public var undo: Undo?

    public init() {}

    public func confirm(_ confirmation: Confirmation) { self.confirmation = confirmation }
    public func ask(_ prompt: Prompt) { self.prompt = prompt }
    public func showToast(_ text: String) { toast = Toast(text: text) }
    public func offerUndo(token: UUID, onUndo: @escaping () -> Void) { undo = Undo(token: token, onUndo: onUndo) }

    public func dismissToast() { toast = nil }
    public func dismissUndo() { undo = nil }
}

private struct DialogAPIKey: EnvironmentKey {
    nonisolated(unsafe) static let defaultValue = DialogAPI()
}

extension EnvironmentValues {
    var dialogs: DialogAPI {
        get { self[DialogAPIKey.self] }
        set { self[DialogAPIKey.self] = newValue }
    }
}

/// Hosts every dialog surface raised through `DialogAPI`.
struct DialogHost: ViewModifier {
    @Bindable var dialogs: DialogAPI
    @FocusState private var promptFocused: Bool
    @State private var promptText = ""
    @State private var promptError: String?

    func body(content: Content) -> some View {
        content
            .confirmationDialog(dialogs.confirmation?.title ?? "",
                                isPresented: Binding(get: { dialogs.confirmation != nil },
                                                     set: { if !$0 { dialogs.confirmation = nil } }),
                                titleVisibility: .visible,
                                presenting: dialogs.confirmation) { item in
                Button(item.confirmTitle, role: item.destructive ? .destructive : nil) {
                    item.onConfirm()
                    dialogs.confirmation = nil
                }
                Button("取消") { dialogs.confirmation = nil }
            } message: { item in
                if let message = item.message { Text(message) }
            }
            .sheet(item: $dialogs.prompt) { item in
                promptPanel(item)
                    .presentationDetents([.height(200)])
                    .presentationDragIndicator(.visible)
                    .presentationBackgroundInteraction(.enabled(upThrough: .height(200)))
            }
            .overlay(alignment: .top) { toastLayer }
            .overlay(alignment: .bottom) { undoLayer }
    }

    private func promptPanel(_ item: DialogAPI.Prompt) -> some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(item.title)
                .font(.headline)
            TextField(item.placeholder, text: $promptText)
                .textFieldStyle(.plain)
                .font(.system(size: 17))
                .padding(.horizontal, 12)
                .frame(height: 44)
                .background(Tokens.Palette.cardRaised, in: RoundedRectangle(cornerRadius: Tokens.Metric.rowRadius, style: .continuous))
                .focused($promptFocused)
                .submitLabel(.done)
                .onSubmit { commit(item) }
            if let promptError {
                Text(promptError)
                    .font(.footnote)
                    .foregroundStyle(Tokens.Palette.destructive)
            }
            HStack(spacing: 12) {
                Button("取消") { dialogs.prompt = nil }
                    .buttonStyle(.bordered)
                    .frame(maxWidth: .infinity)
                Button(item.commitTitle) { commit(item) }
                    .buttonStyle(.borderedProminent)
                    .frame(maxWidth: .infinity)
            }
            .controlSize(.large)
        }
        .padding(16)
        .onAppear {
            promptText = item.initial
            promptError = nil
            promptFocused = true
        }
    }

    private func commit(_ item: DialogAPI.Prompt) {
        if let error = item.validate(promptText) {
            promptError = error
            return
        }
        item.onCommit(promptText)
        dialogs.prompt = nil
    }

    @ViewBuilder private var toastLayer: some View {
        if let toast = dialogs.toast {
            Text(toast.text)
                .font(.footnote)
                .foregroundStyle(Tokens.Palette.textPrimary)
                .padding(.horizontal, 14)
                .frame(height: 34)
                .glassEffect(.regular, in: Capsule())
                .padding(.top, Tokens.Metric.toastTopOffset)
                .allowsHitTesting(false)
                .transition(.opacity.combined(with: .move(edge: .top)))
                .task(id: toast.id) {
                    try? await Task.sleep(for: .seconds(2.2))
                    withAnimation(.snappy) { dialogs.dismissToast() }
                }
        }
    }

    @ViewBuilder private var undoLayer: some View {
        if let undo = dialogs.undo {
            Button {
                undo.onUndo()
                withAnimation(.snappy) { dialogs.dismissUndo() }
            } label: {
                HStack(spacing: 6) {
                    Kubai.line("undo")
                        .renderingMode(.template)
                        .resizable().scaledToFit()
                        .foregroundStyle(.white)
                        .frame(width: 18, height: 18)
                    Text("撤销")
                        .font(.system(size: 16, weight: .medium))
                        .foregroundStyle(.white)
                }
                .padding(.horizontal, 20)
                .frame(height: 48)
                .background(Tokens.Palette.capsuleBlue, in: Capsule())
                .shadow(color: Tokens.Palette.capsuleBlue.opacity(0.35), radius: 12, y: 6)
            }
            .buttonStyle(.plain)
            .padding(.bottom, Tokens.Metric.tabBottomClearance)
            .transition(.move(edge: .bottom).combined(with: .opacity))
        }
    }
}

extension View {
    func dialogHost(_ dialogs: DialogAPI) -> some View {
        modifier(DialogHost(dialogs: dialogs))
    }
}
