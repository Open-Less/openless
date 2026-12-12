package com.openless.app

import org.junit.Assert.*
import org.junit.Test

class ImeVoiceSlideTest {
    @Test fun originalReleaseIsNormal() {
        val slide = ImeVoiceSlide(); slide.start(200f)
        assertEquals(ImeVoiceSlide.Target.NORMAL, slide.move(150f, 153f, 300f, 48f))
        assertEquals(ImeVoiceSlide.Target.NORMAL, slide.finish())
        assertNull(slide.finish())
    }
    @Test fun threeRegionsAndBoundaries() {
        val slide = ImeVoiceSlide(); slide.start(200f)
        for ((x, target) in listOf(0f to ImeVoiceSlide.Target.CANCEL, 99f to ImeVoiceSlide.Target.CANCEL,
            100f to ImeVoiceSlide.Target.TRANSLATE, 199f to ImeVoiceSlide.Target.TRANSLATE,
            200f to ImeVoiceSlide.Target.POLISH, 299f to ImeVoiceSlide.Target.POLISH,
            -1f to ImeVoiceSlide.Target.CANCEL, 300f to ImeVoiceSlide.Target.CANCEL)) {
            assertEquals(target, slide.move(x, 152f, 300f, 48f))
        }
    }
    @Test fun finalRegionWinsAndReturnRestoresNormal() {
        val slide = ImeVoiceSlide(); slide.start(200f)
        slide.move(50f, 100f, 300f, 48f)
        slide.move(250f, 100f, 300f, 48f)
        assertEquals(ImeVoiceSlide.Target.POLISH, slide.finish())
        slide.start(200f); slide.move(150f, 100f, 300f, 48f)
        slide.move(150f, 190f, 300f, 48f)
        assertEquals(ImeVoiceSlide.Target.NORMAL, slide.finish())
    }
    @Test fun everyCancellationDiscardsSelectedAction() {
        for (x in listOf(50f,150f,250f)) {
            val slide = ImeVoiceSlide(); slide.start(200f); slide.move(x, 100f, 300f, 48f)
            assertEquals(ImeVoiceSlide.Target.CANCEL, slide.finish(true))
            assertFalse(slide.active); assertNull(slide.finish())
            slide.start(200f); assertEquals(ImeVoiceSlide.Target.NORMAL, slide.finish())
        }
    }
    @Test fun scaledRegionsMatch() {
        for (width in listOf(180f, 280f, 420f, 1080f)) {
            val slide = ImeVoiceSlide(); slide.start(200f)
            assertEquals(ImeVoiceSlide.Target.TRANSLATE, slide.move(width / 2, 100f, width, 48f))
            assertEquals(ImeVoiceSlide.Target.TRANSLATE, slide.finish())
        }
    }
}
