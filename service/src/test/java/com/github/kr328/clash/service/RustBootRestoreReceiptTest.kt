package com.github.kr328.clash.service

import java.io.File
import java.io.RandomAccessFile
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.Assert.*
import org.junit.Rule
import org.junit.Test
import org.junit.rules.TemporaryFolder

class RustBootRestoreReceiptTest {
    @get:Rule val folder = TemporaryFolder()
    private val dir get() = folder.root
    private fun identity(pure: Boolean = true, code: Int = 200047, updated: Long = 100,
                         path: String? = "/data/app/fixture-a/base.apk") =
        RustBootRestoreReceipt.installationIdentity(pure, code, updated, path)

    @Test fun legacyGoLockNeverAuthorizesOrGetsModifiedByRustPreview() {
        val go = dir.resolve("service_running.lock").apply { createNewFile() }
        val rust = RustBootRestoreReceipt(dir, true) { identity() }
        assertTrue(go.exists())
        assertFalse(rust.ready())
        assertNotNull(rust.begin())
        assertTrue(go.exists())
        rust.clear()
        assertTrue(go.exists())
        assertFalse(rust.ready())
    }

    @Test fun sameInstallationRebootOnlyAfterExplicitReady() {
        val first = RustBootRestoreReceipt(dir, true) { identity() }
        assertFalse(first.ready())
        val token = requireNotNull(first.begin())
        assertFalse(first.ready())
        first.markReady(token)
        assertTrue(first.ready())
        assertTrue(RustBootRestoreReceipt(dir, true) { identity() }.ready())
        first.invalidate(token)
        assertFalse(first.ready())
        first.markReady(token)
        assertTrue(first.ready())
    }

    @Test fun codeTimeSourceAndPackagingChangesNeverReusePreviousReceipt() {
        val first = RustBootRestoreReceipt(dir, true) { identity() }
        val token = requireNotNull(first.begin())
        first.markReady(token)
        for (other in listOf(identity(code = 200048), identity(updated = 101),
            identity(path = "/data/app/fixture-b/base.apk"), null)) {
            val changed = RustBootRestoreReceipt(dir, true) { other }
            assertFalse(changed.ready())
            changed.markReady(token)
            assertFalse(changed.ready())
        }
        assertFalse(RustBootRestoreReceipt(dir, false) { identity(false) }.ready())
        val afterUpdate = RustBootRestoreReceipt(dir, true) { identity(updated = 101) }
        val newer = requireNotNull(afterUpdate.begin())
        assertFalse(afterUpdate.ready())
        first.markReady(token)
        assertFalse(afterUpdate.ready())
        afterUpdate.markReady(newer)
        assertTrue(afterUpdate.ready())
        assertFalse(first.ready())
    }

    @Test fun explicitStopAndNewOwnerRejectLateReadyCallbackAcrossInstances() {
        val service = RustBootRestoreReceipt(dir, true) { identity() }
        val ui = RustBootRestoreReceipt(dir, true) { identity() }
        val old = requireNotNull(service.begin())
        ui.clear()
        service.invalidate(old)
        service.markReady(old)
        assertFalse(ui.ready())
        val current = requireNotNull(service.begin())
        service.markReady(old)
        assertFalse(ui.ready())
        service.markReady(current)
        assertTrue(ui.ready())
        ui.clear()
        service.markReady(current)
        assertFalse(ui.ready())
    }

    @Test fun concurrentStopAndReadyAlwaysFinishWithoutRestoreIntent() {
        val pool = Executors.newFixedThreadPool(2)
        try {
            val service = RustBootRestoreReceipt(dir, true) { identity() }
            val ui = RustBootRestoreReceipt(dir, true) { identity() }
            repeat(12) {
                val token = requireNotNull(service.begin())
                val start = CountDownLatch(1)
                val ready = pool.submit { start.await(); service.markReady(token) }
                val stop = pool.submit { start.await(); ui.clear() }
                start.countDown()
                ready.get(5, TimeUnit.SECONDS)
                stop.get(5, TimeUnit.SECONDS)
                assertFalse(ui.ready())
            }
        } finally { pool.shutdownNow() }
    }

    @Test fun invalidationAndNewClaimFailClosedWhenIdentityUnavailable() {
        var current = identity()
        val receipt = RustBootRestoreReceipt(dir, true) { current }
        val token = requireNotNull(receipt.begin())
        receipt.markReady(token)
        assertTrue(receipt.ready())
        current = null
        receipt.invalidate(token)
        current = identity()
        assertFalse(receipt.ready())
        receipt.markReady(token)
        assertTrue(receipt.ready())
        current = null
        assertNull(receipt.begin())
        current = identity()
        assertFalse(receipt.ready())
        receipt.markReady(token)
        assertFalse(receipt.ready())
    }

    @Test fun malformedAndOversizedReceiptCannotRestoreAndCanBeReplacedOnManualStart() {
        val path = dir.resolve("rust-service-running-pure.receipt")
        val receipt = RustBootRestoreReceipt(dir, true) { identity() }
        for (bytes in listOf(byteArrayOf(), "ready:${identity()}".toByteArray(), ByteArray(129) { 'x'.code.toByte() })) {
            path.writeBytes(bytes)
            assertFalse(receipt.ready())
        }
        RandomAccessFile(path, "rw").use { it.setLength(64L * 1024 * 1024) }
        assertFalse(receipt.ready())
        val token = requireNotNull(receipt.begin())
        receipt.markReady(token)
        assertTrue(receipt.ready())
        assertTrue(path.length() in 1..128)
        assertNull(identity(code = 0))
        assertNull(identity(updated = 0))
        assertNull(identity(path = null))
    }

    @Test fun productionReadinessAndLegacyGoPathsRemainSeparate() {
        val repo = generateSequence(File(requireNotNull(System.getProperty("user.dir"))).canonicalFile) { it.parentFile }
            .first { it.resolve("settings.gradle.kts").isFile }
        val provider = repo.resolve("service/src/main/java/com/github/kr328/clash/service/StatusProvider.kt").readText()
        assertTrue(provider.contains("rustBootSession = rustBootReceipt().begin()"))
        assertTrue(provider.contains("if (owner is TunService) shouldStartClashOnBoot = true"))
        assertTrue(provider.contains("receipt.markReady(rustBootSession) else receipt.clear()"))
        assertTrue(provider.contains("else Global.application.filesDir.resolve(CLASH_SERVICE_RUNNING_FILE).exists()"))
        assertTrue(provider.contains("if (value)\n                        createNewFile()\n                    else\n                        delete()"))
        assertTrue(provider.contains("rustBootReceipt().invalidate(rustBootSession)"))
    }
}
