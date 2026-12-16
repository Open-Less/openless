package com.openless.app.mainui.compose.secondary.vocabulary

import androidx.compose.ui.unit.dp
import java.io.File
import org.junit.Assert.*
import org.junit.Test

class VocabularySecondaryTest {
    private val rows = listOf(VocabularyWord("a", "Alpha"), VocabularyWord("b", "Bravo"),
        VocabularyWord("c", "Charlie"), VocabularyWord("hidden", " 中文 ", visible = false))
    private fun fresh() = VocabularySecondaryState.open(rows, rows.size, supportsUndo = true)
    private fun VocabularySecondaryState.act(action: VocabularyAction) = reduce(input(action))
    private fun VocabularySecondaryState.go(vararg actions: VocabularyAction) = actions.fold(this) { state, action ->
        state.act(action).state
    }
    private fun gallery() = fresh().go(VocabularyAction.Menu, VocabularyAction.Select)

    @Test fun snapshotsRejectPartialAndDuplicateIdentitiesAndDoNotAlias() {
        val source = rows.toMutableList()
        val state = VocabularySecondaryState.open(source, source.size)
        source.clear()
        assertEquals(rows, state.words)
        assertThrows(IllegalArgumentException::class.java) { VocabularySecondaryState.open(rows, rows.size + 1) }
        assertThrows(IllegalArgumentException::class.java) { VocabularySecondaryState.open(rows + rows.first(), rows.size + 1) }
    }

    @Test fun focusScopeSurvivesTypingButOldBackCannotCancelAReopenedSheet() {
        val sheet = fresh().go(VocabularyAction.Add)
        val edited = sheet.go(VocabularyAction.Edit("Delta"))
        assertSame(sheet.scope, edited.scope)
        val back = edited.input(VocabularyAction.Cancel)
        val reopened = edited.reduce(back).state.go(VocabularyAction.Add)
        assertNotSame(edited.scope, reopened.scope)
        assertSame(reopened, reopened.reduce(back).state)
        val saving = edited.go(VocabularyAction.Submit)
        assertTrue(saving.locked)
        assertSame(saving, saving.go(VocabularyAction.Cancel))
    }

    @Test fun duplicateAcrossFiltersAndCancelInvalidateOldSheetAndTimer() {
        val sheet = fresh().go(VocabularyAction.Add)
        assertFalse(sheet.go(VocabularyAction.Edit(" ")).canSubmit)
        assertSame(sheet, sheet.go(VocabularyAction.Edit("x".repeat(21))))
        val duplicate = sheet.go(VocabularyAction.Edit(" aLpHa "))
        assertFalse(duplicate.canSubmit)
        assertNull(duplicate.act(VocabularyAction.Submit).effect)
        val hidden = duplicate.go(VocabularyAction.Edit("中文"))
        assertEquals(VocabularyNotice.Duplicate, hidden.toast?.notice)
        assertSame(hidden, hidden.reduce(VocabularyEvent.Expire(requireNotNull(duplicate.toast))).state)
        val reopened = hidden.go(VocabularyAction.Cancel, VocabularyAction.Add)
        assertEquals("", reopened.draft)
        assertNull(reopened.toast)
        assertSame(reopened, reopened.reduce(hidden.input(VocabularyAction.Edit("stale"))).state)
    }

    @Test fun addRequiresBoundReplyAndMatchingStableRow() {
        val sheet = fresh().go(VocabularyAction.Add, VocabularyAction.Edit(" New "))
        val submit = sheet.act(VocabularyAction.Submit)
        val request = submit.effect as VocabularyEffect.Add
        assertEquals("New", request.phrase)
        assertNull(submit.state.act(VocabularyAction.Submit).effect)
        val reply = VocabularyEvent.Reply(request, VocabularyResult.Added(VocabularyWord("id", "New")))
        val other = sheet.act(VocabularyAction.Submit).state
        assertSame(other, other.reduce(reply).state)
        val added = submit.state.reduce(reply).state
        assertEquals("id", added.words.first().id)
        assertSame(added, added.reduce(reply).state)
        val mismatch = submit.state.reduce(VocabularyEvent.Reply(request, VocabularyResult.Added(rows.first()))).state
        assertTrue(mismatch.uncertain)
        assertEquals(rows, mismatch.words)
        assertTrue(submit.state.reduce(VocabularyEvent.Reply(request, VocabularyResult.Duplicate)).state.duplicate)
    }

    @Test fun remoteDuplicateSurvivesEquivalentEditsAndExpiryUntilCorrected() {
        val sent = fresh().go(VocabularyAction.Add, VocabularyAction.Edit("Remote")).act(VocabularyAction.Submit)
        val request = sent.effect as VocabularyEffect.Add
        val rejected = sent.state.reduce(VocabularyEvent.Reply(request, VocabularyResult.Duplicate)).state
        val toast = requireNotNull(rejected.toast)
        val spaced = rejected.go(VocabularyAction.Edit(" Remote "))
        assertSame(toast, spaced.toast)
        assertFalse(spaced.canSubmit)
        val expired = spaced.reduce(VocabularyEvent.Expire(toast)).state
        val equivalent = expired.go(VocabularyAction.Edit(" REMOTE "), VocabularyAction.Edit("remote"))
        assertEquals("remote", equivalent.draft)
        assertNull(equivalent.toast)
        assertTrue(equivalent.duplicate)
        assertFalse(equivalent.canSubmit)
        assertNull(equivalent.act(VocabularyAction.Submit).effect)
        assertTrue(equivalent.go(VocabularyAction.Edit("Alpha")).duplicate)
        val corrected = equivalent.go(VocabularyAction.Edit("Remote2"))
        assertFalse(corrected.duplicate)
        assertTrue(corrected.canSubmit)
        assertEquals("Remote2", (corrected.act(VocabularyAction.Submit).effect as VocabularyEffect.Add).phrase)
    }

    @Test fun sweepSelectAllShareAndCancelStayWithinVisibleScope() {
        val start = gallery()
        assertNull(start.act(VocabularyAction.Share).effect)
        assertSame(start, start.go(VocabularyAction.Toggle("hidden")))
        val swept = start.go(VocabularyAction.Sweep("c", "a", true), VocabularyAction.Sweep("c", "b", true))
        assertTrue(swept.allSelected)
        assertTrue(swept.go(VocabularyAction.SelectAll).selected.isEmpty())
        val share = swept.act(VocabularyAction.Share)
        assertEquals(setOf("a", "b", "c"), (share.effect as VocabularyEffect.Share).ids)
        val reopened = swept.go(VocabularyAction.Cancel, VocabularyAction.Menu, VocabularyAction.Select)
        assertTrue(reopened.selected.isEmpty())
        assertSame(reopened, reopened.reduce(start.input(VocabularyAction.Sweep("a", "c", true))).state)
    }

    @Test fun confirmationCancellationAndAcknowledgedRemovalHaveSeparateLifetimes() {
        val selected = gallery().go(VocabularyAction.Toggle("b"))
        assertNull(selected.act(VocabularyAction.Confirm).effect)
        val confirm = selected.go(VocabularyAction.Delete)
        val cancelled = confirm.go(VocabularyAction.Cancel)
        assertEquals(selected.selected, cancelled.selected)
        assertSame(cancelled, cancelled.reduce(confirm.input(VocabularyAction.Confirm)).state)
        val sent = confirm.act(VocabularyAction.Confirm)
        val request = sent.effect as VocabularyEffect.Delete
        assertEquals(setOf("b"), request.ids)
        assertEquals(rows, sent.state.words)
        assertNull(sent.state.removal)
        val failed = sent.state.reduce(VocabularyEvent.Reply(request, VocabularyResult.Unknown)).state
        assertTrue(failed.locked)
        assertEquals(rows, failed.words)
        val deleted = sent.state.reduce(VocabularyEvent.Reply(request, VocabularyResult.Applied)).state
        assertEquals(listOf("a", "c", "hidden"), deleted.words.map { it.id })
        assertFalse(deleted.selecting)
        assertTrue(deleted.selected.isEmpty())
        val removal = requireNotNull(deleted.removal)
        assertEquals(rows, removal.before)
        val settled = deleted.reduce(VocabularyEvent.Settled(removal)).state
        assertNull(settled.removal)
        assertSame(settled, settled.reduce(VocabularyEvent.Settled(removal)).state)
        val undo = settled.act(VocabularyAction.Undo)
        assertEquals(deleted.words, undo.state.words)
        assertEquals(rows, undo.state.reduce(VocabularyEvent.Reply(requireNotNull(undo.effect), VocabularyResult.Applied)).state.words)
        val expired = settled.reduce(VocabularyEvent.Expire(requireNotNull(settled.toast))).state
        assertNull(expired.act(VocabularyAction.Undo).effect)
    }

    @Test fun confirmDispatchesOnceAndPreflightFailureKeepsTheSelectionForRetry() {
        val prompt = gallery().go(VocabularyAction.Toggle("b"), VocabularyAction.Delete)
        val tap = prompt.input(VocabularyAction.Confirm)
        val first = prompt.reduce(tap)
        val request = first.effect as VocabularyEffect.Delete
        assertNull(first.state.reduce(tap).effect)
        assertNull(first.state.act(VocabularyAction.Confirm).effect)
        assertSame(first.state, first.state.go(VocabularyAction.Cancel))
        val rejection = VocabularyEvent.Reply(request, VocabularyResult.RejectedBeforeDispatch)
        val retry = first.state.reduce(rejection).state
        assertEquals(VocabularyPanel.DeleteSelected, retry.panel)
        assertEquals(setOf("b"), retry.selected)
        assertEquals(rows, retry.words)
        assertNull(retry.removal)
        assertFalse(retry.canUndo)
        assertNull(retry.reduce(tap).effect)
        val second = retry.act(VocabularyAction.Confirm)
        assertNotSame(request, second.effect)
        assertEquals(request.ids, (second.effect as VocabularyEffect.Delete).ids)
        assertSame(second.state, second.state.reduce(VocabularyEvent.Reply(request, VocabularyResult.Applied)).state)
    }

    @Test fun hiddenRowsAreNotSelectableButClearStillBindsTheCompleteSnapshot() {
        val hidden = rows.filterNot { it.visible }
        val menu = VocabularySecondaryState.open(hidden, hidden.size).go(VocabularyAction.Menu)
        assertSame(menu, menu.go(VocabularyAction.Select))
        val clear = menu.go(VocabularyAction.Clear).act(VocabularyAction.Confirm)
        assertEquals(setOf("hidden"), (clear.effect as VocabularyEffect.Delete).ids)
        val result = clear.state.reduce(VocabularyEvent.Reply(requireNotNull(clear.effect), VocabularyResult.Applied))
        assertTrue(requireNotNull(result.state.removal).departing.isEmpty())
        assertEquals(0, WordMotion(false).end(0))
    }

    @Test fun unsupportedUndoIsRejectedEvenAfterConfirmedDeletion() {
        val pending = VocabularySecondaryState.open(rows, rows.size).go(
            VocabularyAction.Menu, VocabularyAction.Clear, VocabularyAction.Confirm)
        val applied = pending.reduce(VocabularyEvent.Reply(requireNotNull(pending.pending), VocabularyResult.Applied)).state
        val settled = applied.reduce(VocabularyEvent.Settled(requireNotNull(applied.removal))).state
        assertFalse(settled.canUndo)
        assertNull(settled.act(VocabularyAction.Undo).effect)
    }

    @Test fun onlyPreDispatchRejectionReoffersSameDeletionWithFreshUndoLifetime() {
        val sent = gallery().go(VocabularyAction.Toggle("a"), VocabularyAction.Delete).act(VocabularyAction.Confirm)
        val deleted = sent.state.reduce(VocabularyEvent.Reply(requireNotNull(sent.effect), VocabularyResult.Applied)).state
        val removal = requireNotNull(deleted.removal)
        val offered = deleted.reduce(VocabularyEvent.Settled(removal)).state
        val original = requireNotNull(offered.toast)
        val first = offered.act(VocabularyAction.Undo)
        val request = first.effect as VocabularyEffect.Undo
        val rejection = VocabularyEvent.Reply(request, VocabularyResult.RejectedBeforeDispatch)
        val retryable = first.state.reduce(rejection).state
        val freshToast = requireNotNull(retryable.toast)
        assertEquals(VocabularyNotice.Deleted, freshToast.notice)
        assertNotSame(original, freshToast)
        assertEquals(deleted.words, retryable.words)
        assertSame(retryable, retryable.reduce(VocabularyEvent.Expire(original)).state)
        assertNull(retryable.reduce(offered.input(VocabularyAction.Undo)).effect)
        val expired = retryable.reduce(VocabularyEvent.Expire(freshToast)).state
        assertNull(expired.act(VocabularyAction.Undo).effect)

        val retry = retryable.act(VocabularyAction.Undo)
        val second = retry.effect as VocabularyEffect.Undo
        assertSame(removal, second.deletion)
        assertNotSame(request, second)
        assertSame(retry.state, retry.state.reduce(rejection).state)
        val restored = retry.state.reduce(VocabularyEvent.Reply(second, VocabularyResult.Applied)).state
        assertEquals(rows, restored.words)
        assertNull(restored.act(VocabularyAction.Undo).effect)

        val unknown = first.state.reduce(VocabularyEvent.Reply(request, VocabularyResult.Unknown)).state
        assertTrue(unknown.uncertain)
        assertEquals(VocabularyNotice.Uncertain, unknown.toast?.notice)
        assertNull(unknown.act(VocabularyAction.Undo).effect)
        assertSame(unknown, unknown.reduce(rejection).state)
    }

    @Test fun selectionSnapsInBothDirectionsBeforeTheAnimationUpdates() {
        val reduced = WordMotion(true)
        val normal = WordMotion(false)
        val entered = gallery()
        val exited = entered.go(VocabularyAction.Cancel)
        for (sample in listOf(0f, .25f, .75f, 1f)) {
            assertEquals(1f, reduced.selectionProgress(entered.selecting, sample), 0f)
            assertEquals(0f, reduced.selectionProgress(exited.selecting, sample), 0f)
            assertEquals(sample, normal.selectionProgress(entered.selecting, sample), 0f)
            assertEquals(sample, normal.selectionProgress(exited.selecting, sample), 0f)
        }
    }

    @Test fun gallerySharesResolvedSelectionProgressAcrossBarAndCheckRail() {
        val path = "app/src/main/java/com/openless/app/mainui/compose/secondary/vocabulary/VocabularyGallery.kt"
        val source = generateSequence(File(System.getProperty("user.dir")).absoluteFile) { it.parentFile }
            .map { it.resolve(path) }.first { it.isFile }.readText()
        assertTrue(source.contains("tween(motion.selection, easing = WordGeometry.settle)"))
        assertTrue(source.contains("val slide = motion.selectionProgress(state.selecting, animatedSlide)"))
        // The raw sample is only declared and passed to the resolver, never consumed by a control.
        assertEquals(2, Regex("\\banimatedSlide\\b").findAll(source).count())
        val screen = source.substringBefore("private fun GalleryRows(")
        val rail = source.substringAfter("private fun GalleryRows(")
        assertTrue(screen.contains("if (slide > 0f || state.selecting)"))
        assertTrue(screen.contains("alpha = slide"))
        assertTrue(screen.contains("translationY = (1f - slide)"))
        assertTrue(screen.contains("GalleryRows(state, motion, slide,"))
        assertTrue(rail.contains("if (slide > 0f)"))
        assertTrue(rail.contains("WordGeometry.ring * slide"))
        assertTrue(rail.contains("WordGeometry.gap * slide"))
        assertTrue(rail.contains("alpha = slide"))
    }

    @Test fun reducedPanelAndScrimIgnorePreviousFrameWhileNormalMotionInterpolates() {
        val reduced = WordMotion(true)
        val normal = WordMotion(false)
        for (previous in listOf(0f, .35f, 1f)) {
            assertEquals(1f, reduced.overlayProgress(open = true, animated = previous), 0f)
            assertEquals(0f, reduced.overlayProgress(open = false, animated = previous), 0f)
            assertEquals(previous, normal.overlayProgress(open = true, animated = previous), 0f)
            assertEquals(previous, normal.overlayProgress(open = false, animated = previous), 0f)
        }
    }

    @Test fun wireframeTracksHoldUntilLastRowHasLiftedAndSnapAtZeroWhenReduced() {
        val normal = WordMotion(false)
        assertEquals(listOf(380, 270, 340, 150, 260, 280), listOf(normal.menuIn, normal.menuOut,
            normal.sheetIn, normal.sheetOut, normal.toastIn, normal.selection))
        assertEquals(listOf(28, 18, 34, 52, 44, 224, 6, 56, 40, 8, 14, 22, 52, 54, 24).map { it.dp },
            with(WordGeometry) { listOf(sheetRadius, sheetSide, sheetBottom, inputHeight, circle, menuWidth,
                menuTop, toastTop, toastHeight, toastDrop, barSide, barBottom, barHeight, rowHeight, ring) })
        assertEquals(26, normal.deletion.delay(1))
        assertTrue(normal.deletion.peel(386f, 1) > .5f)
        assertEquals(0f, normal.deletion.reflow(386f, 2), 0f)
        assertEquals(1f, normal.deletion.reflow(726f, 2), 0f)
        val reduced = WordMotion(true)
        assertEquals(0, reduced.end(100))
        assertEquals(1f, reduced.deletion.peel(0f, 3), 0f)
        assertEquals(1f, reduced.deletion.reflow(0f, 3), 0f)
    }
}
