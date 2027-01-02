package com.github.kr328.clash.service

import java.io.File
import java.io.IOException
import java.io.InputStream
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class GeoSeedExperimentTest {
    @get:Rule val folder = TemporaryFolder()
    private val dir get() = File(folder.root, "clash")
    private val entries get() = GeoSeedManifest.entries.toTypedArray()
    private val hash = "a".repeat(64)
    private val manifest get() =
        "{\"codec\":\"zstd\",\"files\":{\"country.mmdb\":{\"encoded_bytes\":10,\"encoded_sha256\":\"$hash\",\"raw_bytes\":4,\"raw_sha256\":\"$hash\"}," +
        "\"geosite.dat\":{\"encoded_bytes\":12,\"encoded_sha256\":\"$hash\",\"raw_bytes\":4,\"raw_sha256\":\"$hash\"}},\"schema_version\":1}"

    @Test fun canonicalManifestExactlyTwoFixedFilesAndOptionalLf() {
        for (text in listOf(manifest, "$manifest\n")) {
            val parsed = GeoSeedManifest.parse(text.byteInputStream())
            assertEquals(setOf("country.mmdb", "geosite.dat"), parsed.keys)
            assertEquals(GeoSeedSpec(10, hash, 4, hash), parsed.getValue("country.mmdb"))
        }
        val invalid = listOf(
            "{}", "$manifest\n\n", manifest + " ", " $manifest",
            manifest.replace("\"schema_version\":1", "\"schema_version\":1,\"schema_version\":1"),
            manifest.replace("\"encoded_bytes\":10", "\"encoded_bytes\":10,\"encoded_bytes\":10"),
            manifest.replace("\"raw_bytes\":4", "\"raw_bytes\":\"4\""),
            manifest.replace("\"raw_bytes\":4", "\"raw_bytes\":0"),
            manifest.replace("\"raw_bytes\":4", "\"raw_bytes\":33554433"),
            manifest.replace("\"raw_bytes\":4", "\"raw_bytes\":04"),
            manifest.replace("\"encoded_bytes\":10", "\"encoded_bytes\":3"),
            manifest.replace(hash, "0".repeat(64)),
            manifest.replace(hash, "A".repeat(64)),
            manifest.replace("country.mmdb", "../country.mmdb"),
            manifest.replace("\"schema_version\":1", "\"schema_version\":2"),
            manifest.replace("\"codec\":\"zstd\"", "\"codec\":\"gzip\""),
            manifest.replace("\"schema_version\":1", "\"schema_version\":1,\"extra\":0"),
            "x".repeat(4097),
            "{".repeat(1000) + "}".repeat(1000),
            "[".repeat(1000) + "]".repeat(1000),
            manifest.replace("codec", "co\\u0064ec"),
        )
        invalid.forEach { bad ->
            assertThrows(IOException::class.java) { GeoSeedManifest.parse(bad.byteInputStream()) }
        }
    }

    @Test fun emptyExperimentalInventoryUsesRawBaselineOnly() {
        val seed = GeoSeedExperiment(
            listEntries = { emptyArray() },
            openManifest = { error("baseline has no manifest") },
            openRaw = { it.byteInputStream() },
            decode = { _, _, _ -> error("baseline must not invoke decoder") },
        )
        GeoDatabaseFiles.prepareRustWithWriter(dir, seed::write)
        assertEquals("country.mmdb", dir.resolve("Country.mmdb").readText())
        assertEquals("geosite.dat", dir.resolve("geosite.dat").readText())
    }

    @Test fun validInventoryUsesOnlyDecoderAndKeepsImportedAliases() {
        assertTrue(dir.mkdirs())
        dir.resolve("Country.mmdb").writeText("custom")
        val seed = GeoSeedExperiment(
            listEntries = { entries },
            openManifest = { manifest.byteInputStream() },
            openRaw = { error("compressed mode never uses raw fallback") },
            decode = { name, spec, out ->
                assertEquals("geosite.dat.zst", name)
                assertEquals(GeoSeedSpec(12, hash, 4, hash), spec)
                out.write("site".toByteArray())
            },
        )
        GeoDatabaseFiles.prepareRustWithWriter(dir, seed::write)
        assertEquals("custom", dir.resolve("Country.mmdb").readText())
        assertEquals("site", dir.resolve("geosite.dat").readText())
        assertFalse(dir.resolve("country.mmdb").exists())
        assertFalse(dir.resolve(".geo-install.pending").exists())
        val mustNotRead = GeoSeedExperiment(
            listEntries = { error("existing nonempty databases never inspect any assets") },
            openManifest = { error("existing seed") },
            openRaw = { error("existing seed") },
            decode = { _, _, _ -> error("existing seed") },
        )
        GeoDatabaseFiles.prepareRustWithWriter(dir, mustNotRead::write)
    }

    @Test fun partialInventoryAndManifestNeverFallbackOrDeleteOldData() {
        assertTrue(dir.mkdirs())
        dir.resolve("Country.mmdb").writeText("custom")
        dir.resolve("GeoSite.dat").createNewFile()
        val partialLists = listOf(arrayOf("manifest.json"), arrayOf("geosite.dat.zst"),
            entries + "extra.zst", entries + "manifest.json")
        partialLists.forEach { list ->
            val seed = GeoSeedExperiment(
                listEntries = { list },
                openManifest = { error("incomplete inventory must reject before parse") },
                openRaw = { error("never fall back") },
                decode = { _, _, _ -> error("never decode") },
            )
            assertThrows(IOException::class.java) { GeoDatabaseFiles.prepareRustWithWriter(dir, seed::write) }
            assertEquals("custom", dir.resolve("Country.mmdb").readText())
            assertEquals(0L, dir.resolve("GeoSite.dat").length())
            assertFalse(dir.resolve(".geo-install.pending").exists())
        }
        val seed = GeoSeedExperiment(
            listEntries = { entries },
            openManifest = { "{}".byteInputStream() },
            openRaw = { error("malformed manifest never fall back") },
            decode = { _, _, _ -> error("never decode") },
        )
        assertThrows(IOException::class.java) { GeoDatabaseFiles.prepareRustWithWriter(dir, seed::write) }
        assertEquals(0L, dir.resolve("GeoSite.dat").length())
        assertFalse(dir.resolve(".geo-install.pending").exists())
    }

    @Test fun lateFailurePartialReceiptOrReadErrorDoesNotInstallAndRetryWorks() {
        assertTrue(dir.mkdirs())
        dir.resolve("Country.mmdb").writeText("custom")
        val site = dir.resolve("GeoSite.dat")
        site.createNewFile()
        for (mode in listOf("late", "partial", "read")) {
            val seed = GeoSeedExperiment(
                listEntries = { entries },
                openManifest = {
                    if (mode == "read") object : InputStream() {
                        override fun read(): Int = throw IOException("fixture I/O")
                    } else manifest.byteInputStream()
                },
                openRaw = { error("never fall back") },
                decode = { _, _, out ->
                    if (mode == "late") {
                        out.write("site".toByteArray())
                        throw IOException("late decoder confirmation failure")
                    } else out.write(1)
                },
            )
            assertThrows(IOException::class.java) { GeoDatabaseFiles.prepareRustWithWriter(dir, seed::write) }
            assertEquals(0L, site.length())
            assertFalse(dir.resolve(".geo-install.pending").exists())
        }
        val retry = GeoSeedExperiment(
            listEntries = { entries },
            openManifest = { manifest.byteInputStream() },
            openRaw = { error("compressed mode") },
            decode = { _, _, out -> out.write("site".toByteArray()) },
        )
        GeoDatabaseFiles.prepareRustWithWriter(dir, retry::write)
        assertEquals("site", site.readText())
        assertEquals("custom", dir.resolve("Country.mmdb").readText())
        assertFalse(dir.resolve(".geo-install.pending").exists())
    }
}
