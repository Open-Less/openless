package com.openless.app

import android.view.inputmethod.EditorInfo
import org.junit.Assert.assertEquals
import org.junit.Test

/**
 * Task 282 regression: photo-OCR commit must restore the original editor
 * chain (ticket captured at launch) instead of writing into whatever field
 * happens to be live when the capture card closes.
 */
class ImePhotoCommitTicketTest {

    private fun editor(pkg: String = "com.example.host", field: Int = 7, type: Int = 1, opts: Int = 0) =
        ImePhotoEditorIdentity(pkg, field, type, opts)

    private fun ticket(editor: ImePhotoEditorIdentity? = editor(), token: Int = 42) =
        ImePhotoCommitTicket(sequence = 1, editor = editor, connectionToken = token, composingAtLaunch = false)

    private fun decide(
        t: ImePhotoCommitTicket = ticket(),
        live: ImePhotoEditorIdentity? = editor(),
        token: Int? = 42,
        sensitive: Boolean = false,
        composing: Boolean = false,
        unknown: Boolean = false,
    ) = t.decide(live, token, sensitive, composing, unknown)

    // --- session still gone right after the card closes: WAIT, never drop ---
    @Test fun noLiveSessionWaitsInsteadOfAbandoning() {
        assertEquals(ImePhotoCommitDecision.WAIT, decide(live = null, token = null))
        assertEquals(ImePhotoCommitDecision.WAIT, decide(live = editor(), token = null))
        assertEquals(ImePhotoCommitDecision.WAIT, decide(live = null, token = 42))
    }

    // --- same editor, framework rebound a fresh connection: COMMIT ---
    @Test fun sameEditorWithReboundConnectionCommits() {
        assertEquals(ImePhotoCommitDecision.COMMIT, decide(token = 42))
        assertEquals(ImePhotoCommitDecision.COMMIT, decide(token = 999))
    }

    // --- cross-field guard: any other editor abandons to clipboard ---
    @Test fun differentFieldSamePackageAbandons() {
        assertEquals(ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD, decide(live = editor(field = 8)))
    }

    @Test fun differentPackageAbandons() {
        assertEquals(ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD, decide(live = editor(pkg = "com.other.app")))
    }

    @Test fun recycledFieldIdWithDifferentInputTypeAbandons() {
        // Same package+fieldId but the field was recreated as a different
        // kind (e.g. numeric/password): the old 2-field guard missed this.
        assertEquals(ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD, decide(live = editor(type = 0x12)))
        assertEquals(ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD, decide(live = editor(opts = 0x400000)))
    }

    // --- sensitive live field: abandon (never write, never wait forever) ---
    @Test fun sensitiveFieldAbandons() {
        assertEquals(ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD, decide(sensitive = true))
    }

    // --- composition active in the live session: WAIT, do not interleave ---
    @Test fun composingLiveSessionWaits() {
        assertEquals(ImePhotoCommitDecision.WAIT, decide(composing = true))
    }

    // --- already dispatched once with unknown outcome: never resend ---
    @Test fun dispatchedUnknownAbandonsEvenInSameEditor() {
        assertEquals(ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD, decide(unknown = true))
        assertEquals(ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD, decide(live = null, token = null, unknown = true))
    }

    // --- ticket without launch editor (session was already gone): ---
    // --- identity unknown -> only non-sensitive, non-composing commits ---
    @Test fun unknownLaunchEditorStillGatesOnSensitiveAndComposing() {
        val t = ticket(editor = null)
        assertEquals(ImePhotoCommitDecision.COMMIT, decide(t = t, live = editor(field = 99)))
        assertEquals(ImePhotoCommitDecision.ABANDON_TO_CLIPBOARD, decide(t = t, sensitive = true))
        assertEquals(ImePhotoCommitDecision.WAIT, decide(t = t, composing = true))
    }

    // --- EditorInfo mapping used by the service at both ends ---
    @Test fun identityOfCapturesFullTriple() {
        val info = EditorInfo().apply {
            packageName = "com.example.host"; fieldId = 7; inputType = 1; imeOptions = 0x200000
        }
        assertEquals(editor(opts = 0x200000), ImePhotoEditorIdentity.of(info))
        assertEquals(null, ImePhotoEditorIdentity.of(null))
        assertEquals(null, ImePhotoEditorIdentity.of(EditorInfo()))
    }
}
