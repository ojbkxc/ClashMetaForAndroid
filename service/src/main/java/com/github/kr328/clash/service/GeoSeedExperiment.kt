package com.github.kr328.clash.service

import kotlinx.serialization.json.Json
import kotlinx.serialization.json.JsonObject
import kotlinx.serialization.json.JsonPrimitive
import java.io.FileOutputStream
import java.io.IOException
import java.io.InputStream

/** Exact packaged-only experimental manifest. No dynamic URLs, arbitrary
 * filenames, or user database metadata can enter this parser. */
internal data class GeoSeedSpec(
    val encodedBytes: Long, val encodedSha: String,
    val rawBytes: Long, val rawSha: String,
)

internal object GeoSeedManifest {
    const val ROOT = "geo-seed-experiment"
    const val NAME = "manifest.json"
    private const val MAX_MANIFEST = 4096
    private const val MAX_ASSET = 32L * 1024 * 1024
    private val names = listOf("country.mmdb", "geosite.dat")
    val entries = (names.map { "$it.zst" } + NAME).toSet()

    private fun invalid(): Nothing = throw IOException("geo:seed:manifest")

    fun parse(input: InputStream): Map<String, GeoSeedSpec> {
        val bytes = ByteArray(MAX_MANIFEST + 1)
        var count = 0
        while (count < bytes.size) {
            val n = input.read(bytes, count, bytes.size - count)
            if (n < 0) break
            if (n == 0 || n > bytes.size - count) invalid()
            count += n
        }
        if (count == 0 || count > MAX_MANIFEST || (0 until count).any {
            val b = bytes[it].toInt()
            b !in 0x20..0x7e && !(b == 10 && it == count - 1)
        }) invalid()
        val text = String(bytes, 0, count, Charsets.US_ASCII).removeSuffix("\n")
        // Canonical schema has only three nested objects, no arrays or
        // escapes. Bound structural depth before invoking a JSON parser.
        if ('[' in text || ']' in text || '\\' in text) invalid()
        var depth = 0
        for (c in text) {
            if (c == '{' && ++depth > 3) invalid()
            if (c == '}' && --depth < 0) invalid()
        }
        if (depth != 0) invalid()
        val top = try { Json.parseToJsonElement(text) as? JsonObject ?: invalid() }
            catch (_: Exception) { invalid() }
        if (top.keys != setOf("codec", "files", "schema_version") ||
            top["codec"] != JsonPrimitive("zstd") || top["schema_version"] != JsonPrimitive(1)) invalid()
        val files = top["files"] as? JsonObject ?: invalid()
        if (files.keys != names.toSet()) invalid()
        val spec = names.associateWith { name ->
            val node = files[name] as? JsonObject ?: invalid()
            if (node.keys != setOf("encoded_bytes", "encoded_sha256", "raw_bytes", "raw_sha256"))
                invalid()
            fun number(key: String, minimum: Long): Long {
                val v = node[key] as? JsonPrimitive ?: invalid()
                if (v.isString || v.content.isEmpty() || !v.content.all { it in '0'..'9' }) invalid()
                return v.content.toLongOrNull()?.takeIf { it in minimum..MAX_ASSET } ?: invalid()
            }
            fun hash(key: String): String {
                val v = node[key] as? JsonPrimitive ?: invalid()
                if (!v.isString || v.content.length != 64 ||
                    !v.content.all { it in '0'..'9' || it in 'a'..'f' } ||
                    v.content == "0".repeat(64)) invalid()
                return v.content
            }
            GeoSeedSpec(number("encoded_bytes", 4), hash("encoded_sha256"),
                number("raw_bytes", 1), hash("raw_sha256"))
        }
        // Build-generated compact sorted canonical JSON. Equality rejects
        // duplicate keys, alternate escaping, noncanonical numbers and
        // unreviewed fields even if a general JSON parser accepts them.
        val canonical = buildString {
            append("{\"codec\":\"zstd\",\"files\":{")
            names.forEachIndexed { index, name ->
                val v = spec.getValue(name)
                if (index != 0) append(',')
                append("\"$name\":{\"encoded_bytes\":${v.encodedBytes},\"encoded_sha256\":\"${v.encodedSha}\",")
                append("\"raw_bytes\":${v.rawBytes},\"raw_sha256\":\"${v.rawSha}\"}")
            }
            append("},\"schema_version\":1}")
        }
        if (text != canonical) invalid()
        return spec
    }
}

/** Both A/B cells compile the same opt-in decoder. Only the packaged asset
 * inventory differs. Empty directory = baseline raw; any experimental
 * entries must be exact, canonical, complete and never fall back to raw. */
internal class GeoSeedExperiment(
    private val listEntries: () -> Array<String>,
    private val openManifest: () -> InputStream,
    private val openRaw: (String) -> InputStream,
    private val decode: (String, GeoSeedSpec, FileOutputStream) -> Unit,
) {
    // Lazily inspected only if the existing installer needs a seed.
    private val manifest: Map<String, GeoSeedSpec>? by lazy {
        val entries = listEntries()
        if (entries.isEmpty()) null
        else {
            if (entries.size != GeoSeedManifest.entries.size ||
                entries.toSet() != GeoSeedManifest.entries) throw IOException("geo:seed:inventory")
            openManifest().use(GeoSeedManifest::parse)
        }
    }

    fun write(name: String, output: FileOutputStream) {
        val specs = manifest
        if (specs == null) {
            openRaw(name).use { input ->
                if (input.copyTo(output) == 0L) throw IOException("Empty geo database")
            }
            return
        }
        val spec = specs[name] ?: throw IOException("geo:seed:manifest")
        decode("$name.zst", spec, output)
        if (output.channel.size() != spec.rawBytes) throw IOException("geo:seed:decode")
    }
}
