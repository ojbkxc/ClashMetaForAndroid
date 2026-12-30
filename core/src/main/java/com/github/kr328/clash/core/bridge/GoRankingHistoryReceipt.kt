package com.github.kr328.clash.core.bridge

/** Only the trusted same-process history source may decode the combined receipt.
 * Never pass raw bytes/strings across Binder, logs, storage or diagnostics. */
internal object GoRankingHistoryReceipt {
    internal const val MAX_BYTES = 2 * 1024 * 1024
    private val PROFILE = Regex("[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}")

    fun read(
        engine: String, mainThread: Boolean, profile: String, generation: Long,
        nativeRead: (ByteArray, Long) -> ByteArray?,
    ): String? {
        if (engine != "go" || mainThread || !PROFILE.matches(profile) || generation <= 0) return null
        return try {
            val raw = nativeRead(profile.toByteArray(Charsets.US_ASCII), generation) ?: return null
            try {
                if (raw.size !in 1..MAX_BYTES) return null
                raw.decodeToString(throwOnInvalidSequence = true)
            } finally {
                raw.fill(0)
            }
        } catch (cancelled: java.util.concurrent.CancellationException) {
            throw cancelled
        } catch (_: LinkageError) {
            null
        } catch (_: Exception) {
            null
        }
    }
}
