package com.github.kr328.clash.core.model

import android.os.Parcel
import android.os.Parcelable
import com.github.kr328.clash.core.util.Parcelizer
import kotlinx.serialization.Serializable

/** Bounded, local UI-only typed IPC. No UID, raw controller response, secrets,
 * persisted history or external export. toString never prints sensitive fields. */
@Serializable
data class ActiveConnectionPageWire(
    val status: Status,
    val sessionId: String = "",
    val profileId: String = "",
    val sampleId: String = "",
    val ownerEpoch: String = "",
    val engine: String = "",
    val generation: Long = 0L,
    val sampledAtNanos: Long = 0L,
    val observedCount: Int = 0,
    val complete: Boolean = false,
    val offset: Int = 0,
    val nextOffset: Int? = null,
    val rows: List<Row> = emptyList(),
) : Parcelable {
    @Serializable enum class Status { AVAILABLE, UNSUPPORTED, UNAVAILABLE, STALE, BUSY, LIMITED, ERROR }
    @Serializable enum class FieldState { OBSERVED, UNKNOWN, UNSUPPORTED }
    @Serializable enum class RateState { OBSERVED, UNKNOWN, COUNTER_RESET, UNSUPPORTED }

    @Serializable data class Row(
        val id: String,
        val appState: FieldState,
        val app: String? = null,
        val destinationState: FieldState,
        val destination: String? = null,
        val destinationKind: String? = null,
        val ruleState: FieldState,
        val ruleType: String? = null,
        val rulePayload: String? = null,
        val chainState: FieldState,
        val chain: List<String> = emptyList(),
        val chainOrder: String? = null,
        val counterState: FieldState,
        val upload: Long? = null,
        val download: Long? = null,
        val rateState: RateState,
        val uploadPerSecond: Long? = null,
        val downloadPerSecond: Long? = null,
    ) {
        init {
            require(id.length == 36 && chain.size <= 8)
            require(listOfNotNull(app, ruleType).all { it.length <= 128 })
            require(listOfNotNull(destination, rulePayload).all { it.length <= 253 })
            require(chain.all { it.length <= 128 })
            require(listOfNotNull(upload, download, uploadPerSecond, downloadPerSecond).all { it >= 0 })
        }
        override fun toString() = "ActiveConnectionPageWire.Row(<redacted>)"
    }

    init {
        require(rows.size <= ActiveConnectionSnapshot.MAX_PAGE_ROWS)
        require(observedCount in 0..ActiveConnectionSnapshot.MAX_OBSERVATIONS)
        require(offset in 0..observedCount && offset + rows.size <= observedCount)
        require(nextOffset == null || nextOffset == offset + rows.size && nextOffset < observedCount && rows.isNotEmpty())
        if (status == Status.AVAILABLE) {
            require(listOf(sessionId, profileId, sampleId, ownerEpoch).all { it.length == 36 })
            require(engine == "GO" || engine == "RUST")
            require(generation > 0 && sampledAtNanos >= 0)
        } else {
            require(rows.isEmpty() && nextOffset == null)
        }
    }

    override fun toString() = "ActiveConnectionPageWire($status,<redacted>)"
    override fun describeContents() = 0
    override fun writeToParcel(parcel: Parcel, flags: Int) = Parcelizer.encodeToParcel(serializer(), parcel, this)

    companion object CREATOR : Parcelable.Creator<ActiveConnectionPageWire> {
        // Actual Parcel measurement on Android, in addition to model estimate.
        const val MAX_PARCEL_BYTES = 128 * 1024
        override fun createFromParcel(parcel: Parcel): ActiveConnectionPageWire =
            Parcelizer.decodeFromParcel(serializer(), parcel)
        override fun newArray(size: Int): Array<ActiveConnectionPageWire?> = arrayOfNulls(size)

        private fun field(state: ConnectionFieldState) = FieldState.valueOf(state.name)
        fun fromPage(session: String, offset: Int, page: ActiveConnectionsPage): ActiveConnectionPageWire {
            if (page !is ActiveConnectionsPage.Available) return ActiveConnectionPageWire(Status.STALE)
            val scope = page.token.scope
            return ActiveConnectionPageWire(
                status = Status.AVAILABLE, sessionId = session, profileId = scope.profileId.toString(),
                sampleId = page.token.sampleId.toString(), ownerEpoch = scope.ownerEpoch.toString(),
                engine = scope.engine.name, generation = scope.generation,
                sampledAtNanos = page.token.elapsedNanos, observedCount = page.observedCount,
                complete = page.complete, offset = offset, nextOffset = page.next?.offset,
                rows = page.rows.map { row ->
                    Row(
                        id = row.id.toString(),
                        appState = field(row.application.state), app = row.application.value,
                        destinationState = field(row.destination.state), destination = row.destination.value?.value,
                        destinationKind = row.destination.value?.kind?.name,
                        ruleState = field(row.matchedRule.state), ruleType = row.matchedRule.value?.type,
                        rulePayload = row.matchedRule.value?.payload,
                        chainState = field(row.chain.state), chain = row.chain.value?.hops.orEmpty(),
                        chainOrder = row.chain.value?.order?.name,
                        counterState = field(row.counters.state), upload = row.counters.value?.upload,
                        download = row.counters.value?.download,
                        rateState = RateState.valueOf(row.rate.state.name),
                        uploadPerSecond = row.rate.uploadPerSecond, downloadPerSecond = row.rate.downloadPerSecond,
                    )
                },
            )
        }
    }
}
