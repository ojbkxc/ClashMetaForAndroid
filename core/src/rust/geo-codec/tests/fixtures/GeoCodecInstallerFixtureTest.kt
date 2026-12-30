package com.github.kr328.clash.service

import java.io.File
import java.io.IOException
import java.io.InputStream
import java.security.MessageDigest
import java.util.concurrent.TimeUnit
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

/** Host subprocess only; the installer below is the actual unchanged production Kotlin class. */
class GeoCodecInstallerFixtureTest {
    @get:Rule val folder = TemporaryFolder()
    private val dir get() = File(folder.root, "clash")
    private val fixture get() = requireNotNull(System.getProperty("geo.codec.fixture"))

    private fun hash(bytes: ByteArray): String =
        MessageDigest.getInstance("SHA-256").digest(bytes).joinToString("") { "%02x".format(it) }

    private fun encode(raw: ByteArray): ByteArray {
        val proc = ProcessBuilder(fixture, "encode").redirectError(ProcessBuilder.Redirect.DISCARD).start()
        proc.outputStream.use { it.write(raw) }
        val output = proc.inputStream.use { it.readBytes() }
        check(proc.waitFor(10, TimeUnit.SECONDS) && proc.exitValue() == 0)
        return output
    }

    // The fixture consumes only short synthetic assets, no network. It
    // intentionally checks decoder completion *before* forwarding EOF.
    // A failed receipt can arrive after all decoded bytes were copied.
    private fun decoded(zip: ByteArray, raw: ByteArray, rawHash: String = hash(raw)): InputStream {
        val proc = ProcessBuilder(fixture, "decode", zip.size.toString(), hash(zip), raw.size.toString(), rawHash)
            .redirectError(ProcessBuilder.Redirect.DISCARD).start()
        proc.outputStream.use { it.write(zip) }
        return object : InputStream() {
            private fun verify(n: Int): Int {
                if (n < 0 && (!proc.waitFor(10, TimeUnit.SECONDS) || proc.exitValue() != 0)) {
                    throw IOException("geo:seed:decode")
                }
                return n
            }
            override fun read(): Int = verify(proc.inputStream.read())
            override fun read(b: ByteArray, off: Int, len: Int): Int = verify(proc.inputStream.read(b, off, len))
            override fun close() {
                proc.inputStream.close()
                if (proc.isAlive) {
                    proc.destroyForcibly()
                    proc.waitFor(10, TimeUnit.SECONDS)
                }
            }
        }
    }

    @Test fun exactRustDecodedSeedGoesThroughActualInstallerAndRepeatedSeedDoesNothing() {
        val ip = "synthetic IP table".repeat(50).toByteArray()
        val site = "synthetic site table".repeat(50).toByteArray()
        val zips = mapOf("geoip.metadb" to encode(ip), "geosite.dat" to encode(site))
        val raw = mapOf("geoip.metadb" to ip, "geosite.dat" to site)
        GeoDatabaseFiles.prepare(dir) { name -> decoded(zips.getValue(name), raw.getValue(name)) }
        assertArrayEquals(ip, dir.resolve("geoip.metadb").readBytes())
        assertArrayEquals(site, dir.resolve("geosite.dat").readBytes())
        GeoDatabaseFiles.prepare(dir) { error("nonempty database should not reopen seed") }
        assertFalse(dir.resolve(".geo-install.pending").exists())
    }

    @Test fun missingSeedCorruptReceiptRetainsOriginalEmptyTargetAndUserAlias() {
        assertTrue(dir.mkdirs())
        dir.resolve("Country.mmdb").writeText("user-selected")
        dir.resolve("GeoSite.dat").createNewFile()
        val raw = "synthetic site data".repeat(100).toByteArray()
        val zip = encode(raw)
        // Decoder may stream output but checksum epilogue or exact SHA fails.
        val broken = zip.copyOf(zip.size - 1)
        assertThrows(IOException::class.java) {
            GeoDatabaseFiles.prepare(dir) { name ->
                assertEquals("geosite.dat", name)
                decoded(broken, raw)
            }
        }
        assertEquals("user-selected", dir.resolve("Country.mmdb").readText())
        assertEquals(0L, dir.resolve("GeoSite.dat").length())
        assertFalse(dir.resolve(".geo-install.pending").exists())
        assertFalse(dir.resolve("geoip.metadb").exists())
        assertFalse(dir.resolve("geosite.dat").exists())
        GeoDatabaseFiles.prepare(dir) { name ->
            assertEquals("geosite.dat", name)
            decoded(zip, raw)
        }
        assertArrayEquals(raw, dir.resolve("GeoSite.dat").readBytes())
    }

    @Test fun lateDigestFailureDoesNotReplaceExistingActiveFile() {
        assertTrue(dir.mkdirs())
        val old = dir.resolve("Country.mmdb")
        old.writeText("last good")
        val raw = "synthetic normally valid output".repeat(128).toByteArray()
        val zip = encode(raw)
        // This drives the existing installer streaming operation. It is not
        // a proposal to decode real manual imports (those stay raw).
        assertThrows(IOException::class.java) {
            decoded(zip, raw, "1".repeat(64)).use { stream ->
                GeoDatabaseFiles.importFile(dir, "geoip.metadb", stream)
            }
        }
        assertEquals("last good", old.readText())
        assertFalse(dir.resolve("geoip.metadb").exists())
        assertFalse(dir.resolve(".geo-install.pending").exists())
    }
}
