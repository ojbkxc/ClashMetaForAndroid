package com.github.kr328.clash.core.rust

import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class RustGeoRuntimeHomeTest {
    @get:Rule val folder = TemporaryFolder()

    @Test fun historicalLowercaseSeedUsesCanonicalMeowHome() {
        val root = folder.root
        val seed = root.resolve("clash").apply { mkdir() }
        seed.resolve("country.mmdb").writeBytes(byteArrayOf(1, 2, 3))
        seed.resolve("geosite.dat").writeBytes(byteArrayOf(4, 5))
        val home = root.resolve("rust-validation/meow")
        RustGeoRuntimeHome.prepare(seed, home)
        assertArrayEquals(byteArrayOf(1, 2, 3), home.resolve("Country.mmdb").readBytes())
        assertArrayEquals(byteArrayOf(4, 5), home.resolve("geosite.dat").readBytes())
        assertFalse(home.resolve("country.mmdb").exists())
        assertTrue(seed.resolve("country.mmdb").isFile)
        RustGeoRuntimeHome.verify(home)
    }

    @Test fun dedicatedRustAliasWinsWithoutModifyingGoAlias() {
        val seed = folder.newFolder("clash")
        val go = seed.resolve("Country.mmdb").apply { writeBytes(byteArrayOf(1)) }
        seed.resolve("RustCountry.mmdb").writeBytes(byteArrayOf(2, 3))
        val home = folder.root.resolve("rust-validation/meow")
        RustGeoRuntimeHome.prepare(seed, home)
        assertArrayEquals(byteArrayOf(2, 3), home.resolve("Country.mmdb").readBytes())
        assertArrayEquals(byteArrayOf(1), go.readBytes())
    }

    @Test fun changedSeedIsCopiedIntoValidationAndRuntimeHomes() {
        val seed = folder.newFolder("clash")
        val old = seed.resolve("Country.mmdb").apply { writeBytes(byteArrayOf(1)) }
        val validation = folder.root.resolve("rust-validation/meow")
        val runtime = folder.root.resolve("rust-runtime/profile/meow")
        RustGeoRuntimeHome.prepare(seed, validation)
        old.writeBytes(byteArrayOf(2, 3))
        RustGeoRuntimeHome.prepare(seed, validation)
        RustGeoRuntimeHome.prepare(seed, runtime)
        assertArrayEquals(byteArrayOf(2, 3), validation.resolve("Country.mmdb").readBytes())
        assertArrayEquals(byteArrayOf(2, 3), runtime.resolve("Country.mmdb").readBytes())
    }

    @Test fun absentOrEmptySeedFailsClosedWithoutRemovingOldRuntime() {
        val seed = folder.newFolder("clash")
        val home = folder.newFolder("meow")
        val target = home.resolve("Country.mmdb").apply { writeBytes(byteArrayOf(9)) }
        val absent = assertThrows(RustGeoUnavailable::class.java) { RustGeoRuntimeHome.prepare(seed, home) }
        assertEquals("subscription:rust:geo", absent.message)
        seed.resolve("Country.mmdb").writeBytes(byteArrayOf())
        assertThrows(RustGeoUnavailable::class.java) { RustGeoRuntimeHome.prepare(seed, home) }
        assertArrayEquals(byteArrayOf(9), target.readBytes())
    }

    @Test fun wrongBasenameAndFailedRenameNeverReportSuccess() {
        val seed = folder.newFolder("clash")
        seed.resolve("Country.mmdb").writeBytes(byteArrayOf(1, 2))
        assertThrows(RustGeoUnavailable::class.java) { RustGeoRuntimeHome.prepare(seed, folder.root.resolve("wrong")) }
        val home = folder.newFolder("meow")
        home.resolve("Country.mmdb").apply { mkdir(); resolve("occupied").writeText("fixture") }
        assertThrows(RustGeoUnavailable::class.java) { RustGeoRuntimeHome.prepare(seed, home) }
        assertTrue(home.resolve("Country.mmdb/occupied").isFile)
        assertFalse(home.listFiles()!!.any { it.name.endsWith(".part") })
    }

    @Test fun activeVerificationIsReadOnlyAndRejectsMissingCountry() {
        val home = folder.newFolder("meow")
        assertThrows(RustGeoUnavailable::class.java) { RustGeoRuntimeHome.verify(home) }
        val file = home.resolve("Country.mmdb").apply { writeBytes(byteArrayOf(6, 7, 8)) }
        val modified = file.lastModified()
        RustGeoRuntimeHome.verify(home)
        assertArrayEquals(byteArrayOf(6, 7, 8), file.readBytes())
        assertEquals(modified, file.lastModified())
    }
}
