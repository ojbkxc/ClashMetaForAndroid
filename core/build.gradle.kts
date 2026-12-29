import android.databinding.tool.ext.capitalizeUS
import com.github.kr328.golang.GolangBuildTask
import com.github.kr328.golang.GolangPlugin

plugins {
    kotlin("android")
    id("com.android.library")
    id("kotlinx-serialization")
    id("golang-android")
}

val golangSource = file("src/main/golang/native")

golang {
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

dependencies {
    testImplementation("junit:junit:4.13.2")
    implementation(project(":common"))

    implementation(libs.androidx.core)
    implementation(libs.kotlin.coroutine)
    implementation(libs.kotlin.serialization.json)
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

// Mihomo remains a configuration helper in the Rust variant, not a fallback
// tunnel. Meow is never resolved, built or linked for the default Go build.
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
    require(meowReleaseProfile in setOf("original", "thin-lto-strip", "opt-size")) {
        "cmfaRustReleaseProfile must be original, thin-lto-strip or opt-size"
    }
    val buildMeow = tasks.register<Exec>("buildMeowArm64") {
        inputs.files(buildScript, rootProject.file("tools/prepare_meow_ffi.py"))
        inputs.property("meowReleaseProfile", meowReleaseProfile)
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
