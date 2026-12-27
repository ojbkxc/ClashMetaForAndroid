package com.github.kr328.clash.service.model

import android.os.Parcel
import android.os.Parcelable
import com.github.kr328.clash.core.model.Proxy
import com.github.kr328.clash.core.model.TunnelState
import com.github.kr328.clash.core.util.Parcelizer
import kotlinx.serialization.Serializable

/** A small profile-bound snapshot. Busy is not a confirmed mode. */
@Serializable
data class HomeRouteReadback(
    val profileId: String,
    val status: Status = Status.Unavailable,
    val mode: TunnelState.Mode? = null,
    val node: Proxy? = null,
    val sampledAtMs: Long = 0L,
) : Parcelable {
    @Serializable
    enum class Status { Unavailable, Busy, Confirmed }

    override fun writeToParcel(parcel: Parcel, flags: Int) =
        Parcelizer.encodeToParcel(serializer(), parcel, this)

    override fun describeContents(): Int = 0

    companion object CREATOR : Parcelable.Creator<HomeRouteReadback> {
        override fun createFromParcel(parcel: Parcel): HomeRouteReadback =
            Parcelizer.decodeFromParcel(serializer(), parcel)

        override fun newArray(size: Int): Array<HomeRouteReadback?> = arrayOfNulls(size)

        /** Follow the proxy page's saved group, with its first-group fallback. */
        fun ruleGroup(groups: List<String>, saved: String): String? =
            groups.firstOrNull { it == saved } ?: groups.firstOrNull()
    }
}
