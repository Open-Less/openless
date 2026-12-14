package com.openless.app.mainui.compose.secondary.settings

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

class SettingsSecondaryModelsTest {
    @Test
    fun expandedUnicodeEchoNeverPublishesAProviderOrValidationFeedback() {
        listOf(0x00DF to false, 0x0130 to false, 0x00DF to true).forEach { (code, partial) ->
            val generated = buildString {
                if (partial) append(code.toChar())
                repeat(4) { append(('a'.code + it).toChar()) }
                append(code.toChar())
                append('-')
                repeat(4) { append(('k'.code + it).toChar()) }
            }
            val expanded = when {
                partial -> generated.replaceFirstChar { it.titlecase() }
                code == 0x00DF -> generated.uppercase()
                else -> generated.lowercase()
            }
            assertTrue(expanded.length > generated.length)
            val input = ProviderApiKey.fromInput(generated)
            assertTrue(input.isEchoedIn(expanded))

            fun finish(
                outcome: SettingsSecondaryCredentialOutcome,
                name: String = "Cloud",
                retained: String? = null,
            ): SettingsSecondaryReduction {
                val draft = ProviderDraft(retained, name, ProviderKind.ASR, input)
                val opened = SettingsSecondaryUiState(overlay = SettingsSecondaryOverlay.ProviderConfiguration(draft))
                val pending = reduceSettingsSecondary(opened, SettingsSecondaryIntent.ValidateProvider).state
                val request = requireNotNull(pending.pendingCredentialValidation)
                return reduceSettingsSecondary(
                    pending,
                    SettingsSecondaryIntent.CredentialValidationCompleted(request.requestId, request.draft, outcome),
                )
            }

            val fallback = SettingsSecondaryCredentialOutcome.Accepted(null)
            listOf(
                finish(SettingsSecondaryCredentialOutcome.Accepted(expanded)),
                finish(SettingsSecondaryCredentialOutcome.Accepted("asr:$expanded:row")),
                finish(fallback, retained = expanded),
                finish(fallback, name = expanded.replace('-', ' ')), // Only the generated slug contains the echo.
                finish(SettingsSecondaryCredentialOutcome.Accepted("asr:cloud"), name = expanded),
            ).forEach { rejected ->
                assertTrue(rejected.effect == null)
                assertTrue(rejected.state.providers.isEmpty())
                assertTrue(rejected.state.persisted().providers.isEmpty())
                assertFalse(rejected.state.saving)
                assertNull(rejected.state.pendingCredentialValidation)
                val draft = (rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
                assertTrue(draft.validationMessage == "Provider identity was rejected.")
                assertTrue(rejected.state.toast == draft.validationMessage)
            }
            val feedback = finish(SettingsSecondaryCredentialOutcome.Rejected("Try again after $expanded")).state
            val draft = (feedback.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
            listOf(feedback.toast, draft.validationMessage).forEach { message ->
                assertTrue(message == "Try again after <redacted-credential>")
            }
            if (partial) {
                val surrounded = "Try ${code.toChar()} $expanded again."
                val result = finish(SettingsSecondaryCredentialOutcome.Rejected(surrounded)).state
                val editor = (result.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
                listOf(result.toast, editor.validationMessage).forEach {
                    assertTrue(it == "Try ${code.toChar()} <redacted-credential> again.")
                }
            }
            val safe = finish(SettingsSecondaryCredentialOutcome.Accepted("asr:cloud"))
            assertTrue(safe.effect is SettingsSecondaryEffect.AutoSave)
            assertTrue(safe.state.providers.single().id == "asr:cloud")
        }
    }

    @Test
    fun mixedLocaleExpansionIsBlockedInBothDirectionsBeforePublicationAndSave() {
        val generated = buildString {
            repeat(8) { append(('d'.code + it).toChar()) }
            append(0x00DF.toChar())
        }
        val expanded = generated.uppercase(java.util.Locale.forLanguageTag("tr"))
        assertTrue(expanded.length > generated.length && expanded != generated.uppercase())
        assertReducerMasksEchoes(listOf(generated to expanded, expanded to generated, generated to expanded.lowercase()))
    }

    @Test
    fun canonicalLocaleExpansionsAndReorderedMarksAreBlockedInBothDirections() {
        val locale = java.util.Locale.forLanguageTag("lt")
        val prefix = (0..6).joinToString("") { ('p'.code + it).toChar().toString() }
        for (accent in listOf(0x0300, 0x0301, 0x0303)) {
            val original = java.text.Normalizer.normalize(
                prefix + 'I' + accent.toChar(), java.text.Normalizer.Form.NFC,
            )
            val expanded = original.lowercase(locale)
            assertTrue(original.length == prefix.length + 1 && expanded.length > original.length)
            val below = 0x0323.toChar()
            val reordered = java.text.Normalizer.normalize(expanded + below, java.text.Normalizer.Form.NFD)
            assertTrue(reordered != expanded + below)
            // Only the returned text carries the adjoining mark.
            assertReducerMasksEchoes(listOf(original to expanded), suffix = below.toString())
            assertReducerMasksEchoes(
                listOf(
                    original to expanded, expanded to original,
                    (original + below) to reordered, reordered to (original + below),
                ),
            )
        }
    }

    @Test
    fun uppercaseBeforeDecompositionProtectsBothIdentitiesAndFeedbackInEitherDirection() {
        val prefix = (0..6).joinToString("") { ('a'.code + it).toChar().toString() }
        for (letter in listOf(0x1FB3, 0x1FC3, 0x1FF3)) {
            val original = prefix + letter.toChar() + 0x0301.toChar()
            val expanded = original.uppercase()
            assertTrue(expanded.length > original.length)
            val pairs = listOf(original to expanded, expanded to original)
            assertReducerMasksEchoes(pairs)
            // A lower-class trailing mark moves inside the echo under whole-field NFD.
            assertReducerMasksEchoes(pairs, suffix = 0x0323.toChar().toString())
            assertReducerMasksEchoes(pairs.map { (raw, echo) -> (raw + prefix) to (echo + prefix.uppercase()) })
        }
    }

    @Test
    fun independentClusterExpansionsFailClosedInBothDirectionsAfterNormalization() {
        val prefix = (0..4).joinToString("") { ('a'.code + it).toChar().toString() }
        val clusters = listOf(0x1FB3, 0x1FC3, 0x1FF3).map { it.toChar().toString() + 0x0301.toChar() }
        fun normalize(text: String) = java.text.Normalizer.normalize(text, java.text.Normalizer.Form.NFD)
        for (first in clusters) {
            for (second in clusters) {
                val original = prefix + first + second
                val left = normalize(prefix + first.uppercase() + second)
                val right = normalize(prefix + first + second.uppercase())
                assertTrue(left != right && left != normalize(original) && right != normalize(original))
                assertReducerMasksEchoes(
                    listOf(
                        original to left, left to original, original to right, right to original,
                        left to right, right to left,
                    ),
                    ambiguous = true,
                )
            }
        }
    }

    @Test
    fun lithuanianDotLossAndInternalExpansionsAreBlockedInEitherDirection() {
        val locale = java.util.Locale.forLanguageTag("lt")
        val dot = 0x0307.toChar()
        val edge = (0..2).joinToString("") { ('p'.code + it).toChar().toString() }
        for (softDotted in listOf(0x0456, 0x0458)) {
            for (expanding in listOf(0x00DF, 0xFB03)) {
                val original = edge + softDotted.toChar() + dot + expanding.toChar() + edge
                val upper = original.uppercase(locale)
                assertTrue(dot !in upper && upper.length > original.length - 1)
                val pairs = listOf(original to upper, upper to original)
                assertReducerMasksEchoes(pairs)

                // Only one cluster expands before canonical ordering. Neither whole-key
                // order can safely identify a mask; even a residual echo must fail closed.
                val cluster = 0x1FB3.toChar().toString() + 0x0301.toChar()
                val raw = original + cluster + cluster
                val partial = java.text.Normalizer.normalize(
                    upper + cluster.uppercase() + cluster, java.text.Normalizer.Form.NFD,
                )
                assertReducerMasksEchoes(listOf(raw to partial, partial to raw), ambiguous = true)
            }
        }
    }

    @Test
    fun shortMarkedProjectionsVetoDotLossEvenWhenExpansionRestoresTheLength() {
        val locale = java.util.Locale.forLanguageTag("lt")
        val dot = 0x0307.toChar()
        for (base in listOf(0x0456, 0x0458)) {
            for (width in 1..3) {
                val raw = buildString {
                    append(base.toChar())
                    append(dot)
                    when (width) {
                        1 -> {
                            repeat(6) { append(dot) }
                            append(0x0323.toChar()) // Reorders ahead of the remaining dots.
                        }
                        2 -> {
                            append(0x006B.toChar())
                            repeat(6) { append(dot) }
                        }
                        3 -> {
                            append(0x00DF.toChar())
                            repeat(5) { append(dot) }
                        }
                    }
                }
                val upper = raw.uppercase(locale)
                assertTrue(upper.count { it == dot } == raw.count { it == dot } - 1)
                assertTrue(upper.count { it.isLetter() } == width)
                if (width == 3) assertTrue(raw.length == 8 && upper.length == 8)
                val reordered = java.text.Normalizer.normalize(upper, java.text.Normalizer.Form.NFD)
                if (width == 1) assertTrue(reordered != upper)
                for (form in setOf(upper, reordered)) {
                    assertReducerMasksEchoes(listOf(raw to form, form to raw), ambiguous = true)
                }
                assertReducerMasksEchoes(listOf(raw to raw, upper to upper))
            }
        }
    }

    @Test
    fun shortMarkedProjectionSurvivesIndependentExpansionAndCanonicalReordering() {
        val locale = java.util.Locale.forLanguageTag("lt")
        val dotted = 0x0456.toChar().toString() + 0x0307.toChar()
        val cluster = 0x1FB3.toChar().toString() + 0x0301.toChar() + 0x0323.toChar()
        val tail = 0x0307.toChar().toString().repeat(5)
        val raw = dotted + cluster + tail
        val partial = dotted.uppercase(locale) + cluster.uppercase() + tail
        val ordered = java.text.Normalizer.normalize(partial, java.text.Normalizer.Form.NFD)
        assertTrue(partial != ordered)
        assertReducerMasksEchoes(listOf(raw to ordered, ordered to raw))
    }

    @Test
    fun shortOrEmptyBaseSequencesDoNotSuppressUnrelatedFeedback() {
        val marks = 0x0301.toChar().toString().repeat(8)
        val dots = 0x0307.toChar().toString().repeat(8)
        for (raw in listOf(marks, 'e' + marks, dots, 'e' + dots, 'i' + dots)) {
            val input = ProviderApiKey.fromInput(raw)
            assertTrue(input.isAcceptable())
            assertTrue(input.isEchoedIn("Try $raw again."))
            assertTrue(input.redactFrom("Try $raw again.") == "Try <redacted-credential> again.")
            for (message in listOf("Please try again later.", "R\u00e9essayez plus tard.", "Retry later: x${dots.first()}")) {
                assertFalse(input.isEchoedIn(message))
                assertTrue(input.redactFrom(message) == message)
            }
        }
    }

    @Test
    fun unrelatedAccentsPreserveProviderSaveAndBothFeedbackSurfaces() {
        val label = "Network"
        val acute = 0x0301.toChar()
        for (width in 0..3) {
            val letters = label.take(width)
            for (mark in listOf(acute, 0x0307.toChar())) {
                val run = mark.toString().repeat(8 - width)
                val raw = letters + run
                val input = ProviderApiKey.fromInput(raw)
                assertTrue(input.isAcceptable())
                assertReducerMasksEchoes(listOf(raw to raw))
                val accented = label.take(2) + acute + label.drop(2)
                val names = listOf(
                    "$label Café", accented, label.first().toString() + acute + label.drop(1),
                    letters + run.dropLast(1) + 0x0300.toChar() + label.drop(width),
                    "$label via " + run + " hub",
                )
                for (name in names) {
                    if (width == 0 && name.contains(raw)) continue
                    val draft = ProviderDraft(null, name, ProviderKind.ASR, input)
                    val opened = SettingsSecondaryUiState(overlay = SettingsSecondaryOverlay.ProviderConfiguration(draft))
                    val validation = reduceSettingsSecondary(opened, SettingsSecondaryIntent.ValidateProvider)
                    val platform = validation.effect as SettingsSecondaryEffect.Platform
                    val request = platform.intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
                    assertTrue(request.credential.revealForCredentialAdapter() == raw)
                    fun finish(outcome: SettingsSecondaryCredentialOutcome) = reduceSettingsSecondary(
                        validation.state,
                        SettingsSecondaryIntent.CredentialValidationCompleted(request.requestId, request.draft, outcome),
                    )

                    val admitted = finish(SettingsSecondaryCredentialOutcome.Accepted(name))
                    val saved = (admitted.effect as SettingsSecondaryEffect.AutoSave).snapshot.providers.single()
                    assertTrue(saved.id == name && saved.name == name)
                    assertTrue(admitted.state.providers.single() == saved)
                    val message = "$name unavailable"
                    val rejected = finish(SettingsSecondaryCredentialOutcome.Rejected(message))
                    val editor = (rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
                    assertTrue(rejected.effect == null && rejected.state.toast == message)
                    assertTrue(editor.validationMessage == message)
                }
            }
        }
    }

    @Test
    fun independentlyExpandedEchoCanStartAndEndInsideLongerMarkRuns() {
        val acute = 0x0301.toChar().toString()
        val extra = 0x0300.toChar().toString()
        val cluster = 0x1FB3.toChar().toString() + acute
        val edge = acute.repeat(2)
        val tail = 0x006B.toChar() + edge
        val raw = edge + cluster + cluster + tail
        val partial = java.text.Normalizer.normalize(
            edge + cluster.uppercase() + cluster + tail, java.text.Normalizer.Form.NFD,
        )
        assertReducerMasksEchoes(listOf(raw to (extra + partial), partial to (extra + raw)), extra, ambiguous = true)
        val reordered = java.text.Normalizer.normalize(partial + 0x0323.toChar(), java.text.Normalizer.Form.NFD)
        assertReducerMasksEchoes(listOf(raw to reordered), ambiguous = true)
    }

    private fun assertReducerMasksEchoes(
        pairs: List<Pair<String, String>>,
        suffix: String = "",
        ambiguous: Boolean = false,
    ) {
        pairs.forEach { (raw, transformed) ->
            val echo = transformed + suffix
            val input = ProviderApiKey.fromInput(raw)
            assertTrue(input.revealForCredentialAdapter() == raw)
            assertTrue(input.isEchoedIn(echo))
            assertTrue(input.isEchoedIn("asr:$echo:row"))
            fun finish(name: String, outcome: SettingsSecondaryCredentialOutcome): SettingsSecondaryReduction {
                val draft = ProviderDraft(null, name, ProviderKind.ASR, input)
                val opened = SettingsSecondaryUiState(overlay = SettingsSecondaryOverlay.ProviderConfiguration(draft))
                val validation = reduceSettingsSecondary(opened, SettingsSecondaryIntent.ValidateProvider)
                val platform = validation.effect as SettingsSecondaryEffect.Platform
                assertTrue(requireNotNull(platform.autoSave).snapshot.providers.isEmpty())
                val request = platform.intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
                assertTrue(request.credential.revealForCredentialAdapter().toByteArray().contentEquals(raw.toByteArray()))
                return reduceSettingsSecondary(
                    validation.state,
                    SettingsSecondaryIntent.CredentialValidationCompleted(request.requestId, request.draft, outcome),
                )
            }

            listOf(
                finish("Cloud", SettingsSecondaryCredentialOutcome.Accepted(echo)),
                finish(echo, SettingsSecondaryCredentialOutcome.Accepted("asr:cloud")),
                finish("Cloud", SettingsSecondaryCredentialOutcome.Accepted("asr:$echo:row")),
                finish("Cloud $echo", SettingsSecondaryCredentialOutcome.Accepted("asr:cloud")),
            ).forEach { rejected ->
                assertTrue(rejected.effect == null)
                assertTrue(rejected.state.providers.isEmpty())
                assertTrue(rejected.state.persisted().providers.isEmpty())
                assertFalse(rejected.state.saving)
                assertTrue(rejected.state.pendingCredentialValidation == null)
                assertTrue(rejected.state.toast == "Provider identity was rejected.")
                val editor = (rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
                assertTrue(editor.validationMessage == rejected.state.toast)
            }
            val details = if (ambiguous) {
                listOf("Try $echo again.", "Try $raw or $echo again.")
            } else {
                listOf("Try $echo or $echo again.")
            }
            val expected = if (ambiguous) {
                "Provider error: <redacted-credential>. Check credentials and retry."
            } else {
                "Try <redacted-credential>$suffix or <redacted-credential>$suffix again."
            }
            for (detail in details) {
                val rejection = finish("Cloud", SettingsSecondaryCredentialOutcome.Rejected(detail))
                assertTrue(rejection.effect == null)
                val state = rejection.state
                assertTrue(state.pendingCredentialValidation == null && !state.saving)
                assertTrue(state.providers.isEmpty() && state.persisted().providers.isEmpty())
                val editor = (state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
                assertTrue(state.toast == expected && editor.validationMessage == expected)
            }
            val admitted = finish("Cloud", SettingsSecondaryCredentialOutcome.Accepted("asr:cloud"))
            val saved = (admitted.effect as SettingsSecondaryEffect.AutoSave).snapshot.providers.single()
            assertTrue(saved.id == "asr:cloud" && saved.name == "Cloud")
            assertTrue(admitted.state.providers.single().id == "asr:cloud")
            for (ordinary in listOf("Please try again later.", "Network error: retry in 1000 ms.")) {
                val safe = finish("Cloud", SettingsSecondaryCredentialOutcome.Rejected(ordinary)).state
                assertTrue(safe.toast == ordinary)
                val editor = (safe.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
                assertTrue(editor.validationMessage == ordinary)
            }
        }
    }

    @Test
    fun mountedEditorRequiresItsOwnAcknowledgedNonemptyEdit() {
        val generated = (1..10).joinToString("") { ('a'.code + it).toChar().toString() }
        val retained = ProviderDraft(null, "Cloud", ProviderKind.ASR, ProviderApiKey.fromInput(generated))
        val opened = SettingsSecondaryUiState(overlay = SettingsSecondaryOverlay.ProviderConfiguration(retained))
        assertFalse(retained.hasCurrentEdit(null)) // remounted, no visible edit
        val empty = ProviderApiKey.fromInput("")
        assertFalse(retained.hasCurrentEdit(empty))
        val cleared = reduceSettingsSecondary(opened, SettingsSecondaryIntent.SetProviderApiKey(empty)).state
        assertFalse((cleared.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft.hasCurrentEdit(empty))
        assertNull(reduceSettingsSecondary(cleared, SettingsSecondaryIntent.ValidateProvider).effect)

        val edit = ProviderApiKey.fromInput(generated)
        assertFalse(retained.hasCurrentEdit(edit)) // same text, different binding
        val updated = reduceSettingsSecondary(cleared, SettingsSecondaryIntent.SetProviderApiKey(edit)).state
        val draft = (updated.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
        assertTrue(draft.hasCurrentEdit(edit))
        val pending = reduceSettingsSecondary(updated, SettingsSecondaryIntent.ValidateProvider).state
        assertTrue(pending.pendingCredentialValidation?.credential === edit)
        assertNull(reduceSettingsSecondary(pending, SettingsSecondaryIntent.ValidateProvider).effect)
        val picker = reduceSettingsSecondary(updated, SettingsSecondaryIntent.OpenProviderPicker).state
        val back = reduceSettingsSecondary(picker, SettingsSecondaryIntent.CancelProviderPicker).state
        assertFalse((back.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft.hasCurrentEdit(edit))
    }

    @Test
    fun networkRetryPunctuationSurvivesButUntrustedAssignmentsDoNot() {
        val (pending, request) = pendingCredentialValidation()
        fun feedback(message: String): List<String?> {
            val result = reduceSettingsSecondary(
                pending,
                SettingsSecondaryIntent.CredentialValidationCompleted(
                    request.requestId, request.draft, SettingsSecondaryCredentialOutcome.Rejected(message),
                ),
            ).state
            val draft = (result.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
            return listOf(result.toast, draft.validationMessage)
        }
        val delay = "1" + "0".repeat(3)
        listOf(
            "Network error: retry in $delay ms.",
            "Network timeout: try again after ${delay}0 milliseconds",
            "Network unavailable: please retry in ${delay}00ms",
            "Network failure: retry after ${delay}0000milliseconds.",
            "Network error: retry in 30 seconds.",
            "Network error: retry in 500 ms.",
            "Network timeout: try again after 1 millisecond.",
            "Network unavailable: please retry in 50ms",
            "Network failure: retry after 250 milliseconds",
            "Network error: retry at 12:30",
            "Network timeout: Try again at 09:05:30 UTC.",
            "Network unavailable: please retry later",
        ).forEach { diagnostic ->
            assertTrue(feedback(diagnostic).all { it == diagnostic })
        }
        val marker = (1..4).joinToString("") { ('a'.code + it).toChar().toString() }
        listOf(
            "Network error: $marker",
            "Network error: retry at 23:60",
            "Network error: retry in 500 ms=$marker",
            "Network error: retry in 500 ms. field=$marker",
            "Network error: retry in 500 msx",
            "Network error: retry in $delay msx",
            "Network error: retry in ${delay}00ms=$marker",
            "Network error: retry in ${delay}0000milliseconds. field=$marker",
            "Network error: retry in ${delay}00000 ms",
            "Network error: retry in $delay seconds",
            "Network error: retry in some milliseconds",
            "Network error: retry in 30s; access_tokens=$marker",
            "Network error: retry at 12:30 field=$marker",
            "Network error: retry in " + "1".repeat(32) + " seconds",
        ).forEach { diagnostic ->
            feedback(diagnostic).forEach { message ->
                assertTrue(requireNotNull(message).contains("Check credentials and retry"))
                assertFalse(requireNotNull(message).contains(marker))
            }
        }
    }

    @Test
    fun pluralQuotedAndUnknownAssignmentsFailClosedOnBothSurfaces() {
        val (pending, request) = pendingCredentialValidation()
        val marker = listOf('q', '7', 'z').joinToString("")
        listOf(
            "access_tokens=$marker",
            "client_secrets: '$marker'",
            "\"service_access_tokens\": \"$marker\"",
            "'client-secrets' = '$marker'",
            "customTokens $marker",
            "unrecognized_field=$marker",
        ).forEach { detail ->
            val state = reduceSettingsSecondary(
                pending,
                SettingsSecondaryIntent.CredentialValidationCompleted(
                    request.requestId, request.draft, SettingsSecondaryCredentialOutcome.Rejected(detail),
                ),
            ).state
            val draft = (state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
            listOf(state.toast, draft.validationMessage).forEach { feedback ->
                assertFalse(requireNotNull(feedback).contains(marker))
                assertTrue(requireNotNull(feedback).contains("Check credentials and retry"))
            }
        }
    }

    @Test
    fun normalizedEchoIsRemovedFromToastAndDraftWithoutLosingSafeFeedback() {
        val sample = listOf("Mixed", "Example", "Letters").joinToString("")
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput(sample)))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider).state
        val request = requireNotNull(pending.pendingCredentialValidation)
        listOf(sample, sample.lowercase(), sample.uppercase()).forEach { echo ->
            val rejected = reduceSettingsSecondary(
                pending,
                SettingsSecondaryIntent.CredentialValidationCompleted(
                    request.requestId, request.draft, SettingsSecondaryCredentialOutcome.Rejected("Try again after $echo"),
                ),
            ).state
            val draft = (rejected.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
            listOf(rejected.toast, draft.validationMessage).forEach { feedback ->
                assertFalse(requireNotNull(feedback).contains(sample, ignoreCase = true))
                assertTrue(feedback == "Try again after <redacted-credential>")
            }
        }
    }

    @Test
    fun changingEngineOnlyExpiresItsOwnModelNotification() {
        val switch = SettingsSecondaryIntent.SelectVoiceEngine(VoiceEngine.WHISPER)
        val provider = ProviderUi("asr:one", "One", ProviderKind.ASR)
        val initial = SettingsSecondaryUiState(providers = listOf(provider))
        val issued = reduceSettingsSecondary(initial, SettingsSecondaryIntent.CheckVoiceModel)
        val request = (issued.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        listOf(
            SettingsSecondaryModelCheckOutcome.Completed(true),
            SettingsSecondaryModelCheckOutcome.Completed(false),
            SettingsSecondaryModelCheckOutcome.Completed(true, "Provider restored"),
            SettingsSecondaryModelCheckOutcome.Failed("Try again"),
        ).forEach { outcome ->
            val completion = SettingsSecondaryIntent.ModelCheckCompleted(request.requestId, request.engine, outcome)
            val result = reduceSettingsSecondary(issued.state, completion).state
            assertTrue(result.toast != null)
            val same = reduceSettingsSecondary(result, SettingsSecondaryIntent.SelectVoiceEngine(request.engine)).state
            assertEquals(result, same)
            val changed = reduceSettingsSecondary(same, switch).state
            assertNull(changed.toast)
            assertEquals(VoiceModelStatus(), changed.voice.model)
            assertEquals(result.toast, reduceSettingsSecondary(result.copy(toast = result.toast), switch).state.toast)

            val deleted = reduceSettingsSecondary(issued.state, SettingsSecondaryIntent.DeleteProvider(provider.id)).state
            val newer = reduceSettingsSecondary(deleted, completion).state
            val switched = reduceSettingsSecondary(newer, switch).state
            assertEquals(SETTINGS_SECONDARY_PROVIDER_REMOVED_TOAST, switched.toast)
            val restored = reduceSettingsSecondary(switched, SettingsSecondaryIntent.UndoDeleteProvider).state
            assertEquals(listOf(provider), restored.providers)
            val undone = reduceSettingsSecondary(newer, SettingsSecondaryIntent.UndoDeleteProvider).state
            assertEquals("Provider restored", reduceSettingsSecondary(undone, switch).state.toast)
        }
    }

    @Test
    fun cancellingCapturePortalKeepsTheCurrentMethod() {
        val initial = SettingsSecondaryUiState()
        val opened = reduceSettingsSecondary(initial, SettingsSecondaryIntent.OpenCaptureMethodPortal)
        assertTrue(opened.state.isOverlayOpen)
        assertEquals(SettingsSecondaryReduction(initial), reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.CloseOverlay))
    }

    @Test
    fun acceptedIdentityCannotPublishAnEchoOfThePendingCredential() {
        val sample = listOf("sample", "value").joinToString("-")
        fun complete(name: String, returnedId: String?): SettingsSecondaryReduction {
            val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
            val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName(name))
            val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput(sample)))
            val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
            val request = requireNotNull(pending.state.pendingCredentialValidation)
            return reduceSettingsSecondary(
                pending.state,
                SettingsSecondaryIntent.CredentialValidationCompleted(
                    request.requestId, request.draft, SettingsSecondaryCredentialOutcome.Accepted(returnedId),
                ),
            )
        }
        listOf(
            complete("Cloud", sample),
            complete("Cloud", "asr:$sample:echo"),
            complete("Sample Value", null), // Generated slug, not a literal match in the draft name.
            complete(sample, "asr:cloud"),
        ).forEach { rejected ->
            assertNull(rejected.effect)
            assertTrue(rejected.state.persisted().providers.isEmpty())
            assertFalse(rejected.state.saving)
            assertNull(rejected.state.pendingCredentialValidation)
            val draft = (rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
            assertEquals("Provider identity was rejected.", draft.validationMessage)
            assertEquals(draft.validationMessage, rejected.state.toast)
            val retry = reduceSettingsSecondary(rejected.state, SettingsSecondaryIntent.ValidateProvider)
            assertTrue(retry.effect is SettingsSecondaryEffect.Platform)
        }
        listOf(complete("Cloud", null), complete("Cloud", "asr:cloud")).forEach { accepted ->
            val save = accepted.effect as SettingsSecondaryEffect.AutoSave
            assertEquals("asr:cloud", save.snapshot.providers.single().id)
            assertFalse(accepted.state.isOverlayOpen)
        }
    }

    @Test
    fun multilineRejectionLeavesCancelAndRetryAvailable() {
        val (pending, request) = pendingCredentialValidation()
        val rejected = reduceSettingsSecondary(
            pending,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                request.requestId, request.draft, SettingsSecondaryCredentialOutcome.Rejected("Retry\n".repeat(40)),
            ),
        ).state
        val draft = (rejected.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
        assertTrue(requireNotNull(draft.validationMessage).contains('\n'))
        assertNull(rejected.pendingCredentialValidation)
        assertFalse(reduceSettingsSecondary(rejected, SettingsSecondaryIntent.CloseOverlay).state.isOverlayOpen)
        assertTrue(reduceSettingsSecondary(rejected, SettingsSecondaryIntent.ValidateProvider).state.saving)
    }

    @Test
    fun restoredModelFailureIsRetryableAndNotACompletedNegative() {
        fun roundTrip(outcome: SettingsSecondaryModelCheckOutcome): SettingsSecondaryUiState {
            val issued = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
            val request = (issued.effect as SettingsSecondaryEffect.CheckVoiceModel).request
            val result = reduceSettingsSecondary(
                issued.state,
                SettingsSecondaryIntent.ModelCheckCompleted(request.requestId, request.engine, outcome),
            )
            val restored = restoreSettingsSecondary((result.effect as SettingsSecondaryEffect.AutoSave).snapshot)
            assertEquals(result.state.voice.model, restored.voice.model)
            return restored
        }
        assertFalse(VoiceModelStatus().retryableFailure)
        val failed = roundTrip(SettingsSecondaryModelCheckOutcome.Failed(""))
        assertTrue(failed.voice.model.retryableFailure)
        assertFalse(failed.voice.model.checked)
        assertFalse(failed.voice.model.available)
        assertFalse(failed.voice.model.message.isNullOrBlank())
        val retry = reduceSettingsSecondary(failed, SettingsSecondaryIntent.CheckVoiceModel)
        assertTrue(retry.state.voice.model.checking)
        assertFalse(retry.state.voice.model.retryableFailure)
        assertTrue(retry.effect is SettingsSecondaryEffect.CheckVoiceModel)
        listOf(false, true).forEach { available ->
            val completed = roundTrip(SettingsSecondaryModelCheckOutcome.Completed(available, "Result"))
            assertTrue(completed.voice.model.checked)
            assertEquals(available, completed.voice.model.available)
            assertFalse(completed.voice.model.retryableFailure)
        }
    }

    @Test
    fun snapshotsAndNamedCopiesOwnTheirProviderLists() {
        val provider = ProviderUi("asr:one", "One", ProviderKind.ASR)
        val input = mutableListOf(provider)
        val ui = SettingsSecondaryUiState(providers = input)
        val persisted = SettingsSecondaryPersistedState(
            voice = ui.voice,
            keyboard = ui.keyboard,
            pipeline = ui.pipeline,
            providers = input,
        )
        val uiCopy = ui.copy(providers = input)
        val persistedCopy = persisted.copy(providers = input)
        val uiHash = ui.hashCode()
        val persistedHash = persisted.hashCode()
        input.add(provider)

        assertEquals(uiHash, ui.hashCode())
        assertEquals(persistedHash, persisted.hashCode())
        assertEquals(ui, uiCopy)
        assertEquals(persisted, persistedCopy)
        assertEquals(ui, restoreSettingsSecondary(persistedCopy))
        listOf(ui.providers, uiCopy.providers, persisted.providers, persistedCopy.providers).forEach { snapshot ->
            assertEquals(listOf(provider), snapshot)
            assertThrows(UnsupportedOperationException::class.java) {
                (snapshot as MutableList<ProviderUi>).clear()
            }
        }
        assertThrows(IllegalArgumentException::class.java) { ui.copy(providers = input) }
        assertThrows(IllegalArgumentException::class.java) { persisted.copy(providers = input) }
        val toggled = reduceSettingsSecondary(ui, SettingsSecondaryIntent.ToggleProvider(provider.id))
        assertEquals(listOf(provider.copy(enabled = false)), toggled.state.providers)
        assertEquals(listOf(provider), ui.providers)
        assertTrue(toggled.effect is SettingsSecondaryEffect.AutoSave)
    }

    @Test
    fun descriptorBeforeShortCredentialNeverReachesDraftOrToast() {
        val (pending, request) = pendingCredentialValidation()
        listOf(
            "token access_token: q7z",
            "credential token refresh_token: q7z",
            "SECRET\tclient_secret: q7z",
            "password api_key: 'q7z'",
            "token=access_token: q7z",
            "token access_token: q7z" + "x".repeat(4096),
        ).forEach { detail ->
            val rejected = reduceSettingsSecondary(
                pending,
                SettingsSecondaryIntent.CredentialValidationCompleted(
                    request.requestId,
                    request.draft,
                    SettingsSecondaryCredentialOutcome.Rejected("Provider error $detail"),
                ),
            ).state
            val draft = (rejected.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
            val feedback = requireNotNull(rejected.toast)
            assertEquals(feedback, draft.validationMessage)
            assertFalse(feedback.contains("q7z"))
            assertTrue(feedback.contains("Check credentials and retry"))
            assertTrue(feedback.length <= SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS)
        }
    }

    @Test
    fun portalsRejectBackgroundActionsButAdmitActiveControlsAndCompletions() {
        val checking = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
        val request = (checking.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        val opened = reduceSettingsSecondary(checking.state, SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Draft")).state
        val picker = reduceSettingsSecondary(named, SettingsSecondaryIntent.OpenProviderPicker).state
        val capture = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenCaptureMethodPortal).state
        val (pending, validation) = pendingCredentialValidation()
        listOf(named, picker, capture, pending).forEach { modal ->
            listOf(
                SettingsSecondaryIntent.OpenCaptureMethodPortal,
                SettingsSecondaryIntent.OpenProviderConfiguration(null),
                SettingsSecondaryIntent.RequestMicrophonePermission,
                SettingsSecondaryIntent.CheckVoiceModel,
                SettingsSecondaryIntent.SetKeyboardHeight(DictusSnapLevel.HIGH),
                SettingsSecondaryIntent.SelectPipeline(PipelineMode.MULTIMODAL),
            ).forEach { action ->
                assertEquals(SettingsSecondaryReduction(modal), reduceSettingsSecondary(modal, action))
            }
        }
        val completed = reduceSettingsSecondary(
            picker,
            SettingsSecondaryIntent.ModelCheckCompleted(
                request.requestId, request.engine, SettingsSecondaryModelCheckOutcome.Completed(true),
            ),
        )
        assertTrue(completed.state.voice.model.available)
        assertTrue(completed.effect is SettingsSecondaryEffect.AutoSave)
        val returned = reduceSettingsSecondary(completed.state, SettingsSecondaryIntent.CancelProviderPicker)
        assertEquals(named.overlay, returned.state.overlay)
        val accepted = reduceSettingsSecondary(
            pending,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                validation.requestId, validation.draft, SettingsSecondaryCredentialOutcome.Accepted("asr:one"),
            ),
        )
        assertFalse(accepted.state.isOverlayOpen)
        assertTrue(accepted.effect is SettingsSecondaryEffect.AutoSave)
    }

    @Test
    fun eachSavedHeightHasADistinctIncreasingPreview() {
        val heights = DictusSnapLevel.entries.map { level ->
            val changed = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.SetKeyboardHeight(level))
            val saved = (changed.effect as SettingsSecondaryEffect.AutoSave).snapshot.keyboard.height
            assertEquals(level, saved)
            saved.previewHeightDp
        }
        assertEquals(listOf(92, 107, 122, 137), heights)
    }

    @Test
    fun voiceChangesAutoSaveAndCapturePortalSelectionClosesPortal() {
        val voice = reduceSettingsSecondary(
            SettingsSecondaryUiState(),
            SettingsSecondaryIntent.SelectVoiceEngine(VoiceEngine.DICTUS),
        )
        assertEquals(VoiceEngine.DICTUS, voice.state.voice.engine)
        assertTrue(voice.effect is SettingsSecondaryEffect.AutoSave)

        val portal = reduceSettingsSecondary(
            voice.state,
            SettingsSecondaryIntent.OpenCaptureMethodPortal,
        )
        val selected = reduceSettingsSecondary(
            portal.state,
            SettingsSecondaryIntent.SelectCaptureMethod(CaptureMethod.AUTOMATIC),
        )
        assertEquals(CaptureMethod.AUTOMATIC, selected.state.voice.captureMethod)
        assertEquals(SettingsSecondaryOverlay.None, selected.state.overlay)
    }

    @Test
    fun keyboardResetRestoresFourStepDictusContractInPlace() {
        val changed = reduceSettingsSecondary(
            SettingsSecondaryUiState(),
            SettingsSecondaryIntent.SetKeyboardHeight(DictusSnapLevel.HIGH),
        ).state
        val reset = reduceSettingsSecondary(changed, SettingsSecondaryIntent.ResetKeyboard)
        assertEquals(KeyboardSettingsState.DEFAULT, reset.state.keyboard)
        assertEquals(DictusSnapLevel.entries.size, SettingsSecondaryStaticContract().keyboardSnapCount)
        assertTrue(reset.effect is SettingsSecondaryEffect.AutoSave)
    }

    @Test
    fun modelCheckUsesTypedEffectAndConfirmedOutcomeUpdatesInPlace() {
        val checking = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
        assertTrue(checking.state.voice.model.checking)
        assertTrue(checking.effect is SettingsSecondaryEffect.CheckVoiceModel)
        val checkEffect = checking.effect as SettingsSecondaryEffect.CheckVoiceModel
        val request = checkEffect.request
        val issuedSnapshot = checkEffect.autoSave.snapshot
        assertEquals(checking.state.persisted(), issuedSnapshot)
        assertEquals(request.requestId, issuedSnapshot.nextModelCheckRequestId)
        assertFalse(issuedSnapshot.voice.model.checking)
        val completed = reduceSettingsSecondary(
            checking.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                requestId = request.requestId,
                engine = request.engine,
                outcome = SettingsSecondaryModelCheckOutcome.Completed(true),
            ),
        )
        assertTrue(completed.state.voice.model.available)
        assertFalse(completed.state.voice.model.checking)
        assertEquals("Model is ready", completed.state.toast)
        val save = completed.effect as SettingsSecondaryEffect.AutoSave
        assertEquals(completed.state.persisted(), save.snapshot)
    }

    @Test
    fun failedModelCheckAutosavesItsResultAndNewerRemovalUndoSurvivesCompletion() {
        val provider = ProviderUi("asr:old", "Old", ProviderKind.ASR)
        val checking = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(provider)),
            SettingsSecondaryIntent.CheckVoiceModel,
        )
        val request = (checking.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        val deleted = reduceSettingsSecondary(
            checking.state,
            SettingsSecondaryIntent.DeleteProvider(provider.id),
        )
        val completed = reduceSettingsSecondary(
            deleted.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                request.requestId,
                request.engine,
                SettingsSecondaryModelCheckOutcome.Failed("native unavailable"),
            ),
        )
        assertFalse(completed.state.voice.model.checked)
        assertTrue(completed.state.voice.model.retryableFailure)
        assertFalse(completed.state.voice.model.checking)
        assertNull(completed.state.pendingModelCheckRequestId)
        assertNull(completed.state.pendingModelCheckDeleteGeneration)
        assertEquals(SETTINGS_SECONDARY_PROVIDER_REMOVED_TOAST, completed.state.toast)
        assertEquals(provider, completed.state.lastDeletedProvider)
        assertEquals(listOf(provider), reduceSettingsSecondary(completed.state, SettingsSecondaryIntent.UndoDeleteProvider).state.providers)
        val save = completed.effect as SettingsSecondaryEffect.AutoSave
        assertEquals(completed.state.persisted(), save.snapshot)
    }

    @Test
    fun successfulModelCheckPreservesNewerRemovalUndoState() {
        val provider = ProviderUi("asr:old", "Old", ProviderKind.ASR)
        val checking = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(provider)),
            SettingsSecondaryIntent.CheckVoiceModel,
        )
        val request = (checking.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        val deleted = reduceSettingsSecondary(
            checking.state,
            SettingsSecondaryIntent.DeleteProvider(provider.id),
        )
        val completed = reduceSettingsSecondary(
            deleted.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                request.requestId,
                request.engine,
                SettingsSecondaryModelCheckOutcome.Completed(true, "ready"),
            ),
        )
        assertTrue(completed.state.voice.model.available)
        assertEquals(SETTINGS_SECONDARY_PROVIDER_REMOVED_TOAST, completed.state.toast)
        assertEquals(provider, completed.state.lastDeletedProvider)
        assertNull(completed.state.pendingModelCheckDeleteGeneration)
        val save = completed.effect as SettingsSecondaryEffect.AutoSave
        assertEquals(completed.state.persisted(), save.snapshot)
    }

    @Test
    fun modelCheckBoundsUntrustedMessagesBeforeStateInsertion() {
        val checking = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
        val completed = reduceSettingsSecondary(
            checking.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                requestId = (checking.effect as SettingsSecondaryEffect.CheckVoiceModel).request.requestId,
                engine = (checking.effect as SettingsSecondaryEffect.CheckVoiceModel).request.engine,
                outcome = SettingsSecondaryModelCheckOutcome.Completed(
                    available = false,
                    message = "x".repeat(SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS + 1),
                ),
            ),
        )
        assertEquals(
            SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS,
            completed.state.voice.model.message!!.codePointCount(0, completed.state.voice.model.message.length),
        )
        assertEquals(
            SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS,
            completed.state.toast!!.codePointCount(0, completed.state.toast.length),
        )
    }

    @Test
    fun modelFeedbackUsesOnlyTheVisibleCodePointPrefixForBothOutcomes() {
        val checking = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
        val request = (checking.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        fun finish(outcome: SettingsSecondaryModelCheckOutcome): SettingsSecondaryUiState {
            val result = reduceSettingsSecondary(
                checking.state,
                SettingsSecondaryIntent.ModelCheckCompleted(request.requestId, request.engine, outcome),
            )
            val save = result.effect as SettingsSecondaryEffect.AutoSave
            assertEquals(result.state.voice.model, save.snapshot.voice.model)
            assertNull(result.state.pendingModelCheckRequestId)
            return result.state
        }

        val limit = SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS
        val hidden = " ".repeat(limit) + "unseen".repeat(4096)
        for (available in listOf(true, false)) {
            val done = finish(SettingsSecondaryModelCheckOutcome.Completed(available, hidden))
            assertNull(done.voice.model.message)
            assertEquals(if (available) "Model is ready" else "Model is unavailable", done.toast)
        }
        val failed = finish(SettingsSecondaryModelCheckOutcome.Failed(hidden))
        assertTrue(failed.voice.model.retryableFailure)
        assertEquals("System voice model check failed.", failed.toast)
        assertEquals(failed.toast, failed.voice.model.message)

        val prefix = String(Character.toChars(0x1F399)).repeat(limit)
        for ((input, expected) in listOf("Check again later" to "Check again later", (prefix + "!") to prefix)) {
            listOf(
                finish(SettingsSecondaryModelCheckOutcome.Completed(false, input)),
                finish(SettingsSecondaryModelCheckOutcome.Failed(input)),
            ).forEach {
                assertEquals(expected, it.toast)
                assertEquals(expected, it.voice.model.message)
            }
        }
    }

    @Test
    fun modelCheckCompletionIsFencedToTheIssuedEngineAndBlankSuccessStaysSuccessful() {
        val checking = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
        val request = (checking.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        val stale = reduceSettingsSecondary(
            reduceSettingsSecondary(checking.state, SettingsSecondaryIntent.SelectVoiceEngine(VoiceEngine.WHISPER)).state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                requestId = request.requestId,
                engine = request.engine,
                outcome = SettingsSecondaryModelCheckOutcome.Completed(true),
            ),
        )
        assertEquals(VoiceEngine.WHISPER, stale.state.voice.engine)
        assertFalse(stale.state.voice.model.checked)
        assertNull(stale.effect)

        val second = reduceSettingsSecondary(stale.state, SettingsSecondaryIntent.CheckVoiceModel)
        val secondRequest = (second.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        val success = reduceSettingsSecondary(
            second.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                requestId = secondRequest.requestId,
                engine = secondRequest.engine,
                outcome = SettingsSecondaryModelCheckOutcome.Completed(true, "  "),
            ),
        )
        assertTrue(success.state.voice.model.available)
        assertEquals("Model is ready", success.state.toast)
        assertNull(success.state.voice.model.message)
    }

    @Test
    fun persistedSnapshotClearsInFlightModelCheckWithoutLosingCompletedStatus() {
        val checking = reduceSettingsSecondary(
            SettingsSecondaryUiState(voice = VoiceSettingsState(engine = VoiceEngine.WHISPER)),
            SettingsSecondaryIntent.CheckVoiceModel,
        )
        assertTrue(checking.state.voice.model.checking)
        assertFalse(checking.state.persisted().voice.model.checking)
        assertTrue(checking.state.voice.model.checking)

        val restored = restoreSettingsSecondary(checking.state.persisted())
        assertFalse(restored.voice.model.checking)
        val retried = reduceSettingsSecondary(restored, SettingsSecondaryIntent.CheckVoiceModel)
        val retryRequest = (retried.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        assertTrue(retried.state.voice.model.checking)

        val completed = reduceSettingsSecondary(
            retried.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                requestId = retryRequest.requestId,
                engine = retryRequest.engine,
                outcome = SettingsSecondaryModelCheckOutcome.Completed(true, "Whisper ready"),
            ),
        )
        val persisted = completed.state.persisted().voice.model
        assertFalse(persisted.checking)
        assertTrue(persisted.checked)
        assertTrue(persisted.available)
        assertEquals("Whisper ready", persisted.message)
    }

    @Test
    fun restoredSettingsKeepModelRequestIdsMonotonicAndRejectStalePreRestoreCompletion() {
        val checking = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
        val checkEffect = checking.effect as SettingsSecondaryEffect.CheckVoiceModel
        val staleRequest = checkEffect.request
        val persisted = checkEffect.autoSave.snapshot
        assertEquals(checking.state.persisted(), persisted)
        assertEquals(staleRequest.requestId, persisted.nextModelCheckRequestId)
        assertFalse(persisted.voice.model.checking)

        val restored = restoreSettingsSecondary(persisted)
        assertEquals(staleRequest.requestId, restored.nextModelCheckRequestId)
        val retried = reduceSettingsSecondary(restored, SettingsSecondaryIntent.CheckVoiceModel)
        val retryRequest = (retried.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        assertEquals(staleRequest.engine, retryRequest.engine)
        assertEquals(staleRequest.requestId + 1, retryRequest.requestId)

        val stale = reduceSettingsSecondary(
            retried.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                requestId = staleRequest.requestId,
                engine = staleRequest.engine,
                outcome = SettingsSecondaryModelCheckOutcome.Completed(true, "stale"),
            ),
        )
        assertEquals(retried.state, stale.state)
        assertNull(stale.effect)
        assertTrue(stale.state.voice.model.checking)
        assertFalse(stale.state.voice.model.checked)

        val completed = reduceSettingsSecondary(
            retried.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                requestId = retryRequest.requestId,
                engine = retryRequest.engine,
                outcome = SettingsSecondaryModelCheckOutcome.Completed(true, "fresh"),
            ),
        )
        assertTrue(completed.state.voice.model.available)
        assertEquals("fresh", completed.state.voice.model.message)
        assertNull(completed.state.pendingModelCheckRequestId)
    }

    @Test
    fun restoringLastAutoSaveSnapshotAfterModelCheckIssuanceKeepsRetryFenced() {
        val checking = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.CheckVoiceModel)
        val issued = checking.effect as SettingsSecondaryEffect.CheckVoiceModel
        val staleRequest = issued.request
        val restored = restoreSettingsSecondary(issued.autoSave.snapshot)
        assertEquals(staleRequest.requestId, restored.nextModelCheckRequestId)
        assertFalse(restored.voice.model.checking)

        val retried = reduceSettingsSecondary(restored, SettingsSecondaryIntent.CheckVoiceModel)
        val retryRequest = (retried.effect as SettingsSecondaryEffect.CheckVoiceModel).request
        assertEquals(staleRequest.requestId + 1, retryRequest.requestId)

        val preRestoreCompletion = reduceSettingsSecondary(
            retried.state,
            SettingsSecondaryIntent.ModelCheckCompleted(
                requestId = staleRequest.requestId,
                engine = staleRequest.engine,
                outcome = SettingsSecondaryModelCheckOutcome.Completed(true, "pre-restore"),
            ),
        )
        assertEquals(retried.state, preRestoreCompletion.state)
        assertNull(preRestoreCompletion.effect)
        assertTrue(retryRequest.requestId > staleRequest.requestId)
    }

    @Test
    fun restoredSettingsKeepCredentialRequestIdsMonotonicAndRejectStalePreRestoreCompletion() {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val pendingEffect = pending.effect as SettingsSecondaryEffect.Platform
        val staleRequest = pendingEffect.intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val persisted = requireNotNull(pendingEffect.autoSave).snapshot
        assertEquals(pending.state.persisted(), persisted)
        assertEquals(staleRequest.requestId, persisted.nextCredentialValidationRequestId)

        val restored = restoreSettingsSecondary(persisted)
        assertEquals(staleRequest.requestId, restored.nextCredentialValidationRequestId)
        assertFalse(restored.saving)
        assertNull(restored.pendingCredentialValidation)

        val reopened = reduceSettingsSecondary(restored, SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val restoredNamed = reduceSettingsSecondary(reopened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val restoredKeyed = reduceSettingsSecondary(restoredNamed.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val retried = reduceSettingsSecondary(restoredKeyed.state, SettingsSecondaryIntent.ValidateProvider)
        val retryRequest = (retried.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        assertEquals(staleRequest.draft, retryRequest.draft)
        assertEquals(staleRequest.requestId + 1, retryRequest.requestId)

        val stale = reduceSettingsSecondary(
            retried.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = staleRequest.requestId,
                draft = staleRequest.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted("asr:stale"),
            ),
        )
        assertEquals(retried.state, stale.state)
        assertNull(stale.effect)
        assertTrue(stale.state.saving)
        assertTrue(stale.state.providers.isEmpty())
        assertEquals(retryRequest.requestId, stale.state.pendingCredentialValidation?.requestId)

        val accepted = reduceSettingsSecondary(
            retried.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = retryRequest.requestId,
                draft = retryRequest.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted("asr:cloud"),
            ),
        )
        assertEquals("asr:cloud", accepted.state.providers.single().id)
        assertTrue(accepted.effect is SettingsSecondaryEffect.AutoSave)
    }

    @Test
    fun restoringLastAutoSaveSnapshotAfterCredentialIssuanceKeepsRetryFenced() {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val effect = pending.effect as SettingsSecondaryEffect.Platform
        val staleRequest = effect.intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val issuedSnapshot = requireNotNull(effect.autoSave).snapshot
        assertEquals(staleRequest.requestId, issuedSnapshot.nextCredentialValidationRequestId)
        assertEquals(pending.state.persisted(), issuedSnapshot)

        val restored = restoreSettingsSecondary(issuedSnapshot)
        assertEquals(staleRequest.requestId, restored.nextCredentialValidationRequestId)
        assertNull(restored.pendingCredentialValidation)
        assertFalse(restored.saving)
        val reopened = reduceSettingsSecondary(restored, SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val restoredNamed = reduceSettingsSecondary(reopened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val restoredKeyed = reduceSettingsSecondary(restoredNamed.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val retried = reduceSettingsSecondary(restoredKeyed.state, SettingsSecondaryIntent.ValidateProvider)
        val retryRequest = (retried.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        assertEquals(staleRequest.requestId + 1, retryRequest.requestId)
        assertEquals(staleRequest.draft, retryRequest.draft)

        val preRestoreCompletion = reduceSettingsSecondary(
            retried.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = staleRequest.requestId,
                draft = staleRequest.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted("asr:pre-restore"),
            ),
        )
        assertEquals(retried.state, preRestoreCompletion.state)
        assertNull(preRestoreCompletion.effect)
        assertTrue(preRestoreCompletion.state.saving)
        assertTrue(preRestoreCompletion.state.providers.isEmpty())
    }

    @Test
    fun providerQueryBoundUsesCodePointsWithoutSplittingSupplementaryCharacters() {
        val source = "a".repeat(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS - 1) + "😀"
        val bounded = source.takeCodePoints(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS)
        assertEquals(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS, bounded.codePointCount(0, bounded.length))
        assertFalse(bounded.toCharArray().lastOrNull()?.isHighSurrogate() == true)
    }

    @Test
    fun providerDeleteAndUndoUseTypedEffectsWithoutInventingUnknownIds() {
        val provider = ProviderUi("asr:one", "One", ProviderKind.ASR)
        val initial = SettingsSecondaryUiState(providers = listOf(provider))
        val unknown = reduceSettingsSecondary(initial, SettingsSecondaryIntent.DeleteProvider("missing"))
        assertEquals(initial, unknown.state)
        assertNull(unknown.effect)

        val deleted = reduceSettingsSecondary(initial, SettingsSecondaryIntent.DeleteProvider(provider.id))
        assertTrue(deleted.state.providers.isEmpty())
        assertTrue(deleted.effect is SettingsSecondaryEffect.DeleteProvider)
        val restored = reduceSettingsSecondary(deleted.state, SettingsSecondaryIntent.UndoDeleteProvider)
        assertEquals(listOf(provider), restored.state.providers)
        val restoreEffect = restored.effect as SettingsSecondaryEffect.RestoreProvider
        assertEquals(provider, restoreEffect.provider)
        assertEquals(restored.state.persisted(), restoreEffect.snapshot)
    }

    @Test
    fun undoDeleteEffectCarriesRestoredProviderAndResultingSnapshot() {
        val first = ProviderUi("asr:first", "First", ProviderKind.ASR)
        val middle = ProviderUi("llm:middle", "Middle", ProviderKind.LLM, enabled = false, configured = true)
        val last = ProviderUi("omni:last", "Last", ProviderKind.OMNI)
        val initial = SettingsSecondaryUiState(providers = listOf(first, middle, last))
        val deleted = reduceSettingsSecondary(initial, SettingsSecondaryIntent.DeleteProvider(middle.id))
        val deleteEffect = deleted.effect as SettingsSecondaryEffect.DeleteProvider
        assertEquals(listOf(first.id, last.id), deleteEffect.snapshot.providers.map { it.id })

        val restored = reduceSettingsSecondary(deleted.state, SettingsSecondaryIntent.UndoDeleteProvider)
        val restoreEffect = restored.effect as SettingsSecondaryEffect.RestoreProvider
        assertEquals(middle, restoreEffect.provider)
        assertEquals(listOf(first.id, middle.id, last.id), restoreEffect.snapshot.providers.map { it.id })
        assertEquals(restored.state.persisted(), restoreEffect.snapshot)
        assertFalse(restored.state.saving)
    }

    @Test
    fun duplicateValidateIsIgnoredWhileCredentialValidationIsPending() {
        val (pendingState, request) = pendingCredentialValidation()
        val repeated = reduceSettingsSecondary(pendingState, SettingsSecondaryIntent.ValidateProvider)
        assertEquals(pendingState, repeated.state)
        assertNull(repeated.effect)
        assertEquals(request.requestId, pendingState.pendingCredentialValidation?.requestId)
    }

    @Test
    fun editingRejectsAReturnedIdentityThatDoesNotMatchTheDraftTarget() {
        val existing = ProviderUi("llm:cloud", "Cloud", ProviderKind.LLM, enabled = false, configured = true)
        val opened = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(existing)),
            SettingsSecondaryIntent.OpenProviderConfiguration(existing.id),
        )
        val keyed = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val message = "Provider identity does not match the provider being edited."
        val rejected = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted("asr:other"),
            ),
        )
        assertEquals(listOf(existing), rejected.state.providers)
        assertFalse(rejected.state.saving)
        assertNull(rejected.effect)
        assertEquals(message, rejected.state.toast)
        val overlay = rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration
        assertEquals(message, overlay.draft.validationMessage)
    }

    @Test
    fun addingRejectsAnIdentityThatCollidesWithAnExistingProvider() {
        val existing = ProviderUi("asr:cloud", "Cloud", ProviderKind.ASR, enabled = false, configured = true)
        val opened = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(existing)),
            SettingsSecondaryIntent.OpenProviderConfiguration(null),
        )
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val rejected = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted(null),
            ),
        )
        assertEquals(listOf(existing), rejected.state.providers)
        assertFalse(rejected.state.saving)
        assertNull(rejected.effect)
        assertEquals("A provider with this identity already exists.", rejected.state.toast)
    }

    @Test
    fun fireAndForgetMutationsDoNotLatchSavingWithoutACompletionIntent() {
        val changed = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.SelectVoiceEngine(VoiceEngine.DICTUS))
        assertFalse(changed.state.saving)
        val effect = changed.effect as SettingsSecondaryEffect.AutoSave
        assertEquals(changed.state.persisted(), effect.snapshot)

        val provider = ProviderUi("asr:one", "One", ProviderKind.ASR)
        val deleted = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(provider)),
            SettingsSecondaryIntent.DeleteProvider(provider.id),
        )
        assertFalse(deleted.state.saving)
        val restored = reduceSettingsSecondary(deleted.state, SettingsSecondaryIntent.UndoDeleteProvider)
        assertFalse(restored.state.saving)

        assertThrows(IllegalArgumentException::class.java) {
            SettingsSecondaryUiState(saving = true)
        }
    }

    @Test
    fun providerPickerCancelReturnsToConfigurationWithTheCurrentDraft() {
        val opened = reduceSettingsSecondary(
            SettingsSecondaryUiState(),
            SettingsSecondaryIntent.OpenProviderConfiguration(null),
        )
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val picked = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.OpenProviderPicker)
        val picker = picked.state.overlay as SettingsSecondaryOverlay.ProviderPickerPortal
        val cancelled = reduceSettingsSecondary(picked.state, SettingsSecondaryIntent.CancelProviderPicker)
        val configuration = cancelled.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration
        assertEquals(picker.draft, configuration.draft)
        assertEquals("Cloud", configuration.draft.name)
        assertNull(cancelled.effect)
    }

    @Test
    fun providerPickerSelectionChangesKindInTheConfigurationDraft() {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val picked = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.OpenProviderPicker)
        assertTrue(picked.state.overlay is SettingsSecondaryOverlay.ProviderPickerPortal)
        val selected = reduceSettingsSecondary(picked.state, SettingsSecondaryIntent.SelectProviderKind(ProviderKind.LLM))
        assertEquals(ProviderKind.LLM, (selected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft.kind)
    }

    @Test
    fun providerValidationRejectsBlankOrShortSecretsAndCancelClosesSheet() {
        val opened = reduceSettingsSecondary(
            SettingsSecondaryUiState(),
            SettingsSecondaryIntent.OpenProviderConfiguration(null),
        )
        val invalid = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.ValidateProvider)
        val draft = (invalid.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
        assertEquals("Provider name is required.", draft.validationMessage)
        assertNull(invalid.effect)

        val named = reduceSettingsSecondary(invalid.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val shortKey = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret")))
        val rejected = reduceSettingsSecondary(shortKey.state, SettingsSecondaryIntent.ValidateProvider)
        assertEquals("Enter a valid API key.", (rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft.validationMessage)
        assertNull(rejected.effect)

        val cancelled = reduceSettingsSecondary(rejected.state, SettingsSecondaryIntent.CloseOverlay)
        assertEquals(SettingsSecondaryOverlay.None, cancelled.state.overlay)
    }

    @Test
    fun acceptedCredentialClosesSheetAutosavesAndNeverExposesSecret() {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val effect = pending.effect as SettingsSecondaryEffect.Platform
        val credential = (effect.intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential).credential
        assertEquals("<redacted-credential>", credential.toString())
        val request = (effect.intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential)
        val accepted = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted(null),
            ),
        )
        assertEquals(SettingsSecondaryOverlay.None, accepted.state.overlay)
        assertEquals("Cloud", accepted.state.providers.single().name)
        assertTrue(accepted.effect is SettingsSecondaryEffect.AutoSave)
        assertFalse(accepted.state.providers.single().name.contains("secret"))
    }

    @Test
    fun acceptedCredentialIsNotDiscardedByAnUnrelatedRemovalUndoToast() {
        val deletedProvider = ProviderUi("asr:old", "Old", ProviderKind.ASR)
        val deleted = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(deletedProvider)),
            SettingsSecondaryIntent.DeleteProvider(deletedProvider.id),
        )
        val opened = reduceSettingsSecondary(
            deleted.state,
            SettingsSecondaryIntent.OpenProviderConfiguration(null),
        )
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val accepted = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted("asr:cloud"),
            ),
        )
        assertEquals(SettingsSecondaryOverlay.None, accepted.state.overlay)
        assertEquals(listOf("asr:cloud"), accepted.state.providers.map { it.id })
        assertTrue(accepted.effect is SettingsSecondaryEffect.AutoSave)
        assertNull(accepted.state.lastDeletedProvider)
    }

    @Test
    fun acceptedCredentialPreservesDisabledExistingProviderAndItsPosition() {
        val first = ProviderUi("asr:first", "First", ProviderKind.ASR)
        val existing = ProviderUi("llm:cloud", "Old cloud", ProviderKind.LLM, enabled = false)
        val opened = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(first, existing)),
            SettingsSecondaryIntent.OpenProviderConfiguration(existing.id),
        )
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val accepted = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted(existing.id),
            ),
        )
        assertEquals(listOf(first.id, existing.id), accepted.state.providers.map { it.id })
        assertFalse(accepted.state.providers[1].enabled)
        assertTrue(accepted.state.providers[1].configured)
    }

    @Test
    fun lateCredentialCompletionCannotMutateAReopenedOrChangedDraft() {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val reopened = reduceSettingsSecondary(pending.state, SettingsSecondaryIntent.CloseOverlay)
        val successor = reduceSettingsSecondary(reopened.state, SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val late = reduceSettingsSecondary(
            successor.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted(null),
            ),
        )
        assertEquals(successor.state, late.state)
        assertNull(late.effect)
    }

    @Test
    fun rejectionAndProviderNameBoundsAreSafeForUnicodeAndUntrustedText() {
        val name = "😀".repeat(SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS + 1)
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName(name))
        val draft = (named.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
        assertEquals(SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS, draft.name.codePointCount(0, draft.name.length))
        assertTrue(draft.name.toCharArray().lastOrNull()?.isHighSurrogate() != true)

        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val rejected = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Rejected("x".repeat(1000)),
            ),
        )
        val rejectedDraft = (rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
        assertEquals(SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS, rejected.state.toast!!.codePointCount(0, rejected.state.toast.length))
        assertEquals(SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS, rejectedDraft.validationMessage!!.codePointCount(0, rejectedDraft.validationMessage.length))
    }

    @Test
    fun credentialRejectionSanitizesSubmittedAndCredentialLikeTextBeforeBoundedDisplay() {
        val submittedSecret = "sk-live-secret-abcd1234"
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput(submittedSecret)))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        val echoed = reduceSettingsSecondary(
            pending.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Rejected(
                    "Adapter rejected key $submittedSecret (401): retry later",
                ),
            ),
        )
        assertFalse(echoed.state.toast!!.contains(submittedSecret))
        assertTrue(echoed.state.toast!!.contains("Adapter rejected key"))
        assertTrue(echoed.state.toast!!.contains("<redacted-credential>"))
        val echoedDraft = (echoed.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration).draft
        assertFalse(echoedDraft.validationMessage!!.contains(submittedSecret))
        assertTrue(echoedDraft.validationMessage!!.contains("Adapter rejected key"))

        val other = pendingCredentialValidationWithEffect()
        val credentialLike = reduceSettingsSecondary(
            other.first.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = other.second.requestId,
                draft = other.second.draft,
                outcome = SettingsSecondaryCredentialOutcome.Rejected(
                    "Provider error token=ghp_1234567890abcdef api_key: \"xyz123\" long abcdefghijklmnopqrstuvwx123",
                ),
            ),
        )
        val message = credentialLike.state.toast!!
        assertFalse(message.contains("ghp_1234567890abcdef"))
        assertFalse(message.contains("xyz123"))
        assertFalse(message.contains("abcdefghijklmnopqrstuvwx123"))
        assertTrue(message.contains("Provider error"))
        assertTrue(message.contains("<redacted-credential>"))
        assertTrue(message.codePointCount(0, message.length) <= SETTINGS_SECONDARY_MAX_VALIDATION_MESSAGE_CODE_POINTS)

        val authorization = pendingCredentialValidationWithEffect()
        val bearerRejected = reduceSettingsSecondary(
            authorization.first.state,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = authorization.second.requestId,
                draft = authorization.second.draft,
                outcome = SettingsSecondaryCredentialOutcome.Rejected(
                    "Provider error Authorization: Bearer abc.def-123",
                ),
            ),
        )
        val bearerMessage = bearerRejected.state.toast!!
        assertFalse(bearerMessage.contains("abc.def-123"))
        assertTrue(bearerMessage.contains("Provider error"))
        assertTrue(bearerMessage.contains("<redacted-credential>"))
        assertTrue(submittedSecret.isNotEmpty())
    }

    @Test
    fun credentialRejectionRedactsCompoundTokenAssignmentsWithShortValues() {
        val (pending, request) = pendingCredentialValidation()
        val rejected = reduceSettingsSecondary(
            pending,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Rejected(
                    "Provider error access_token=abc123xyz refresh_token=abc123xyz client_secret: \"short value\" (401): retry later",
                ),
            ),
        )
        val expected = "Provider error access_token: <redacted-credential> refresh_token: <redacted-credential> " +
            "client_secret: <redacted-credential> (401): retry later"
        assertEquals(expected, rejected.state.toast)
        val configuration = rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration
        assertEquals(expected, configuration.draft.validationMessage)
    }

    @Test
    fun providerDeletionIsFencedWhileProviderPickerPortalIsOpen() {
        val provider = ProviderUi("asr:cloud", "Cloud", ProviderKind.ASR, configured = true)
        val opened = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(provider)),
            SettingsSecondaryIntent.OpenProviderConfiguration(provider.id),
        )
        val picked = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.OpenProviderPicker)
        val picker = picked.state.overlay as SettingsSecondaryOverlay.ProviderPickerPortal
        assertEquals(provider.id, picker.draft.existingProviderId)
        val deletion = reduceSettingsSecondary(picked.state, SettingsSecondaryIntent.DeleteProvider(provider.id))

        assertEquals(picked.state, deletion.state)
        assertNull(deletion.effect)
        val cancelled = reduceSettingsSecondary(deletion.state, SettingsSecondaryIntent.CancelProviderPicker)
        assertEquals(opened.state, cancelled.state)
        val closed = reduceSettingsSecondary(cancelled.state, SettingsSecondaryIntent.CloseOverlay)
        val deleted = reduceSettingsSecondary(closed.state, SettingsSecondaryIntent.DeleteProvider(provider.id))
        assertTrue(deleted.state.providers.isEmpty())
        assertTrue(deleted.effect is SettingsSecondaryEffect.DeleteProvider)
    }

    @Test
    fun undoRestoresOriginalIndexAndDismissInvalidatesUndoTarget() {
        val first = ProviderUi("asr:first", "First", ProviderKind.ASR)
        val middle = ProviderUi("llm:middle", "Middle", ProviderKind.LLM, enabled = false)
        val last = ProviderUi("omni:last", "Last", ProviderKind.OMNI)
        val deleted = reduceSettingsSecondary(
            SettingsSecondaryUiState(providers = listOf(first, middle, last)),
            SettingsSecondaryIntent.DeleteProvider(middle.id),
        )
        val restored = reduceSettingsSecondary(deleted.state, SettingsSecondaryIntent.UndoDeleteProvider)
        assertEquals(listOf(first.id, middle.id, last.id), restored.state.providers.map { it.id })
        assertFalse(restored.state.providers[1].enabled)
        val dismissed = reduceSettingsSecondary(deleted.state, SettingsSecondaryIntent.DismissToast)
        assertNull(dismissed.state.lastDeletedProvider)
        assertEquals(dismissed.state, reduceSettingsSecondary(dismissed.state, SettingsSecondaryIntent.UndoDeleteProvider).state)
    }

    private fun pendingCredentialValidation(): Pair<SettingsSecondaryUiState, SettingsSecondaryPlatformIntent.ValidateProviderCredential> {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        return pending.state to request
    }

    private fun pendingCredentialValidationWithEffect(): Pair<SettingsSecondaryReduction, SettingsSecondaryPlatformIntent.ValidateProviderCredential> {
        val opened = reduceSettingsSecondary(SettingsSecondaryUiState(), SettingsSecondaryIntent.OpenProviderConfiguration(null))
        val named = reduceSettingsSecondary(opened.state, SettingsSecondaryIntent.SetProviderName("Cloud"))
        val keyed = reduceSettingsSecondary(named.state, SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value")))
        val pending = reduceSettingsSecondary(keyed.state, SettingsSecondaryIntent.ValidateProvider)
        val request = (pending.effect as SettingsSecondaryEffect.Platform).intent as SettingsSecondaryPlatformIntent.ValidateProviderCredential
        return pending to request
    }

    @Test
    fun acceptedCredentialRejectsBlankOrOversizedProviderIdentityBeforeStateInsertion() {
        val (pendingState, request) = pendingCredentialValidation()
        listOf(
            "",
            "   ",
            " padded-identity",
            "line\nbreak",
            "x".repeat(SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS + 1),
            " ".repeat(65536) + "row",
            String(Character.toChars(0x1F399)).repeat(SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS + 1),
        ).forEach { rejectedId ->
            val rejected = reduceSettingsSecondary(
                pendingState,
                SettingsSecondaryIntent.CredentialValidationCompleted(
                    requestId = request.requestId,
                    draft = request.draft,
                    outcome = SettingsSecondaryCredentialOutcome.Accepted(rejectedId),
                ),
            )
            assertTrue(rejected.state.providers.isEmpty())
            assertNull(rejected.effect)
            assertFalse(rejected.state.saving)
            assertEquals("Provider identity was rejected.", rejected.state.toast)
            val overlay = rejected.state.overlay as SettingsSecondaryOverlay.ProviderConfiguration
            assertEquals("Provider identity was rejected.", overlay.draft.validationMessage)
        }
    }

    @Test
    fun providerIdentityPreservesEverySupplementaryPointAtTheLimit() {
        val (pending, request) = pendingCredentialValidation()
        val id = String(Character.toChars(0x1F399)).repeat(SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS)
        val result = reduceSettingsSecondary(
            pending,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                request.requestId, request.draft, SettingsSecondaryCredentialOutcome.Accepted(id),
            ),
        )
        assertEquals(id, result.state.providers.single().id)
        assertEquals(id, (result.effect as SettingsSecondaryEffect.AutoSave).snapshot.providers.single().id)
    }

    @Test
    fun acceptedCredentialStillAdmitsABoundedProviderIdentity() {
        val (pendingState, request) = pendingCredentialValidation()
        val accepted = reduceSettingsSecondary(
            pendingState,
            SettingsSecondaryIntent.CredentialValidationCompleted(
                requestId = request.requestId,
                draft = request.draft,
                outcome = SettingsSecondaryCredentialOutcome.Accepted("asr:cloud-1"),
            ),
        )
        assertEquals("asr:cloud-1", accepted.state.providers.single().id)
        assertEquals(SettingsSecondaryOverlay.None, accepted.state.overlay)
        assertTrue(accepted.effect is SettingsSecondaryEffect.AutoSave)
    }

    @Test
    fun providerConstructionAndCopyBoundBothFieldsWithoutSplittingSupplementaryPoints() {
        val point = String(Character.toChars(0x1F399))
        val id = point.repeat(SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS)
        val name = point.repeat(SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS)
        val row = ProviderUi(id, name, ProviderKind.ASR)
        assertEquals(row, row.copy(id = id, name = name))
        val oversizedId = " ".repeat(id.length) + "x"
        val oversizedName = " ".repeat(name.length) + "x"
        assertThrows(IllegalArgumentException::class.java) { ProviderUi(oversizedId, name, row.kind) }
        assertThrows(IllegalArgumentException::class.java) { ProviderUi(id, oversizedName, row.kind) }
        assertThrows(IllegalArgumentException::class.java) { row.copy(id = oversizedId) }
        assertThrows(IllegalArgumentException::class.java) { row.copy(name = oversizedName) }
        assertThrows(IllegalArgumentException::class.java) {
            row.copy(name = "x".repeat(SETTINGS_SECONDARY_MAX_PROVIDER_NAME_CODE_POINTS + 1))
        }
    }

    @Test
    fun providerIdentityModelBoundaryRejectsBlankAndOversizedIds() {
        assertThrows(IllegalArgumentException::class.java) { ProviderUi("  ", "One", ProviderKind.ASR) }
        assertThrows(IllegalArgumentException::class.java) {
            ProviderUi("x".repeat(SETTINGS_SECONDARY_MAX_PROVIDER_ID_CODE_POINTS + 1), "One", ProviderKind.ASR)
        }
    }

    @Test
    fun sectionSearchMatchesPartialAndMultiWordQueries() {
        val voice = listOf(
            "voice",
            "engine",
            "model",
            "check model",
            "checking model",
            "model ready",
            "model unavailable",
            "microphone",
            "microphone permission",
            "capture",
            "capture method",
            "hold to speak",
            "tap to toggle",
            "automatic",
            "system",
            "system voice",
            "dictus",
            "dictusengine",
            "whisper",
        )
        val keyboard = listOf("keyboard", "height", "position", "vibration", "volume", "dictus", "reset") +
            settingsSecondaryNormalizedQuery(VOICE_BUTTON_POSITION_LABEL)
        val developer = listOf("developer", "pipeline", "traditional", "multimodal", "provider", "add")

        assertTrue(settingsSecondarySectionMatches("voi", voice))
        assertTrue(settingsSecondarySectionMatches("sys", voice))
        assertTrue(settingsSecondarySectionMatches("dictusengine", voice))
        assertTrue(settingsSecondarySectionMatches("whis", voice))
        assertTrue(settingsSecondarySectionMatches("check mod", voice))
        assertTrue(settingsSecondarySectionMatches("check model", voice))
        assertTrue(settingsSecondarySectionMatches("permission", voice))
        assertTrue(settingsSecondarySectionMatches("hold to speak", voice))
        assertTrue(settingsSecondarySectionMatches("hold", voice))
        assertTrue(settingsSecondarySectionMatches("tap to toggle", voice))
        assertTrue(settingsSecondarySectionMatches("toggle", voice))
        assertTrue(settingsSecondarySectionMatches("automatic", voice))
        assertTrue(settingsSecondarySectionMatches("auto", voice))
        listOf("voi", "voice but", "voice button", "button", "button pos", "Voice button position", "voi pos").forEach {
            val query = settingsSecondaryNormalizedQuery(it)
            assertTrue(settingsSecondarySectionMatches(query, keyboard))
            assertFalse(settingsSecondaryProviderMatches("Cloud", query))
        }
        assertFalse(settingsSecondarySectionMatches("voice engine", keyboard))
        assertTrue(settingsSecondaryProviderMatches("Button Cloud", "button"))
        assertTrue(settingsSecondarySectionMatches("key", keyboard))
        assertTrue(settingsSecondarySectionMatches("dev", developer))
        assertTrue(settingsSecondarySectionMatches("voice engine", voice))
        assertTrue(settingsSecondarySectionMatches("system voice", voice))
        assertTrue(settingsSecondarySectionMatches("model voice", voice))
        assertTrue(settingsSecondarySectionMatches("voice model check", voice))
        assertTrue(settingsSecondarySectionMatches("", voice))
        assertFalse(settingsSecondarySectionMatches("zzz", voice))
    }

    @Test
    fun setProviderApiKeyIntentDoesNotStringifyRawCredential() {
        val intent = SettingsSecondaryIntent.SetProviderApiKey(ProviderApiKey.fromInput("secret-value"))
        val rendered = intent.toString()
        assertFalse(rendered.contains("secret-value"))
        assertEquals("<redacted-credential>", intent.value.toString())
    }

    @Test
    fun providerFilteringRemainsActiveWhenADeveloperKeywordAlsoMatches() {
        val normalizedQuery = settingsSecondaryNormalizedQuery("provider")
        val providers = listOf("Cloud", "Local")

        assertTrue(settingsSecondarySectionMatches(normalizedQuery, listOf("provider", "developer")))
        assertFalse(settingsSecondaryProviderMatches(providers[0], normalizedQuery))
        assertFalse(settingsSecondaryProviderMatches(providers[1], normalizedQuery))
        assertTrue(settingsSecondaryProviderMatches("Provider Cloud", normalizedQuery))
    }

    @Test
    fun searchQueryBoundsDisplayAndFilterOnTheSameCodePointPrefix() {
        val raw = "a".repeat(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS - 1) + "😀" + "b".repeat(64)
        val bounded = settingsSecondaryBoundedQuery(raw)
        val expanded = settingsSecondaryNormalizedQuery("İ".repeat(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS))
        assertEquals(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS, bounded.codePointCount(0, bounded.length))
        assertTrue(bounded.endsWith("😀"))
        assertEquals(bounded.trim().lowercase(), settingsSecondaryNormalizedQuery(raw))
        assertEquals(SETTINGS_SECONDARY_MAX_QUERY_CODE_POINTS, expanded.codePointCount(0, expanded.length))
    }
}
