public struct Word: Codable, Identifiable, Hashable, Sendable {
    public var id: String
    public var text: String
    public var automatic: Bool

    public init(id: String, text: String, automatic: Bool = false) {
        self.id = id
        self.text = text
        self.automatic = automatic
    }
}

public struct HistoryEntry: Codable, Identifiable, Hashable, Sendable {
    public var id: String
    public var text: String
    public var original: String
    public var timestamp: Double
    public var style: String
    public var secondsSaved: Int

    public init(id: String, text: String, original: String, timestamp: Double, style: String, secondsSaved: Int) {
        self.id = id
        self.text = text
        self.original = original
        self.timestamp = timestamp
        self.style = style
        self.secondsSaved = secondsSaved
    }
}

public struct StylePack: Codable, Identifiable, Hashable, Sendable {
    public var id: String
    public var title: String
    public var englishTitle: String?
    public var author: String
    public var prompt: String

    public init(id: String, title: String, englishTitle: String? = nil, author: String, prompt: String) {
        self.id = id
        self.title = title
        self.englishTitle = englishTitle
        self.author = author
        self.prompt = prompt
    }

    public static let original = StylePack(id: "original", title: "原文", englishTitle: "Original", author: "OpenLess", prompt: "保留语音识别原文。")
    public static let polish = StylePack(id: "polish", title: "轻度润色", englishTitle: "Light polish", author: "OpenLess", prompt: "删去语气词、重复和口误，保留原意。")
    public static let catalog = [
        StylePack(id: "concise", title: "口语精简", englishTitle: "Concise", author: "OpenLess", prompt: "保留关键信息，压缩冗余表达。"),
        StylePack(id: "mail", title: "邮件纪要", englishTitle: "Email recap", author: "OpenLess", prompt: "将内容整理成简洁的邮件纪要。"),
        StylePack(id: "notes", title: "结构化笔记", englishTitle: "Structured notes", author: "OpenLess", prompt: "以清晰的标题和要点组织记录。"),
    ]
}

public enum TargetLanguage: String, Codable, CaseIterable, Identifiable, Sendable {
    case english, chinese, japanese, korean, french, german, spanish, italian, russian, portuguese, arabic, thai
    public var id: Self { self }
    public var code: String {
        switch self {
        case .english: "EN"; case .chinese: "中文"; case .japanese: "日"; case .korean: "한"
        case .french: "FR"; case .german: "DE"; case .spanish: "ES"; case .italian: "IT"
        case .russian: "RU"; case .portuguese: "PT"; case .arabic: "AR"; case .thai: "TH"
        }
    }
}

public struct Library: Codable, Equatable, Sendable {
    public var history: [HistoryEntry] = []
    public var words: [Word] = []
    public var styles: [StylePack] = [.original, .polish]
    public var activeStyle = StylePack.original.id
    public var targets: [TargetLanguage] = [.english, .japanese]
    public var defaultTarget: TargetLanguage? = .english

    public init() {}
}
