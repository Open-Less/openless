import OpenLessApplication
import SwiftUI

/// Fixed 52pt chrome bar. Height never changes with candidate presence.
public struct KeyboardToolbar: View {
    public var state: KeyboardSession.ToolbarState
    public var showsClipboard: Bool
    public var showsMicrophone: Bool
    public var onClipboard: () -> Void
    public var onUndo: () -> Void
    public var onDismissNotice: () -> Void
    public var onCandidate: (String) -> Void
    public var onExpandCandidates: () -> Void
    public var onMicTap: () -> Void
    public var onMicHoldBegan: () -> Void
    public var onMicHoldEnded: (Bool) -> Void
    public var styleMenu: () -> AnyView

    public var body: some View {
        HStack(spacing: 8) {
            if !state.candidates.isEmpty {
                candidateBar
            } else {
                idleBar
            }
        }
        .padding(.horizontal, 8)
        .frame(height: 52)
    }

    private var idleBar: some View {
        HStack(spacing: 8) {
            if showsClipboard {
                Button(action: onClipboard) {
                    Image(systemName: "doc.on.clipboard")
                        .font(.system(size: 18, weight: .regular))
                        .frame(width: 36, height: 36)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(Text("剪贴板", comment: "Clipboard"))
            }

            if let notice = state.notice {
                Button(action: onDismissNotice) {
                    Text(notice == .voiceUnavailable ? "语音不可用" : "输入位置已变化")
                        .font(.system(size: 13))
                        .padding(.horizontal, 10)
                        .frame(height: 30)
                        .glassEffect(.regular, in: Capsule())
                }
                .buttonStyle(.plain)
            } else if state.canUndo {
                Button(action: onUndo) {
                    Label("撤销", systemImage: "arrow.uturn.backward")
                        .font(.system(size: 13))
                        .padding(.horizontal, 10)
                        .frame(height: 30)
                        .glassEffect(.regular, in: Capsule())
                }
                .buttonStyle(.plain)
            }

            Spacer(minLength: 0)

            styleMenu()

            if showsMicrophone {
                SpeakButton(mode: mode, onTap: onMicTap, onHoldBegan: onMicHoldBegan, onHoldEnded: onMicHoldEnded)
            }
        }
    }

    private var candidateBar: some View {
        HStack(spacing: 6) {
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 14) {
                    ForEach(state.candidates, id: \.self) { candidate in
                        Button { onCandidate(candidate) } label: {
                            Text(candidate)
                                .font(.system(size: 18))
                                .foregroundStyle(.primary)
                                .fixedSize(horizontal: true, vertical: false)
                                .lineLimit(1)
                        }
                        .buttonStyle(.plain)
                    }
                }
                .padding(.horizontal, 4)
            }
            .scrollEdgeEffectHidden(true, for: .all)
            .scrollBounceBehavior(.basedOnSize, axes: .horizontal)

            Button(action: onExpandCandidates) {
                Image(systemName: state.expandedCandidates ? "chevron.up" : "chevron.down")
                    .font(.system(size: 14, weight: .semibold))
                    .frame(width: 32, height: 32)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(Text("展开候选", comment: "Expand candidates"))
        }
    }

    private var mode: SpeakButton.Mode {
        switch state.voice {
        case .idle: .idle
        case .recording: .recording
        case .processing: .processing
        }
    }
}

/// Multi-row candidate drawer shown when the expand arrow is active.
public struct CandidateDrawer: View {
    public var candidates: [String]
    public var onCandidate: (String) -> Void

    public var body: some View {
        ScrollView(.vertical, showsIndicators: false) {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 88), spacing: 6)], spacing: 6) {
                ForEach(candidates, id: \.self) { candidate in
                    Button { onCandidate(candidate) } label: {
                        Text(candidate)
                            .font(.system(size: 17))
                            .foregroundStyle(.primary)
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 10)
                            .frame(height: 38)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(8)
        }
        .frame(maxHeight: 132)
    }
}
