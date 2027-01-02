package com.openless.app

import android.app.Activity
import android.app.Application
import android.view.View
import android.view.ViewGroup
import android.view.WindowInsets
import android.widget.HorizontalScrollView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.annotation.Config

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class)
class ImeNavigationPagingUpgradeTest {
    private fun all(v: View): List<View> = listOf(v) + if(v is ViewGroup) (0 until v.childCount).flatMap{all(v.getChildAt(it))} else emptyList()
    private fun layout(v: View, w: Int, h: Int) {
        v.measure(View.MeasureSpec.makeMeasureSpec(w,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(h,View.MeasureSpec.EXACTLY))
        v.layout(0,0,w,h)
    }

    private fun scrollChanged(v: View) {
        View::class.java.getDeclaredMethod("onScrollChanged",Int::class.javaPrimitiveType,Int::class.javaPrimitiveType,
            Int::class.javaPrimitiveType,Int::class.javaPrimitiveType).apply{isAccessible=true}.invoke(v,v.scrollX,v.scrollY,v.scrollX,v.scrollY)
    }

    @Test fun bothScrollAxesAppendWithoutPageButtonsOrDuplicateRequests() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            for(expanded in listOf(false,true)) {
                val strip=ImeCandidateStrip(c,ImePalette.resolve(false),false)
                val root=LinearLayout(c).apply { orientation=LinearLayout.VERTICAL
                    addView(strip,LinearLayout.LayoutParams(500,60))
                    addView(strip.expandedView,LinearLayout.LayoutParams(500,200)) }
                c.setContentView(root)
                fun items(n: Int)=(1..n).map { ImeCandidateStrip.Item("候选词条$it",{}) }
                strip.submit(items(40))
                org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(32,java.util.concurrent.TimeUnit.MILLISECONDS)
                if(expanded) strip.findViewWithTag<View>("ime-cand-expand").performClick()
                layout(root,500,260)
                var requests=0
                strip.setPagination(loader = { requests++ })
                val scroller=if(expanded) strip.expandedView.findViewWithTag<ScrollView>("ime-candidate-expanded-scroll") else strip.findViewWithTag<HorizontalScrollView>("ime-candidate-horizontal-scroll")
                scrollChanged(scroller)
                assertEquals(0,requests)
                root.visibility=View.INVISIBLE
                if(scroller is ScrollView) scroller.scrollTo(0,scroller.getChildAt(0).height-scroller.height-60)
                else (scroller as HorizontalScrollView).scrollTo(scroller.getChildAt(0).width-scroller.width-60,0)
                scrollChanged(scroller);assertEquals(0,requests)
                root.visibility=View.VISIBLE
                fun reachLoadedEnd() {
                    repeat(10) {
                        layout(root,500,260)
                        if (scroller is ScrollView) scroller.scrollTo(0, 100_000)
                        else (scroller as HorizontalScrollView).scrollTo(100_000, 0)
                        scrollChanged(scroller)
                    }
                }
                reachLoadedEnd()
                assertEquals(1,requests)
                val before=if(expanded)scroller.scrollY else scroller.scrollX
                strip.setPagination(loader = { requests++ })
                strip.submit(items(80))
                org.robolectric.Shadows.shadowOf(android.os.Looper.getMainLooper()).idleFor(32,java.util.concurrent.TimeUnit.MILLISECONDS)
                layout(root,500,260)
                assertEquals(before,if(expanded)scroller.scrollY else scroller.scrollX)
                assertFalse(all(root).filterIsInstance<TextView>().any{it.text.contains("下一页") || it.text.contains("上一页")})
                // Virtualized candidates outside the viewport are not materialized until scrolled to.
                reachLoadedEnd()
                assertTrue(all(root).filterIsInstance<TextView>().any{it.text=="候选词条80"})
                assertEquals(2,requests)
                strip.setPagination(null)
                scrollChanged(scroller);assertEquals(2,requests)
                strip.setPagination(null, source="new-composition")
                assertEquals(0,scroller.scrollX);assertEquals(0,scroller.scrollY)
            }
        }
    }

    @Test fun numericNineGridNeverShowsSymbolShortcutsAndSymbolsRemainCategorized() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            val actions=mutableListOf<ImeKeyAction>()
            val panel=ImeTypingPanel(c,ImePalette.resolve(false),View(c),{actions+=it},{},{false},{})
            c.setContentView(panel)
            panel.openTool("numbers");assertEquals(ImeKeyAction.ToggleNumbers,actions.last())
            panel.openTool("symbols");assertEquals(ImeKeyAction.ToggleSymbols,actions.last())
            repeat(2) {
                panel.renderKeyboard(ImeKeyboardLayer.NUMBERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
                assertNull(panel.findViewWithTag<View>("ime-symbol-shortcuts"))
                assertNull(panel.findViewWithTag<View>("ime-key-symbol_more"))
                val count=actions.size
                panel.openTool("numbers");assertEquals(count,actions.size)
                panel.openTool("symbols");assertEquals(ImeKeyAction.ToggleSymbols,actions.last())
                val numbers=ImeKeyboardLayouts.rows(ImeKeyboardLayer.NUMBERS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter")
                assertEquals(listOf("1","2","3"),numbers[0].subList(1,4).map{it.label})
                assertEquals(listOf("4","5","6"),numbers[1].subList(1,4).map{it.label})
                assertEquals(listOf("7","8","9"),numbers[2].subList(1,4).map{it.label})
                assertTrue(numbers.flatten().any{it.label=="符号" && it.action==ImeKeyAction.ToggleSymbols})
                panel.renderKeyboard(ImeKeyboardLayer.SYMBOLS,ImeTypingLanguage.PINYIN,ImeLetterCase.LOWER,"Enter",false)
                assertEquals(View.VISIBLE,panel.findViewWithTag<View>("ime-key-symbol_more").visibility)
                panel.openTool("numbers");assertEquals(ImeKeyAction.ToggleSymbols,actions.last())
                val symbols=ImeKeyboardLayouts.symbolPage("括号").flatten()
                assertTrue(symbols.any{it.label=="（"})
                assertFalse(symbols.any{it.id=="number_1"})
                assertTrue(symbols.any{it.label=="123"})
                assertEquals(ImeKeyboardLayouts.symbolCategories.size,symbols.count{it.id.startsWith("symbol_category_")})
            }
        }
    }

    @Suppress("DEPRECATION")
    @Test @Config(sdk=[29,30])
    fun navigationColorsFollowBothThemesWithoutOverwritingOtherSystemFlags() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val w=owner.get().window
            w.decorView.systemUiVisibility=View.SYSTEM_UI_FLAG_LAYOUT_STABLE
            for(dark in listOf(false,true,false)) {
                val color=ImePalette.resolve(dark).gradientEnd
                ImeNavigationBar.sync(w,color)
                assertEquals(color,w.navigationBarColor)
                assertEquals(!dark,w.decorView.systemUiVisibility and View.SYSTEM_UI_FLAG_LIGHT_NAVIGATION_BAR != 0)
                assertTrue(w.decorView.systemUiVisibility and View.SYSTEM_UI_FLAG_LAYOUT_STABLE != 0)
                assertFalse(w.isNavigationBarContrastEnforced)
                assertEquals(0,w.decorView.systemUiVisibility and View.SYSTEM_UI_FLAG_HIDE_NAVIGATION)
                assertEquals(color,w.navigationBarDividerColor)
                if(android.os.Build.VERSION.SDK_INT>=30) assertEquals(!dark,
                    w.insetsController!!.systemBarsAppearance and android.view.WindowInsetsController.APPEARANCE_LIGHT_NAVIGATION_BARS != 0)
            }
        }
    }

    @Test fun frameworkInsetsDoNotCreateAnotherBottomSpacer() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val c=owner.get()
            val host=ImeSurfaceHost(c)
            val keys=View(c).apply { minimumHeight=300 }
            host.render(keys,null)
            host.dispatchApplyWindowInsets(WindowInsets.Builder().setSystemWindowInsets(android.graphics.Insets.of(0,0,0,120)).build())
            host.measure(View.MeasureSpec.makeMeasureSpec(500,View.MeasureSpec.EXACTLY),View.MeasureSpec.makeMeasureSpec(900,View.MeasureSpec.AT_MOST))
            assertEquals(0,host.paddingBottom)
            assertEquals(300,host.measuredHeight)
            val service=Robolectric.buildService(OpenLessImeService::class.java).get()
            val wrap=OpenLessImeService::class.java.getDeclaredMethod("applyKeyboardRaise",View::class.java).apply{isAccessible=true}
            run {
                service.getSharedPreferences("openless_ime_ui",0).edit().putInt("keyboard_raise_dp",0).apply()
                val input=wrap.invoke(service,View(service)) as View
                val spacer=input.findViewWithTag<View>("ime-keyboard-raise-spacer")
                assertEquals(0,spacer.layoutParams.height)
                assertEquals(View.GONE,spacer.visibility)
                val framework=Robolectric.buildService(android.inputmethodservice.InputMethodService::class.java).get()
                for(target in listOf(service,framework)) for(name in listOf("mInputFrame","mCandidatesFrame")) {
                    android.inputmethodservice.InputMethodService::class.java.getDeclaredField(name).apply{isAccessible=true}
                        .set(target,android.widget.FrameLayout(target))
                }
                val actual=android.inputmethodservice.InputMethodService.Insets()
                val expected=android.inputmethodservice.InputMethodService.Insets()
                service.onComputeInsets(actual);framework.onComputeInsets(expected)
                assertEquals(expected.touchableInsets,actual.touchableInsets)
                assertEquals(expected.contentTopInsets,actual.contentTopInsets)
                assertEquals(expected.visibleTopInsets,actual.visibleTopInsets)
                service.getSharedPreferences("openless_ime_ui",0).edit().putInt("keyboard_raise_dp",24).apply()
                val raised=(wrap.invoke(service,View(service)) as View).findViewWithTag<View>("ime-keyboard-raise-spacer")
                assertEquals((24*c.resources.displayMetrics.density).toInt(),raised.layoutParams.height)
            }
        }
    }
}
