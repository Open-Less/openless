package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeWindowGeometryTest {
    @Test fun frameworkAppliedInsetsAreNotAddedTwice(){val f=ImeWindowGeometry.safeLocal(1000,400,0,500,1000,1000,ImeWindowGeometry.Insets(0,24,0,100));assertEquals(ImeWindowGeometry.Frame(0,0,1000,400),f)}
    @Test fun allFourEdgesInLandscape(){val f=ImeWindowGeometry.safeLocal(1000,500,0,0,1000,500,ImeWindowGeometry.Insets(60,20,40,30));assertEquals(ImeWindowGeometry.Frame(60,20,960,470),f)}
    @Test fun keyboardOriginAccountsForSideCutout(){val f=ImeWindowGeometry.safeLocal(940,400,60,500,1000,1000,ImeWindowGeometry.Insets(60,20,0,100));assertEquals(ImeWindowGeometry.Frame(0,0,940,400),f)}
    @Test fun popupClampsAndRebuildsGeometryAtEveryCorner(){val safe=ImeWindowGeometry.Frame(10,20,310,420);for(x in listOf(-200f,600f))for(y in listOf(-300f,700f)){val p=ImeWindowGeometry.popup(x,y,120,60,safe);assertTrue(p.left>=safe.left&&p.right<=safe.right&&p.top>=safe.top&&p.bottom<=safe.bottom);assertEquals(120,p.width);assertEquals(60,p.height)}}
    @Test fun oversizedPopupShrinksBeforeAnchoring(){assertEquals(ImeWindowGeometry.Frame(10,20,30,40),ImeWindowGeometry.popup(200f,200f,500,500,ImeWindowGeometry.Frame(10,20,30,40)))}
    @Test fun zeroWindowDoesNotProduceNegativeGeometry(){val f=ImeWindowGeometry.safeLocal(0,0,0,0,0,0,ImeWindowGeometry.Insets(100,100,100,100));assertEquals(0,f.width);assertEquals(0,f.height)}
}
