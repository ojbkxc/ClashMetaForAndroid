package com.github.kr328.clash.core.model

import android.os.Parcel
import android.os.Parcelable
import com.github.kr328.clash.core.util.Parcelizer
import kotlinx.serialization.Serializable

@Serializable
data class Proxy(
    val name: String,
    val title: String,
    val subtitle: String,
    val type: String,
    val delay: Int,
    var isGroup: Boolean,
    // Direct endpoint transport RTT; UInt16 max means not measured/unsupported.
    val nodeDelay: Int = 0xffff,
    val nodeDelayKind: String = "",
    val nodeTestId: String = "",
    val nodeTestState: String = "",
    val nodeFreshForMs: Long = 0L,
    // Remaining freshness of delay (through-node HTTP URLTest), not endpoint RTT.
    val routeFreshForMs: Long = 0L,
    val nodeShareId: String = "",
    val routeTestFailed: Boolean = false,
) : Parcelable {

    override fun writeToParcel(parcel: Parcel, flags: Int) {
        Parcelizer.encodeToParcel(serializer(), parcel, this)
    }

    override fun describeContents(): Int {
        return 0
    }

    companion object CREATOR : Parcelable.Creator<Proxy> {
        override fun createFromParcel(parcel: Parcel): Proxy {
            return Parcelizer.decodeFromParcel(serializer(), parcel)
        }

        override fun newArray(size: Int): Array<Proxy?> {
            return arrayOfNulls(size)
        }
    }
}
