package com.github.kr328.clash.core.model

import android.os.Parcel
import android.os.Parcelable
import com.github.kr328.clash.core.util.Parcelizer
import kotlinx.serialization.Serializable

/** Local ranking for a single loaded profile. Never a network-interface meter or bill. */
@Serializable
data class ActiveTrafficRankRow(val name: String, val upload: Long, val download: Long) {
    init {
        require(name.length <= ActiveTrafficRanking.MAX_NAME && upload >= 0 && download >= 0)
    }
    val bytes: Long get() = saturatedAdd(upload, download)
}

@Serializable
data class ActiveTrafficRanking(
    val profileId: String,
    val generation: Long,
    val complete: Boolean,
    val applications: List<ActiveTrafficRankRow>,
    val websites: List<ActiveTrafficRankRow>,
    val nodes: List<ActiveTrafficRankRow>,
    val sampled: Boolean = false,
    val sessionNodes: Boolean = false,
    /** Service-only acknowledgement of the exact foreground history view's
     * renewal. Ordinary live ranking and native reducers never set this. */
    val historyViewRenewed: Boolean = false,
) : Parcelable {
    init {
        require(profileId.isNotBlank() && profileId.length <= 64 && generation > 0)
        require(listOf(applications, websites, nodes).all { it.size <= MAX_RANK })
    }
    override fun writeToParcel(parcel: Parcel, flags: Int) =
        Parcelizer.encodeToParcel(serializer(), parcel, this)
    override fun describeContents(): Int = 0
    companion object CREATOR : Parcelable.Creator<ActiveTrafficRanking> {
        const val MAX_NAME = 128 // UTF-16 code units; no long raw per-connection fields over Binder.
        const val MAX_RANK = 20
        override fun createFromParcel(parcel: Parcel): ActiveTrafficRanking =
            Parcelizer.decodeFromParcel(serializer(), parcel)
        override fun newArray(size: Int): Array<ActiveTrafficRanking?> = arrayOfNulls(size)
    }
}

internal fun saturatedAdd(x: Long, y: Long): Long =
    if (Long.MAX_VALUE - x < y) Long.MAX_VALUE else x + y
