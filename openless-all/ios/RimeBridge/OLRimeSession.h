#import <Foundation/Foundation.h>
NS_ASSUME_NONNULL_BEGIN
@interface OLRimeSnapshot : NSObject
@property(nonatomic, copy, readonly) NSString *preedit;
@property(nonatomic, copy, readonly) NSString *rawInput;
@property(nonatomic, copy, readonly) NSString *committedText;
@property(nonatomic, copy, readonly) NSArray<NSString *> *candidates;
@property(nonatomic, readonly) BOOL handled;
@property(nonatomic, readonly) BOOL hasNextPage;
@end

typedef NS_ENUM(NSInteger, OLRimeVocabularyUpdate) {
    OLRimeVocabularyUpdateFailed = 0,
    OLRimeVocabularyUpdateApplied,
    OLRimeVocabularyUpdateDeferred,
    OLRimeVocabularyUpdateUnchanged,
};
@interface OLRimeSession : NSObject
@property(nonatomic, readonly, nullable) NSError *vocabularyImportError;
- (nullable instancetype)initWithSharedDataPath:(NSString *)shared
                                  userDataPath:(NSString *)user
                                         error:(NSError **)error;
- (OLRimeSnapshot *)processKey:(int)keyCode;
- (OLRimeSnapshot *)selectCandidate:(NSUInteger)index;
- (OLRimeSnapshot *)commitComposition;
- (OLRimeSnapshot *)commitRawInput;
- (OLRimeSnapshot *)clearComposition;
- (OLRimeSnapshot *)nextPage;
/// Compiles confirmed phrases into an extension-private dictionary at the next idle boundary.
- (OLRimeVocabularyUpdate)importConfirmedPhrases:(NSArray<NSString *> *)phrases
                                      revision:(NSString *)revision
                                         error:(NSError * _Nullable * _Nullable)error;
/// Conservative native Mandarin transliteration: pure Han only, or nil.
+ (nullable NSString *)pinyinForPhrase:(NSString *)phrase;
@end
NS_ASSUME_NONNULL_END
