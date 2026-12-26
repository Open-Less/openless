import SwiftUI

struct ExternalSyncConflictSheet: View {
  let context: AccountSettingsScreen.ExternalConflictContext
  let provider: ExternalSyncProvider?
  @ObservedObject var account: AccountSyncUseCase
  let dialogAPI: DialogAPI

  private static let pageSize = 10

  @State private var itemChoices: [String: ExternalSyncChoice] = [:]
  @State private var legacyChoice: ExternalSyncChoice?
  @State private var acknowledged = false
  @State private var page = 0
  @State private var isStale = false
  @State private var applying = false
  @State private var resolved = false
  @State private var submitError: String?
  @Environment(\.dismiss) private var dismiss

  private var hasConflicts: Bool { !context.conflicts.isEmpty }
  private var totalPages: Int { max(1, (context.conflicts.count + Self.pageSize - 1) / Self.pageSize) }
  private var clampedPage: Int { min(max(0, page), totalPages - 1) }
  private var interactive: Bool { !applying && !isStale && !account.externalPausePending }

  private var counts: (selected: Int, local: Int, remote: Int) {
    ExternalSyncConflictLabels.choiceCounts(conflicts: context.conflicts, choices: itemChoices)
  }

  private var allItemsSelected: Bool {
    hasConflicts
      && ExternalSyncConflictLabels.validateChoices(
        conflicts: context.conflicts,
        choices: itemChoices
      ) == nil
  }

  private var canSubmit: Bool {
    guard interactive, acknowledged else { return false }
    if hasConflicts {
      return allItemsSelected
    }
    return legacyChoice != nil
  }

  private var pageIndices: [Int] {
    let start = clampedPage * Self.pageSize
    let end = min(context.conflicts.count, start + Self.pageSize)
    guard start < end else { return [] }
    return Array(start..<end)
  }

  var body: some View {
    NavigationStack {
      ScrollView {
        VStack(alignment: .leading, spacing: 12) {
          Text(
            hasConflicts
              ? String(
                format: NSLocalizedString("检测到 %lld 项冲突，请为每一项选择保留本机或使用云端。可先批量填充再逐项调整，非冲突数据会正常保留。", comment: ""),
                Int64(context.conflicts.count)
              )
              : NSLocalizedString("未检测到具体条目冲突。当前为首次确认，仅合并无冲突内容；请选择偏好侧并勾选确认后继续。", comment: "")
          )
          .font(.footnote)
          .foregroundStyle(AppDesign.inkSecondary)
          .fixedSize(horizontal: false, vertical: true)

          if let rev = context.revision, !rev.isEmpty {
            HStack {
              Text(provider?.displayTitle ?? NSLocalizedString("外部存储加密同步", comment: ""))
                .font(.caption.weight(.medium))
                .foregroundStyle(AppDesign.inkSecondary)
              Spacer()
              Text(NSLocalizedString("远端版本", comment: ""))
                .font(.caption)
                .foregroundStyle(AppDesign.inkSecondary)
              Text(rev)
                .font(.caption.monospaced())
                .foregroundStyle(AppDesign.inkTertiary)
                .lineLimit(1)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
            .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
          } else {
            Text(provider?.displayTitle ?? NSLocalizedString("外部存储加密同步", comment: ""))
              .font(.caption.weight(.medium))
              .foregroundStyle(AppDesign.inkSecondary)
          }

          if hasConflicts {
            let summaryCounts = counts
            VStack(alignment: .leading, spacing: 4) {
              Text(
                String(
                  format: NSLocalizedString("已选 %lld / %lld · 本机 %lld · 云端 %lld", comment: ""),
                  Int64(summaryCounts.selected),
                  Int64(context.conflicts.count),
                  Int64(summaryCounts.local),
                  Int64(summaryCounts.remote)
                )
              )
              .font(.subheadline.weight(.semibold).monospacedDigit())
              .foregroundStyle(AppDesign.ink)
              .frame(minHeight: 20, alignment: .leading)

              Text(
                allItemsSelected
                  ? NSLocalizedString("已全部选择，勾选下方确认框即可应用。", comment: "")
                  : NSLocalizedString("请先为每一项冲突选择保留本机或使用云端，再勾选确认。", comment: "")
              )
              .font(.caption)
              .foregroundStyle(allItemsSelected ? AppDesign.inkSecondary : AppDesign.inkTertiary)
              .fixedSize(horizontal: false, vertical: true)
              .frame(minHeight: 18, alignment: .leading)
            }

            ViewThatFits(in: .horizontal) {
              HStack(spacing: 8) {
                bulkFillButton(title: NSLocalizedString("全部设为本机", comment: ""), side: .local)
                bulkFillButton(title: NSLocalizedString("全部设为云端", comment: ""), side: .remote)
              }
              VStack(spacing: 8) {
                bulkFillButton(title: NSLocalizedString("全部设为本机", comment: ""), side: .local)
                bulkFillButton(title: NSLocalizedString("全部设为云端", comment: ""), side: .remote)
              }
            }

            ForEach(pageIndices, id: \.self) { index in
              let item = context.conflicts[index]
              conflictCard(item: item, ordinal: index + 1)
            }

            if totalPages > 1 {
              HStack(spacing: 12) {
                pageButton(
                  title: NSLocalizedString("上一页", comment: ""),
                  targetPage: clampedPage - 1,
                  enabled: interactive && clampedPage > 0
                )
                Spacer()
                Text("\(clampedPage + 1) / \(totalPages)")
                  .font(.subheadline.monospacedDigit())
                  .foregroundStyle(AppDesign.ink)
                  .frame(minWidth: 52, alignment: .center)
                Spacer()
                pageButton(
                  title: NSLocalizedString("下一页", comment: ""),
                  targetPage: clampedPage + 1,
                  enabled: interactive && clampedPage + 1 < totalPages
                )
              }
              .padding(.top, 4)
            }
          } else {
            HStack(spacing: 8) {
              sideOptionButton(
                title: NSLocalizedString("保留本机", comment: ""),
                selected: legacyChoice == .local,
                enabled: interactive
              ) {
                legacyChoice = .local
                acknowledged = false
              }
              sideOptionButton(
                title: NSLocalizedString("使用云端", comment: ""),
                selected: legacyChoice == .remote,
                enabled: interactive
              ) {
                legacyChoice = .remote
                acknowledged = false
              }
            }
          }

          Toggle(isOn: $acknowledged) {
            Text(
              hasConflicts
                ? NSLocalizedString("我已核对上方每一项冲突的选择，了解非冲突数据会正常保留。", comment: "")
                : NSLocalizedString("我已了解当前无冲突，仅合并无冲突内容并保留双方其他数据。", comment: "")
            )
            .font(.footnote.weight(.medium))
            .foregroundStyle(AppDesign.ink)
            .fixedSize(horizontal: false, vertical: true)
          }
          .tint(AppDesign.accent)
          .disabled(!interactive)
          .padding(12)
          .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))

          FieldMessageSlot(error: submitError, lines: 2)
        }
        .padding(AppDesign.Space.page)
      }
      .opaqueRouteSurface()
      .navigationTitle("审阅外部同步冲突")
      .navigationBarTitleDisplayMode(.inline)
      .toolbar {
        ToolbarItem(placement: .cancellationAction) {
          Button("取消") { dismiss() }
            .disabled(applying)
        }
        ToolbarItem(placement: .confirmationAction) {
          Button("确认选择") {
            Task { await submit() }
          }
          .disabled(!canSubmit)
        }
      }
    }
    .onAppear {
      if hasConflicts && !ExternalSyncConflictLabels.conflictsAreValid(context.conflicts) {
        markStaleAndClear()
      } else {
        checkForStaleness(status: account.externalStatus)
      }
    }
    .onChange(of: account.externalStatus) { next in
      checkForStaleness(status: next)
    }
    .sheetContentEntrance()
    .presentationDetents(hasConflicts ? [.large] : [.medium, .large])
    .liquidGlassSheetPresentation()
    .interactiveDismissDisabled(true)
  }

  private func bulkFillButton(title: String, side: ExternalSyncChoice) -> some View {
    Button {
      AppHaptics.selection()
      guard interactive, hasConflicts else { return }
      guard ExternalSyncConflictLabels.conflictsAreValid(context.conflicts) else {
        markStaleAndClear()
        return
      }
      itemChoices = Dictionary(uniqueKeysWithValues: context.conflicts.map { ($0.id, side) })
      acknowledged = false
    } label: {
      Text(title)
        .font(.subheadline.weight(.medium))
        .foregroundStyle(AppDesign.ink)
        .lineLimit(2)
        .multilineTextAlignment(.center)
        .frame(maxWidth: .infinity, minHeight: 40)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
          RoundedRectangle(cornerRadius: 10, style: .continuous)
            .stroke(AppDesign.cardBorder, lineWidth: 1)
        )
    }
    .buttonStyle(LiquidGlassPressButtonStyle())
    .disabled(!interactive)
    .opacity(interactive ? 1.0 : 0.45)
  }

  private func conflictCard(item: ExternalSyncConflict, ordinal: Int) -> some View {
    let selected = itemChoices[item.id]
    let category = ExternalSyncConflictLabels.categoryTitle(for: item.kind)
    return VStack(alignment: .leading, spacing: 8) {
      HStack(alignment: .top, spacing: 8) {
        Text(
          String(
            format: NSLocalizedString("冲突 %lld · %@", comment: ""),
            Int64(ordinal),
            category
          )
        )
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(AppDesign.ink)
        .frame(maxWidth: .infinity, alignment: .leading)

        if item.sensitive {
          Text(NSLocalizedString("敏感项", comment: ""))
            .font(.caption2.weight(.semibold))
            .foregroundStyle(AppDesign.danger)
            .padding(.horizontal, 8)
            .padding(.vertical, 3)
            .background(
              AppDesign.danger.opacity(0.10),
              in: RoundedRectangle(cornerRadius: 6, style: .continuous)
            )
        }
      }

      Text(ExternalSyncConflictLabels.reasonTitle(for: item.reason))
        .font(.caption)
        .foregroundStyle(AppDesign.inkSecondary)
        .fixedSize(horizontal: false, vertical: true)

      if item.sensitive {
        VStack(alignment: .leading, spacing: 2) {
          Text(NSLocalizedString("日期/时间未知", comment: ""))
            .font(.caption)
            .foregroundStyle(AppDesign.inkTertiary)
          Text(NSLocalizedString("敏感项风险提示：不展示值、ID 或密钥，日期/时间已隐藏；请谨慎选择保留本机或使用云端。", comment: ""))
            .font(.caption)
            .foregroundStyle(AppDesign.danger)
            .fixedSize(horizontal: false, vertical: true)
        }
      } else {
        VStack(alignment: .leading, spacing: 2) {
          Text(ExternalSyncConflictLabels.displayTimeText(for: item, side: .local))
            .font(.caption.monospacedDigit())
            .foregroundStyle(AppDesign.inkTertiary)
          Text(ExternalSyncConflictLabels.displayTimeText(for: item, side: .remote))
            .font(.caption.monospacedDigit())
            .foregroundStyle(AppDesign.inkTertiary)
        }
      }

      HStack(spacing: 8) {
        sideOptionButton(
          title: NSLocalizedString("保留本机", comment: ""),
          selected: selected == .local,
          enabled: interactive
        ) {
          itemChoices[item.id] = .local
          acknowledged = false
        }
        sideOptionButton(
          title: NSLocalizedString("使用云端", comment: ""),
          selected: selected == .remote,
          enabled: interactive
        ) {
          itemChoices[item.id] = .remote
          acknowledged = false
        }
      }
    }
    .padding(12)
    .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 12, style: .continuous))
  }

  private func sideOptionButton(
    title: String,
    selected: Bool,
    enabled: Bool,
    action: @escaping () -> Void
  ) -> some View {
    Button {
      AppHaptics.selection()
      guard enabled else { return }
      action()
    } label: {
      HStack(spacing: 6) {
        KubaiLineIcon(selected ? .checkCircle : .check, size: 14, strokeWidth: 1.9)
          .foregroundStyle(selected ? AppDesign.accent : AppDesign.inkTertiary)
          .opacity(selected ? 1.0 : 0.35)
        Text(title)
          .font(.subheadline.weight(.medium))
          .foregroundStyle(selected ? AppDesign.ink : AppDesign.inkSecondary)
          .lineLimit(2)
          .multilineTextAlignment(.center)
      }
      .frame(maxWidth: .infinity, minHeight: 44)
      .padding(.horizontal, 10)
      .background(
        selected ? AppDesign.accentSoft : AppDesign.surfaceSecondary,
        in: RoundedRectangle(cornerRadius: 10, style: .continuous)
      )
      .overlay(
        RoundedRectangle(cornerRadius: 10, style: .continuous)
          .stroke(selected ? AppDesign.accent : AppDesign.cardBorder, lineWidth: 1)
      )
    }
    .buttonStyle(LiquidGlassPressButtonStyle())
    .disabled(!enabled)
    .opacity(enabled ? 1.0 : 0.45)
  }

  private func pageButton(title: String, targetPage: Int, enabled: Bool) -> some View {
    Button {
      AppHaptics.selection()
      guard enabled else { return }
      page = min(max(0, targetPage), totalPages - 1)
    } label: {
      Text(title)
        .font(.subheadline.weight(.medium))
        .foregroundStyle(AppDesign.ink)
        .frame(minWidth: 72, minHeight: 36)
        .padding(.horizontal, 10)
        .background(AppDesign.surface, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(
          RoundedRectangle(cornerRadius: 10, style: .continuous)
            .stroke(AppDesign.cardBorder, lineWidth: 1)
        )
    }
    .buttonStyle(LiquidGlassPressButtonStyle())
    .disabled(!enabled)
    .opacity(enabled ? 1.0 : 0.35)
  }

  private func checkForStaleness(status: ExternalSyncStatus?) {
    guard !applying && !resolved else { return }
    if ExternalSyncConflictLabels.hasStaleReview(
      current: status,
      review: context.review,
      conflicts: context.conflicts
    ) {
      markStaleAndClear()
    }
  }

  private func markStaleAndClear() {
    itemChoices.removeAll()
    legacyChoice = nil
    acknowledged = false
    page = 0
    isStale = true
    submitError = NSLocalizedString("复核已过期或冲突列表已变化，已清空先前选择；请取消后重新打开审阅。", comment: "")
  }

  private func submit() async {
    guard canSubmit else { return }
    if ExternalSyncConflictLabels.hasStaleReview(
      current: account.externalStatus,
      review: context.review,
      conflicts: context.conflicts
    ) {
      markStaleAndClear()
      return
    }
    applying = true
    submitError = nil
    defer { applying = false }
    do {
      if hasConflicts {
        _ = try await account.resolveExternalConflictItems(
          review: context.review,
          choices: itemChoices
        )
      } else if let legacyChoice {
        _ = try await account.resolveExternalConflict(
          review: context.review,
          choice: legacyChoice
        )
      }
      resolved = true
      dialogAPI.showToast("冲突已处理", tone: .success)
      dismiss()
    } catch let coreError as CoreBridgeError where coreError.code == "stale_review" || coreError.code == "unlock_required" {
      markStaleAndClear()
      if coreError.code == "unlock_required" {
        submitError = coreError.localizedDescription
      }
    } catch {
      submitError = error.localizedDescription
      if !resolved && ExternalSyncConflictLabels.hasStaleReview(
        current: account.externalStatus,
        review: context.review,
        conflicts: context.conflicts
      ) {
        markStaleAndClear()
      }
    }
  }
}
