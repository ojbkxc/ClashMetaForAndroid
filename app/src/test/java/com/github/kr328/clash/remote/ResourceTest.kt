package com.github.kr328.clash.remote

import kotlinx.coroutines.CoroutineStart
import kotlinx.coroutines.async
import kotlinx.coroutines.cancelAndJoin
import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertFalse
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

class ResourceTest {
    private data class Binder(val name: String)

    @Test
    fun lateResetCannotClearAnEqualButDifferentBinder() = runBlocking {
        val resource = Resource<Binder>()
        val stale = Binder("same")
        val live = Binder("same")
        resource.set(stale)
        resource.set(live)
        resource.reset(stale)

        val waiter = async(start = CoroutineStart.UNDISPATCHED) { resource.get() }
        assertTrue(waiter.isCompleted)
        assertSame(live, waiter.await())
    }

    @Test
    fun clearingTheCurrentBinderAwaitsAReplacement() = runBlocking {
        val resource = Resource<Binder>()
        val dead = Binder("dead")
        val live = Binder("live")
        resource.set(dead)
        resource.reset(dead)

        val waiter = async(start = CoroutineStart.UNDISPATCHED) { resource.get() }
        assertFalse(waiter.isCompleted)
        resource.set(live)
        assertSame(live, waiter.await())
    }

    @Test
    fun abandonedConsumerDoesNotAffectFutureBinding() = runBlocking {
        val resource = Resource<Binder>()
        val abandoned = async(start = CoroutineStart.UNDISPATCHED) { resource.get() }
        abandoned.cancelAndJoin()
        val live = Binder("live")
        resource.set(live)

        assertTrue(abandoned.isCancelled)
        assertSame(live, resource.get())
    }
}
