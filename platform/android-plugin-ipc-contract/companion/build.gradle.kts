plugins {
    id("com.android.library") version "8.8.0"
    id("org.jetbrains.kotlin.android") version "2.1.0"
}
android {
    namespace = "com.lxseek.blueplanet.pluginipc"
    compileSdk = 35
    defaultConfig { minSdk = 28 }
    buildFeatures { aidl = true }
    sourceSets.getByName("main").aidl.srcDir("../src/main/aidl")
}
kotlin {
    sourceSets.getByName("main").kotlin.apply {
        srcDir("../../../app/src/main/java")
        srcDir("../../../design/src/main/java")
        include("com/lxseek/blueplanet/pluginipc/**")
        include("com/github/kr328/clash/PluginInventoryWire.kt")
        include("com/github/kr328/clash/design/model/OptionalPluginPresentation.kt")
        include("com/github/kr328/clash/design/model/PluginInventoryPayload.kt")
    }
}
