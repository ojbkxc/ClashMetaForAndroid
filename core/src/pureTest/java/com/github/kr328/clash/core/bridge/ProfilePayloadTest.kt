package com.github.kr328.clash.core.bridge

import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.Job
import okhttp3.HttpUrl.Companion.toHttpUrl
import org.junit.Assert.*
import org.junit.Test
import java.io.ByteArrayInputStream
import java.io.InputStream

class ProfilePayloadTest {
    @Test fun cancelledTransfersAbortOnlyTheCurrentCallAndNeverReportNetworkFailure() {
        val owner = Job()
        var aborts = 0
        assertEquals(123, ProfilePayload.cancellable(owner, { aborts++ }) { 123 })
        assertFalse(owner.children.any())
        assertThrows(CancellationException::class.java) {
            ProfilePayload.cancellable(owner, { aborts++ }) {
                owner.cancel()
                throw java.io.IOException("aborted")
            }
        }
        assertEquals(1, aborts)
        assertFalse(owner.children.any())
        var started = false
        assertThrows(CancellationException::class.java) {
            ProfilePayload.cancellable(owner, {}) { started = true }
        }
        assertFalse(started)
    }

    @Test fun externalProvidersRefreshEvenWithAnOldPrimaryStaged() {
        for (hasFile in listOf(true, false)) {
            assertEquals(ProfilePayload.Source.Content, ProfilePayload.source(true, hasFile, "content"))
            assertEquals(ProfilePayload.Source.Https, ProfilePayload.source(true, hasFile, "https"))
            for (scheme in listOf("file", "http", "data", null)) {
                assertNull(ProfilePayload.source(true, hasFile, scheme))
            }
        }
        assertEquals(ProfilePayload.Source.Staged, ProfilePayload.source(false, true, null))
        assertEquals(ProfilePayload.Source.Content, ProfilePayload.source(false, false, "content"))
        assertNull(ProfilePayload.source(false, false, "file"))
    }

    @Test fun optionalMetadataCannotRejectAValidPrimary() {
        val headers = listOf(listOf("upload=1; download=2; total=3"), listOf("12"))
        val valid = ProfilePayload.metadata(headers) { encoded ->
            assertTrue(encoded.startsWith("[["))
            "[\"upload=1; download=2; total=3\",\"12\"]"
        }
        assertEquals(listOf("upload=1; download=2; total=3", "12"), valid)
        for (receipt in listOf(null, "", "{}", "[]", "[\"one\"]")) {
            assertEquals(listOf("", ""), ProfilePayload.metadata(headers) { receipt })
        }
        assertEquals(listOf("", ""), ProfilePayload.metadata(headers) { throw IllegalArgumentException() })
        assertThrows(CancellationException::class.java) {
            ProfilePayload.metadata(headers) { throw CancellationException() }
        }
    }

    @Test fun absentMetadataAllowsHeadButPresentInvalidMetadataOwnsGet() {
        assertNull(ProfilePayload.metadataOrAbsent(listOf(emptyList(), emptyList())) { error("absent headers") })
        assertEquals(listOf("", ""), ProfilePayload.metadataOrAbsent(listOf(listOf(""), emptyList())) { null })
        assertEquals(listOf("", ""), ProfilePayload.metadataOrAbsent(listOf(listOf("conflict", "other"), emptyList())) { null })
        assertEquals(listOf("upload=1; total=3", "12"),
            ProfilePayload.metadataOrAbsent(listOf(listOf("upload=1; total=3"), listOf("12"))) {
                "[\"upload=1; total=3\",\"12\"]"
            })
    }

    @Test fun completeResponsesOnly() {
        assertTrue(ProfilePayload.complete(200, false))
        assertFalse(ProfilePayload.complete(200, true))
        for (code in listOf(199, 201, 204, 205, 206, 302, 304, 400, 500)) {
            assertFalse(ProfilePayload.complete(code, false))
        }
    }

    @Test fun onlyCredentialFreeHttpsOnTheOriginalOrigin() {
        val origin = "https://example.invalid/sub".toHttpUrl()
        assertTrue(ProfilePayload.allowed(origin, origin))
        assertTrue(ProfilePayload.allowed(origin.resolve("/new/path")!!, origin))
        for (url in listOf("http://example.invalid/sub", "https://example.invalid:8443/",
            "https://cdn.example.invalid/", "https://user@example.invalid/sub",
            "https://example.invalid@other.invalid", "https://example.invalid/sub#fragment")) {
            assertFalse(ProfilePayload.allowed(url.toHttpUrl(), origin))
        }
    }

    @Test fun exactLengthOrBoundedDecodedStream() {
        val bytes = ByteArray(32769) { it.toByte() }
        for (len in listOf(-1L, bytes.size.toLong())) {
            assertArrayEquals(bytes, ProfilePayload.read(ByteArrayInputStream(bytes), len))
        }
        for (len in listOf(-2L, 0L, 1L, 32768L, 32770L, PureProfiles.MAX + 1L)) {
            assertThrows(IllegalArgumentException::class.java) { ProfilePayload.read(bytes.inputStream(), len) }
        }
        assertThrows(IllegalArgumentException::class.java) { ProfilePayload.read(byteArrayOf().inputStream(), -1) }
    }

    @Test fun readsAtMostOneExtraByteEvenFromAnInfiniteBody() {
        val stream = object : InputStream() {
            var consumed = 0
            override fun read(): Int = error("single byte read")
            override fun read(b: ByteArray, off: Int, len: Int): Int {
                consumed += len
                return len
            }
        }
        assertThrows(IllegalArgumentException::class.java) { ProfilePayload.read(stream, 8193) }
        assertEquals(8194, stream.consumed)
        stream.consumed = 0
        assertThrows(IllegalArgumentException::class.java) { ProfilePayload.read(stream, -1) }
        assertEquals(PureProfiles.MAX + 1, stream.consumed)
    }
}
