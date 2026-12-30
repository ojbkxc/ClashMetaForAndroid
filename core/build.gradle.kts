import android.databinding.tool.ext.capitalizeUS
import com.github.kr328.golang.GolangBuildTask
import com.github.kr328.golang.GolangPlugin

plugins {
    kotlin("android")
    id("com.android.library")
    id("kotlinx-serialization")
}

val pureRust = providers.gradleProperty("cmfaRustNoGo").orNull == "true"
val geoSeedExperiment = providers.gradleProperty("cmfaGeoSeedExperiment").orElse("false").get().toBooleanStrict()

if (!pureRust) {
    apply(plugin = "golang-android")
    val golangSource = file("src/main/golang/native")

    extensions.configure<com.github.kr328.golang.GolangExtension> {
        sourceSets {
            create("alpha") {
                tags.set(listOf("foss", "with_gvisor", "cmfa", "no_naive", "no_tailscale", "no_zerotier", "no_easytier"))
                srcDir.set(file("src/foss/golang"))
            }
            all {
                fileName.set("libclash.so")
                packageName.set("cfa/native")
            }
        }
    }

    android {
        productFlavors {
            all {
                externalNativeBuild {
                    cmake {
                        arguments("-DGO_SOURCE:STRING=${golangSource}")
                        arguments("-DGO_OUTPUT:STRING=${GolangPlugin.outputDirOf(project, null, null)}")
                        arguments("-DFLAVOR_NAME:STRING=$name")
                    }
                }
            }
        }

        externalNativeBuild {
            cmake {
                path = file("src/main/cpp/CMakeLists.txt")
                if (providers.gradleProperty("cmfaEngine").orNull == "rust") {
                    buildStagingDirectory = file(".cxx-rust")
                }
            }
        }
    }

    // Native Go tests and CI invoke the same idempotent helper directly; local
    // Gradle builds must use the exact same observed upstream URLTest code.
    val mihomoDiagnosticPatches = rootProject.file(".github/mihomo-patch")
    val mihomoDiagnosticHelper = rootProject.file("tools/apply_mihomo_diagnostics.py")
    val prepareMihomoDiagnostics = tasks.register<Exec>("prepareMihomoDiagnostics") {
        inputs.dir(mihomoDiagnosticPatches)
        inputs.file(mihomoDiagnosticHelper)
        val defaultPython = if (System.getProperty("os.name").startsWith("Windows", ignoreCase = true)) "python" else "python3"
        commandLine(providers.environmentVariable("PYTHON").orElse(defaultPython).get(), mihomoDiagnosticHelper.absolutePath)
    }

    afterEvaluate {
        tasks.withType(GolangBuildTask::class.java).forEach {
            it.dependsOn(prepareMihomoDiagnostics)
            it.inputs.dir(golangSource)
            it.inputs.dir(mihomoDiagnosticPatches)
        }
    }

    val abis = listOf("arm64-v8a" to "Arm64V8a")

    androidComponents.onVariants { variant ->
        val cmakeName = if (variant.buildType == "debug") "Debug" else "RelWithDebInfo"

        abis.forEach { (abi, goAbi) ->
            tasks.configureEach {
                if (name.startsWith("buildCMake$cmakeName[$abi]")) {
                    dependsOn("externalGolangBuild${variant.name.capitalizeUS()}$goAbi")
                    println("Set up dependency: $name -> externalGolangBuild${variant.name.capitalizeUS()}$goAbi")
                }
            }
        }
    }
} else {
    // Keep the legacy JNI class and loader out of every pure DEX including debug.
    val pureSources = layout.buildDirectory.dir("generated/pureSources")
    val preparePureSources = tasks.register<Sync>("preparePureSources") {
        inputs.property("geoSeedExperiment", geoSeedExperiment)
        from("src/main/java") {
            exclude("**/bridge/Bridge.kt", "**/meow/core/MeowCore.kt")
            if (geoSeedExperiment) exclude("**/rust/RustGeoSeedDecoder.kt")
        }
        if (geoSeedExperiment) from("src/geoSeedExperiment/java")
        from("src/main/java") {
            include("**/meow/core/MeowCore.kt")
            filter { line: String ->
                if (line == "internal object MeowCore {") {
                    line + "\n    external fun nativeProfile(op: Int, primary: ByteArray, request: ByteArray): ByteArray?" +
                        (if (geoSeedExperiment)
                            "\n    external fun nativeDecodeGeoSeed(inputFd: Int, outputFd: Int, offset: Long, encodedBytes: Long, encodedSha: String, rawBytes: Long, rawSha: String): Int"
                        else "")
                } else line
            }
        }
        into(pureSources)
    }
    android.sourceSets.getByName("main").java.setSrcDirs(listOf(pureSources, file("src/pure/java")))
    android.sourceSets.getByName("test").java.srcDir("src/pureTest/java")
    tasks.named("preBuild") { dependsOn(preparePureSources) }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    implementation(project(":common"))
    if (pureRust) implementation("com.squareup.okhttp3:okhttp:4.12.0")

    implementation(libs.androidx.core)
    implementation(libs.kotlin.coroutine)
    implementation(libs.kotlin.serialization.json)
}

// Only the hybrid variant uses Mihomo for configuration. Both Rust variants run Meow.
if (providers.gradleProperty("cmfaEngine").orNull == "rust") {
    val jniRoot = layout.buildDirectory.dir("generated/meow/jniLibs")
    val meowLibrary = jniRoot.map { it.file("arm64-v8a/libmeow_android_ffi.so") }
    val buildScript = rootProject.file("tools/build_meow_ffi.py")
    val ndkRoot = androidComponents.sdkComponents.ndkDirectory
    val python = providers.environmentVariable("PYTHON").orElse(
        if (System.getProperty("os.name").startsWith("Windows", true)) "python" else "python3"
    )
    // Optional existing clone, read as verified Git objects by the native builder.
    val meowSource = providers.environmentVariable("MEOW_ANDROID_SOURCE")
    val buildOffline = gradle.startParameter.isOffline
    val meowReleaseProfile = providers.gradleProperty("cmfaRustReleaseProfile").orElse("thin-lto-strip").get()
    require(meowReleaseProfile in setOf("original", "thin-lto-strip", "opt-size", "thin-lto-strip-s", "thin-lto-strip-z")) {
        "cmfaRustReleaseProfile must be a supported profile"
    }
    require(meowReleaseProfile !in setOf("thin-lto-strip-s", "thin-lto-strip-z") ||
            (pureRust && !geoSeedExperiment && !rootProject.file("signing.properties").exists())) {
        "size-opt profiles are unsigned pure Rust raw-Geo experiments only"
    }
    val buildMeow = tasks.register<Exec>("buildMeowArm64") {
        inputs.files(buildScript, rootProject.file("tools/prepare_meow_ffi.py"))
        inputs.property("meowReleaseProfile", meowReleaseProfile)
        inputs.property("pureRust", pureRust)
        inputs.property("geoSeedExperiment", geoSeedExperiment)
        if (geoSeedExperiment) inputs.file(rootProject.file("tools/prepare_geo_seed.py"))
        if (pureRust) {
            inputs.file(rootProject.file("tools/prepare_pure_profile.py"))
            for (part in listOf("import", "stage")) {
                inputs.files(rootProject.fileTree("platform/rust-profile-$part") { include("Cargo.toml", "src/**") })
            }
        }
        inputs.files(fileTree("src/rust") { exclude("**/__pycache__/**") })
        inputs.file(ndkRoot.map { it.file("source.properties") })
        outputs.file(meowLibrary)
        executable(python.get())
        workingDir(rootProject.projectDir)
        doFirst {
            val arguments = mutableListOf(buildScript.absolutePath,
                "--cache", rootProject.file("build-rust/native-cache").absolutePath,
                "--ndk", ndkRoot.get().asFile.absolutePath, "--output", meowLibrary.get().asFile.absolutePath,
                "--release-profile", meowReleaseProfile)
            meowSource.orNull?.let { arguments.addAll(listOf("--source", it)) }
            if (pureRust) arguments.add("--pure-profile")
            if (geoSeedExperiment) arguments.add("--geo-seed-experiment")
            if (buildOffline) arguments.add("--offline")
            setArgs(arguments)
        }
    }
    val noticeAssets = layout.buildDirectory.dir("generated/meow/assets")
    val notices = tasks.register<Sync>("stageMeowNotices") {
        from(file("src/rust")) { include("LICENSE.meow-*"); into("licenses") }
        into(noticeAssets)
    }
    android.sourceSets.getByName("main").apply {
        jniLibs.srcDir(jniRoot)
        assets.srcDir(noticeAssets)
    }
    tasks.named("preBuild") { dependsOn(buildMeow, notices) }
}
