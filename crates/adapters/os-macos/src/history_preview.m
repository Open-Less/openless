#import <Foundation/Foundation.h>
#import <ImageIO/ImageIO.h>
#import <CoreGraphics/CoreGraphics.h>

static NSData *preview(CGImageSourceRef source, BOOL onlyHEIC) {
    if (CGImageSourceGetCount(source) != 1 ||
        (onlyHEIC && ![(__bridge NSString *)CGImageSourceGetType(source) isEqual:@"public.heic"])) {
        return nil;
    }
    NSDictionary *meta = CFBridgingRelease(CGImageSourceCopyPropertiesAtIndex(source, 0, NULL));
    uint64_t w = [meta[(__bridge NSString *)kCGImagePropertyPixelWidth] unsignedLongLongValue];
    uint64_t h = [meta[(__bridge NSString *)kCGImagePropertyPixelHeight] unsignedLongLongValue];
    // Allow landscape and portrait photographs without decoding full-size rasters.
    if (!w || !h || w > 16384 || h > 16384 || w * h > 64000000) return nil;
    NSDictionary *options = @{
        (__bridge NSString *)kCGImageSourceCreateThumbnailFromImageAlways: @YES,
        (__bridge NSString *)kCGImageSourceCreateThumbnailWithTransform: @YES,
        (__bridge NSString *)kCGImageSourceThumbnailMaxPixelSize: @1024,
        (__bridge NSString *)kCGImageSourceShouldCacheImmediately: @YES,
    };
    CGImageRef thumbnail = CGImageSourceCreateThumbnailAtIndex(source, 0, (__bridge CFDictionaryRef)options);
    if (!thumbnail) return nil;
    size_t width = CGImageGetWidth(thumbnail), height = CGImageGetHeight(thumbnail);
    if (!width || !height || width > 1024 || height > 1024) {
        CGImageRelease(thumbnail);
        return nil;
    }
    // A new sRGB raster carries no source photo properties or metadata.
    CGColorSpaceRef space = CGColorSpaceCreateWithName(kCGColorSpaceSRGB);
    CGContextRef raster = CGBitmapContextCreate(NULL, width, height, 8, 0, space, (CGBitmapInfo)kCGImageAlphaPremultipliedLast);
    CGColorSpaceRelease(space);
    if (!raster) { CGImageRelease(thumbnail); return nil; }
    CGContextDrawImage(raster, CGRectMake(0, 0, width, height), thumbnail);
    CGImageRelease(thumbnail);
    CGImageRef clean = CGBitmapContextCreateImage(raster);
    CGContextRelease(raster);
    if (!clean) return nil;
    NSMutableData *png = [NSMutableData data];
    CGImageDestinationRef writer = CGImageDestinationCreateWithData((__bridge CFMutableDataRef)png, CFSTR("public.png"), 1, NULL);
    if (!writer) { CGImageRelease(clean); return nil; }
    CGImageDestinationAddImage(writer, clean, NULL);
    BOOL encoded = CGImageDestinationFinalize(writer);
    CFRelease(writer);
    CGImageRelease(clean);
    return encoded ? png : nil;
}

size_t ol_history_preview(const uint8_t *data, size_t size, uint8_t *out, size_t capacity) {
    @autoreleasepool {
        NSData *input = [NSData dataWithBytesNoCopy:(void *)data length:size freeWhenDone:NO];
        CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)input, NULL);
        if (!source) return 0;
        NSData *png = preview(source, YES);
        CFRelease(source);
        if (!png.length || png.length > capacity) return 0;
        memcpy(out, png.bytes, png.length);
        return png.length;
    }
}

NSData *ol_copy_preview(NSData *data) {
    CGImageSourceRef source = CGImageSourceCreateWithData((__bridge CFDataRef)data, NULL);
    if (!source) return nil;
    NSData *png = preview(source, NO);
    CFRelease(source);
    return png;
}
