#import <UIKit/UIKit.h>

NS_ASSUME_NONNULL_BEGIN

/// Requests UIKit's supplementary lexicon (contacts & text replacements) and
/// extracts bounded `[userInput, documentText]` pairs purely in memory on
/// UIKit's callback queue before dispatching `completion` onto the main queue.
/// Never persists entries to disk and never lets UIKit's XPC queue enter a
/// Swift `@MainActor` closure directly under Swift 6 strict concurrency.
FOUNDATION_EXPORT void OLRequestSupplementaryLexicon(
    UIInputViewController *controller,
    void (^completion)(NSArray<NSArray<NSString *> *> *pairs));

NS_ASSUME_NONNULL_END
