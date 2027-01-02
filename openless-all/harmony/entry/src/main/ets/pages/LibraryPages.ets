/**
 * Library surfaces: 词典 / 纠正规则 / 风格（风格包 + 风格市场同页）.
 *
 * Ported from `ios/App/VocabularyView.swift` and `ios/App/StyleLibraryView.swift`
 * rather than re-designed: the same inline page title with one trailing 44pt
 * button, the same search field + segmented filter above the list, the same
 * phrase-first dictionary rows and the same style cards (`StyleSummary` next to
 * a 36pt sparkles tile, one trailing capsule, a 使用中 badge).
 *
 * The only structural adaptation is Harmony-specific and pre-existing: wide
 * windows keep a right detail column and compact windows lift the same detail
 * body into a `bindSheet`, so one sheet anchor per page switches content through
 * `sheetMode` and two sheets can never stack. Every mutation still goes through
 * the typed `Api` façade — no entry, rule or pack lost a button.
 */

export { VocabPage } from './library/VocabPage';
export { CorrectionsPage } from './library/CorrectionsPage';
export { StylePage } from './library/StylePage';
