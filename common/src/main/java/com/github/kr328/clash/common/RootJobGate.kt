package com.github.kr328.clash.common

import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicBoolean
import java.util.concurrent.locks.ReentrantLock

/**
 * A timed-out privileged job is not proof that its commands stopped. Serialize
 * submissions, invalidate that authorization and prevent replacement until both
 * the old worker and explicit shell retirement have completed.
 */
internal class RootJobGate {
    private val lock = ReentrantLock()
    private val worker = Executors.newSingleThreadExecutor { task ->
        Thread(task, "root-job").apply { isDaemon = true }
    }
    private val retirement = Executors.newSingleThreadExecutor { task ->
        Thread(task, "root-retirement").apply { isDaemon = true }
    }
    private val runningJob = AtomicBoolean()
    private val retiring = AtomicBoolean()

    val available: Boolean get() = !retiring.get() && !runningJob.get()

    fun <T> run(timeoutMillis: Long, task: () -> T, retire: () -> Unit): T? {
        if (!lock.tryLock()) return null
        try {
            if (!available) return null
            runningJob.set(true)
            val future = worker.submit<T> {
                try { task() } finally { runningJob.set(false) }
            }
            return try {
                future.get(timeoutMillis, TimeUnit.MILLISECONDS)
            } catch (_: Exception) {
                retiring.set(true)
                // Don't block waiting on libsu close(), which may itself wait for
                // the hung job. No fresh session or subsequent job is accepted.
                retirement.execute {
                    try { retire() } finally { retiring.set(false) }
                }
                null
            }
        } finally {
            lock.unlock()
        }
    }
}
