@file:Suppress("UNUSED_VARIABLE")

import com.android.build.gradle.AppExtension
import com.android.build.gradle.BaseExtension
import java.net.URI
import java.util.*

buildscript {
    repositories {
        mavenCentral()
        google()
        maven("https://raw.githubusercontent.com/MetaCubeX/maven-backup/main/releases")
    }
    dependencies {
        classpath(libs.build.android)
        classpath(libs.build.kotlin.common)
        classpath(libs.build.kotlin.serialization)
        classpath(libs.build.ksp)
        classpath(libs.build.golang)
    }
}

// Compile exactly one data plane into the runtime dispatch. Keeping the Go
// default also keeps existing callers and the stable-release job unchanged.
val cmfaEngine = providers.gradleProperty("cmfaEngine").orElse("go").get()
require(cmfaEngine in setOf("go", "rust")) { "cmfaEngine must be go or rust" }
val pureRust = providers.gradleProperty("cmfaRustNoGo").orElse("false").get().toBooleanStrict()
require(!pureRust || cmfaEngine == "rust") { "cmfaRustNoGo requires -PcmfaEngine=rust" }
val geoSeedExperiment = providers.gradleProperty("cmfaGeoSeedExperiment").orElse("false").get().toBooleanStrict()
require(!geoSeedExperiment || pureRust) { "cmfaGeoSeedExperiment requires pure Rust" }
// This opt-in comparison is deliberately unsigned. The tracked
// release.keystore alone does not configure signing; signing.properties does.
// Reject configured credentials (including AGP injected signing inputs) only
// for the experiment; ordinary signing is unchanged.
val sizeExperiment = pureRust && providers.gradleProperty("cmfaRustReleaseProfile").orNull in
    setOf("thin-lto-strip-s", "thin-lto-strip-z")
require(!(geoSeedExperiment || sizeExperiment) || (
    !file("signing.properties").exists() &&
    listOf(
        "android.injected.signing.store.file", "android.injected.signing.store.password",
        "android.injected.signing.key.alias", "android.injected.signing.key.password"
    ).none { providers.gradleProperty(it).isPresent } &&
    listOf("SIGNING_STORE_PASSWORD", "SIGNING_KEY_ALIAS", "SIGNING_KEY_PASSWORD")
        .none { providers.environmentVariable(it).isPresent }
)) {
    "Rust size experiment requires an unsigned build"
}
val rustRoot = if (pureRust) "build-rust-pure" else "build-rust"
if (cmfaEngine == "rust") layout.buildDirectory.set(layout.projectDirectory.dir(rustRoot))

subprojects {
    if (cmfaEngine == "rust") {
        layout.buildDirectory.set(rootProject.layout.projectDirectory.dir("$rustRoot/" + path.removePrefix(":").replace(':', '/')))
    }
    repositories {
        mavenCentral()
        google()
        maven("https://raw.githubusercontent.com/MetaCubeX/maven-backup/main/releases")
        maven("https://jitpack.io")
    }

    val isApp = name == "app"

    apply(plugin = if (isApp) "com.android.application" else "com.android.library")

    extensions.configure<BaseExtension> {
        buildFeatures.buildConfig = true
        defaultConfig {
            if (isApp && pureRust) {
                // English is also the default. Keep base Chinese and its regional variants.
                resourceConfigurations.addAll(listOf(
                    "en", "zh", "zh-rCN", "zh-rHK", "zh-rTW", "ja-rJP", "ko-rKR", "ru", "vi"
                ))
            }
            if (isApp) {
                applicationId = "com.lxseek.alpha"
                manifestPlaceholders["cmfaCoreEngine"] = cmfaEngine
                manifestPlaceholders["cmfaPackaging"] = if (pureRust) "rust-pure" else cmfaEngine
            }

            project.name.let { name ->
                namespace = if (name == "app") "com.github.kr328.clash"
                else "com.github.kr328.clash.$name"
            }

            buildConfigField("String", "CORE_ENGINE", "\"$cmfaEngine\"")

            buildConfigField("boolean", "PURE_RUST", pureRust.toString())
            buildConfigField("boolean", "GEO_SEED_EXPERIMENT", geoSeedExperiment.toString())
            minSdk = 21
            targetSdk = 35

            versionName = "2.0.4"
            versionCode = 200052

            resValue("string", "release_name", "v$versionName")
            resValue("integer", "release_code", "$versionCode")

            if (!isApp) ndk {
                abiFilters += listOf("arm64-v8a")
            }

            externalNativeBuild {
                cmake {
                    abiFilters("arm64-v8a")
                }
            }

            if (!isApp) {
                consumerProguardFiles("consumer-rules.pro")
            } else {
                setProperty("archivesBaseName", when {
                    pureRust -> "cmfa-$versionName-rust-pure"
                    cmfaEngine == "rust" -> "cmfa-$versionName-rust"
                    else -> "cmfa-$versionName"
                })
            }

            // V2Board configuration (from v2board.properties)
            if (isApp) {
                val v2boardProps = Properties()
                val v2boardFile = rootProject.file("v2board.properties")
                if (v2boardFile.exists()) {
                    v2boardFile.reader(Charsets.UTF_8).use { v2boardProps.load(it) }
                }

                val v2boardUrl = v2boardProps.getProperty("v2board.server.url", "")
                val v2boardDomains = v2boardProps.getProperty("v2board.server.domains", "")
                val v2boardApiMap = v2boardProps.getProperty("v2board.server.api_map", "https://jc.lxseek.com=https://cdn.lxseek.link")
                require(v2boardApiMap.none { it == '"' || it == '\\' || it.isISOControl() }) { "Invalid V2Board API map" }
                val v2boardSyncInterval = v2boardProps.getProperty("v2board.sync.interval", "1440")
                val v2boardAppName = v2boardProps.getProperty("v2board.app.name", "")

                buildConfigField("String", "V2BOARD_URL", "\"${v2boardUrl}\"")
                buildConfigField("String", "V2BOARD_DOMAINS", "\"${v2boardDomains}\"")
                buildConfigField("String", "V2BOARD_API_MAP", "\"${v2boardApiMap}\"")
                buildConfigField("long", "V2BOARD_SYNC_INTERVAL", v2boardSyncInterval)
                buildConfigField("String", "V2BOARD_APP_NAME", "\"${v2boardAppName}\"")
            }
        }

        ndkVersion = "29.0.14206865"

        compileSdkVersion(defaultConfig.targetSdk!!)

        if (isApp) {
            packagingOptions {
                resources {
                    excludes.add("DebugProbesKt.bin")
                    if (pureRust) {
                        excludes.addAll(listOf("META-INF/*.version", "META-INF/*.kotlin_module",
                            "META-INF/CHANGES", "META-INF/README.md"))
                    }
                }
            }
        }

        productFlavors {
            flavorDimensions("feature")

            create("alpha") {
                isDefault = true
                dimension = flavorDimensionList[0]
                buildConfigField("boolean", "PREMIUM", "Boolean.parseBoolean(\"false\")")
                resValue("string", "launch_name", "@string/launch_name_alpha")
                resValue("string", "application_name", "@string/application_name_alpha")
            }
        }

        sourceSets {
            getByName("alpha") {
                java.srcDirs("src/foss/java")
            }
        }

        signingConfigs {
            val keystore = rootProject.file("signing.properties")
            if (keystore.exists()) {
                create("release") {
                    val prop = Properties().apply {
                        keystore.inputStream().use(this::load)
                    }

                    storeFile = rootProject.file("release.keystore")
                    storePassword = prop.getProperty("keystore.password")!!
                    keyAlias = prop.getProperty("key.alias")!!
                    keyPassword = prop.getProperty("key.password")!!
                }
            }
        }

        buildTypes {
            named("release") {
                isMinifyEnabled = isApp
                isShrinkResources = isApp
                signingConfig = signingConfigs.findByName("release")
                proguardFiles(
                    getDefaultProguardFile("proguard-android-optimize.txt"),
                    "proguard-rules.pro"
                )
            }
            named("debug") {
                versionNameSuffix = ".debug"
            }
        }

        buildFeatures.apply {
            dataBinding {
                isEnabled = name != "hideapi"
            }
        }

        if (isApp) {
            this as AppExtension

            splits {
                abi {
                    isEnable = true
                    isUniversalApk = false
                    reset()
                    include("arm64-v8a")
                }
            }
        }

        compileOptions {
            sourceCompatibility = JavaVersion.VERSION_21
            targetCompatibility = JavaVersion.VERSION_21
        }
    }

    plugins.withId("kotlin-android") {
        extensions.configure<org.jetbrains.kotlin.gradle.dsl.KotlinAndroidProjectExtension> {
            compilerOptions {
                jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_21)
            }
        }
    }
}

task("clean", type = Delete::class) {
    delete(rootProject.layout.buildDirectory)
}

tasks.wrapper {
    distributionType = Wrapper.DistributionType.ALL

    doLast {
        val sha256 = URI("$distributionUrl.sha256").toURL().openStream()
            .use { it.reader().readText().trim() }

        file("gradle/wrapper/gradle-wrapper.properties")
            .appendText("distributionSha256Sum=$sha256")
    }
}