package com.github.kr328.clash.core.bridge

import androidx.annotation.Keep

@Keep
interface LogcatInterface {
    /** 0 accepted, 1 closed, 2 temporarily full. */
    fun received(jsonPayload: String): Int
}