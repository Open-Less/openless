package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeDynamicHitFieldTest {
    private fun box(l:Float,t:Float,r:Float,b:Float)=ImeDynamicHitField.Box(l,t,r,b)
    private val cells=listOf(
        ImeDynamicHitField.Cell("q",box(5f,5f,95f,95f),box(0f,0f,100f,100f),true),
        ImeDynamicHitField.Cell("w",box(105f,5f,195f,95f),box(100f,0f,200f,100f),true),
        ImeDynamicHitField.Cell("del",box(205f,5f,295f,95f),box(200f,0f,300f,100f),false))
    private fun field(prior:Map<String,Float> = mapOf("q" to 1f,"w" to .00001f))=ImeDynamicHitField(1,2,cells,prior)
    @Test fun strongPriorCannotStealFourPercentInsideNeighbour() {
        assertEquals("w", field().hit(104f, 50f, ImeDynamicHitField.Mode.BOUNDED).resolved)
    }
    @Test fun shadowRecordsProposalButReturnsRaw(){val h=field().hit(102f,50f,ImeDynamicHitField.Mode.SHADOW);assertEquals("w",h.raw);assertEquals("w",h.resolved);assertEquals("q",h.proposed)}
    @Test fun gapOnlyChangesGapButNeverVisualCap(){val f=field();assertEquals("q",f.hit(102f,50f,ImeDynamicHitField.Mode.GAP_ONLY).resolved);assertEquals("w",f.hit(106f,50f,ImeDynamicHitField.Mode.GAP_ONLY).resolved)}
    @Test fun boundedAllowsLimitedBorderChange(){assertEquals("q",field().hit(103f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved);assertEquals("w",field().hit(105f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved)}
    @Test fun everyProtectedCoreAlwaysOwnsItsPoint(){for(mode in ImeDynamicHitField.Mode.entries)for(c in cells)for(x in c.visual.core().left.toInt() until c.visual.core().right.toInt())for(y in c.visual.core().top.toInt() until c.visual.core().bottom.toInt()) assertEquals(c.id,field().hit(x.toFloat(),y.toFloat(),mode).resolved)}
    @Test fun functionsNeverCompete(){for(x in 200..299)assertEquals("del",field().hit(x.toFloat(),50f,ImeDynamicHitField.Mode.BOUNDED).resolved)}
    @Test fun finiteDomainHasUniqueOwnerAndNoGhosts(){val f=field();for(x in 0..299)for(y in 0..99)assertNotNull(f.hit(x.toFloat(),y.toFloat(),ImeDynamicHitField.Mode.BOUNDED).resolved);for(p in listOf(-1f to 50f,300f to 50f,0f to -1f,50f to 100f,Float.NaN to 10f))assertNull(f.hit(p.first,p.second,ImeDynamicHitField.Mode.BOUNDED).resolved)}
    @Test fun noModelNanAndMissingRevisionAreStatic(){for(prior in listOf(emptyMap(),mapOf("q" to Float.NaN),mapOf("q" to Float.POSITIVE_INFINITY),mapOf("q" to -1f))){assertEquals("w",field(prior).hit(102f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved)};val f=ImeDynamicHitField(1,2,cells,mapOf("q" to 1f,"w" to 0f),priorCompositionRevision=1);assertEquals("w",f.hit(102f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved)}
    @Test fun staleLayoutIsStatic(){val f=ImeDynamicHitField(1,2,cells,mapOf("q" to 1f),priorLayoutRevision=9);assertEquals("w",f.hit(102f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved)}
    @Test fun exactInputAlwaysStatic(){assertEquals("w",field().hit(102f,50f,ImeDynamicHitField.Mode.BOUNDED,true).resolved)}
    @Test fun sourceMutationCannotChangeSnapshot(){val prior=mutableMapOf("q" to 1f,"w" to .00001f);val f=field(prior);prior["q"]=0f;prior["w"]=1f;assertEquals("q",f.hit(102f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved)}
    @Test fun oldSnapshotUnaffectedByNewPublication(){val old=field();val next=field(mapOf("q" to .00001f,"w" to 1f));assertEquals("q",old.hit(102f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved);assertEquals("w",next.hit(102f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved)}
    @Test fun splitClustersDoNotCross(){val split=cells.map{if(it.id=="w")it.copy(cluster=1)else it};val f=ImeDynamicHitField(1,2,split,mapOf("q" to 1f,"w" to 0f));assertEquals("w",f.hit(102f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved)}
    @Test fun offAndUnknownPreferenceAreSafe(){assertEquals("w",field().hit(102f,50f,ImeDynamicHitField.Mode.OFF).resolved);assertEquals(ImeDynamicHitField.Mode.SHADOW,ImeDynamicHitField.Mode.parse("typo"))}
    @Test fun uniformPriorKeepsSymmetricBoundary(){val f=field(mapOf("q" to 1f,"w" to 1f));assertEquals("q",f.hit(99f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved);assertEquals("w",f.hit(100f,50f,ImeDynamicHitField.Mode.BOUNDED).resolved)}
}
