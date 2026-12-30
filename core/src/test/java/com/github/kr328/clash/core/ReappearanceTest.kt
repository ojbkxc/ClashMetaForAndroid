package com.github.kr328.clash.core
import java.util.UUID
import org.junit.Assert.*
import org.junit.Test

class ReappearanceTest {
    private fun flow(id: Long, up: Long) = ObservedTrafficWindow.Flow(UUID(0,id),"com.synthetic","example.invalid","leaf",up,0)
    @Test fun evictionAndReappearanceMustNeverDoubleCountOrClaimComplete() {
        val w=ObservedTrafficWindow()
        fun read(rows:List<ObservedTrafficWindow.Flow>)=w.observe("p",1,rows,true,null)
        val first=read(listOf(flow(1,100)))
        assertEquals(100L,first.applications.single().upload)
        read((2L..4097L).map { flow(it,1) })
        val full=read((4098L..8193L).map { flow(it,1) })
        val reappeared=read(listOf(flow(1,100)))
        println("eviction: first=${first.applications.single().upload}, filled=${full.applications.single().upload}, reappeared=${reappeared.applications.single().upload}, complete=${reappeared.complete}")
        assertFalse("history lost: must be marked partial",reappeared.complete)
        assertEquals("same ID with unchanged cumulative count cannot increase usage",full.applications.single().upload,reappeared.applications.single().upload)
        val next=read(listOf(flow(1,101)))
        assertEquals(reappeared.applications.single().upload+1,next.applications.single().upload)
        assertFalse(next.complete)
        assertTrue(w.observe("p",2,listOf(flow(1,100)),true,null).complete)
    }

    @Test fun evictionProtectsSeenLiveTrackerAndBaselinesAmbiguousNewTracker() {
        val w=ObservedTrafficWindow()
        fun read(rows:List<ObservedTrafficWindow.Flow>)=w.observe("p",1,rows,true,null)
        read((1L..4096L).map { flow(it,1) })
        val full=read((4097L..8192L).map { flow(it,1) })
        assertEquals(8192L,full.applications.single().upload)
        assertTrue(full.complete)
        // The new ID appears first; existing ID1 was previously oldest.
        val next=read(listOf(flow(8193,300),flow(1,8)))
        assertEquals(8199L,next.applications.single().upload)
        assertFalse(next.complete)
        val later=read(listOf(flow(8193,305),flow(1,8)))
        assertEquals(8204L,later.applications.single().upload)
        assertFalse(later.complete)
    }
}
