package com.github.kr328.clash.core.rust

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.io.File
import java.io.FileOutputStream
import java.nio.ByteBuffer

/**
 * Local Android preferences for Meow, not a new core or traffic transport.
 * Keep the exact existing private clash/override.json schema and path;
 * session preferences are only in this service process, as in the old
 * helper. No Go JNI call and no controller call for a persisted setting.
 */
internal class RustModeOverrideStore(
    private val file: File,
    private val replace: (File, File) -> Boolean = { staged, target -> staged.renameTo(target) },
) {
    private data class Stored(val exists: Boolean, val raw: String)
    private var session = EMPTY

    /** Display readback may retain an old Go-only JSON object. This does
     * not authorize applying it to Rust or dropping unknown fields. */
    @Synchronized
    fun read(persist: Boolean): String = if (persist) readPersisted().raw else session

    @Synchronized
    fun effectiveMode(): String {
        val persistentMode = checkedMode(readPersisted().raw)
        return checkedMode(session).ifEmpty { persistentMode }
    }

    /** Validate both old settings and the new candidate before any effect.
     * The actual Meow controller callback includes mode readback. A rejected
     * or uncertain controller write cannot change the stored session mode. */
    @Synchronized
    fun patch(persist: Boolean, raw: String, setLiveMode: (String) -> Unit) {
        val before = readPersisted()
        checkedMode(before.raw)
        checkedMode(session)
        val next = checkedMode(raw)
        if (persist) {
            writePersisted(raw, before)
        } else {
            if (next.isNotEmpty()) setLiveMode(next)
            session = raw
        }
    }

    @Synchronized
    fun clear(persist: Boolean) {
        if (!persist) {
            // Service startup/shutdown retires only the in-memory session.
            session = EMPTY
            return
        }
        val before = readPersisted()
        checkedMode(before.raw)
        checkedMode(session)
        if (!before.exists) return
        checkedStorage {
            check(readPersisted() == before && file.delete() && !file.exists())
        }
    }

    private fun readPersisted(): Stored = checkedStorage {
        val directory = requireNotNull(file.absoluteFile.parentFile)
        // Android may alias filesDir, but its private clash child must
        // never redirect a read, temporary write or deletion elsewhere.
        val root = requireNotNull(directory.parentFile).canonicalFile
        val parent = root.resolve(directory.name)
        check(directory.canonicalFile == parent)
        // Avoid turning a private mode preference read into a file traversal.
        check(file.canonicalFile == parent.resolve(file.name))
        if (!file.exists()) return@checkedStorage Stored(false, EMPTY)
        val size = file.length()
        check(file.isFile && size in 0..MAX_BYTES.toLong())
        // Bounded even if an unexpected writer replaces/grows the file
        // between stat and open; do not keep legacy secret-bearing bytes.
        val bytes = ByteArray(size.toInt() + 1)
        val raw = try {
            val count = file.inputStream().use { input ->
                var pos = 0
                while (pos < bytes.size) {
                    val count = input.read(bytes, pos, bytes.size - pos)
                    if (count < 0) break
                    check(count > 0)
                    pos += count
                }
                pos
            }
            check(count.toLong() == size)
            Charsets.UTF_8.newDecoder().decode(ByteBuffer.wrap(bytes, 0, count)).toString()
        } finally {
            bytes.fill(0)
        }
        check(Json.parseToJsonElement(raw) is JsonObject)
        Stored(true, raw)
    }

    private fun writePersisted(raw: String, before: Stored) = checkedStorage {
        val parent = requireNotNull(file.absoluteFile.parentFile)
        check((parent.isDirectory || parent.mkdirs()) && parent.isDirectory)
        check(readPersisted() == before)
        val tmp = File.createTempFile(".override-", ".tmp", parent)
        try {
            FileOutputStream(tmp).use { stream ->
                stream.write(raw.toByteArray(Charsets.UTF_8))
                stream.fd.sync()
            }
            // Same-directory POSIX rename, just like the prior Go writer.
            // Failure before rename leaves the existing file byte-for-byte.
            check(readPersisted() == before && replace(tmp, file))
            check(readPersisted() == Stored(true, raw))
        } finally {
            tmp.delete()
        }
    }

    private inline fun <T> checkedStorage(block: () -> T): T = try {
        block()
    } catch (_: Exception) {
        // Never send contents, unreviewed exception text or private paths to UI/logs.
        throw IllegalStateException("Rust 版无法验证或保存覆写设置")
    }

    companion object {
        private const val EMPTY = "{}"
        private const val MAX_BYTES = 65536

        fun checkedMode(raw: String): String {
            require(raw.length <= MAX_BYTES && raw.toByteArray(Charsets.UTF_8).size <= MAX_BYTES &&
                ',' !in raw) { "Rust 版暂不支持当前覆写；原设置未修改" }
            // A mode-only object cannot have a comma; refuse ambiguous
            // duplicate mode keys rather than silently accepting the last.
            val obj = runCatching { Json.parseToJsonElement(raw) as? JsonObject }.getOrNull()
            require(obj != null && obj.keys.all { it == "mode" }) { "Rust 版暂不支持当前覆写；原设置未修改" }
            if ("mode" !in obj) return ""
            val mode = (obj["mode"] as? JsonPrimitive)?.takeIf { it.isString }?.content
            require(mode == "rule" || mode == "global") { "Rust 版暂不支持此模式" }
            return mode!!
        }
    }
}
