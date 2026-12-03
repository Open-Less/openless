/*
 * SPDX-FileCopyrightText: 2025 OpenLess Contributors
 *
 * SPDX-License-Identifier: LGPL-2.1-or-later
 *
 * fcitx5 插件 — 供 OpenLess 听写文字提交 + 快捷键监听。
 *
 * DBus 接口: org.fcitx.Fcitx.OpenLess1  (对象路径 /openless)
 *  方法:
 *    CommitText(s: text) -> b      — 将文字提交到当前焦点输入上下文
 *                                    安全性：本接口在会话总线(session bus)上对同用户
 *                                    所有进程开放，此为 fcitx5/IBus 体系的标准安全模型
 *                                    （非特权进程隔离）。
 *    SetHotkey(as: keys)           — 设置听写触发快捷键 (Key::parse 格式)
 *    SetHotkeyRaw(uu: sym, states) — 直接设听写触发 sym+states (不走 parse)
 *    SetCustomDictationTrigger(s: keyString) — 设置自定义组合键 (Key::parse 格式)
 *    SetQaHotkeyRaw(uu: sym, states)     — 直接设 QA 面板触发 sym+states
 *    SetTranslationHotkeyRaw(uu: sym, states) — 直接设翻译模式触发 sym+states
 *    GetSelectionText() -> s             — 读取**当前** PRIMARY 选区文本：探针可用时以合成器为准，
 *                                          当前选区没有 text mime 时返回空，而不是 clipboard
 *                                          addon 里那份可能过期的缓存（见 primary_selection.h）
 *    SetClipboardText(s: text) -> b      — 通过 clipboard addon 写入 CLIPBOARD
 *    CaptureSelectionTarget(s: ticket) -> s — 捕获选区和原输入上下文
 *    ApplySelectionTarget(sss: ticket, source, replacement) -> b — 校验后替换
 *    RevertSelectionTarget(s: ticket) -> b — 校验光标前文本后撤销替换
 *    RekeySelectionTarget(ss: oldTicket, newTicket) -> b — 把 QA 目标交给 Core 预览
 *    CancelSelectionTarget(s: ticket) -> b — 释放未使用的目标
 *  信号:
 *    DictationKeyEvent(uub: sym, states, isPress) — 听写热键按下/抬起
 *    QaShortcutEvent(uub: sym, states, isPress)   — QA 快捷键按下/抬起
 *    SelectionPolishEvent(uub: sym, states, isPress) — 选区润色快捷键按下/抬起
 *    TranslationModifierEvent(uub: sym, states, isPress) — 翻译修饰键按下/抬起
 */

#include <algorithm>
#include <deque>
#include <unordered_set>
#include <chrono>
#include <cstdlib>
#include <filesystem>
#include <functional>
#include <memory>
#include <string>
#include <tuple>
#include <unordered_map>
#include <vector>

#include <fcitx-config/configuration.h>
#include <fcitx-config/iniparser.h>
#include <fcitx-config/option.h>
#include <fcitx-utils/dbus/bus.h>
#include <fcitx-utils/dbus/objectvtable.h>
#include <fcitx-utils/handlertable.h>
#include <fcitx-utils/i18n.h>
#include <fcitx-utils/key.h>

#include "hotkey_match.h"
#include "primary_selection.h"
#include <fcitx-utils/log.h>
#include <fcitx-utils/utf8.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addoninstance.h>
#include <fcitx/addonmanager.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputcontextmanager.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx-module/clipboard/clipboard_public.h>
#include <fcitx-module/dbus/dbus_public.h>

FCITX_DEFINE_LOG_CATEGORY(openless, "openless");

namespace fcitx {

FCITX_CONFIGURATION(OpenLessConfig,
    KeyListOption triggerKey{this,
        "TriggerKey",
        _("Dictation trigger key"),
        {},
        KeyListConstrain()};
);

class OpenLess final : public AddonInstance,
                       public dbus::ObjectVTable<OpenLess> {
public:
    OpenLess(Instance *instance)
        : instance_(instance),
          triggerRawSym_(0),
          triggerRawStates_(0),
          qaRawSym_(0),
          qaRawStates_(0),
          quickNoteRawSym_(0),
          quickNoteRawStates_(0),
          selectionPolishRawSym_(0),
          selectionPolishRawStates_(0),
          translationRawSym_(0),
          translationRawStates_(0),
          switchStyleRawSym_(0),
          switchStyleRawStates_(0),
          openAppRawSym_(0),
          openAppRawStates_(0),
          hasCustomDictationKey_(false),
          dictationTriggerHeld_(false),
          dictationTriggerCombined_(false),
          savedIc_(nullptr),
          selectionIc_(nullptr),
          primarySelectionReader_(openless_selection::readPrimarySelection),
          selectionCacheReader_([this]() { return cachedPrimarySelection(); }) {

        reloadConfig();

        auto *dbusMod = instance_->addonManager().addon("dbus", true);
        if (dbusMod) {
            auto *bus = dbusMod->call<IDBusModule::bus>();
            if (bus) {
                bus->addObjectVTable(
                    "/openless",
                    "org.fcitx.Fcitx.OpenLess1",
                    *this);
                FCITX_LOGC(openless, Info)
                    << "DBus interface registered at /openless";
            } else {
                FCITX_LOGC(openless, Warn)
                    << "Failed to get DBus bus";
            }
        } else {
            FCITX_LOGC(openless, Warn)
                << "DBus module not available";
        }

        eventHandlers_.push_back(
            instance_->watchEvent(
                EventType::InputContextKeyEvent,
                EventWatcherPhase::PreInputMethod,
                [this](Event &event) {
                    auto &keyEvent = static_cast<KeyEvent &>(event);
                    if (!keyEvent.isRelease()) {
                        savedIc_ = keyEvent.inputContext();
                    }
                    auto sym = static_cast<uint32_t>(keyEvent.key().sym());
                    auto states = static_cast<uint32_t>(keyEvent.key().states()) &
                                  openless_hotkeys::kModifierMask;
                    bool isPress = !keyEvent.isRelease();

                    const auto hit = [&](uint32_t registeredSym,
                                         uint32_t registeredStates) {
                        return openless_hotkeys::matches(
                            sym, states, registeredSym, registeredStates);
                    };
                    const auto consume = [&](uint32_t registeredSym) {
                        if (openless_hotkeys::shouldConsume(registeredSym)) {
                            keyEvent.filterAndAccept();
                        }
                    };
                    if (isPress) {
                        if (hotkeyTraceEnabled()) {
                            FCITX_LOGC(openless, Info)
                                << "[trace] key sym=0x" << std::hex << sym
                                << std::dec << " states=0x" << std::hex << states
                                << std::dec;
                        }
                        logHotkeyNearMiss(sym, states);
                    }

                    if (hasCustomDictationKey_ &&
                        hit(static_cast<uint32_t>(customDictationKey_.sym()),
                            static_cast<uint32_t>(customDictationKey_.states()))) {
                        FCITX_LOGC(openless, Debug)
                            << "Custom dictation: sym=" << sym << " states=" << states;
                        if (isModifierKeySym(
                                static_cast<uint32_t>(customDictationKey_.sym()))) {
                            dictationTriggerHeld_ = isPress;
                            if (isPress) {
                                dictationTriggerCombined_ = false;
                            }
                        }
                        dictationKeyEvent(
                            static_cast<uint32_t>(customDictationKey_.sym()),
                            static_cast<uint32_t>(customDictationKey_.states()),
                            isPress);
                        consume(static_cast<uint32_t>(customDictationKey_.sym()));
                        return;
                    }
                    if ((triggerRawSym_ != 0 &&
                         hit(triggerRawSym_, triggerRawStates_)) ||
                        (triggerRawSym_ == 0 && [&]() {
                            for (const auto &hk : triggerKeyList_) {
                                if (hit(static_cast<uint32_t>(hk.sym()),
                                        static_cast<uint32_t>(hk.states())))
                                    return true;
                            }
                            return false;
                        }())) {
                        uint32_t dsym = triggerRawSym_;
                        uint32_t dstates = triggerRawStates_;
                        if (triggerRawSym_ == 0 && !triggerKeyList_.empty()) {
                            dsym = static_cast<uint32_t>(triggerKeyList_[0].sym());
                            dstates = static_cast<uint32_t>(triggerKeyList_[0].states());
                        }
                        if (dsym == 0) {
                            return;
                        }
                        if (!hasCustomDictationKey_ && isModifierKeySym(dsym)) {
                            dictationTriggerHeld_ = isPress;
                            if (isPress) {
                                dictationTriggerCombined_ = false;
                            }
                        }
                        FCITX_LOGC(openless, Debug)
                            << "Dictation hotkey sym=" << dsym;
                        dictationKeyEvent(dsym, dstates, isPress);
                        consume(dsym);
                        return;
                    }
                    if (isPress && dictationTriggerHeld_ && !isModifierKeySym(sym) &&
                        !dictationTriggerCombined_) {
                        FCITX_LOGC(openless, Debug)
                            << "Dictation hotkey combined with sym=" << sym;
                        dictationTriggerCombined_ = true;
                        dictationKeyCombined(sym, states, true);
                    }
                    if (qaRawSym_ != 0 && hit(qaRawSym_, qaRawStates_)) {
                        if (isPress) selectionIc_ = keyEvent.inputContext();
                        FCITX_LOGC(openless, Debug)
                            << "QA shortcut sym=0x" << std::hex << sym << std::dec
                            << " states=0x" << std::hex << states;
                        if (openless_hotkeys::shouldNotifyAction(isPress,
                                static_cast<uint32_t>(keyEvent.origKey().states()))) {
                            qaShortcutEvent(qaRawSym_, qaRawStates_, isPress);
                        }
                        consume(qaRawSym_);
                        return;
                    }
                    if (quickNoteRawSym_ != 0 && hit(quickNoteRawSym_, quickNoteRawStates_)) {
                        if (openless_hotkeys::shouldNotifyAction(isPress,
                                static_cast<uint32_t>(keyEvent.origKey().states()))) {
                            quickNoteEvent(quickNoteRawSym_, quickNoteRawStates_, isPress);
                        }
                        consume(quickNoteRawSym_);
                        return;
                    }
                    if (selectionPolishRawSym_ != 0 &&
                        hit(selectionPolishRawSym_, selectionPolishRawStates_)) {
                        if (isPress) selectionIc_ = keyEvent.inputContext();
                        FCITX_LOGC(openless, Debug)
                            << "Selection polish shortcut";
                        selectionPolishEvent(selectionPolishRawSym_,
                                             selectionPolishRawStates_, isPress);
                        consume(selectionPolishRawSym_);
                        return;
                    }
                    bool translationMatched = false;
                    if (translationRawSym_ != 0 &&
                        hit(translationRawSym_, translationRawStates_))
                        translationMatched = true;
                    if (translationRawSym_ != 0 &&
                        (sym == 0xffe1 || sym == 0xffe2))
                        translationMatched = true;
                    if (translationMatched) {
                        FCITX_LOGC(openless, Debug)
                            << "Translation modifier: sym=" << sym;
                        translationModifierEvent(sym, states, isPress);
                    }
                    if (switchStyleRawSym_ != 0 &&
                        hit(switchStyleRawSym_, switchStyleRawStates_)) {
                        switchStyleEvent(sym, states, isPress);
                        consume(switchStyleRawSym_);
                        return;
                    }
                    if (openAppRawSym_ != 0 &&
                        hit(openAppRawSym_, openAppRawStates_)) {
                        openAppEvent(sym, states, isPress);
                        consume(openAppRawSym_);
                        return;
                    }
                    for (const auto &[packId, packSym, packStates] : stylePackHotkeys_) {
                        if (packSym != 0 && hit(packSym, packStates)) {
                            stylePackHotkeyEvent(sym, states, isPress);
                            consume(packSym);
                            return;
                        }
                    }
                }));

        eventHandlers_.push_back(
            instance_->watchEvent(
                EventType::InputContextDestroyed,
                EventWatcherPhase::Default,
                [this](Event &event) {
                    auto &icEvent = static_cast<InputContextEvent &>(event);
                    if (icEvent.inputContext() == savedIc_) {
                        savedIc_ = nullptr;
                    }
                    if (icEvent.inputContext() == selectionIc_) {
                        selectionIc_ = nullptr;
                    }
                    for (auto it = selectionTargets_.begin();
                         it != selectionTargets_.end();) {
                        if (it->second.inputContext == icEvent.inputContext()) {
                            it = selectionTargets_.erase(it);
                        } else {
                            ++it;
                        }
                    }
                    for (auto it = dictationTargets_.begin(); it != dictationTargets_.end();) {
                        if (it->second == icEvent.inputContext()) {
                            dictationInitial_.erase(it->first);
                            materialTargets_.erase(it->first);
                            it = dictationTargets_.erase(it);
                        } else {
                            ++it;
                        }
                    }
                }));

        FCITX_LOGC(openless, Info) << "OpenLess plugin loaded";
    }

    ~OpenLess() = default;

    bool commitText(const std::string &text) {
        auto *ic = savedIc_;
        if (!ic) {
            FCITX_LOGC(openless, Warn)
                << "CommitText: savedIc_ is null, trying foreachFocused";
            auto &mgr = instance_->inputContextManager();
            mgr.foreachFocused([&](InputContext *focusedIc) {
                ic = focusedIc;
                return false;
            });
        }
        if (!ic) {
            FCITX_LOGC(openless, Warn)
                << "CommitText: no input context available";
            return false;
        }
        FCITX_LOGC(openless, Debug) << "CommitText: " << text;
        ic->commitString(text);
        return true;
    }

    std::string captureSelectionTarget(const std::string &ticket) {
        if (ticket.empty() || !selectionIc_) {
            return std::string();
        }
        const auto &surrounding = selectionIc_->surroundingText();
        const std::string surroundingSelected =
            surrounding.isValid() ? surrounding.selectedText() : std::string();
        const auto primary = primarySelectionReader_();
        auto source =
            openless_selection::chooseSelectionSource(primary, surroundingSelected);
        if (source.text.empty() &&
            primary.status == openless_selection::PrimarySelectionStatus::Unsupported) {
            source = {selectionCacheReader_(), "clipboard-cache-fallback"};
        }
        logSelectionCapture(primary, source, surroundingSelected);
        if (source.text.empty()) {
            return std::string();
        }
        selectionTargets_[ticket] = {
            selectionIc_, source.text, std::string(), surrounding.text(),
            surrounding.cursor(), surrounding.anchor(), surrounding.isValid()};
        return source.text;
    }

    bool captureDictationTarget(const std::string &ticket) {
        if (ticket.empty() || !savedIc_ || retiredDictationTickets_.count(ticket) || dictationTargets_.size() >= 256) return false;
        if (!dictationTargets_.emplace(ticket, savedIc_).second) return false;
        dictationInitial_[ticket] = materialPosition(savedIc_);
        return true;
    }

    bool commitDictationTarget(const std::string &ticket, const std::string &text) {
        auto found = dictationTargets_.find(ticket);
        if (found == dictationTargets_.end()) return false;
        found->second->commitString(text);
        return true;
    }

    bool cancelDictationTarget(const std::string &ticket) {
        if (retiredDictationTickets_.insert(ticket).second) {
            retiredDictationOrder_.push_back(ticket);
            while (retiredDictationOrder_.size() > 1024) { retiredDictationTickets_.erase(retiredDictationOrder_.front()); retiredDictationOrder_.pop_front(); }
        }
        dictationInitial_.erase(ticket);
        materialTargets_.erase(ticket);
        return dictationTargets_.erase(ticket) > 0;
    }

    bool beginMaterialDelivery(const std::string &ticket) {
        const auto target = dictationTargets_.find(ticket);
        const auto captured = dictationInitial_.find(ticket);
        if (target == dictationTargets_.end() || captured == dictationInitial_.end() ||
            !target->second->hasFocus() || !sameMaterialPosition(captured->second, materialPosition(target->second))) return false;
        materialTargets_[ticket] = {captured->second, captured->second, 0};
        return true;
    }

    // 1 = verified expected range, 0 = prior state awaiting a text receipt,
    // -1 = invalid/changed. Merely reusing the same InputContext is insufficient.
    int32_t materialTargetStatus(const std::string &ticket) {
        const auto target = dictationTargets_.find(ticket);
        const auto found = materialTargets_.find(ticket);
        if (target == dictationTargets_.end() || found == materialTargets_.end() || !target->second->hasFocus()) return -1;
        auto &state = found->second;
        const auto current = materialPosition(target->second);
        if (sameMaterialPosition(state.expected, current)) { state.pending = 0; return 1; }
        if (state.pending == 1 && sameMaterialPosition(state.before, current)) return 0;
        if (state.pending == 2 && sameMaterialPosition(state.before, current)) {
            state.expected = current; state.pending = 0; return 1;
        }
        return -1;
    }

    bool commitDictationMaterial(const std::string &ticket, const std::string &text) {
        if (materialTargetStatus(ticket) != 1) return false;
        auto &state = materialTargets_.at(ticket);
        MaterialPosition next;
        if (!replaceMaterialPosition(state.expected, text, next)) return false;
        state.before = state.expected; state.expected = std::move(next); state.pending = 1;
        dictationTargets_.at(ticket)->commitString(text);
        return true;
    }

    bool pasteDictationTarget(const std::string &ticket) {
        const auto found = dictationTargets_.find(ticket);
        if (found == dictationTargets_.end() || materialTargetStatus(ticket) != 1) return false;
        auto &state = materialTargets_.at(ticket);
        MaterialPosition next;
        if (!replaceMaterialPosition(state.expected, "\xef\xbf\xbc", next)) return false;
        state.before = state.expected; state.expected = std::move(next); state.pending = 2;
        const Key paste(FcitxKey_v, KeyState::Ctrl);
        found->second->forwardKey(paste, false);
        found->second->forwardKey(paste, true);
        return true;
    }

    bool applySelectionTarget(const std::string &ticket,
                              const std::string &source,
                              const std::string &replacement) {
        auto found = selectionTargets_.find(ticket);
        if (found == selectionTargets_.end() || source != found->second.source ||
            replacement.empty()) {
            return false;
        }
        auto *ic = found->second.inputContext;
        const auto &surrounding = ic->surroundingText();
        const auto &captured = found->second;
        if (!captured.surroundingValid || !surrounding.isValid() ||
            captured.surroundingText != surrounding.text() ||
            captured.cursor != surrounding.cursor() ||
            captured.anchor != surrounding.anchor() ||
            surrounding.selectedText() != source) {
            return false;
        }
        ic->commitString(replacement);
        found->second.replacement = replacement;
        return true;
    }

    bool revertSelectionTarget(const std::string &ticket) {
        auto found = selectionTargets_.find(ticket);
        if (found == selectionTargets_.end() || found->second.replacement.empty()) {
            return false;
        }
        auto *ic = found->second.inputContext;
        const auto &replacement = found->second.replacement;
        const auto &surrounding = ic->surroundingText();
        if (!surrounding.isValid()) {
            FCITX_LOGC(openless, Warn)
                << "RevertSelectionTarget: surrounding text is unavailable";
            return false;
        }
        const auto replacementChars = utf8::lengthValidated(replacement);
        const auto textChars = utf8::lengthValidated(surrounding.text());
        if (replacementChars == utf8::INVALID_LENGTH ||
            textChars == utf8::INVALID_LENGTH ||
            surrounding.cursor() > textChars ||
            surrounding.cursor() < replacementChars) {
            return false;
        }
        const auto &captured = found->second;
        if (surrounding.cursor() != std::min(captured.cursor, captured.anchor) + replacementChars ||
            surrounding.anchor() != surrounding.cursor()) {
            return false;
        }
        auto end = utf8::nextNChar(
            surrounding.text().begin(), surrounding.cursor());
        auto begin = utf8::nextNChar(
            surrounding.text().begin(), surrounding.cursor() - replacementChars);
        if (std::string(begin, end) != replacement) {
            FCITX_LOGC(openless, Warn)
                << "RevertSelectionTarget: text changed after replacement";
            return false;
        }
        ic->deleteSurroundingText(-static_cast<int>(replacementChars),
                                  static_cast<unsigned int>(replacementChars));
        ic->commitString(found->second.source);
        selectionTargets_.erase(found);
        return true;
    }

    bool cancelSelectionTarget(const std::string &ticket) {
        return selectionTargets_.erase(ticket) > 0;
    }

    bool rekeySelectionTarget(const std::string &oldTicket,
                              const std::string &newTicket) {
        auto found = selectionTargets_.find(oldTicket);
        if (found == selectionTargets_.end() || newTicket.empty()) {
            return false;
        }
        auto target = std::move(found->second);
        selectionTargets_.erase(found);
        selectionTargets_[newTicket] = std::move(target);
        return true;
    }

    void setHotkey(const std::vector<std::string> &keys) {
        hasCustomDictationKey_ = false;
        resetDictationTriggerState();
        KeyList keyList;
        for (const auto &s : keys) {
            Key key(s);
            if (key.isValid()) {
                keyList.push_back(key);
            } else {
                FCITX_LOGC(openless, Warn)
                    << "SetHotkey: invalid key '" << s << "'";
            }
        }
        config_.triggerKey.setValue(keyList);
        triggerRawSym_ = 0;
        triggerRawStates_ = 0;
        safeSaveAsIni(config_, configFile());
        {
            RawConfig raw;
            readAsIni(raw, configFile());
            raw.setValueByPath("TriggerRawSym", "0");
            raw.setValueByPath("TriggerRawStates", "0");
            safeSaveAsIni(raw, configFile());
        }
        rebuildTriggerKeys();
    }

    void setHotkeyRaw(uint32_t sym, uint32_t states) {
        hasCustomDictationKey_ = false;
        resetDictationTriggerState();
        triggerRawSym_ = sym;
        triggerRawStates_ = states;
        Key key(static_cast<KeySym>(sym),
                static_cast<KeyStates>(states));
        if (key.isValid()) {
            KeyList keys = {key};
            config_.triggerKey.setValue(keys);
        } else {
            config_.triggerKey.setValue(KeyList{});
        }
        RawConfig raw;
        raw.setValueByPath("TriggerRawSym", std::to_string(sym));
        raw.setValueByPath("TriggerRawStates", std::to_string(states));
        raw.setValueByPath("CustomDictationKey", "");
        config_.save(raw);
        safeSaveAsIni(raw, configFile());
        rebuildTriggerKeys();
    }

    void setCustomDictationTrigger(const std::string &keyString) {
        Key key(keyString);
        if (!key.isValid()) {
            FCITX_LOGC(openless, Warn)
                << "SetCustomDictationTrigger: invalid key '" << keyString << "'";
            hasCustomDictationKey_ = false;
            resetDictationTriggerState();
            return;
        }
        customDictationKey_ = key;
        hasCustomDictationKey_ = true;
        resetDictationTriggerState();
        triggerRawSym_ = 0;
        triggerRawStates_ = 0;
        config_.triggerKey.setValue(KeyList{});
        {
            RawConfig raw;
            readAsIni(raw, configFile());
            config_.save(raw);
            raw.setValueByPath("TriggerRawSym", "0");
            raw.setValueByPath("TriggerRawStates", "0");
            raw.setValueByPath("CustomDictationKey", keyString);
            safeSaveAsIni(raw, configFile());
        }
        FCITX_LOGC(openless, Info)
            << "SetCustomDictationTrigger: '" << keyString << "'"
            << " sym=" << static_cast<uint32_t>(key.sym())
            << " states=" << static_cast<uint32_t>(key.states());
    }

    void setQuickNoteHotkeyRaw(uint32_t sym, uint32_t states) {
        quickNoteRawSym_ = sym;
        quickNoteRawStates_ = states;
        RawConfig raw;
        readAsIni(raw, configFile());
        raw.setValueByPath("QuickNoteRawSym", std::to_string(sym));
        raw.setValueByPath("QuickNoteRawStates", std::to_string(states));
        safeSaveAsIni(raw, configFile());
    }

    void setQaHotkeyRaw(uint32_t sym, uint32_t states) {
        qaRawSym_ = sym;
        qaRawStates_ = states;
        RawConfig raw;
        readAsIni(raw, configFile());
        raw.setValueByPath("QaRawSym", std::to_string(sym));
        raw.setValueByPath("QaRawStates", std::to_string(states));
        safeSaveAsIni(raw, configFile());
        FCITX_LOGC(openless, Info)
            << "SetQaHotkeyRaw: sym=" << sym << " states=" << states;
    }

    void setSelectionPolishHotkeyRaw(uint32_t sym, uint32_t states) {
        selectionPolishRawSym_ = sym;
        selectionPolishRawStates_ = states;
        RawConfig raw;
        readAsIni(raw, configFile());
        raw.setValueByPath("SelectionPolishRawSym", std::to_string(sym));
        raw.setValueByPath("SelectionPolishRawStates", std::to_string(states));
        safeSaveAsIni(raw, configFile());
        FCITX_LOGC(openless, Info)
            << "SetSelectionPolishHotkeyRaw: sym=" << sym << " states=" << states;
    }

    void setTranslationHotkeyRaw(uint32_t sym, uint32_t states) {
        translationRawSym_ = sym;
        translationRawStates_ = states;
        RawConfig raw;
        readAsIni(raw, configFile());
        raw.setValueByPath("TranslationRawSym", std::to_string(sym));
        raw.setValueByPath("TranslationRawStates", std::to_string(states));
        safeSaveAsIni(raw, configFile());
        FCITX_LOGC(openless, Info)
            << "SetTranslationHotkeyRaw: sym=" << sym << " states=" << states;
    }

    void setSwitchStyleHotkeyRaw(uint32_t sym, uint32_t states) {
        switchStyleRawSym_ = sym;
        switchStyleRawStates_ = states;
        persistRawHotkey("SwitchStyle", sym, states);
    }

    void setOpenAppHotkeyRaw(uint32_t sym, uint32_t states) {
        openAppRawSym_ = sym;
        openAppRawStates_ = states;
        persistRawHotkey("OpenApp", sym, states);
    }

    void setStylePackHotkeys(
        const std::vector<dbus::DBusStruct<std::string, uint32_t, uint32_t>> &bindings) {
        stylePackHotkeys_.clear();
        stylePackHotkeys_.reserve(bindings.size());
        for (const auto &binding : bindings) {
            stylePackHotkeys_.push_back(binding.data());
        }
        RawConfig raw;
        readAsIni(raw, configFile());
        raw.setValueByPath("StylePackHotkeyCount", std::to_string(bindings.size()));
        for (size_t index = 0; index < stylePackHotkeys_.size(); ++index) {
            const auto prefix = "StylePackHotkey" + std::to_string(index);
            raw.setValueByPath(prefix + "Id", std::get<0>(stylePackHotkeys_[index]));
            raw.setValueByPath(prefix + "Sym", std::to_string(std::get<1>(stylePackHotkeys_[index])));
            raw.setValueByPath(prefix + "States", std::to_string(std::get<2>(stylePackHotkeys_[index])));
        }
        safeSaveAsIni(raw, configFile());
    }

    /// Reads the current PRIMARY selection text, returning empty if no text selection exists.
    std::string getSelectionText() {
        using Status = openless_selection::PrimarySelectionStatus;
        const auto primary = primarySelectionReader_();
        if (primary.status == Status::Text) {
            FCITX_LOGC(openless, Debug)
                << "GetSelectionText: probe read " << primary.text.size()
                << " chars";
            return primary.text;
        }
        if (primary.status == Status::NoText ||
            primary.status == Status::NoSelection) {
            FCITX_LOGC(openless, Debug)
                << "GetSelectionText: no text selection (" << primary.detail
                << ")";
            return std::string();
        }
        FCITX_LOGC(openless, Warn)
            << "GetSelectionText: primary probe unavailable (" << primary.detail
            << "), falling back to the clipboard addon cache";
        return selectionCacheReader_();
    }

    bool setClipboardText(const std::string &text) {
        auto *clipboard = instance_->addonManager().addon("clipboard");
        if (!clipboard) {
            FCITX_LOGC(openless, Debug)
                << "SetClipboardText: clipboard addon not loaded";
            return false;
        }
        clipboard->call<IClipboard::setClipboard>("openless", text);
        return true;
    }

    FCITX_OBJECT_VTABLE_METHOD(commitText, "CommitText", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(captureDictationTarget, "CaptureDictationTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(commitDictationTarget, "CommitDictationTarget", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(cancelDictationTarget, "CancelDictationTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(pasteDictationTarget, "PasteDictationTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(beginMaterialDelivery, "BeginMaterialDelivery", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(materialTargetStatus, "MaterialTargetStatus", "s", "i");
    FCITX_OBJECT_VTABLE_METHOD(commitDictationMaterial, "CommitDictationMaterial", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(captureSelectionTarget, "CaptureSelectionTarget", "s", "s");
    FCITX_OBJECT_VTABLE_METHOD(applySelectionTarget, "ApplySelectionTarget", "sss", "b");
    FCITX_OBJECT_VTABLE_METHOD(revertSelectionTarget, "RevertSelectionTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(rekeySelectionTarget, "RekeySelectionTarget", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(cancelSelectionTarget, "CancelSelectionTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(setHotkey, "SetHotkey", "as", "");
    FCITX_OBJECT_VTABLE_METHOD(setHotkeyRaw, "SetHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setCustomDictationTrigger, "SetCustomDictationTrigger", "s", "");
    FCITX_OBJECT_VTABLE_METHOD(setQaHotkeyRaw, "SetQaHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setQuickNoteHotkeyRaw, "SetQuickNoteHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setSelectionPolishHotkeyRaw, "SetSelectionPolishHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setTranslationHotkeyRaw, "SetTranslationHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setSwitchStyleHotkeyRaw, "SetSwitchStyleHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setOpenAppHotkeyRaw, "SetOpenAppHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setStylePackHotkeys, "SetStylePackHotkeys", "a(suu)", "");
    FCITX_OBJECT_VTABLE_METHOD(getSelectionText, "GetSelectionText", "", "s");
    FCITX_OBJECT_VTABLE_METHOD(setClipboardText, "SetClipboardText", "s", "b");
    FCITX_OBJECT_VTABLE_SIGNAL(dictationKeyEvent, "DictationKeyEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(dictationKeyCombined, "DictationKeyCombined", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(qaShortcutEvent, "QaShortcutEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(quickNoteEvent, "QuickNoteEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(selectionPolishEvent, "SelectionPolishEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(translationModifierEvent, "TranslationModifierEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(switchStyleEvent, "SwitchStyleEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(openAppEvent, "OpenAppEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(stylePackHotkeyEvent, "StylePackHotkeyEvent", "uub");

    Instance *instance() { return instance_; }

    void reloadConfig() override {
        resetDictationTriggerState();
        readAsIni(config_, configFile());
        RawConfig raw;
        readAsIni(raw, configFile());
        {
            auto *v = raw.valueByPath("TriggerRawSym");
            triggerRawSym_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        {
            auto *v = raw.valueByPath("TriggerRawStates");
            triggerRawStates_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        {
            auto *v = raw.valueByPath("QaRawSym");
            qaRawSym_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        {
            auto *v = raw.valueByPath("QaRawStates");
            qaRawStates_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        {
            auto *v = raw.valueByPath("QuickNoteRawSym");
            quickNoteRawSym_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        {
            auto *v = raw.valueByPath("QuickNoteRawStates");
            quickNoteRawStates_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        {
            auto *v = raw.valueByPath("SelectionPolishRawSym");
            selectionPolishRawSym_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        {
            auto *v = raw.valueByPath("SelectionPolishRawStates");
            selectionPolishRawStates_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        {
            auto *v = raw.valueByPath("TranslationRawSym");
            translationRawSym_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        {
            auto *v = raw.valueByPath("TranslationRawStates");
            translationRawStates_ = v ? std::stoul(*v, nullptr, 0) : 0;
        }
        loadRawHotkey(raw, "SwitchStyle", switchStyleRawSym_, switchStyleRawStates_);
        loadRawHotkey(raw, "OpenApp", openAppRawSym_, openAppRawStates_);
        stylePackHotkeys_.clear();
        if (auto *countValue = raw.valueByPath("StylePackHotkeyCount")) {
            const auto count = std::min<size_t>(
                std::stoul(*countValue, nullptr, 0), 128);
            for (size_t index = 0; index < count; ++index) {
                const auto prefix = "StylePackHotkey" + std::to_string(index);
                auto *id = raw.valueByPath(prefix + "Id");
                auto *sym = raw.valueByPath(prefix + "Sym");
                auto *states = raw.valueByPath(prefix + "States");
                if (id && sym && states && !id->empty()) {
                    stylePackHotkeys_.emplace_back(
                        *id, std::stoul(*sym, nullptr, 0),
                        std::stoul(*states, nullptr, 0));
                }
            }
        }
        rebuildTriggerKeys();
        hasCustomDictationKey_ = false;
        if (auto *value = raw.valueByPath("CustomDictationKey"); value && !value->empty()) {
            Key key(*value);
            if (key.isValid()) {
                customDictationKey_ = key;
                hasCustomDictationKey_ = true;
                triggerRawSym_ = 0;
                triggerKeyList_.clear();
            }
        }
    }

    const Configuration *getConfig() const override {
        return &config_;
    }

    void setConfig(const RawConfig &rawConfig) override {
        config_.load(rawConfig, true);
        safeSaveAsIni(config_, configFile());
        rebuildTriggerKeys();
    }

private:
    friend struct OpenLessInputTargetContract;

    std::string cachedPrimarySelection() {
        auto *clipboard = instance_->addonManager().addon("clipboard");
        if (!clipboard) {
            FCITX_LOGC(openless, Debug)
                << "GetSelectionText: clipboard addon not loaded";
            return std::string();
        }
        std::string text = clipboard->call<IClipboard::primary>(nullptr);
        FCITX_LOGC(openless, Debug)
            << "GetSelectionText: cached " << text.size() << " chars";
        return text;
    }

    void logSelectionCapture(
        const openless_selection::PrimarySelectionSnapshot &primary,
        const openless_selection::SelectionSource &source,
        const std::string &surroundingSelected) const {
        const char *sameAsSurrounding = "n/a";
        if (!surroundingSelected.empty()) {
            sameAsSurrounding =
                surroundingSelected == source.text ? "yes" : "no";
        }
        FCITX_LOGC(openless, Debug)
            << "CaptureSelection: rule=" << source.rule
            << " probe=" << describePrimaryStatus(primary.status)
            << " sourceChars=" << source.text.size()
            << " surroundingChars=" << surroundingSelected.size()
            << " sameAsSurrounding=" << sameAsSurrounding
            << " mimes=[" << primary.detail << "]";
    }

    static const char *describePrimaryStatus(
        openless_selection::PrimarySelectionStatus status) {
        using Status = openless_selection::PrimarySelectionStatus;
        switch (status) {
        case Status::Unsupported:
            return "unsupported";
        case Status::NoSelection:
            return "no-selection";
        case Status::NoText:
            return "no-text-mime";
        case Status::ReadFailed:
            return "read-failed";
        case Status::Text:
            return "text";
        }
        return "unknown";
    }
    struct SelectionTarget {
        InputContext *inputContext;
        std::string source;
        std::string replacement;
        std::string surroundingText;
        // Cursor and anchor offsets count Unicode characters, not UTF-8 bytes.
        unsigned int cursor;
        unsigned int anchor;
        bool surroundingValid;
    };
    struct MaterialPosition { std::string text; unsigned cursor = 0; unsigned anchor = 0; bool valid = false; };
    struct MaterialState { MaterialPosition expected; MaterialPosition before; int pending = 0; };
    static MaterialPosition materialPosition(InputContext *context) {
        const auto &s = context->surroundingText();
        if (s.text().size() > 256 * 1024) return {};
        return {s.text(), s.cursor(), s.anchor(), s.isValid()};
    }
    static bool sameMaterialPosition(const MaterialPosition &a, const MaterialPosition &b) {
        return a.valid && b.valid && a.text == b.text && a.cursor == b.cursor && a.anchor == b.anchor;
    }
    static bool replaceMaterialPosition(const MaterialPosition &before, const std::string &text, MaterialPosition &after) {
        const auto length = utf8::lengthValidated(before.text);
        const auto added = utf8::lengthValidated(text);
        if (!before.valid || length == utf8::INVALID_LENGTH || added == utf8::INVALID_LENGTH || before.cursor > length || before.anchor > length) return false;
        const auto start = std::min(before.cursor, before.anchor);
        const auto end = std::max(before.cursor, before.anchor);
        const auto first = utf8::nextNChar(before.text.begin(), start);
        const auto last = utf8::nextNChar(before.text.begin(), end);
        after = {std::string(before.text.begin(), first) + text + std::string(last, before.text.end()), static_cast<unsigned>(start + added), static_cast<unsigned>(start + added), true};
        return true;
    }

    static constexpr const char *configFile() {
        return "conf/openless.conf";
    }

    static bool isModifierKeySym(uint32_t sym) {
        return openless_hotkeys::isModifierSym(sym);
    }

    void logHotkeyNearMiss(uint32_t sym, uint32_t states) {
        struct Entry {
            const char *name;
            uint32_t sym;
            uint32_t states;
        };
        std::vector<Entry> entries = {
            {"dictation_raw", triggerRawSym_, triggerRawStates_},
            {"qa", qaRawSym_, qaRawStates_},
            {"quick_note", quickNoteRawSym_, quickNoteRawStates_},
            {"selection_polish", selectionPolishRawSym_, selectionPolishRawStates_},
            {"translation", translationRawSym_, translationRawStates_},
            {"switch_style", switchStyleRawSym_, switchStyleRawStates_},
            {"open_app", openAppRawSym_, openAppRawStates_},
        };
        if (hasCustomDictationKey_) {
            entries.push_back({"dictation_custom",
                               static_cast<uint32_t>(customDictationKey_.sym()),
                               static_cast<uint32_t>(customDictationKey_.states())});
        }
        for (const auto &[packId, packSym, packStates] : stylePackHotkeys_) {
            entries.push_back({"style_pack", packSym, packStates});
        }
        const auto now = std::chrono::steady_clock::now();
        const uint32_t looseMask = openless_hotkeys::kModifierMask & ~openless_hotkeys::kShiftBit;
        for (const auto &entry : entries) {
            if (entry.sym == 0 ||
                (entry.states & looseMask) != (states & looseMask)) {
                continue;
            }
            if (openless_hotkeys::matches(sym, states, entry.sym, entry.states)) {
                continue;
            }
            if (!openless_hotkeys::symMatches(sym, entry.sym) &&
                !openless_hotkeys::isShiftPair(sym, entry.sym)) {
                continue;
            }
            if (now - lastNearMissLog_ < std::chrono::seconds(1)) {
                return;
            }
            lastNearMissLog_ = now;
            FCITX_LOGC(openless, Info)
                << "hotkey near miss: " << entry.name
                << " registered sym=0x" << std::hex << entry.sym << std::dec
                << " states=0x" << std::hex << entry.states << std::dec
                << " but the key arrived as sym=0x" << std::hex << sym << std::dec
                << " states=0x" << std::hex << states;
            return;
        }
    }

    /// Diagnostic key trace toggle (`OPENLESS_HOTKEY_TRACE=1` or `~/.config/fcitx5/openless-hotkey-trace`).
    static bool hotkeyTraceEnabled() {
        static std::chrono::steady_clock::time_point checked{};
        static bool enabled = false;
        const auto now = std::chrono::steady_clock::now();
        if (checked.time_since_epoch().count() != 0 &&
            now - checked < std::chrono::seconds(5)) {
            return enabled;
        }
        checked = now;
        const char *env = std::getenv("OPENLESS_HOTKEY_TRACE");
        if (env != nullptr && env[0] != '\0' && std::string(env) != "0") {
            enabled = true;
            return enabled;
        }
        std::filesystem::path flag;
        const char *configHome = std::getenv("XDG_CONFIG_HOME");
        if (configHome != nullptr && configHome[0] != '\0') {
            flag = std::filesystem::path(configHome) / "fcitx5" / "openless-hotkey-trace";
        } else {
            const char *home = std::getenv("HOME");
            if (home == nullptr || home[0] == '\0') {
                enabled = false;
                return enabled;
            }
            flag = std::filesystem::path(home) / ".config" / "fcitx5" /
                   "openless-hotkey-trace";
        }
        std::error_code error;
        enabled = std::filesystem::exists(flag, error);
        return enabled;
    }

    void resetDictationTriggerState() {
        dictationTriggerHeld_ = false;
        dictationTriggerCombined_ = false;
    }

    void rebuildTriggerKeys() {
        triggerKeyList_ = config_.triggerKey.value();
    }

    void persistRawHotkey(const std::string &name, uint32_t sym,
                          uint32_t states) {
        RawConfig raw;
        readAsIni(raw, configFile());
        raw.setValueByPath(name + "RawSym", std::to_string(sym));
        raw.setValueByPath(name + "RawStates", std::to_string(states));
        safeSaveAsIni(raw, configFile());
    }

    static void loadRawHotkey(RawConfig &raw, const std::string &name,
                              uint32_t &sym, uint32_t &states) {
        auto *symValue = raw.valueByPath(name + "RawSym");
        auto *statesValue = raw.valueByPath(name + "RawStates");
        sym = symValue ? std::stoul(*symValue, nullptr, 0) : 0;
        states = statesValue ? std::stoul(*statesValue, nullptr, 0) : 0;
    }

    Instance *instance_;
    OpenLessConfig config_;
    KeyList triggerKeyList_;
    uint32_t triggerRawSym_;
    uint32_t triggerRawStates_;
    uint32_t qaRawSym_;
    uint32_t qaRawStates_;
    uint32_t quickNoteRawSym_;
    uint32_t quickNoteRawStates_;
    uint32_t selectionPolishRawSym_;
    uint32_t selectionPolishRawStates_;
    uint32_t translationRawSym_;
    uint32_t translationRawStates_;
    uint32_t switchStyleRawSym_;
    uint32_t switchStyleRawStates_;
    uint32_t openAppRawSym_;
    uint32_t openAppRawStates_;
    std::vector<std::tuple<std::string, uint32_t, uint32_t>> stylePackHotkeys_;
    Key customDictationKey_;
    bool hasCustomDictationKey_;
    bool dictationTriggerHeld_;
    bool dictationTriggerCombined_;
    std::chrono::steady_clock::time_point lastNearMissLog_{};
    /// InputContext saved at hotkey press for `commitText`.
    InputContext *savedIc_;
    /// InputContext saved at QA/Selection hotkey press.
    InputContext *selectionIc_;
    std::function<openless_selection::PrimarySelectionSnapshot()>
        primarySelectionReader_;
    std::function<std::string()> selectionCacheReader_;
    /// Maps Core session UUIDs to native target handles.
    std::unordered_map<std::string, SelectionTarget> selectionTargets_;
    std::unordered_map<std::string, InputContext *> dictationTargets_;
    std::unordered_map<std::string, MaterialPosition> dictationInitial_;
    std::unordered_map<std::string, MaterialState> materialTargets_;
    std::unordered_set<std::string> retiredDictationTickets_;
    std::deque<std::string> retiredDictationOrder_;
    std::vector<std::unique_ptr<HandlerTableEntry<EventHandler>>>
        eventHandlers_;
};

class OpenLessFactory : public AddonFactory {
public:
    AddonInstance *create(AddonManager *manager) override {
        return new OpenLess(manager->instance());
    }
};

}

FCITX_ADDON_FACTORY(fcitx::OpenLessFactory);
