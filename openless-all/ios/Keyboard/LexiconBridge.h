#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN

/// Requests UIKit's supplementary lexicon and extracts `[userInput, documentText]`
/// string pairs on UIKit's callback queue before dispatching `completion` onto
/// the main queue. This ensures UIKit's background XPC reply queue never enters
/// a Swift `@MainActor` closure directly under Swift 6 actor isolation.
FOUNDATION_EXPORT void OLRequestSupplementaryLexicon(
    UIInputViewController *controller,
    void (^completion)(NSArray<NSArray<NSString *> *> *pairs));

NS_ASSUME_NONNULL_END
