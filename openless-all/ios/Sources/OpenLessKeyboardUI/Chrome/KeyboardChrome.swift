import OpenLessApplication
import OpenLessDomain
import SwiftUI

/// SwiftUI chrome stacked above the UIKit key plane. Never overlaps the key plane,
/// so no SwiftUI gesture can compete with direct UITouch handling.
struct KeyboardChrome: View {
    let session: KeyboardSession
    let styles: [StylePack]
    let targets: [TargetLanguage]
    let showsClipboard: Bool
    let showsMicrophone: Bool

    var body: some View {
        VStack(spacing: 0) {
            overlay
            bar
        }
    }

    @ViewBuilder private var overlay: some View {
        if session.clipboardState.open {
            ClipboardPanel(state: session.clipboardState,
                           onPaste: session.paste,
                           onImport: session.collect,
                           onDelete: session.removeClip,
                           onClear: session.clearClipboard,
                           onToggleSearch: session.toggleClipboardSearch,
                           onClose: session.closeClipboard)
        } else if session.toolbar.expandedCandidates {
            CandidateDrawer(candidates: session.toolbar.candidates, onCandidate: session.choose)
        }
    }

    @ViewBuilder private var bar: some View {
        if session.toolbar.translationArcOpen {
            TranslationArc(targets: targets,
                           selected: session.target,
                           onSelect: { session.translate(to: $0) },
                           onCancel: session.closeTranslationArc)
        } else if case .recording(let startedAt) = session.toolbar.voice {
            RecordingOverlay(startedAt: startedAt,
                             level: { session.level },
                             statusText: "正在聆听",
                             onCancel: session.cancelVoice,
                             onConfirm: session.finishVoice)
        } else {
            KeyboardToolbar(state: session.toolbar,
                            showsClipboard: showsClipboard,
                            showsMicrophone: showsMicrophone,
                            onClipboard: session.openClipboard,
                            onUndo: session.undoVoice,
                            onDismissNotice: session.dismissNotice,
                            onCandidate: session.choose,
                            onExpandCandidates: session.toggleCandidates,
                            onMicTap: toggleVoice,
                            onMicHoldBegan: session.startVoice,
                            onMicHoldEnded: { cancelled in cancelled ? session.cancelVoice() : session.finishVoice() },
                            styleMenu: styleMenu)
        }
    }

    private func toggleVoice() {
        switch session.voiceState {
        case .idle: session.startVoice()
        case .recording: session.finishVoice()
        case .processing: break
        }
    }

    private func styleMenu() -> AnyView {
        AnyView(
            Menu {
                ForEach(styles) { style in
                    Button { session.activateStyle(style) } label: {
                        HStack {
                            Text(style.title)
                            if style.id == session.style.id { Image(systemName: "checkmark") }
                        }
                    }
                }
            } label: {
                HStack(spacing: 4) {
                    Image(systemName: "wand.and.stars")
                        .font(.system(size: 13))
                    Text(session.toolbar.style.title)
                        .font(.system(size: 13))
                        .lineLimit(1)
                }
                .padding(.horizontal, 10)
                .frame(height: 30)
                .glassEffect(.regular, in: Capsule())
            }
            .simultaneousGesture(LongPressGesture(minimumDuration: 0.4).onEnded { _ in session.openTranslationArc() })
        )
    }
}
