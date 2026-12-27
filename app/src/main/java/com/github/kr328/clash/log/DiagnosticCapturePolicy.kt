package com.github.kr328.clash.log

/** Each visible page attempts to bind at most once until readiness or visibility changes. */
internal object DiagnosticCapturePolicy {
    fun canAttempt(visible: Boolean, attempted: Boolean, bound: Boolean, binding: Boolean): Boolean =
        visible && !attempted && !bound && !binding
}
