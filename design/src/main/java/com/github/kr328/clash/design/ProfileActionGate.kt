package com.github.kr328.clash.design

/** Main-thread guard for tap requests whose result is delivered asynchronously. */
class ProfileActionGate {
    private var pending = false

    fun offer(enqueue: () -> Boolean) {
        if (pending) return
        pending = true
        if (!enqueue()) pending = false
    }

    fun ready() { pending = false }
}
