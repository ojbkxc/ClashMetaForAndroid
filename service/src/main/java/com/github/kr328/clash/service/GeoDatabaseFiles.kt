package com.github.kr328.clash.service

import java.io.File
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream
import java.io.RandomAccessFile

/** The bundled data is an offline seed, not an update policy for user-imported databases. */
object GeoDatabaseFiles {
    // Match the names and first-in-lexical-order selection accepted by Mihomo's constant/path.go.
    private val bundled = mapOf(
        "geoip.metadb" to listOf("country.mmdb", "geoip.db", "geoip.metadb"),
        "geosite.dat" to listOf("geosite.dat"),
    )

    internal fun prepare(dir: File, openAsset: (String) -> InputStream) =
        prepareWithWriter(dir) { asset, output ->
            openAsset(asset).use { input -> copyRaw(input, output) }
        }

    /** One installer/lock/alias/rename path. Only the missing bundled seed
     * source-to-pending writer is replaceable by the experimental decoder.
     * It must not return until a definitive integrity receipt is verified. */
    private val rustBundled = mapOf(
        "country.mmdb" to ("Country.mmdb" to listOf("RustCountry.mmdb", "Country.mmdb", "country.mmdb")),
        "geosite.dat" to ("geosite.dat" to listOf("geosite.dat")),
    )

    internal fun prepareWithWriter(dir: File, writeAsset: (String, FileOutputStream) -> Unit) = locked(dir) {
        val files = dataFiles(dir)
        for ((asset, aliases) in bundled) {
            val target = files.firstOrNull { file -> aliases.any { file.name.equals(it, true) } }
                ?: dir.resolve(asset)
            if (target.isFile && target.length() > 0) continue
            replaceLocked(target) { output -> writeAsset(asset, output) }
        }
    }

    /** Rust/meow-rs reads Country.mmdb (MMDB country.iso_code) and cannot parse geoip.metadb. */
    internal fun prepareRust(dir: File, openAsset: (String) -> InputStream) =
        prepareRustWithWriter(dir) { asset, output ->
            openAsset(asset).use { input -> copyRaw(input, output) }
        }

    internal fun prepareRustWithWriter(dir: File, writeAsset: (String, FileOutputStream) -> Unit) = locked(dir) {
        val files = dataFiles(dir)
        for ((asset, spec) in rustBundled) {
            val (defaultName, aliases) = spec
            val existing = aliases.firstNotNullOfOrNull { alias ->
                files.firstOrNull { it.name == alias }
            } ?: files.firstOrNull { file -> aliases.any { file.name.equals(it, true) } }
            // Mihomo Meta-geoip0 does not contain Meow's country.iso_code
            // records, even if a previous import named it Country.mmdb.
            // Preserve the original byte-for-byte for Go and seed a separate
            // Rust-only file. Unknown/custom databases are left untouched.
            val target = if (asset == "country.mmdb" && existing != null && isMihomoMeta(existing)) {
                dir.resolve("RustCountry.mmdb")
            } else existing ?: dir.resolve(defaultName)
            if (target.isFile && target.length() > 0) {
                if (target.name == "RustCountry.mmdb" && isMihomoMeta(target))
                    throw IOException("Incompatible Rust country database")
                continue
            }
            replaceLocked(target) { output -> writeAsset(asset, output) }
        }
    }

    private fun isMihomoMeta(file: File): Boolean {
        if (!file.isFile || file.length() == 0L) return false
        // MaxMind metadata begins with a fixed marker and contains a typed
        // UTF-8 database_type. Read only the bounded tail, not the database.
        val tail = RandomAccessFile(file, "r").use { input ->
            ByteArray(minOf(input.length(), 128 * 1024L).toInt()).also {
                input.seek(input.length() - it.size)
                input.readFully(it)
            }
        }.toString(Charsets.ISO_8859_1)
        val marker = tail.lastIndexOf("\u00ab\u00cd\u00efMaxMind.com")
        return marker >= 0 && tail.indexOf("Mdatabase_typeKMeta-geoip0", marker) >= 0
    }

    /** The caller owns the source. A failed import never truncates the active database. */
    fun importFile(dir: File, name: String, source: InputStream) = locked(dir) {
        val (defaultName, aliases) = when (name) {
            "geoip.metadb", "geoip.db", "geoip.mmdb", "country.mmdb" ->
                "geoip.metadb" to bundled.getValue("geoip.metadb")
            "RustCountry.mmdb" -> name to listOf(name)
            "geosite.dat" -> "geosite.dat" to bundled.getValue("geosite.dat")
            "geoip.dat" -> name to listOf(name)
            "ASN.mmdb" -> name to listOf(name)
            else -> throw IOException("Unsupported geo database type")
        }
        // Replace the path the core will actually read, even if an older import used another case/name.
        val target = dataFiles(dir).firstOrNull { file -> aliases.any { file.name.equals(it, true) } }
            ?: dir.resolve(if (name == "geoip.mmdb") defaultName else name)
        replaceLocked(target, source)
    }

    private fun dataFiles(dir: File): List<File> =
        dir.listFiles()?.filterNot { it.isDirectory }?.sortedBy { it.name }
            ?: throw IOException("Could not read geo database directory")

    // A JVM lock handles competing coroutines; the file lock handles UI/service processes.
    @Synchronized
    private fun locked(dir: File, action: () -> Unit) {
        if (!dir.isDirectory && !dir.mkdirs() && !dir.isDirectory)
            throw IOException("Could not create geo database directory")
        RandomAccessFile(dir.resolve(".geo-install.lock"), "rw").use { handle ->
            val lock = handle.channel.lock()
            try {
                // A prior process may die during an import while both active
                // databases remain valid. Reclaim its staging file even when
                // no seed is needed, before any new writer can open the path.
                reclaimPending(dir)
                action()
            } finally { lock.release() }
        }
    }

    private fun pendingFile(dir: File) = dir.resolve(".geo-install.pending")

    private fun reclaimPending(dir: File) {
        val pending = pendingFile(dir)
        // Never recurse or delete an unexpected directory or special file.
        // File.delete unlinks the reserved path itself, not a linked target.
        if ((pending.exists() && !pending.isFile) ||
            (!pending.delete() && pending.exists()))
            throw IOException("Could not reclaim pending geo database")
    }

    private fun copyRaw(input: InputStream, output: FileOutputStream) {
        if (input.copyTo(output) == 0L) throw IOException("Empty geo database")
    }

    private fun replaceLocked(target: File, input: InputStream) =
        replaceLocked(target) { output -> copyRaw(input, output) }

    private fun replaceLocked(target: File, write: (FileOutputStream) -> Unit) {
        // The lock reclaimed interrupted staging before this action. Create
        // a new file exclusively rather than truncating an unexpected path.
        val tmp = pendingFile(target.parentFile ?: throw IOException("Missing geo database directory"))
        if (!tmp.createNewFile()) throw IOException("Could not create pending geo database")
        try {
            FileOutputStream(tmp).use { output ->
                write(output)
                if (output.channel.size() <= 0) throw IOException("Empty geo database")
                output.fd.sync()
            }
            if (!tmp.renameTo(target)) throw IOException("Could not install geo database")
        } finally {
            tmp.delete()
        }
    }
}
