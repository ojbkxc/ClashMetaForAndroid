package com.github.kr328.clash.service

import com.github.kr328.clash.core.model.ConnectionEngine
import com.github.kr328.clash.core.model.ConnectionScope

/**
 * Reserved in the existing 2x32-bit tagged traffic encoding: the upload word
 * is tag 2 with payload zero. RustTraffic.pack chooses tag 2 only above one
 * MiB, where its scaled payload is at least 100 (including saturation).
 * Negative native inputs are rejected by checkedHomeTotal. Thus no valid
 * Rust sample can equal this value; measured 0/0 remains distinct.
 */
const val RUST_HOME_TRAFFIC_UNAVAILABLE: Long = Long.MIN_VALUE

/** Read-only home meter. No data or identity persists and no native read
 * is attempted until the loaded profile/generation/owner is current. */
internal object RustHomeTrafficRead {
    fun sample(expectedProfileId: String, expectedGeneration: Long,
               currentScope: () -> ConnectionScope?, running: () -> Boolean,
               readPacked: () -> Long?): Long {
        if (expectedProfileId.isEmpty() || expectedGeneration <= 0L) return RUST_HOME_TRAFFIC_UNAVAILABLE
        val before = currentScope() ?: return RUST_HOME_TRAFFIC_UNAVAILABLE
        if (before.engine != ConnectionEngine.RUST || before.profileId.toString() != expectedProfileId ||
            before.generation != expectedGeneration || !running()) return RUST_HOME_TRAFFIC_UNAVAILABLE
        val packed = readPacked() ?: return RUST_HOME_TRAFFIC_UNAVAILABLE
        return packed.takeIf { running() && currentScope() == before } ?: RUST_HOME_TRAFFIC_UNAVAILABLE
    }
}
