package com.github.kr328.clash.service.remote

/** Only lock contention can return this marker. A valid empty catalogue is "[]". */
object HomeRegionRead {
    const val BUSY = "profile-busy"
}
