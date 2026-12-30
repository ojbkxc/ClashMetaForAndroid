package com.github.kr328.clash.remote

import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.filterNotNull
import kotlinx.coroutines.flow.first

class Resource<T : Any> {
    // A binder has instance identity, even if the wrapped implementation also defines equals().
    private class Binding<T>(val value: T)

    private val binding = MutableStateFlow<Binding<T>?>(null)

    suspend fun get(): T = binding.filterNotNull().first().value

    // Non-blocking observation of the already-bound service; never binds.
    fun currentOrNull(): T? = binding.value?.value

    // Non-blocking check for work already bound to a particular service.
    fun isCurrent(value: T): Boolean = binding.value?.value === value

    fun set(value: T?) {
        binding.value = value?.let { Binding(it) }
    }

    fun reset(stale: T) {
        while (true) {
            val observed = binding.value ?: return
            if (observed.value !== stale || binding.compareAndSet(observed, null)) return
        }
    }
}
