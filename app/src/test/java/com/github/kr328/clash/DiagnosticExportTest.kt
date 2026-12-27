package com.github.kr328.clash

import com.github.kr328.clash.common.log.DiagnosticJournal as D
import com.github.kr328.clash.log.LogcatReader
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
