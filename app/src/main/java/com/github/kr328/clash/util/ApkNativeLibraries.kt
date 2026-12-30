package com.github.kr328.clash.util

import java.io.File
import java.util.zip.ZipFile

// Look up only exact ABI entries and close each archive, including on a short-circuit match.
internal fun apkContainsSupportedClashLibrary(sources: List<File>, supportedAbis: List<String>): Boolean =
    supportedAbis.isNotEmpty() && sources.any { source ->
        source.isFile && ZipFile(source).use { zip ->
            supportedAbis.any { abi ->
                zip.getEntry("lib/$abi/libclash.so")?.let { !it.isDirectory && it.size > 0 } == true
            }
        }
    }

// Scan all splits so a legacy helper in a second archive cannot pass the pure check.
internal fun apkContainsOnlyMeow(sources: List<File>, supportedAbis: List<String>): Boolean {
    if ("arm64-v8a" !in supportedAbis) return false
    var found = false
    for (source in sources) {
        if (!source.isFile) return false
        ZipFile(source).use { zip ->
            for (entry in zip.entries()) {
                if (entry.isDirectory || !entry.name.startsWith("lib/")) continue
                if (found || entry.name != "lib/arm64-v8a/libmeow_android_ffi.so" || entry.size <= 0) return false
                found = true
            }
        }
    }
    return found
}
