package com.github.kr328.clash

import com.github.kr328.clash.log.CoreDiagnosticExport
import com.github.kr328.clash.log.CoreLogPrivacy
import com.github.kr328.clash.log.DiagnosticReportFiles
import com.github.kr328.clash.log.LogcatReader
import com.github.kr328.clash.design.model.LogFile
import java.io.File
import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Test

class DiagnosticReportFileTest {
    @Test fun reportFilesStayPrivateUntilCompleteAndClearInvalidatesStagedCopies() {
        val cache = Files.createTempDirectory("diag-file").toFile()
        try {
            val first = DiagnosticReportFiles.prepare(cache, 200036)
            assertFalse(first.file.exists())
            assertFalse(cache.resolve("diagnostic-exports").exists())
            assertTrue(runCatching { DiagnosticReportFiles.publishForShare(cache, first) }.isFailure)
            first.file.writeText("first completed report\n# End of retained application diagnostics\n")
            val share1 = DiagnosticReportFiles.publishForShare(cache, first)
            first.close()
            val second = DiagnosticReportFiles.prepare(cache, 200036)
            second.file.writeText("second report\n# End of retained application diagnostics\n")
            val share2 = DiagnosticReportFiles.publishForShare(cache, second)
            second.close()
            assertNotEquals(share1, share2)
            assertTrue(share1.readText().startsWith("first completed report"))
            assertEquals(cache.resolve("diagnostic-exports"), share2.parentFile)
            assertTrue(share2.name.matches(Regex("clash-diagnostics-200036-\\d+-[a-f0-9]{8}\\.txt")))
            val unrelated = cache.resolve("unrelated.txt").apply { writeText("not ours") }
            val stale = DiagnosticReportFiles.prepare(cache, 200036)
            stale.file.writeText("old snapshot")
            assertTrue(DiagnosticReportFiles.clear(cache))
            assertFalse(share1.exists())
            assertFalse(share2.exists())
            assertTrue(unrelated.exists())
            assertTrue(runCatching { DiagnosticReportFiles.publishForShare(cache, stale) }.isFailure)
            stale.close()
        } finally { cache.deleteRecursively() }
    }

    @Test fun coverageMarksTornTailAndRetainsOnlyCompleteRows() {
        val directory = Files.createTempDirectory("diag-coverage").toFile()
        try {
            val legacy = directory.resolve("clash-1000.log").apply { writeText("1001:Info:legacy complete\n") }
            val recent = directory.resolve("clash-capture-2000-0.log").apply { writeText("2001:Info:recent complete\n2002:Info:broken") }
            val core = listOf(legacy, recent).map { requireNotNull(LogFile.parseFromFileName(it.name)) to it }
            val coverage = CoreDiagnosticExport.coverage(core)
            assertEquals(2, coverage.files)
            assertEquals(1, coverage.managed)
            assertEquals(1, coverage.incompleteTails)
            assertEquals(legacy.length() + recent.length(), coverage.bytes)
            assertEquals(listOf("legacy complete", "recent complete"),
                requireNotNull(CoreDiagnosticExport.orderedOrNull(core)).map { it.message.message })
        } finally { directory.deleteRecursively() }
    }

    @Test fun rawEndpointsAndDialNamesAreMaskedInLegacyExportButStructuredFieldsAreUnchanged() {
        val raw = "[TCP] dial Example Private Route (match DomainKeyword/example) 127.0.0.1:12345 --> target.example.org:443 error: failed to connect to [2001:db8::1234]:443 from 192.0.2.10:443 via 2001:db8::2222: read: connection reset by peer uuid 12345678-1234-1234-1234-1234567890ab https://private.example.org/key?token=private-key"
        val row = "[APP] NETDIAG v1 kind=health protocol=vless phase=website result=failed count=3 elapsed_ms=6169"
        val safe = CoreLogPrivacy.redact(raw)
        for (fragment in listOf("Example Private Route", "DomainKeyword/example", "127.0.0.1", "target.example.org", "2001:db8", "192.0.2.10", "12345678", "private.example.org", "private-key")) {
            assertFalse("Unexpected private material: $fragment", safe.contains(fragment))
        }
        assertTrue(safe.contains("read: connection reset by peer"))
        assertEquals(row, CoreLogPrivacy.redact(row))
        assertEquals(safe, CoreLogPrivacy.redact(safe))
        val file = Files.createTempFile("diag-raw", ".log").toFile()
        try {
            file.writeText("10:Warning:$raw\n20:Info:$row\n")
            val retained = mutableListOf<String>()
            LogcatReader(file).use { reader -> reader.forEachRetainedMessage { retained += it.message } }
            assertEquals(listOf(safe, row), retained)
        } finally { file.delete() }
    }

    @Test fun userShareUsesExactReadOnlyFileAndSaveFreezesReportBeforeOpeningPicker() {
        val repo = generateSequence(File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile && it.resolve("app/src/main/java").isDirectory }
        val activity = repo.resolve("app/src/main/java/com/github/kr328/clash/LogcatActivity.kt").readText()
        val action = activity.substringAfter("LogcatDesign.Request.Export, LogcatDesign.Request.ShareReport ->")
            .substringBefore("else -> Unit")
        assertTrue(action.indexOf("prepareDiagnosticReport()") in 0 until action.indexOf("ActivityResultContracts.CreateDocument"))
        assertTrue(action.contains("Intent.ACTION_SEND"))
        assertTrue(action.contains("Intent.EXTRA_STREAM, uri"))
        assertTrue(action.contains("Intent.FLAG_GRANT_READ_URI_PERMISSION"))
        assertFalse(action.contains("FLAG_GRANT_WRITE_URI_PERMISSION"))
        assertFalse(action.contains("Intent.EXTRA_TEXT"))
        assertTrue(action.contains("Intent.createChooser"))
        assertTrue(activity.contains("LogcatWriter.snapshotRetained(this@LogcatActivity, directory)"))
        val provider = repo.resolve("app/src/main/res/xml/diagnostic_file_paths.xml").readText()
        assertTrue(provider.contains("path=\"diagnostic-exports/\""))
        assertEquals(1, Regex("[a-z]+-path name=").findAll(provider).count())
        val manifest = repo.resolve("app/src/main/AndroidManifest.xml").readText().substringAfter("android:name=\".DiagnosticReportProvider\"")
            .substringBefore("</provider>")
        assertTrue(manifest.contains("android:exported=\"false\""))
        assertTrue(manifest.contains("android:grantUriPermissions=\"true\""))
    }
}
