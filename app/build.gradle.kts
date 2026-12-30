import java.io.IOException
import java.net.URI
import java.nio.file.Files
import java.nio.file.StandardCopyOption

plugins {
    kotlin("android")
    kotlin("kapt")
    id("com.android.application")
}

dependencies {
    compileOnly(project(":hideapi"))

    implementation(project(":core"))
    implementation(project(":service"))
    implementation(project(":design"))
    implementation(project(":common"))
    implementation(project(":v2board"))

    implementation(libs.kotlin.coroutine)
    implementation(libs.androidx.core)
    implementation("androidx.webkit:webkit:1.12.1")
    implementation(libs.androidx.activity)
    implementation(libs.androidx.fragment)
    implementation(libs.androidx.appcompat)
    implementation(libs.androidx.coordinator)
    implementation(libs.androidx.recyclerview)
    implementation(libs.google.material)
    testImplementation("junit:junit:4.13.2")
    testImplementation("com.google.zxing:core:3.5.3") // round-trip offline QR fixture

    implementation("com.squareup.okhttp3:okhttp:4.12.0")
}

tasks.getByName("clean", type = Delete::class) {
    delete(file("release"))
}

// Build-generated data belongs in build/, keeping clean away from source assets.
val geoAssets = layout.buildDirectory.dir("generated/geoAssets")
android.sourceSets.getByName("main").assets.srcDir(geoAssets)

val downloadGeoFiles by tasks.registering {
    val names = listOf("geoip.metadb", "geosite.dat")
    outputs.files(names.map { name -> geoAssets.map { it.file(name) } })
    doLast {
        val dir = geoAssets.get().asFile.apply { mkdirs() }
        for (name in names) {
            val output = dir.resolve(name)
            if (output.length() > 0) continue
            val url = URI("https://github.com/MetaCubeX/meta-rules-dat/releases/download/latest/$name").toURL()
            val temp = Files.createTempFile(dir.toPath(), name, ".part")
            try {
                for (attempt in 1..3) {
                    try {
                        val connection = url.openConnection().apply {
                            connectTimeout = 15000
                            readTimeout = 60000
                        }
                        val size = connection.getInputStream().use { input ->
                            Files.copy(input, temp, StandardCopyOption.REPLACE_EXISTING)
                        }
                        val expected = connection.contentLengthLong
                        if (size <= 0 || (expected > 0 && expected != size)) {
                            throw IOException("Incomplete download for $name")
                        }
                        Files.move(temp, output.toPath(), StandardCopyOption.REPLACE_EXISTING)
                        break
                    } catch (error: IOException) {
                        if (attempt == 3) throw error
                        Thread.sleep(1000L * attempt)
                    }
                }
            } finally {
                Files.deleteIfExists(temp)
            }
        }
    }
}

// Assets must exist before merging, even for clean parallel builds.
// Strict pure Rust profiles do not support Mihomo GeoIP or GeoSite rules.
if (providers.gradleProperty("cmfaRustNoGo").orNull != "true") {
    tasks.named("preBuild") { dependsOn(downloadGeoFiles) }
}
