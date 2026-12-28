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
        }
    }
}

dependencies {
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