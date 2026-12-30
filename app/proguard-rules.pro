# Add project specific ProGuard rules here.
# You can control the set of applied configuration files using the
# proguardFiles setting in build.gradle.
#
# For more details, see
#   http://developer.android.com/guide/developing/tools/proguard.html

# If your project uses WebView with JS, uncomment the following
# and specify the fully qualified class name to the JavaScript interface
# class:
#-keepclassmembers class fqcn.of.javascript.interface.for.webview {
#   public *;
#}

# Uncomment this to preserve the line number information for
# debugging stack traces.
#-keepattributes SourceFile,LineNumberTable

# If you keep the line number information, uncomment this to
# hide the original source file name.
#-renamesourcefileattribute SourceFile

-dontobfuscate

-optimizationpasses 5

-assumenosideeffects class kotlin.jvm.internal.Intrinsics {
    public static void checkNotNull(...);
    public static void checkExpressionValueIsNotNull(...);
    public static void checkNotNullExpressionValue(...);
    public static void checkReturnedValueIsNotNull(...);
    public static void checkFieldIsNotNull(...);
    public static void checkParameterIsNotNull(...);
    public static void checkNotNullParameter(...);
}

# Kotlin Coroutine
# Allow R8 to optimize away the FastServiceLoader.
# Together with ServiceLoader optimization in R8
# this results in direct instantiation when loading Dispatchers.Main
-assumenosideeffects class kotlinx.coroutines.internal.MainDispatcherLoader {
    boolean FAST_SERVICE_LOADER_ENABLED return false;
}

-assumenosideeffects class kotlinx.coroutines.internal.FastServiceLoaderKt {
    boolean ANDROID_DETECTED return true;
}

-keep class kotlinx.coroutines.android.AndroidDispatcherFactory {*;}

# Disable support for "Missing Main Dispatcher", since we always have Android main dispatcher
-assumenosideeffects class kotlinx.coroutines.internal.MainDispatchersKt {
    boolean SUPPORT_MISSING return false;
}

# Statically turn off all debugging facilities and assertions
-assumenosideeffects class kotlinx.coroutines.DebugKt {
    boolean getASSERTIONS_ENABLED() return false;
    boolean getDEBUG() return false;
    boolean getRECOVER_STACK_TRACES() return false;
}

# V2Board - OkHttp
-dontwarn okhttp3.**
-dontwarn okio.**
-dontwarn javax.annotation.**
-keepnames class okhttp3.internal.publicsuffix.PublicSuffixDatabase

# The route policy persisted by the release APK must retain its generated
# serializer and companion entry point. Debug JVM tests alone cannot detect
# R8 removing the reflective entry point (as happened in build 200042).
# Production calls the generated serializer explicitly; keep this narrow
# contract so any future reified call is also safe.
-keep class com.github.kr328.clash.service.route.LocalPurposePolicy {
    public static final com.github.kr328.clash.service.route.LocalPurposePolicy$Companion Companion;
}
-keep class com.github.kr328.clash.service.route.LocalPurposePolicy$Companion {
    public kotlinx.serialization.KSerializer serializer();
}
-keep class com.github.kr328.clash.service.route.LocalPurposePolicy$$serializer { *; }
-keep class com.github.kr328.clash.service.route.LocalPurposeBinding$$serializer { *; }

# Keep only the persisted local app policy's generated entry points. These
# files may outlive an engine switch; debug-only roundtrips cannot prove R8 safety.
-keep class com.github.kr328.clash.service.route.LocalAppPolicy {
    public static final com.github.kr328.clash.service.route.LocalAppPolicy$Companion Companion;
}
-keep class com.github.kr328.clash.service.route.LocalAppPolicy$Companion {
    public kotlinx.serialization.KSerializer serializer();
}
-keep class com.github.kr328.clash.service.route.LocalAppPolicy$$serializer { *; }
-keep class com.github.kr328.clash.service.route.LocalAppBinding$$serializer { *; }

# Local typed connection-page IPC: keep the exact Parcelable creator and
# generated serializers required by KAIDL. Verify real DEX definitions during
# both Go/Rust release builds; do not keep all connection/core classes.
-keep class com.github.kr328.clash.core.model.ActiveConnectionPageWire {
    public static final com.github.kr328.clash.core.model.ActiveConnectionPageWire$CREATOR CREATOR;
    public void writeToParcel(android.os.Parcel, int);
}
-keep class com.github.kr328.clash.core.model.ActiveConnectionPageWire$CREATOR { *; }
-keep class com.github.kr328.clash.core.model.ActiveConnectionPageWire$Row {
    public static final com.github.kr328.clash.core.model.ActiveConnectionPageWire$Row$Companion Companion;
}
-keep class com.github.kr328.clash.core.model.ActiveConnectionPageWire$Row$Companion {
    public kotlinx.serialization.KSerializer serializer();
}
-keep class com.github.kr328.clash.core.model.ActiveConnectionPageWire$$serializer { *; }
-keep class com.github.kr328.clash.core.model.ActiveConnectionPageWire$Row$$serializer { *; }

# Bounded private typed history IPC; keep only its explicit generated serializer entrypoints.
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryEnvelope { public static final com.github.kr328.clash.service.traffic.TrafficHistoryEnvelope$Companion Companion; }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryEnvelope$Companion { public kotlinx.serialization.KSerializer serializer(); }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryEnvelope$$serializer { *; }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryWireLedger { public static final com.github.kr328.clash.service.traffic.TrafficHistoryWireLedger$Companion Companion; }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryWireLedger$Companion { public kotlinx.serialization.KSerializer serializer(); }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryWireLedger$$serializer { *; }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryWirePeriod { public static final com.github.kr328.clash.service.traffic.TrafficHistoryWirePeriod$Companion Companion; }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryWirePeriod$Companion { public kotlinx.serialization.KSerializer serializer(); }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryWirePeriod$$serializer { *; }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryWireRank { public static final com.github.kr328.clash.service.traffic.TrafficHistoryWireRank$Companion Companion; }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryWireRank$Companion { public kotlinx.serialization.KSerializer serializer(); }
-keep class com.github.kr328.clash.service.traffic.TrafficHistoryWireRank$$serializer { *; }

# Service-only history view heartbeat travels in the existing rank Parcelable.
-keep class com.github.kr328.clash.core.model.ActiveTrafficRanking {
    public static final com.github.kr328.clash.core.model.ActiveTrafficRanking$CREATOR CREATOR;
    public boolean getHistoryViewRenewed();
    public void writeToParcel(android.os.Parcel, int);
}
-keep class com.github.kr328.clash.core.model.ActiveTrafficRanking$CREATOR { *; }
-keep class com.github.kr328.clash.core.model.ActiveTrafficRanking$$serializer { *; }
