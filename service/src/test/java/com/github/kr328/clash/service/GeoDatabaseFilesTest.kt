package com.github.kr328.clash.service

import java.io.File
import java.io.IOException
import java.io.InputStream
import java.io.RandomAccessFile
import java.nio.file.Files
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicInteger
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class GeoDatabaseFilesTest {
    @get:Rule val folder = TemporaryFolder()
    private val dir get() = File(folder.root, "clash")
    private fun prepare() = GeoDatabaseFiles.prepare(dir) { it.byteInputStream() }

    @Test fun coldServiceAndRepeatedStartsAreOfflineAndIdempotent() {
        prepare()
        assertEquals("geoip.metadb", dir.resolve("geoip.metadb").readText())
        assertEquals("geosite.dat", dir.resolve("geosite.dat").readText())
        GeoDatabaseFiles.prepare(dir) { error("existing data must not reopen APK assets") }
    }

    @Test fun manualDatabasesAndMihomoCaseAliasesSurviveAnUpgrade() {
        dir.mkdirs()
        dir.resolve("Country.mmdb").writeText("custom ip")
        dir.resolve("GeoSite.dat").writeText("custom site")
        GeoDatabaseFiles.prepare(dir) { error("must preserve imported databases") }
        assertFalse(dir.resolve("geoip.metadb").exists())
        assertFalse(dir.resolve("geosite.dat").exists())
        assertEquals("custom ip", dir.resolve("Country.mmdb").readText())
        assertEquals("custom site", dir.resolve("GeoSite.dat").readText())
    }

    @Test fun importingUsesTheActiveAliasInsteadOfAnIgnoredDuplicate() {
        dir.mkdirs()
        dir.resolve("GeoSite.dat").writeText("before")
        dir.resolve("Country.mmdb").writeText("before")
        GeoDatabaseFiles.importFile(dir, "geosite.dat", "site".byteInputStream())
        GeoDatabaseFiles.importFile(dir, "geoip.mmdb", "ip".byteInputStream())
        assertEquals("site", dir.resolve("GeoSite.dat").readText())
        assertEquals("ip", dir.resolve("Country.mmdb").readText())
        assertFalse(dir.resolve("geosite.dat").exists())
        assertFalse(dir.resolve("geoip.mmdb").exists())
        assertThrows(IOException::class.java) { GeoDatabaseFiles.importFile(dir, "geosite.db", "unused".byteInputStream()) }
        assertFalse(dir.resolve("geosite.db").exists())
    }

    @Test fun failedOrEmptyImportPreservesOldFileAndRetryRepairsMissingSeed() {
        dir.mkdirs()
        dir.resolve("geoip.metadb").writeText("custom")
        val interrupted = object : InputStream() {
            var first = true
            override fun read(): Int { if (first) { first = false; return 4 }; throw IOException("interrupted") }
        }
        for (source in listOf(interrupted, byteArrayOf().inputStream())) {
            assertThrows(IOException::class.java) { GeoDatabaseFiles.importFile(dir, "geoip.metadb", source) }
            assertEquals("custom", dir.resolve("geoip.metadb").readText())
            assertFalse(dir.resolve(".geo-install.pending").exists())
        }
        dir.resolve("geosite.dat").createNewFile()
        assertThrows(IOException::class.java) { GeoDatabaseFiles.prepare(dir) { throw IOException("asset read failed") } }
        prepare()
        assertEquals("geosite.dat", dir.resolve("geosite.dat").readText())
    }

    @Test fun completedDatabasesReclaimPendingAfterInterruptedImportWithoutReopeningAssets() {
        prepare()
        val pending = dir.resolve(".geo-install.pending")
        // Simulate process death during a large manual import. Sparse fixture
        // exercises the lifecycle without allocating a large byte array.
        RandomAccessFile(pending, "rw").use { it.setLength(64L * 1024 * 1024) }
        GeoDatabaseFiles.prepare(dir) { error("valid existing databases must not reopen assets") }
        assertFalse(pending.exists())
        assertEquals("geoip.metadb", dir.resolve("geoip.metadb").readText())
        assertEquals("geosite.dat", dir.resolve("geosite.dat").readText())
    }

    @Test fun stalePendingLinkIsNotFollowedIntoActiveDatabase() {
        assertTrue(dir.mkdirs())
        val active = dir.resolve("Country.mmdb").apply { writeText("user database") }
        val pending = dir.resolve(".geo-install.pending")
        try {
            Files.createSymbolicLink(pending.toPath(), active.toPath())
        } catch (_: UnsupportedOperationException) {
            org.junit.Assume.assumeTrue("symbolic link support required", false)
        } catch (_: IOException) {
            org.junit.Assume.assumeTrue("symbolic link support required", false)
        }
        GeoDatabaseFiles.prepare(dir) { name ->
            assertEquals("geosite.dat", name)
            "site".byteInputStream()
        }
        assertEquals("user database", active.readText())
        assertEquals("site", dir.resolve("geosite.dat").readText())
        assertFalse(Files.isSymbolicLink(dir.resolve("geosite.dat").toPath()))
        assertFalse(Files.isSymbolicLink(pending.toPath()))
    }

    @Test fun unexpectedPendingDirectoryFailsClosedWithoutDeletingContents() {
        prepare()
        val pending = dir.resolve(".geo-install.pending")
        assertTrue(pending.mkdir())
        val marker = pending.resolve("unrelated").apply { writeText("keep") }
        assertThrows(IOException::class.java) {
            GeoDatabaseFiles.prepare(dir) { error("existing assets must not reopen") }
        }
        assertEquals("keep", marker.readText())
        assertEquals("geoip.metadb", dir.resolve("geoip.metadb").readText())
        assertEquals("geosite.dat", dir.resolve("geosite.dat").readText())
    }

    @Test fun secondSeedStorageFailureKeepsCompletedFirstSeedAndRetriesOnlyMissingFile() {
        assertThrows(IOException::class.java) {
            GeoDatabaseFiles.prepareWithWriter(dir) { name, output ->
                if (name == "geoip.metadb") output.write("ip".toByteArray())
                else {
                    output.write(1)
                    throw IOException("fixture: storage full")
                }
            }
        }
        assertEquals("ip", dir.resolve("geoip.metadb").readText())
        assertFalse(dir.resolve("geosite.dat").exists())
        assertFalse(dir.resolve(".geo-install.pending").exists())
        GeoDatabaseFiles.prepareWithWriter(dir) { name, output ->
            assertEquals("geosite.dat", name)
            output.write("site".toByteArray())
        }
        assertEquals("ip", dir.resolve("geoip.metadb").readText())
        assertEquals("site", dir.resolve("geosite.dat").readText())
        assertFalse(dir.resolve(".geo-install.pending").exists())
    }

    @Test fun simultaneousPreparationAndManualImportNeverDuplicateOrClobberUserData() {
        val pool = Executors.newFixedThreadPool(5)
        val start = CountDownLatch(1)
        val seeds = AtomicInteger()
        try {
            val prepares = (1..4).map {
                pool.submit {
                    start.await()
                    GeoDatabaseFiles.prepare(dir) { name ->
                        seeds.incrementAndGet()
                        name.byteInputStream()
                    }
                }
            }
            val imported = pool.submit { start.await(); GeoDatabaseFiles.importFile(dir, "geoip.metadb", "custom".byteInputStream()) }
            start.countDown()
            (prepares + imported).forEach { it.get(5, TimeUnit.SECONDS) }
            assertTrue(seeds.get() in 1..2)
            assertEquals("custom", dir.resolve("geoip.metadb").readText())
            assertEquals("geosite.dat", dir.resolve("geosite.dat").readText())
        } finally { pool.shutdownNow() }
    }

    @Test fun rustSeedNeverReusesOrOverwritesAnAliasedGoMetadb() {
        dir.mkdirs()
        val authored = ("prefix\u00ab\u00cd\u00efMaxMind.comMdatabase_typeKMeta-geoip0")
            .toByteArray(Charsets.ISO_8859_1)
        dir.resolve("Country.mmdb").writeBytes(authored)
        GeoDatabaseFiles.prepareRust(dir) { name -> name.byteInputStream() }
        assertArrayEquals(authored, dir.resolve("Country.mmdb").readBytes())
        assertEquals("country.mmdb", dir.resolve("RustCountry.mmdb").readText())
        GeoDatabaseFiles.prepareRust(dir) { error("already seeded") }
        GeoDatabaseFiles.importFile(dir, "RustCountry.mmdb", "custom rust".byteInputStream())
        assertArrayEquals(authored, dir.resolve("Country.mmdb").readBytes())
        assertEquals("custom rust", dir.resolve("RustCountry.mmdb").readText())
    }

    @Test fun prepareRustExtractsCountryMmdbEvenIfMetadbExistsAndPreservesCustom() {
        dir.mkdirs()
        dir.resolve("geoip.metadb").writeText("legacy metadb")
        GeoDatabaseFiles.prepareRust(dir) { name -> name.byteInputStream() }
        assertEquals("country.mmdb", dir.resolve("Country.mmdb").readText())
        assertEquals("geosite.dat", dir.resolve("geosite.dat").readText())

        dir.resolve("Country.mmdb").writeText("custom mmdb")
        GeoDatabaseFiles.prepareRust(dir) { error("existing Country.mmdb and geosite.dat must not reopen") }
        assertEquals("custom mmdb", dir.resolve("Country.mmdb").readText())
    }
}
