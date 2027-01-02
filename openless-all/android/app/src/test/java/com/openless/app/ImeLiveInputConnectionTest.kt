package com.openless.app

import android.app.Activity
import android.app.Application
import android.os.Looper
import android.text.InputType
import android.view.inputmethod.EditorInfo
import android.view.inputmethod.ExtractedText
import android.view.inputmethod.ExtractedTextRequest
import android.view.inputmethod.InputConnection
import android.view.inputmethod.InputConnectionWrapper
import android.widget.EditText
import org.json.JSONObject
import org.junit.Assert.*
import org.junit.Test
import org.junit.runner.RunWith
import org.robolectric.Robolectric
import org.robolectric.RobolectricTestRunner
import org.robolectric.Shadows.shadowOf
import org.robolectric.annotation.Config
import org.robolectric.annotation.LooperMode
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

@RunWith(RobolectricTestRunner::class)
@Config(sdk=[29], application=Application::class, manifest=Config.NONE)
@LooperMode(LooperMode.Mode.PAUSED)
class ImeLiveInputConnectionTest {
    private fun <T> done(future:CompletableFuture<T>):T {shadowOf(Looper.getMainLooper()).idle();return future.get(5,TimeUnit.SECONDS)}

    @Test fun draftReadsReuseMonitoredProofAndRefreshOnlyAfterEditorChanges() {
        Robolectric.buildActivity(Activity::class.java).setup().use { owner ->
            val edit = EditText(owner.get()).apply { setText("汉字"); setSelection(2) }
            owner.get().setContentView(edit)
            var reads = 0
            val spy = object : InputConnectionWrapper(requireNotNull(edit.onCreateInputConnection(EditorInfo())), false) {
                override fun getExtractedText(request: ExtractedTextRequest?, flags: Int): ExtractedText? {
                    reads++
                    return super.getExtractedText(request,flags)
                }
            }
            val port = AndroidImeLivePort(spy,"10",{true},{true})
            val before = requireNotNull(done(port.capture()))
            repeat(40) { assertSame(before,done(port.captureDraft())) }
            assertEquals(1,reads)
            assertFalse(port.observeSelection(2,2,-1,-1))
            edit.setSelection(1)
            assertTrue(port.observeSelection(1,1,-1,-1))
            val after = requireNotNull(done(port.captureDraft()))
            assertEquals("汉",after.before)
            assertNotEquals(before.state.getString("document_revision"),after.state.getString("document_revision"))
            assertEquals(2,reads)
            assertNotNull(done(port.capture())) // strict write/document proof path never uses the draft cache
            assertEquals(3,reads)
        }
    }
    private fun grant(snapshot:ImeLiveSnapshot,text:String,transaction:String="1",undo:Boolean=false):JSONObject = JSONObject()
        .put("scope",JSONObject().put("session","1").put("generation","1").put("revision",transaction))
        .put("token",JSONObject().put("session","1").put("transaction",transaction).put("attempt","1"))
        .put("kind",if(undo)"undo" else "commit").put("expected",snapshot.state)
        .put("replace",JSONObject().put("start",1).put("end",3)).put("text",text)
        .put("consume_end",if(undo)0 else 5).put("expected_inserted",if(undo)"你好" else JSONObject.NULL)
    @Test fun sameLabelCandidateReuseCannotRetargetInProgressGesture(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val strip=ImeCandidateStrip(activity.get(),ImePalette.resolve(false),false)
            activity.get().setContentView(strip)
            var old=0;var replacement=0
            strip.submit(listOf(ImeCandidateStrip.Item("你好",{old++})))
            shadowOf(Looper.getMainLooper()).idleFor(32,TimeUnit.MILLISECONDS)
            strip.measure(android.view.View.MeasureSpec.makeMeasureSpec(400,android.view.View.MeasureSpec.EXACTLY),android.view.View.MeasureSpec.makeMeasureSpec(40,android.view.View.MeasureSpec.EXACTLY));strip.layout(0,0,400,40)
            val button=strip.findViewWithTag<android.view.View>("ime-cand-0")
            // The strip owns the display lease; a child-only click bypasses it.
            val bounds = android.graphics.Rect()
            button.getDrawingRect(bounds)
            strip.offsetDescendantRectToMyCoords(button, bounds)
            fun touch(action: Int) {
                val event = android.view.MotionEvent.obtain(0, 0, action, bounds.exactCenterX(), bounds.exactCenterY(), 0)
                try { assertTrue(strip.dispatchTouchEvent(event)) } finally { event.recycle() }
            }
            touch(android.view.MotionEvent.ACTION_DOWN)
            touch(android.view.MotionEvent.ACTION_UP)
            assertEquals(1,old);assertEquals(0,replacement)
            touch(android.view.MotionEvent.ACTION_DOWN)
            strip.submit(listOf(ImeCandidateStrip.Item("你好",{replacement++})))
            shadowOf(Looper.getMainLooper()).idleFor(32,TimeUnit.MILLISECONDS)
            assertSame(button,strip.findViewWithTag<android.view.View>("ime-cand-0"))
            touch(android.view.MotionEvent.ACTION_UP)
            // The original grant was revoked; neither callback may win this tap.
            assertEquals(1,old);assertEquals(0,replacement)
            assertSame(button,strip.findViewWithTag<android.view.View>("ime-cand-0"))
            button.performClick();assertEquals(1,old);assertEquals(1,replacement)
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun translationCompositionUnderlinesReplacesWithoutDuplicationAndConfirmsOnce() {
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit=EditText(activity.get()).apply { inputType=InputType.TYPE_CLASS_TEXT; setText("前旧后"); setSelection(1,2) }
            activity.get().setContentView(edit); edit.requestFocus()
            val port=AndroidImeLivePort(requireNotNull(edit.onCreateInputConnection(EditorInfo())),"10",{true},{true})
            requireNotNull(port.readNow())
            assertTrue(done(port.previewTranslation("Hello")))
            assertEquals("前Hello后",edit.text.toString())
            assertTrue(android.view.inputmethod.BaseInputConnection.getComposingSpanStart(edit.text)>=0)
            assertTrue(edit.text.getSpans(0,edit.length(),android.text.style.UnderlineSpan::class.java).isNotEmpty())
            assertNotNull(port.readNow())
            done(port.clearTranslation()); assertEquals("前旧后",edit.text.toString()); assertEquals(1,edit.selectionStart); assertEquals(2,edit.selectionEnd)
            assertTrue(done(port.previewTranslation("World"))); assertTrue(done(port.finishTranslation()))
            assertEquals("前World后",edit.text.toString())
            assertEquals(-1,android.view.inputmethod.BaseInputConnection.getComposingSpanStart(edit.text))
            assertFalse(done(port.finishTranslation())); done(port.clearTranslation()); assertEquals("前World后",edit.text.toString())
        } finally { activity.pause().stop().destroy() }
    }
    @Test fun translationCompositionCannotWriteAfterEditorRetirement() {
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            var alive=true
            val edit=EditText(activity.get()).apply { setText("原文"); setSelection(2) }
            activity.get().setContentView(edit); edit.requestFocus()
            val port=AndroidImeLivePort(requireNotNull(edit.onCreateInputConnection(EditorInfo())),"10",{alive},{true})
            alive=false
            assertFalse(done(port.previewTranslation("foreign"))); assertFalse(done(port.finishTranslation())); assertEquals("原文",edit.text.toString())
        } finally { activity.pause().stop().destroy() }
    }
    @Test fun realEditableInputConnectionCommitsUnicodeSelectionAndUndo(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("甲🙂旧乙");setSelection(1,4)}
            activity.get().setContentView(edit);edit.requestFocus()
            val connection=edit.onCreateInputConnection(EditorInfo())
            assertNotNull(connection)
            val port=AndroidImeLivePort(requireNotNull(connection),"10",{true},{true})
            val before=requireNotNull(port.readNow())
            assertEquals(1,before.state.getJSONObject("selection").getInt("start"));assertEquals(3,before.state.getJSONObject("selection").getInt("end"))
            val receipt=done(port.execute(grant(before,"你好")){true})
            assertEquals("applied",receipt.outcome);assertEquals("甲你好乙",edit.text.toString());assertEquals("🙂旧",receipt.replaced)
            val after=requireNotNull(receipt.snapshot)
            val undone=done(port.execute(grant(after,"🙂旧","2",true)){true})
            assertEquals("applied",undone.outcome);assertEquals("甲🙂旧乙",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun aiSelectionInsertAndReplaceUseActualInputConnectionSuggestionGrant(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            for(replace in listOf(false,true)){
                val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("前😀源文后");setSelection(3,5)}
                activity.get().setContentView(edit);edit.requestFocus()
                val port=AndroidImeLivePort(requireNotNull(edit.onCreateInputConnection(EditorInfo())),"10",{true},{true})
                val before=requireNotNull(port.readNow());val text=if(replace)"结果" else "源文结果"
                val write=grant(before,text).put("kind","suggestion").put("consume_end",0).put("replace",JSONObject().put("start",2).put("end",4)).put("expected_inserted","源文").put("selection_after",JSONObject().put("start",2+text.codePointCount(0,text.length)).put("end",2+text.codePointCount(0,text.length)))
                val receipt=done(port.execute(write){true});assertEquals("applied",receipt.outcome);assertEquals("源文",receipt.replaced);assertEquals("前😀${text}后",edit.text.toString())
                assertNotEquals("applied",done(port.execute(write){true}).outcome)
            }
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun fieldClearIncludesSuffixAndNativeRestorePreservesNoncollapsedSelection(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            for(selected in listOf(false,true)){
                val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("甲🙂旧乙");if(selected)setSelection(1,4)else setSelection(1)}
                activity.get().setContentView(edit);edit.requestFocus()
                val port=AndroidImeLivePort(requireNotNull(edit.onCreateInputConnection(EditorInfo())),"10",{true},{true});val before=requireNotNull(port.readNow())
                val range=if(selected)JSONObject().put("start",1).put("end",3)else JSONObject().put("start",0).put("end",4)
                val removed=if(selected)"🙂旧" else "甲🙂旧乙"
                val clear=grant(before,"",undo=true).put("kind","delete").put("replace",range).put("expected_inserted",removed)
                val cleared=done(port.execute(clear){true});assertEquals("applied",cleared.outcome);assertEquals(if(selected)"甲乙" else "",edit.text.toString())
                val after=requireNotNull(cleared.snapshot)
                val restore=grant(after,removed,"2").put("kind","suggestion").put("consume_end",0).put("expected_inserted","").put("replace",after.state.getJSONObject("selection")).put("selection_after",JSONObject().put("start",1).put("end",if(selected)3 else 1))
                val restored=done(port.execute(restore){true});assertEquals("applied",restored.outcome);assertEquals("甲🙂旧乙",edit.text.toString());assertEquals(1,edit.selectionStart);assertEquals(if(selected)4 else 1,edit.selectionEnd)
            }
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun ordinaryGraphemeDeletionUsesExactRegionWithoutBreakingEmoji(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("甲👩🏽‍💻乙");setSelection(8)}
            activity.get().setContentView(edit);edit.requestFocus();val connection=requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            val port=AndroidImeLivePort(connection,"10",{true},{true});val before=requireNotNull(port.readNow())
            val action=grant(before,"",undo=true).put("kind","delete").put("replace",JSONObject().put("start",1).put("end",5)).put("expected_inserted","👩🏽‍💻")
            val receipt=done(port.execute(action){true});assertEquals("applied",receipt.outcome);assertEquals("甲乙",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun privacyAndFocusGatePreventExtractedTextReadsAndWrites(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("甲旧文乙");setSelection(1,3)}
            activity.get().setContentView(edit);edit.requestFocus()
            val actual=requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            var reads=0
            val spy=object:InputConnectionWrapper(actual,false){override fun getExtractedText(request:ExtractedTextRequest?,flags:Int):ExtractedText?{reads++;return super.getExtractedText(request,flags)}}
            val private=AndroidImeLivePort(spy,"10",{true},{false})
            assertNull(private.readNow());assertNull(done(private.capture()));assertEquals(0,reads)
            var alive=true
            val port=AndroidImeLivePort(spy,"10",{alive},{true});val snapshot=requireNotNull(port.readNow());reads=0;alive=false
            var claims=0;val receipt=done(port.execute(grant(snapshot,"你好")){claims++;true})
            assertEquals("not_applied",receipt.outcome);assertEquals(0,claims);assertEquals(0,reads);assertEquals("甲旧文乙",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun dailyPairAndCursorPerformExactReadbackAndNeverCommitOnCursor(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("甲👩🏽‍💻乙");setSelection(8)}
            activity.get().setContentView(edit);edit.requestFocus()
            val actual=requireNotNull(edit.onCreateInputConnection(EditorInfo()));var commits=0
            val spy=object:InputConnectionWrapper(actual,false){override fun commitText(text:CharSequence?,newCursorPosition:Int):Boolean{commits++;return super.commitText(text,newCursorPosition)}}
            val port=AndroidImeLivePort(spy,"10",{true},{true});val before=requireNotNull(port.readNow())
            fun daily(s:ImeLiveSnapshot,kind:String,text:String,caret:Int,id:String)=grant(s,text,id).put("kind",kind).put("consume_end",0).put("expected_inserted","")
                .put("replace",s.state.getJSONObject("selection")).put("selection_after",JSONObject().put("start",caret).put("end",caret))
            val moved=done(port.execute(daily(before,"cursor","",1,"1")){true})
            assertEquals("applied",moved.outcome);assertEquals(1,edit.selectionStart);assertEquals(0,commits);assertEquals("甲👩🏽‍💻乙",edit.text.toString())
            val paired=done(port.execute(daily(requireNotNull(moved.snapshot),"punctuation","（）",2,"2")){true})
            assertEquals("applied",paired.outcome);assertEquals("甲（）👩🏽‍💻乙",edit.text.toString());assertEquals(2,edit.selectionStart);assertEquals(1,commits)
            val chip=done(port.execute(daily(requireNotNull(paired.snapshot),"suggestion","123456",8,"3")){true})
            assertEquals("applied",chip.outcome);assertEquals("甲（123456）👩🏽‍💻乙",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun suggestionTopStripKeepsAllChipsAndDetachedClickCannotRetarget(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val panel=ImeTypingPanel(activity.get(),ImePalette.resolve(false),android.view.View(activity.get()),{},{},{false},{})
            activity.get().setContentView(panel);var old=0;var replacement=0
            panel.submitCandidates(listOf(ImeTypingPanel.Candidate("候选",{})),null,null)
            panel.setLiveSuggestionChips(listOf(ImeTypingPanel.Candidate("验证码 · 123456",{old++}),ImeTypingPanel.Candidate("邮箱 · x@example.com",{})))
            val chip=panel.findViewWithTag<android.view.View>("ime-live-suggestion-0");assertNotNull(chip);assertNotNull(panel.findViewWithTag<android.view.View>("ime-live-suggestion-1"))
            panel.setLiveSuggestionChips(listOf(ImeTypingPanel.Candidate("验证码 · 654321",{replacement++})))
            chip.performClick();assertEquals(0,old);assertEquals(0,replacement)
            panel.findViewWithTag<android.view.View>("ime-live-suggestion-0").performClick();assertEquals(1,replacement)
            panel.setLiveSuggestionChips(emptyList());assertNull(panel.findViewWithTag<android.view.View>("ime-live-suggestion-0"))
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun proSettingsPersistOnlyExperimentalConfigAndRejectDuplicateTriggers(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val prefs=activity.get().getSharedPreferences("ime13-settings",0);prefs.edit().clear().commit()
            val content=android.widget.LinearLayout(activity.get());activity.get().setContentView(content)
            ImeProSettings.add(activity.get(),content,prefs)
            val children=(0 until content.childCount).map{content.getChildAt(it)}
            val spinner=children.filterIsInstance<android.widget.Spinner>().single();spinner.setSelection(1)
            spinner.onItemSelectedListener!!.onItemSelected(spinner,null,1,0)
            val fuzzy=children.filterIsInstance<android.widget.Switch>().first{it.text=="实验模糊音 z/zh"};fuzzy.isChecked=true
            assertTrue(children.filterIsInstance<EditText>().isEmpty())
            assertTrue(children.filterIsInstance<android.widget.Button>().none{it.text.toString().contains("常用语")})
            val config=JSONObject(prefs.getString("ime_actor_pro","{}")!!)
            assertEquals("flypy",config.getString("scheme"));assertEquals(1,config.getInt("fuzzy"))
            assertFalse(config.optBoolean("emoji",false));assertFalse(config.optBoolean("snippet_prefix",false))
            assertFalse(prefs.contains("rime_fuzzy_groups"));prefs.edit().clear().commit()
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun fourteenNativeT9SidebarAndExperimentalDefaults(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val context=activity.get();val prefs=context.getSharedPreferences("ime14-settings",0);prefs.edit().clear().commit()
            val content=android.widget.LinearLayout(context);ImeProSettings.add(context,content,prefs)
            val flags=(0 until content.childCount).map{content.getChildAt(it)}.filterIsInstance<android.widget.Switch>().filter{it.text.startsWith("实验九宫格")||it.text.startsWith("繁体输出（全键盘统一")||it.text.startsWith("实验会话剪贴板")}
            assertEquals(3,flags.size);assertTrue(flags.none{it.isChecked});flags.forEach{it.isChecked=true}
            val config=JSONObject(prefs.getString("ime_actor_pro","{}")!!);assertTrue(config.getBoolean("t9"));assertFalse(config.has("traditional"));assertTrue(ImeScriptPreference.read(context));assertTrue(config.getBoolean("clipboard"))
            val actions=mutableListOf<ImeKeyAction>();val panel=ImeTypingPanel(context,ImePalette.resolve(false),android.view.View(context),{actions.add(it)},{},{false},{})
            context.setContentView(panel);var selected=0
            panel.setExperimentalT9(true,listOf(ImeTypingPanel.Candidate("ni",{selected++})))
            fun texts(view:android.view.View):List<android.widget.TextView> = if(view is android.view.ViewGroup)(0 until view.childCount).flatMap{texts(view.getChildAt(it))}else if(view is android.widget.TextView)listOf(view)else emptyList()
            panel.findViewWithTag<android.view.View>("ime-key-t9-6 mno").performClick();assertEquals(ImeKeyAction.Text("6"),actions.single())
            val ni=texts(panel).first{it.text=="ni"};ni.performClick();assertEquals(1,selected)
            panel.setExperimentalT9(true,emptyList());ni.performClick();assertEquals(1,selected)
            panel.clearExperiment();prefs.edit().clear().commit()
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun fifteenNativeCanvasMultistrokeBackstrokeClearAndOptInDefaults(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try{
            val context=activity.get();val emitted=mutableListOf<List<List<Pair<Float,Float>>>>();val canvas=ImeHandwritingView(context){emitted.add(it)};context.setContentView(canvas);canvas.layout(0,0,300,200)
            fun event(type:Int,x:Float,y:Float){val e=android.view.MotionEvent.obtain(0,0,type,x,y,0);canvas.onTouchEvent(e);e.recycle()}
            fun line(y:Float){event(android.view.MotionEvent.ACTION_DOWN,30f,y);event(android.view.MotionEvent.ACTION_MOVE,150f,y);event(android.view.MotionEvent.ACTION_UP,270f,y)}
            line(60f);line(140f);assertEquals(2,emitted.last().size);assertEquals(0.1f,emitted.last()[0][0].first,0.001f);assertTrue(canvas.backstroke());assertEquals(1,emitted.last().size)
            val bitmap=android.graphics.Bitmap.createBitmap(300,200,android.graphics.Bitmap.Config.ARGB_8888);canvas.draw(android.graphics.Canvas(bitmap));bitmap.recycle()
            canvas.clear();assertTrue(emitted.last().isEmpty());assertFalse(canvas.backstroke());canvas.isEnabled=false;val count=emitted.size;line(60f);assertEquals(count,emitted.size)
            val prefs=context.getSharedPreferences("ime15-settings",0);prefs.edit().clear().commit();val content=android.widget.LinearLayout(context);ImeProSettings.add(context,content,prefs)
            val flags=(0 until content.childCount).map{content.getChildAt(it)}.filterIsInstance<android.widget.Switch>().filter{it.text.startsWith("实验翻译输入")||it.text.startsWith("实验翻译使用")||it.text.startsWith("本地汉字手写")};assertEquals(3,flags.size);assertTrue(flags.none{it.isChecked});flags.forEach{it.isChecked=true}
            val config=JSONObject(prefs.getString("ime_actor_pro","{}")!!);assertTrue(config.getBoolean("translation"));assertTrue(config.getBoolean("translation_cloud"));assertTrue(config.getBoolean("handwriting"));assertFalse(prefs.getBoolean("ime_actor_enabled",false));prefs.edit().clear().commit()
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun strippedComposingEvidenceAndRichEntitiesAreNeverAdmitted(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("@Alice 对象");setSelection(0,6)}
            activity.get().setContentView(edit);edit.requestFocus()
            val actual=requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            assertTrue(actual.setComposingRegion(0,6))
            var writes=0
            val stripped=object:InputConnectionWrapper(actual,false){
                override fun getExtractedText(request:ExtractedTextRequest?,flags:Int):ExtractedText? = super.getExtractedText(request,flags)?.apply{text=text.toString()}
                override fun commitText(text:CharSequence?,newCursorPosition:Int):Boolean{writes++;return super.commitText(text,newCursorPosition)}
            }
            assertNull(AndroidImeLivePort(stripped,"10",{true},{true}).readNow())
            actual.finishComposingText()
            // Unknown entity/mention spans and embedded ReplacementSpan objects
            // must not become plain-text AI replace or Undo authorization.
            for(span in listOf<Any>(android.text.Annotation("mention","user:42"),object:android.text.style.ReplacementSpan(){
                override fun getSize(paint:android.graphics.Paint,text:CharSequence,start:Int,end:Int,fm:android.graphics.Paint.FontMetricsInt?)=20
                override fun draw(canvas:android.graphics.Canvas,text:CharSequence,start:Int,end:Int,x:Float,top:Int,y:Int,bottom:Int,paint:android.graphics.Paint){}
            })){
                val rich=android.text.SpannableString("@Alice 对象").apply{setSpan(span,0,6,android.text.Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)}
                var exposed:CharSequence=android.text.SpannableString("@Alice 对象")
                val connection=object:InputConnectionWrapper(actual,false){
                    override fun getExtractedText(request:ExtractedTextRequest?,flags:Int):ExtractedText? = super.getExtractedText(request,flags)?.apply{text=exposed}
                    override fun commitText(text:CharSequence?,newCursorPosition:Int):Boolean{writes++;return super.commitText(text,newCursorPosition)}
                }
                val port=AndroidImeLivePort(connection,"10",{true},{true})
                val plain=requireNotNull(port.readNow())
                exposed=rich
                assertNull(port.readNow())
                var claims=0
                assertEquals("not_applied",done(port.execute(grant(plain,"AI rewrite")){claims++;true}).outcome)
                assertEquals(0,claims)
            }
            assertEquals(0,writes);assertEquals("@Alice 对象",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
    @Test fun systemComposingRegionIsNotAdmitted(){
        val activity=Robolectric.buildActivity(Activity::class.java).setup()
        try {
            val edit=EditText(activity.get()).apply{inputType=InputType.TYPE_CLASS_TEXT;setText("")}
            activity.get().setContentView(edit);edit.requestFocus()
            val connection=requireNotNull(edit.onCreateInputConnection(EditorInfo()))
            assertTrue(connection.setComposingText("ni",1))
            val port=AndroidImeLivePort(connection,"10",{true},{true})
            assertNull(port.readNow());assertEquals("ni",edit.text.toString())
        }finally{activity.pause().stop().destroy()}
    }
}
