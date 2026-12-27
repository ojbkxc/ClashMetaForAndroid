package com.github.kr328.clash.log

import androidx.collection.CircularArray
import com.github.kr328.clash.core.model.LogMessage
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock

class LogcatCache {
    data class Snapshot(val messages: List<LogMessage>, val removed: Int, val appended: Int, val generation: Long)

    private val array = CircularArray<LogMessage>(CAPACITY)
    private val lock = Mutex()
    private var generation = 0L
    private var observedCutoff = -1L

    suspend fun append(msg: LogMessage) {
        lock.withLock {
            if (msg.time.time <= LogcatWriter.clearCutoff) return@withLock
            if (array.size() >= CAPACITY) array.removeFromStart(1)
            array.addLast(msg)
            generation++
        }
    }

    suspend fun snapshot(since: Long): Snapshot? = lock.withLock {
        if (observedCutoff != LogcatWriter.clearCutoff) {
            observedCutoff = LogcatWriter.clearCutoff
            generation++
        }
        if (since == generation) return@withLock null
        // Every reader holds its own generation. Never reuse another reader's delta cursor.
        Snapshot(List(array.size()) { array[it] }.filter { it.time.time > observedCutoff }, -1, -1, generation)
    }

    companion object {
        const val CAPACITY = 512
    }
}
