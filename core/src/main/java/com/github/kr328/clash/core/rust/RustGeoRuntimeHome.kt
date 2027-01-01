package com.github.kr328.clash.core.rust

import java.io.File

internal class RustGeoUnavailable : IllegalStateException("subscription:rust:geo")

/** Meow resolves XDG_CONFIG_HOME/meow, regardless of the basename passed to JNI. */
internal object RustGeoRuntimeHome {
    fun prepare(source: File, home: File) {
        try {
            check(home.name == "meow")
            check(home.isDirectory || home.mkdirs() || home.isDirectory)
            val country = listOf("RustCountry.mmdb", "Country.mmdb", "country.mmdb").map(source::resolve)
                .firstOrNull { it.isFile && it.length() > 0L } ?: throw RustGeoUnavailable()
            stage(country, home.resolve("Country.mmdb"))
            source.resolve("geosite.dat").takeIf { it.isFile && it.length() > 0L }
                ?.let { stage(it, home.resolve("geosite.dat")) }
            verify(home)
        } catch (_: Exception) { throw RustGeoUnavailable() }
    }

    fun verify(home: File) {
        if (home.name != "meow" || !home.resolve("Country.mmdb").let { it.isFile && it.length() > 0L })
            throw RustGeoUnavailable()
    }

    private fun stage(source: File, target: File) {
        val length = source.length()
        val modified = source.lastModified()
        check(length > 0L)
        if (target.isFile && target.length() == length && target.lastModified() == modified) return
        val temp = File.createTempFile(".${target.name}-", ".part", target.parentFile)
        try {
            val copied = source.inputStream().use { input -> temp.outputStream().use { input.copyTo(it) } }
            check(copied == length && temp.length() == length && source.length() == length && source.lastModified() == modified)
            check(temp.setLastModified(modified))
            check(temp.renameTo(target))
            check(target.isFile && target.length() == length)
        } finally { temp.delete() }
    }
}
