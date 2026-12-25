import Foundation

nonisolated struct CoreHistoryEntry: Codable, Identifiable, Hashable, Sendable {
  let id: String
  let createdAt: String
  let finalText: String
  let rawTranscript: String
  let errorCode: String?
  let providerFailure: String?
  let durationMs: UInt64?
  let mode: String?
  let stylePackId: String?
  let hasAudioRecording: Bool?
  let asrTranscript: String?
  let asrProvider: String?
  let asrModel: String?
  let llmProvider: String?
  let llmModel: String?
  let characterCount: UInt64?
  let isPreview: Bool?
  private let cachedDate: Date?

  private enum CodingKeys: String, CodingKey {
    case id, createdAt, finalText, rawTranscript, errorCode, providerFailure, durationMs
    case mode, stylePackId, hasAudioRecording, asrTranscript
    case asrProvider, asrModel, llmProvider, llmModel, characterCount, isPreview
  }

  init(
    id: String,
    createdAt: String,
    finalText: String,
    rawTranscript: String,
    errorCode: String? = nil,
    providerFailure: String? = nil,
    durationMs: UInt64? = nil,
    mode: String? = nil,
    stylePackId: String? = nil,
    hasAudioRecording: Bool? = nil,
    asrTranscript: String? = nil,
    asrProvider: String? = nil,
    asrModel: String? = nil,
    llmProvider: String? = nil,
    llmModel: String? = nil,
    characterCount: UInt64? = nil,
    isPreview: Bool? = nil
  ) {
    self.id = id
    self.createdAt = createdAt
    self.finalText = finalText
    self.rawTranscript = rawTranscript
    self.errorCode = errorCode
    self.providerFailure = providerFailure
    self.durationMs = durationMs
    self.mode = mode
    self.stylePackId = stylePackId
    self.hasAudioRecording = hasAudioRecording
    self.asrTranscript = asrTranscript
    self.asrProvider = asrProvider
    self.asrModel = asrModel
    self.llmProvider = llmProvider
    self.llmModel = llmModel
    self.characterCount = characterCount
    self.isPreview = isPreview
    self.cachedDate = HistoryFormatting.date(createdAt)
  }

  init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    id = try c.decode(String.self, forKey: .id)
    createdAt = try c.decode(String.self, forKey: .createdAt)
    finalText = try c.decode(String.self, forKey: .finalText)
    rawTranscript = try c.decode(String.self, forKey: .rawTranscript)
    errorCode = try c.decodeIfPresent(String.self, forKey: .errorCode)
    providerFailure = try c.decodeIfPresent(String.self, forKey: .providerFailure)
    durationMs = try c.decodeIfPresent(UInt64.self, forKey: .durationMs)
    mode = try c.decodeIfPresent(String.self, forKey: .mode)
    stylePackId = try c.decodeIfPresent(String.self, forKey: .stylePackId)
    hasAudioRecording = try c.decodeIfPresent(Bool.self, forKey: .hasAudioRecording)
    asrTranscript = try c.decodeIfPresent(String.self, forKey: .asrTranscript)
    asrProvider = try c.decodeIfPresent(String.self, forKey: .asrProvider)
    asrModel = try c.decodeIfPresent(String.self, forKey: .asrModel)
    llmProvider = try c.decodeIfPresent(String.self, forKey: .llmProvider)
    llmModel = try c.decodeIfPresent(String.self, forKey: .llmModel)
    characterCount = try c.decodeIfPresent(UInt64.self, forKey: .characterCount)
    isPreview = try c.decodeIfPresent(Bool.self, forKey: .isPreview)
    cachedDate = HistoryFormatting.date(createdAt)
  }

  var displayText: String { finalText.isEmpty ? rawTranscript : finalText }
  var originalText: String { asrTranscript ?? rawTranscript }
  var date: Date? { cachedDate }
  var effectiveCharCount: UInt64 {
    characterCount ?? UInt64(displayText.unicodeScalars.count)
  }

  var canExportAudio: Bool {
    hasAudioRecording == true && [
      "recording", "recordingFailed", "transcribeFailed", "emptyTranscript", "cancelled", "interrupted",
    ].contains(errorCode ?? "")
  }

  var providerFailureMessage: String? {
    if let specific = ProviderFailureMessage.specific(for: providerFailure) {
      return specific
    }
    if errorCode == "llmNotConfigured" {
      return ProviderFailureMessage.localized(for: "channel_not_configured")
    }
    return nil
  }

  var statusTitle: String {
    switch errorCode {
    case nil: NSLocalizedString("已完成", comment: "")
    case "recording": NSLocalizedString("未完成录音", comment: "")
    case "cancelled": NSLocalizedString("已取消", comment: "")
    case "transcribeFailed": NSLocalizedString("识别未完成", comment: "")
    case "emptyTranscript": NSLocalizedString("未识别到文字", comment: "")
    case "polishFailed": NSLocalizedString("润色未完成，原文已保留", comment: "")
    case "llmNotConfigured": NSLocalizedString("未配置模型，原文已保留", comment: "")
    case "insertFailed": NSLocalizedString("文字已保留，输入未完成", comment: "")
    default: NSLocalizedString("未完成", comment: "")
    }
  }
}

nonisolated struct CoreActivityDay: Codable, Identifiable, Equatable, Sendable {
  let date: String
  let count: UInt64
  let chars: UInt64
  let durationMs: UInt64
  var id: String { date }
}

nonisolated struct CoreActivityStats: Codable, Equatable, Sendable {
  let totalCount: UInt64
  let totalChars: UInt64
  let totalDurationMs: UInt64
  let days: [CoreActivityDay]

  init(
    totalCount: UInt64 = 0,
    totalChars: UInt64 = 0,
    totalDurationMs: UInt64 = 0,
    days: [CoreActivityDay] = []
  ) {
    self.totalCount = totalCount
    self.totalChars = totalChars
    self.totalDurationMs = totalDurationMs
    self.days = days
  }

  /// Estimated time saved vs. manual mobile typing (~150 chars/min = 2.5 chars/sec).
  var savedMinutes: Int {
    let typingSeconds = Double(totalChars) / 2.5
    let speechSeconds = Double(totalDurationMs) / 1000.0
    let delta = max(0, typingSeconds - speechSeconds)
    return Int((delta / 60.0).rounded())
  }
}

nonisolated struct LibraryStyle: Codable, Identifiable, Equatable, Sendable {
  let id: String
  let name: String
}

nonisolated struct ActivityPoint: Identifiable, Equatable, Sendable {
  let date: Date
  let count: UInt64
  let chars: UInt64
  let durationMs: UInt64
  var id: Date { date }
}

nonisolated struct HeatmapDayCell: Identifiable, Equatable, Sendable {
  let id: String
  let date: Date
  let month: Int
  let count: UInt64
  let level: Int
}

nonisolated struct HeatmapWeekColumn: Identifiable, Equatable, Sendable {
  let id: Int
  let monthLabel: String?
  let days: [HeatmapDayCell]
}

nonisolated struct AnnualHeatmapSummary: Equatable, Sendable {
  let year: Int
  let totalCount: UInt64
  let activeDays: Int
  let peakDayCount: UInt64
  let dailyAverage: Double
  let weeks: [HeatmapWeekColumn]
}

nonisolated struct TodayMetrics: Equatable, Sendable {
  let characters: UInt64
  let durationMs: UInt64
  let count: Int
  var averageDurationMs: UInt64 { count == 0 ? 0 : durationMs / UInt64(count) }

  init(history: [CoreHistoryEntry], now: Date = .now, calendar: Calendar = .current) {
    let start = calendar.startOfDay(for: now)
    let end = calendar.date(byAdding: .day, value: 1, to: start) ?? now
    let today = history.filter { entry in entry.date.map { $0 >= start && $0 < end } ?? false }
    count = today.count
    characters = HistoryFormatting.sum(today.map { $0.characterCount ?? UInt64($0.finalText.unicodeScalars.count) })
    durationMs = HistoryFormatting.sum(today.map { $0.durationMs ?? 0 })
  }
}

nonisolated enum HistoryFormatting {
  static func newestFirst(_ entries: [CoreHistoryEntry]) -> [CoreHistoryEntry] {
    let dated: [(index: Int, entry: CoreHistoryEntry, date: Date)] = entries.enumerated().map {
      (index: $0.offset, entry: $0.element, date: $0.element.date ?? Date.distantPast)
    }
    let ordered = dated.sorted { lhs, rhs in
      lhs.date == rhs.date ? lhs.index < rhs.index : lhs.date > rhs.date
    }
    return ordered.map(\.entry)
  }

  private static let isoLock = NSLock()
  nonisolated(unsafe) private static let iso = ISO8601DateFormatter()
  nonisolated(unsafe) private static let fractional: ISO8601DateFormatter = {
    let value = ISO8601DateFormatter()
    value.formatOptions.insert(.withFractionalSeconds)
    return value
  }()

  static func date(_ value: String) -> Date? {
    isoLock.lock()
    defer { isoLock.unlock() }
    return fractional.date(from: value) ?? iso.date(from: value)
  }

  static func isoString(_ date: Date) -> String {
    isoLock.lock()
    defer { isoLock.unlock() }
    return iso.string(from: date)
  }

  static func duration(_ milliseconds: UInt64) -> String {
    let seconds = milliseconds / 1000
    if seconds >= 3600 { return "\(seconds / 3600)小时\((seconds % 3600) / 60)分" }
    if seconds >= 60 { return "\(seconds / 60)分\(seconds % 60)秒" }
    return "\(seconds)秒"
  }

  static func savedTimeSummary(minutes: Int) -> String {
    guard minutes > 0 else { return "0 分" }
    if minutes >= 60 {
      let hours = minutes / 60
      let rem = minutes % 60
      return rem == 0 ? "\(hours) 小时" : "\(hours)小时\(rem)分"
    }
    return "\(minutes) 分"
  }

  static func sum(_ values: [UInt64]) -> UInt64 {
    values.reduce(0) { sum, value in
      let result = sum.addingReportingOverflow(value)
      return result.overflow ? .max : result.partialValue
    }
  }

  private static let dayFormatterLock = NSLock()
  nonisolated(unsafe) private static var dayFormatters: [String: DateFormatter] = [:]
  nonisolated(unsafe) private static var monthFormatters: [String: DateFormatter] = [:]

  private static func dayKeyFormatter(timeZone: TimeZone) -> DateFormatter {
    let key = timeZone.identifier
    dayFormatterLock.lock()
    defer { dayFormatterLock.unlock() }
    if let existing = dayFormatters[key] { return existing }
    let formatter = DateFormatter()
    formatter.locale = Locale(identifier: "en_US_POSIX")
    formatter.calendar = Calendar(identifier: .gregorian)
    formatter.timeZone = timeZone
    formatter.dateFormat = "yyyy-MM-dd"
    dayFormatters[key] = formatter
    return formatter
  }

  private static func monthLabelFormatter(locale: Locale, calendar: Calendar) -> DateFormatter {
    let key = "\(locale.identifier)|\(calendar.timeZone.identifier)"
    dayFormatterLock.lock()
    defer { dayFormatterLock.unlock() }
    if let existing = monthFormatters[key] { return existing }
    let formatter = DateFormatter()
    formatter.locale = locale
    formatter.calendar = calendar
    formatter.timeZone = calendar.timeZone
    formatter.setLocalizedDateFormatFromTemplate("MMM")
    monthFormatters[key] = formatter
    return formatter
  }

  static func series(_ days: [CoreActivityDay], period: Int, now: Date = .now, calendar: Calendar = .current) -> [ActivityPoint] {
    let byDate = Dictionary(days.map { ($0.date, $0) }, uniquingKeysWith: { _, last in last })
    let formatter = dayKeyFormatter(timeZone: calendar.timeZone)
    let startOfToday = calendar.startOfDay(for: now)
    return (0..<max(0, min(period, 30))).reversed().compactMap { offset in
      guard let date = calendar.date(byAdding: .day, value: -offset, to: startOfToday) else { return nil }
      let day = byDate[formatter.string(from: date)]
      return ActivityPoint(date: date, count: day?.count ?? 0, chars: day?.chars ?? 0, durationMs: day?.durationMs ?? 0)
    }
  }

  static func heatmap(
    _ days: [CoreActivityDay],
    weekCount: Int = 18,
    now: Date = .now,
    calendar: Calendar = .current,
    locale: Locale = .current
  ) -> AnnualHeatmapSummary {
    let totalDays = max(1, weekCount) * 7
    let byDate = Dictionary(days.map { ($0.date, $0) }, uniquingKeysWith: { _, last in last })
    let formatter = dayKeyFormatter(timeZone: calendar.timeZone)
    let monthFormatter = monthLabelFormatter(locale: locale, calendar: calendar)

    let today = calendar.startOfDay(for: now)
    let year = calendar.component(.year, from: today)
    let yearPrefix = "\(year)-"
    let yearDays = days.filter { $0.date.hasPrefix(yearPrefix) }
    let yearTotal = sum(yearDays.map(\.count))
    let activeDays = yearDays.filter { $0.count > 0 }.count
    let peak = yearDays.map(\.count).max() ?? 0
    let dayOfYear = max(1, calendar.ordinality(of: .day, in: .year, for: today) ?? 1)
    let avg = Double(yearTotal) / Double(dayOfYear)

    guard let start = calendar.date(byAdding: .day, value: -(totalDays - 1), to: today) else {
      return AnnualHeatmapSummary(year: year, totalCount: yearTotal, activeDays: activeDays, peakDayCount: peak, dailyAverage: avg, weeks: [])
    }

    var counts: [UInt64] = []
    var rawCells: [(String, Date, Int, UInt64)] = []
    counts.reserveCapacity(totalDays)
    rawCells.reserveCapacity(totalDays)
    for offset in 0..<totalDays {
      guard let d = calendar.date(byAdding: .day, value: offset, to: start) else { continue }
      let key = formatter.string(from: d)
      let c = byDate[key]?.count ?? 0
      counts.append(c)
      rawCells.append((key, d, calendar.component(.month, from: d), c))
    }
    let maxInWindow = max(UInt64(1), counts.max() ?? 1)

    func intensityLevel(for count: UInt64) -> Int {
      guard count > 0 else { return 0 }
      let ratio = Double(count) / Double(maxInWindow)
      if ratio >= 0.75 { return 4 }
      if ratio >= 0.50 { return 3 }
      if ratio >= 0.25 { return 2 }
      return 1
    }

    var weeks: [HeatmapWeekColumn] = []
    var lastLabeledMonth = 0
    for w in 0..<weekCount {
      let base = w * 7
      guard base < rawCells.count else { break }
      let slice = rawCells[base..<min(base + 7, rawCells.count)]
      let month = slice.first?.2 ?? 0
      let showMonth = month != lastLabeledMonth && (w == 0 || w >= 2)
      if showMonth { lastLabeledMonth = month }
      let cells = slice.map { item in
        HeatmapDayCell(id: item.0, date: item.1, month: item.2, count: item.3, level: intensityLevel(for: item.3))
      }
      let monthText: String? = showMonth ? slice.first.map { monthFormatter.string(from: $0.1) } : nil
      weeks.append(HeatmapWeekColumn(id: w, monthLabel: monthText, days: cells))
    }

    return AnnualHeatmapSummary(
      year: year,
      totalCount: yearTotal,
      activeDays: activeDays,
      peakDayCount: peak,
      dailyAverage: avg,
      weeks: weeks
    )
  }
}
