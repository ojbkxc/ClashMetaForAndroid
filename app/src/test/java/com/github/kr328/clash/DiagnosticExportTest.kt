package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.log.LogcatReader
import com.github.kr328.clash.log.CoreDiagnosticExport
import com.github.kr328.clash.log.DiagnosticNetworkSummary
import com.github.kr328.clash.design.model.LogFile
import java.nio.file.Files
import org.junit.Assert.*
import org.junit.Test

class DiagnosticExportTest {
    @Test fun crashExportContainsTypeFramesAndCauseButNotSecretMessages() {
        val root = Files.createTempDirectory("diag-crash").toFile()
        try {
            D.init(root, false, 200025)
            val error = IllegalArgumentException("secret-account-data", IllegalStateException("another-secret"))
            error.stackTrace = arrayOf(StackTraceElement("com.example.Crash", "connect", "secret-path", 42))
            D.recordCrash(error)
            val detail = D.crashDetails().single()
            assertEquals(200025, detail.versionCode)
            assertTrue(detail.summary.contains("Exception: java.lang.IllegalArgumentException"))
            assertTrue(detail.summary.contains("Caused by: java.lang.IllegalStateException"))
            assertTrue(detail.summary.contains("com.example.Crash.connect:42"))
            assertFalse(detail.summary.contains("secret"))
        } finally {
            root.deleteRecursively()
        }
    }

    @Test fun exportReadsPastTimelineLimitAcrossRetainedJournalSegments() {
        val root = Files.createTempDirectory("diag-export").toFile()
        try {
            D.init(root, false)
            val directory = root.resolve("app-diagnostics").apply { mkdirs() }
            val parts = listOf("app.old", "app.current", "service.old", "service.current")
            parts.forEachIndexed { part, name ->
                directory.resolve(name).bufferedWriter().use { writer ->
                    repeat(1200) { offset ->
                        writer.appendLine(D.Entry((part * 1200 + offset).toLong(), D.Source.APP,
                            D.Level.INFO, D.Event.PROCESS_STARTED).line())
                    }
                }
            }
            val full = requireNotNull(D.readRetainedOrNull())
            assertEquals(4800, full.size)
            assertEquals(0L, full.first().time)
            assertEquals(4799L, full.last().time)
            assertEquals(4096, requireNotNull(D.snapshotOrNull()).size)
        } finally {
            root.deleteRecursively()
        }
    }

    @Test fun orderedCoreExportKeepsReplayOriginalTimeAndEveryCompleteRawRow() {
        val root = Files.createTempDirectory("diag-order").toFile()
        try {
            val first = root.resolve("clash-capture-1000-0.log")
            val second = root.resolve("clash-capture-2000-0.log")
            val site = "[APP] NETDIAG v1 kind=health protocol=anytls phase=website result=ok count=1 elapsed_ms=200"
            val refused = "[APP] NETDIAG v1 kind=transport protocol=anytls phase=tcp_setup result=refused count="
            first.writeText("1100:Info:$site\n1200:Info:${refused}2 elapsed_ms=30\n")
            second.writeText("2100:Info:${refused}126 elapsed_ms=40\n1100:Info:$site\n" +
                "2200:Warning:Authorization: Bearer fixture-secret\n2300:Info:unfinished")
            val files = listOf(first, second).map { file ->
                requireNotNull(LogFile.parseFromFileName(file.name)) to file
            }
            val ordered = requireNotNull(CoreDiagnosticExport.orderedOrNull(files))
            assertEquals(listOf(1100L, 1100L, 1200L, 2100L, 2200L), ordered.map { it.message.time.time })
            assertEquals(listOf(first.name, second.name), ordered.take(2).map { it.capture })
            assertEquals(5, ordered.size) // raw replay row remains available
            assertFalse(ordered.any { it.message.message.contains("unfinished") || it.message.message.contains("fixture-secret") })
            val summary = DiagnosticNetworkSummary(emptyList())
            ordered.forEach { summary.observeCore(it.message.message, it.message.time.time, it.capture) }
            val report = summary.coreLines().joinToString("\n")
            assertTrue(report.contains("kind=health protocol=anytls phase=website result=ok records=1 count=1"))
            assertTrue(report.contains("max_observed_count=126 max_observed_setup_ms=40 latest_epoch_ms=2100 latest_count=126"))
            assertTrue(report.contains("exact_cross_file_candidates_excluded=1"))
        } finally { root.deleteRecursively() }
    }

    @Test fun oversizedLegacyHistoryFallsBackWithoutDiscardAndUnframedRowsAreNotRetimestamped() {
        val root = Files.createTempDirectory("diag-legacy").toFile()
        try {
            val large = root.resolve("clash-1000.log")
            java.io.RandomAccessFile(large, "rw").use { it.setLength(9L * 1024 * 1024) }
            assertNull(CoreDiagnosticExport.orderedOrNull(listOf(requireNotNull(LogFile.parseFromFileName(large.name)) to large)))
            val small = root.resolve("clash-capture-2000-0.log")
            small.writeText("2010:Info:fixture\n[APP] NETDIAG v1 kind=health protocol=all phase=website result=ok count=42 elapsed_ms=1\n")
            val rows = requireNotNull(CoreDiagnosticExport.orderedOrNull(listOf(requireNotNull(LogFile.parseFromFileName(small.name)) to small)))
            assertEquals(2, rows.size)
            assertTrue(rows.first().message.message.startsWith("[UNFRAMED: time unknown]"))
            val summary = DiagnosticNetworkSummary(emptyList())
            rows.forEach { summary.observeCore(it.message.message, it.message.time.time, it.capture) }
            assertTrue(summary.coreLines().joinToString("\n").contains("Probe evidence unavailable: unknown"))
        } finally { root.deleteRecursively() }
    }

    @Test fun orderedCoreExportPreservesOpaqueReceiptsAndOmitsInvalidReceiptFields() {
        val root = Files.createTempDirectory("diag-node-receipts").toFile()
        try {
            val first = root.resolve("clash-capture-1000-0.log")
            val second = root.resolve("clash-capture-2000-0.log")
            val row = "[APP] NETDIAG v2 kind=health protocol=vless phase=website_dial result=dns count=1 elapsed_ms=500 node=0123456789abcdef batch=1234567890abcdef"
            first.writeText("1000:Info:$row\n")
            second.writeText("1000:Info:$row\n2000:Info:$row host=private.example\n3000:Info:incomplete")
            val files = listOf(first, second).map { requireNotNull(LogFile.parseFromFileName(it.name)) to it }
            val ordered = requireNotNull(CoreDiagnosticExport.orderedOrNull(files))
            assertEquals(listOf(row, row, "[APP] NETDIAG v2 [malformed receipt omitted]"), ordered.map { it.message.message })
            val summary = DiagnosticNetworkSummary(emptyList())
            ordered.forEach { summary.observeCore(it.message.message, it.message.time.time, it.capture) }
            val report = summary.coreLines().joinToString("\n")
            assertTrue(report.contains("node=0123456789abcdef batch=1234567890abcdef attempts=1 ok=0 other=1"))
            assertTrue(report.contains("phase=website_dial result=dns attempts=1"))
            assertTrue(report.contains("exact_cross_file_candidates_excluded=1"))
            assertTrue(report.contains("Unrecognized structured probe records: 1"))
            assertFalse(report.contains("private.example"))
        } finally { root.deleteRecursively() }
    }

    @Test fun exportEntryPointWritesOrderedSummaryBeforeRawAndMarksEnd() {
        val repo = generateSequence(java.io.File(System.getProperty("user.dir")).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile && it.resolve("app/src/main/java").isDirectory }
        val source = repo.resolve("app/src/main/java/com/github/kr328/clash/LogcatActivity.kt").readText()
            .substringAfter("private suspend fun writeAllRetainedDiagnostics")
            .substringBefore("private suspend fun writeLogTo")
        assertTrue(source.contains("CoreDiagnosticExport.orderedOrNull(core)"))
        assertTrue(source.indexOf("networkSummary.coreLines()") < source.indexOf("# Core capture files:"))
        assertTrue(source.indexOf("# End of retained application diagnostics") > source.indexOf("# Subscription sync details"))
        assertTrue(source.contains("record.message.time.time, record.capture"))
    }

    @Test fun coreExportIncludesOlderRecordsAndRedactsSecretsWithoutIncludingPartialLine() {
        val file = Files.createTempFile("diag-core", ".log").toFile()
        try {
            file.bufferedWriter(Charsets.UTF_8).use { writer ->
                repeat(1500) { writer.appendLine("$it:Info:连接日志 $it") }
                writer.appendLine("1500:Warning:Authorization: Bearer secret-value")
                writer.append("1501:Info:partial")
            }
            val records = mutableListOf<String>()
            LogcatReader(file).use { it.forEachRetainedMessage { message -> records.add(message.message) } }
            assertEquals(1501, records.size)
            assertEquals("连接日志 0", records.first())
            assertEquals("连接日志 1499", records[1499])
            assertFalse(records.last().contains("secret-value"))
            assertFalse(records.any { it.contains("partial") })
        } finally {
            file.delete()
        }
    }
}
