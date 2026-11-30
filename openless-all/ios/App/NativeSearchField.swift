import SwiftUI
import UIKit

struct NativeSearchField: UIViewRepresentable {
  @Binding var text: String
  var placeholder: String
  var identifier: String
  var focused: Bool = false
  var hideBuiltInIcon: Bool = false
  var onIconTap: (() -> Void)? = nil
  var onEndEditing: (() -> Void)? = nil
  @Environment(\.locale) private var locale

  func makeCoordinator() -> Coordinator { Coordinator(text: $text) }
  func makeUIView(context: Context) -> UISearchTextField {
    let field = UISearchTextField()
    field.autocapitalizationType = .none
    field.autocorrectionType = .no
    field.returnKeyType = .search
    field.clearButtonMode = .never
    field.delegate = context.coordinator
    field.addTarget(context.coordinator, action: #selector(Coordinator.changed), for: .editingChanged)
    field.backgroundColor = .clear
    field.borderStyle = .none
    field.font = .preferredFont(forTextStyle: .body)
    field.adjustsFontForContentSizeCategory = true
    field.setContentHuggingPriority(.defaultLow, for: .horizontal)
    if hideBuiltInIcon {
      field.leftView = nil
      field.leftViewMode = .never
    }
    return field
  }
  func updateUIView(_ field: UISearchTextField, context: Context) {
    context.coordinator.text = $text
    context.coordinator.onEndEditing = onEndEditing
    if field.text != text { field.text = text }
    let language = locale.language.languageCode?.identifier == "en" ? "en" : "zh-Hans"
    let bundle = Bundle.main.path(forResource: language, ofType: "lproj").flatMap(Bundle.init(path:)) ?? .main
    field.placeholder = bundle.localizedString(forKey: placeholder, value: placeholder, table: nil)
    field.accessibilityIdentifier = identifier
    context.coordinator.onIconTap = onIconTap
    if hideBuiltInIcon && onIconTap == nil {
      field.leftView = nil
      field.leftViewMode = .never
    } else if onIconTap != nil, !(field.leftView is UIButton) {
      let icon = UIButton(type: .system)
      icon.setImage(KubaiIconView.uiImage(.search, size: 18, strokeWidth: 1.9), for: .normal)
      icon.tintColor = .label
      icon.frame = CGRect(x: 0, y: 0, width: 44, height: 44)
      icon.accessibilityLabel = bundle.localizedString(forKey: "关闭搜索", value: "关闭搜索", table: nil)
      icon.accessibilityIdentifier = "searchVocabulary"
      icon.addTarget(context.coordinator, action: #selector(Coordinator.iconTapped), for: .touchUpInside)
      field.leftView = icon
      field.leftViewMode = .always
    }
    if context.coordinator.requestedFocus != focused {
      context.coordinator.requestedFocus = focused
      DispatchQueue.main.async { [weak field] in
        guard let field else { return }
        if focused { field.becomeFirstResponder() } else { field.resignFirstResponder() }
      }
    }
  }
  final class Coordinator: NSObject, UITextFieldDelegate {
    var text: Binding<String>
    var requestedFocus = false
    var onIconTap: (() -> Void)?
    var onEndEditing: (() -> Void)?
    @objc func iconTapped() { onIconTap?() }
    init(text: Binding<String>) { self.text = text }
    @objc func changed(_ field: UITextField) { text.wrappedValue = field.text ?? "" }
    func textFieldShouldReturn(_ textField: UITextField) -> Bool {
      textField.resignFirstResponder()
      return true
    }
    func textFieldDidEndEditing(_ textField: UITextField) {
      requestedFocus = false
      onEndEditing?()
    }
  }
}

struct SearchGlass: ViewModifier {
  func body(content: Content) -> some View {
    content.liquidGlass(in: Capsule(), interactive: true)
  }
}

struct PinnedSearchBar: View {
  @Binding var text: String
  let placeholder: String
  let identifier: String
  var body: some View {
    HStack(spacing: 8) {
      NativeSearchField(text: $text, placeholder: placeholder, identifier: identifier)
        .frame(height: 40)
      if !text.isEmpty {
        Button { text = "" } label: {
          KubaiIconView(.xmark, size: 13, strokeWidth: 2.2, color: AppDesign.ink2)
            .frame(width: 28, height: 28)
            .background(AppDesign.surface3, in: Circle())
        }
        .buttonStyle(PressFeedbackStyle())
        .accessibilityLabel("清空搜索")
      }
    }
    .padding(.horizontal, 12)
    .background(AppDesign.surface2, in: RoundedRectangle(cornerRadius: AppDesign.Radius.control, style: .continuous))
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.vertical, 8)
    .background(AppDesign.canvas)
    .overlay(alignment: .bottom) { Rectangle().fill(AppDesign.outline).frame(height: 0.5) }
  }
}
