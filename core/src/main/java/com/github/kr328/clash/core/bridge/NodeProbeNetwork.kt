package com.github.kr328.clash.core.bridge

import androidx.annotation.Keep

@Keep
fun interface NodeProbeNetwork {
    /** fd == -1 only validates path; nonnegative fd is borrowed, never owned. */
    fun bindSocket(fd: Int): Boolean
}
