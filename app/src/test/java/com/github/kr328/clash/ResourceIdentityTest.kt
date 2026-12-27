package com.github.kr328.clash

import com.github.kr328.clash.remote.Resource
import org.junit.Assert.*
import org.junit.Test

class ResourceIdentityTest {
    @Test fun currentBindingUsesInstanceIdentityAndNeverWaitsForReplacement() {
        val resource = Resource<String>()
        val first = String(charArrayOf('x'))
        val equalReplacement = String(charArrayOf('x'))
        assertEquals(first, equalReplacement)
        assertNotSame(first, equalReplacement)
        assertFalse(resource.isCurrent(first))
        resource.set(first)
        assertTrue(resource.isCurrent(first))
        resource.set(equalReplacement)
        assertFalse(resource.isCurrent(first))
        assertTrue(resource.isCurrent(equalReplacement))
        resource.reset(first)
        assertTrue(resource.isCurrent(equalReplacement))
        resource.set(null)
        assertFalse(resource.isCurrent(equalReplacement))
    }
}
