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
