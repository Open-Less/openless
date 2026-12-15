package com.openless.app.mainui.compose.assembly

import androidx.compose.foundation.layout.*
import androidx.compose.foundation.lazy.LazyColumn
import androidx.compose.foundation.lazy.items
import androidx.compose.runtime.*
import androidx.compose.runtime.saveable.rememberSaveable
import androidx.compose.ui.Modifier
import com.openless.app.mainui.compose.designsystem.OpenLessSemanticButton
import com.openless.app.mainui.compose.secondary.market.*
import com.openless.app.mainui.compose.secondary.translation.*
import java.util.Locale

internal fun marketStep(state: StyleMarketState, intent: StyleMarketIntent): StyleMarketState {
    val step = reduceStyleMarket(state, intent)
    val reply = when (val effect = step.effect) {
        null -> return step.state
        is StyleMarketEffect.Load -> StyleMarketIntent.LoadFailed(
            effect.generation, "Market catalog unavailable. Installed styles are in My styles.",
        )
        is StyleMarketEffect.Install -> StyleMarketIntent.InstallFailed(
            effect.generation, "Installation unavailable. No changes made.",
        )
    }
    return reduceStyleMarket(step.state, reply).state
}

@Composable
internal fun MarketPage() {
    var query by rememberSaveable { mutableStateOf("") }
    var market by remember {
        mutableStateOf(marketStep(StyleMarketState(query = query), StyleMarketIntent.Refresh))
    }
    var denied by remember { mutableStateOf(false) }
    fun send(intent: StyleMarketIntent) {
        denied = intent is StyleMarketIntent.Install
        market = marketStep(market, intent)
        query = market.query
    }
    val back: (() -> Unit)? = when {
        market.detailStyleId != null -> ({ send(StyleMarketIntent.CloseDetail) })
        query.isNotEmpty() -> ({ send(StyleMarketIntent.SearchChanged("")) })
        else -> null
    }
    ChildPage(onBack = back) {
        if (denied) Feedback("Installation unavailable. No changes made.")
        StyleMarketScreen(state = market, onIntent = ::send, modifier = Modifier.weight(1f))
    }
}

/** Device locale names are choices for a local preview, not a list of supported engines. */
@Composable
internal fun TranslationPage() {
    var preview by remember { mutableStateOf(TranslationState.initial()) }
    var rejection by remember { mutableStateOf<String?>(null) }
    var picking by rememberSaveable { mutableStateOf(false) }
    fun send(intent: TranslationIntent) {
        rejection = null
        val step = reduceTranslation(preview, intent)
        preview = step.state
        when (val effect = step.effect) {
            null -> Unit
            TranslationEffect.RequestAddLanguage -> picking = true
            is TranslationEffect.DeleteLanguage -> {
                // Only the preview exists. No delete endpoint or authoritative acknowledgement.
                val failure = TranslationIntent.DeleteFailed(effect.languageId, "Target deletion unavailable. Reset the preview instead.")
                preview = reduceTranslation(preview, failure).state
                rejection = failure.message
            }
        }
    }
    val back: (() -> Unit)? = when {
        picking -> ({ picking = false })
        preview.menuOpen -> ({ send(TranslationIntent.ToggleOutputMenu) })
        preview.swipe != TranslationSwipeState.Idle -> ({ preview = preview.copy(swipe = TranslationSwipeState.Idle) })
        preview.query.isNotEmpty() -> ({ send(TranslationIntent.SearchChanged("")) })
        else -> null
    }
    ChildPage(onBack = back, actions = {
        if (!picking && !preview.menuOpen && preview.languages.size in 1 until TRANSLATION_MAX_LANGUAGES) {
            OpenLessSemanticButton(label = "Add language", onClick = { send(TranslationIntent.RequestAddLanguage) })
        }
        if (!picking && !preview.menuOpen && preview.languages.isNotEmpty()) {
            OpenLessSemanticButton(label = "Reset preview", onClick = {
                preview = TranslationState.initial()
                rejection = null
            })
        }
    }) {
        Feedback("Local preview only. Translation targets cannot be applied or saved.")
        rejection?.let { Feedback(it) }
        if (picking) {
            val choices = remember(preview.languages) {
                Locale.getISOLanguages().distinct().filterNot { code -> preview.languages.any { it.id == code } }
                    .map { code ->
                        val locale = Locale.forLanguageTag(code)
                        TranslationLanguage(code, locale.displayLanguage.ifBlank { code }, locale.getDisplayLanguage(locale))
                    }.sortedBy { it.name }
            }
            LazyColumn(Modifier.weight(1f)) {
                items(choices, key = { it.id }) { language ->
                    OpenLessSemanticButton(label = language.name, onClick = {
                        picking = false
                        send(TranslationIntent.SearchChanged(""))
                        send(TranslationIntent.LanguageAdded(language))
                    })
                }
            }
        } else {
            TranslationScreen(state = preview, onIntent = ::send, modifier = Modifier.weight(1f))
        }
    }
}
