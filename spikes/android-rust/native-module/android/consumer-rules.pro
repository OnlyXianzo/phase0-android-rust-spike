# JNA core & reflection rules for Android R8/ProGuard
-dontwarn java.awt.*
-dontwarn com.sun.jna.**
-keep class com.sun.jna.** { *; }
-keep class * extends com.sun.jna.Structure {
    public *;
    protected *;
    private *;
}
-keep class * extends com.sun.jna.Structure$* { *; }
-keep class * implements com.sun.jna.Callback { *; }
-keep @com.sun.jna.Structure$FieldOrder class * { *; }
-keep @com.sun.jna.Structure$FieldOrder interface * { *; }

# Keep generic signatures, annotations, and inner classes used by JNA & UniFFI
-keepattributes *Annotation*,Signature,InnerClasses,EnclosingMethod,DeclaringClass

# UniFFI generated Kotlin bindings
-keep class uniffi.financial_core.** { *; }
-keepclassmembers class uniffi.financial_core.** { *; }
-dontwarn uniffi.financial_core.**

# Expo module class
-keep class expo.modules.financialcore.** { *; }
