package com.github.kr328.clash.util

import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder
import java.io.File
import java.util.zip.ZipEntry
import java.util.zip.ZipOutputStream

class ApkNativeLibrariesTest {
    @get:Rule
    val directory = TemporaryFolder()

    @Test
    fun checksBaseAndSplitArchives() {
        val base = apk("base.apk", "lib/arm64-v8a/libclash.so" to 1)
        val resources = apk("resources.apk", "resources.arsc" to 1)
        val arm64Split = apk("split.apk", "lib/arm64-v8a/libclash.so" to 1)
        val arm64 = listOf("arm64-v8a")

        assertTrue(apkContainsSupportedClashLibrary(listOf(base, resources), arm64))
        assertTrue(apkContainsSupportedClashLibrary(listOf(resources, arm64Split), arm64))
    }

    @Test
    fun ignoresUnsupportedAbisAndLookalikeNames() {
        val file = apk(
            "unsupported.apk",
            "lib/x86_64/libclash.so" to 1,
            "lib/arm64-v8a/libclash.so.disabled" to 1,
            "assets/lib/arm64-v8a/libclash.so" to 1,
        )

        assertFalse(apkContainsSupportedClashLibrary(listOf(file), listOf("arm64-v8a")))
    }

    @Test
    fun unavailableOrEmptyNativeLibrariesAreNotAccepted() {
        val missing = File(directory.root, "missing.apk")
        val empty = apk("empty.apk", "lib/arm64-v8a/libclash.so" to 0)

        assertFalse(apkContainsSupportedClashLibrary(listOf(missing, empty), listOf("arm64-v8a")))
        assertFalse(apkContainsSupportedClashLibrary(listOf(empty), emptyList()))
    }

    private fun apk(name: String, vararg entries: Pair<String, Int>): File =
        directory.newFile(name).also { file ->
            ZipOutputStream(file.outputStream()).use { zip ->
                entries.forEach { (entry, size) ->
                    zip.putNextEntry(ZipEntry(entry))
                    zip.write(ByteArray(size))
                    zip.closeEntry()
                }
            }
        }
}
