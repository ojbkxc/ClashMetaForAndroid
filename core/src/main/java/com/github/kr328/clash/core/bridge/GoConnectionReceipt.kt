package com.github.kr328.clash.core.bridge

/** Bounded local receipt. Null is unavailable/unsupported, never an empty
 * snapshot. The caller still verifies actual owner, profile and generation. */
internal object GoConnectionReceipt {
    private const val MAX_BYTES = 8 * 1024 * 1024

    fun read(engine: String, mainThread: Boolean, nativeRead: () -> ByteArray?): String? {
        if (engine != "go" || mainThread) return null
        return try {
            val raw = nativeRead() ?: return null
            if (raw.size !in 1..MAX_BYTES) return null
            raw.decodeToString(throwOnInvalidSequence = true)
        } catch (cancelled: java.util.concurrent.CancellationException) {
            throw cancelled
        } catch (_: LinkageError) {
            null
        } catch (_: Exception) {
            null
        }
    }
}
