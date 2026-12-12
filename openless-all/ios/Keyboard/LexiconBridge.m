#import "LexiconBridge.h"

static const NSUInteger OLMaxSupplementaryLexiconEntries = 2048;
static const NSUInteger OLMaxLexiconInputBytes = 128;
static const NSUInteger OLMaxLexiconTextBytes = 512;

void OLRequestSupplementaryLexicon(
    UIInputViewController *controller,
    void (^completion)(NSArray<NSArray<NSString *> *> *pairs)) {
  void (^copiedCompletion)(NSArray<NSArray<NSString *> *> *) = [completion copy];
  [controller requestSupplementaryLexiconWithCompletion:^(UILexicon *lexicon) {
    NSMutableArray<NSArray<NSString *> *> *pairs = [NSMutableArray array];
    NSCharacterSet *controlChars = NSCharacterSet.controlCharacterSet;
    @try {
      NSArray<UILexiconEntry *> *entries = lexicon.entries;
      NSUInteger limit = MIN(entries.count, OLMaxSupplementaryLexiconEntries);
      for (NSUInteger index = 0; index < limit; index++) {
        UILexiconEntry *entry = entries[index];
        NSString *input = entry.userInput;
        NSString *text = entry.documentText;
        if (![input isKindOfClass:NSString.class] || ![text isKindOfClass:NSString.class]) {
          continue;
        }
        if (input.length == 0 || text.length == 0) {
          continue;
        }
        if ([input lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > OLMaxLexiconInputBytes ||
            [text lengthOfBytesUsingEncoding:NSUTF8StringEncoding] > OLMaxLexiconTextBytes) {
          continue;
        }
        if ([text rangeOfCharacterFromSet:controlChars].location != NSNotFound) {
          continue;
        }
        [pairs addObject:@[[input copy], [text copy]]];
      }
    } @catch (__unused NSException *exception) {
      [pairs removeAllObjects];
    }
    NSArray<NSArray<NSString *> *> *snapshot = [pairs copy];
    dispatch_async(dispatch_get_main_queue(), ^{
      if (copiedCompletion) {
        copiedCompletion(snapshot);
      }
    });
  }];
}
