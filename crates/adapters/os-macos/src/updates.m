#import <Foundation/Foundation.h>
#import <Security/Security.h>

bool ol_replace_application(const char *path) {
    @autoreleasepool {
        NSBundle *installed = NSBundle.mainBundle;
        NSURL *candidate = [NSURL fileURLWithFileSystemRepresentation:path isDirectory:YES relativeToURL:nil];
        if (![installed.bundleIdentifier isEqual:@"com.openless.app"] ||
            ![installed.bundleURL.pathExtension isEqual:@"app"] ||
            ![[NSBundle bundleWithURL:candidate].bundleIdentifier isEqual:installed.bundleIdentifier]) return false;
        SecStaticCodeRef code = NULL;
        if (SecStaticCodeCreateWithPath((__bridge CFURLRef)candidate, kSecCSDefaultFlags, &code) != errSecSuccess) return false;
        OSStatus status = SecStaticCodeCheckValidity(code, kSecCSStrictValidate | kSecCSCheckAllArchitectures, NULL);
        CFRelease(code);
        if (status != errSecSuccess) return false;
        return [NSFileManager.defaultManager replaceItemAtURL:installed.bundleURL withItemAtURL:candidate
            backupItemName:nil options:NSFileManagerItemReplacementUsingNewMetadataOnly
            resultingItemURL:NULL error:NULL];
    }
}
