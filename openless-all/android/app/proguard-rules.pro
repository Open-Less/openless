-keep class ai.onnxruntime.** { *; }
# JNI exports and Rust->Kotlin lookups use stable fully-qualified class/method names.
-keep,includedescriptorclasses class com.openless.app.OpenLessNative { *; }
-keep,includedescriptorclasses class com.openless.app.mainui.core.NativeCoreEvents { *; }
-keep,includedescriptorclasses class com.openless.app.mainui.capture.CaptureNative { *; }
-keep,includedescriptorclasses class com.openless.app.mainui.capture.NativeCapturedInsertion { *; }
-keep,includedescriptorclasses class com.openless.app.mainui.capture.NativeCapturedInsertionReceiver { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessBackendWarmupActivity { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessOverlayBridge { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessPermissionBridge { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessCredentialVault { *; }
-keep class com.openless.app.BundledAsrModel {
    public static void install(android.content.Context, java.lang.String);
}
-keep,includedescriptorclasses class com.openless.app.OpenLessContentReader { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessContentWriter { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessUpdateInstaller { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessMigrationState { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessShizukuBridge { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessAccessibilityService { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessRime { *; }
-keep,includedescriptorclasses class com.openless.app.OpenLessShizukuUserService { *; }
-keep,includedescriptorclasses class com.openless.app.IOpenLessShizukuUserService$* { *; }
-keepclasseswithmembernames,includedescriptorclasses class * { native <methods>; }
-keep @androidx.annotation.Keep class * { *; }
-keepclassmembers class * { @androidx.annotation.Keep *; }
-keepattributes RuntimeVisibleAnnotations,RuntimeInvisibleAnnotations,AnnotationDefault,InnerClasses,EnclosingMethod
# No JavascriptInterface/Wry/Tauri keep rules: this target does not host a WebView.
