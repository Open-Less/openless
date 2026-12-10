#import <Foundation/Foundation.h>

NS_ASSUME_NONNULL_BEGIN

/// UIKit declares UITextDocumentProxy.documentIdentifier nonnull, but a detached
/// remote keyboard proxy can return nil at runtime. Keep the ObjC boundary nullable
/// so Swift never triggers a forced UUID bridge trap.
FOUNDATION_EXPORT NSUUID * _Nullable OLReadDocumentIdentifier(id _Nullable proxy);

NS_ASSUME_NONNULL_END
