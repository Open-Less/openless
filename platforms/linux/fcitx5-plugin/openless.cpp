/*
 * SPDX-FileCopyrightText: 2025 OpenLess Contributors
 *
 * SPDX-License-Identifier: LGPL-2.1-or-later
 *
 * fcitx5 插件 — 供 OpenLess 听写文字提交 + 快捷键监听。
 *
 * DBus 接口: org.fcitx.Fcitx.OpenLess1  (对象路径 /openless)
 *  方法:
 *    CaptureFocusedDictationTarget(s: ticket) -> i (-1 absent, 0 blocked, 1 whole text, 2 observable)
 *    CommitDictationTarget(ss: ticket, text) -> i (0 revoked, 1 sent, -1 unsupported)
 *    CancelDictationTarget(s: ticket) -> b
 *    SetHotkeyRaw(uu: sym, states) — 直接设听写触发 sym+states (不走 parse)
 *    SetQaHotkeyRaw(uu: sym, states)     — 直接设 QA 面板触发 sym+states
 *    SetTranslationHotkeyRaw(uu: sym, states) — 直接设翻译模式触发 sym+states
 *    GetSelectionText() -> s             — 读取**当前** PRIMARY 选区文本：探针可用时以合成器为准，
 *                                          当前选区没有 text mime 时返回空，而不是 clipboard
 *                                          addon 里那份可能过期的缓存（见 primary_selection.h）
 *    GetFocusedSurroundingText() -> s           — 焦点输入上下文的光标上下文：
 *                                          text=应用自报的全文，cursor/anchor=字符偏移，
 *                                          valid=应用是否支持 surrounding text，
 *                                          program=应用程序名（用于敏感应用门禁）。
 *                                          Linux 的光标上下文与自动学词都以它为准，
 *                                          不支持 surrounding text 的应用返回 valid=0。
 *                                          编码：`valid\x1fprogram\x1fcursor\x1fanchor\x1ftext`
 *                                          （偏移是字符数，text 在最后一段，可含任意字符）。
 *    SetClipboardText(s: text) -> b      — 通过 clipboard addon 写入 CLIPBOARD
 *    CaptureSelectionTarget(s: ticket) -> s — 捕获选区和原输入上下文
 *    ApplySelectionTarget(sss: ticket, source, replacement) -> i (same as Commit)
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
#include <optional>
#include <set>
#include <string>
#include <thread>
#include <utility>
#include <tuple>
#include <unordered_map>
#include <vector>

#include <fcitx-config/configuration.h>
#include <fcitx-config/iniparser.h>
#include <fcitx-config/option.h>
#include <fcitx-utils/dbus/bus.h>
#include <fcitx-utils/dbus/objectvtable.h>
#include <fcitx-utils/dbus/servicewatcher.h>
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
    enum class TargetPurpose { Dictation, Ask };
    enum class Pending { None, Dictation, Text, Image };
    struct MaterialPosition {
        std::string text;
        unsigned cursor = 0;
        unsigned anchor = 0;
        bool valid = false;
    };
    struct DictationTarget {
        InputContext *context;
        uint64_t epoch;
        TargetPurpose purpose;
        MaterialPosition before;
        std::optional<MaterialPosition> expected;
        Pending pending = Pending::None;
    };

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
          skipAutoStyleRawSym_(0),
          skipAutoStyleRawStates_(0),
          openAppRawSym_(0),
          openAppRawStates_(0),
          dictationTriggerHeld_(false),
          dictationTriggerCombined_(false),
          savedIc_(nullptr),
          selectionIc_(nullptr),
          primarySelectionReader_(openless_selection::readPrimarySelection) {

        reloadConfig();

        auto *dbusMod = instance_->addonManager().addon("dbus", true);
        if (dbusMod) {
            auto *bus = dbusMod->call<IDBusModule::bus>();
            if (bus && bus->addObjectVTable(
                           "/openless", "org.fcitx.Fcitx.OpenLess1", *this)) {
                captureWatcher_ = std::make_unique<dbus::ServiceWatcher>(*bus);
                FCITX_LOGC(openless, Info)
                    << "DBus interface registered at /openless";
            } else {
                FCITX_LOGC(openless, Warn) << "Failed to register the OpenLess DBus interface";
            }
        } else {
            FCITX_LOGC(openless, Warn)
                << "DBus module not available";
        }

        // PreInputMethod 在引擎 InputMethod 阶段之前运行，
        // filterAndAccept() 设 filtered+accepted → 引擎跳过 commit → 字符不泄漏。
        eventHandlers_.push_back(
            instance_->watchEvent(
                EventType::InputContextKeyEvent,
                EventWatcherPhase::PreInputMethod,
                [this](Event &event) {
                    // Fcitx can load the addon without its D-Bus module. In that
                    // state a signal has no destination and creating it can crash
                    // the input method. Leave every key with the normal engine.
                    if (!isRegistered()) {
                        return;
                    }
                    auto &keyEvent = static_cast<KeyEvent &>(event);
                    const auto origStates = static_cast<uint32_t>(keyEvent.origKey().states());
                    const auto keyId = keyEvent.origKey().code() ? static_cast<uint32_t>(keyEvent.origKey().code())
                        : 0x80000000u | static_cast<uint32_t>(keyEvent.origKey().sym());
                    const bool isPress = !keyEvent.isRelease();
                    const bool repeat = !openless_hotkeys::shouldNotifyAction(
                        isPress, origStates);
                    if (captureKeys_.passThrough(!captureOwner_.empty(), keyId, !isPress, repeat)) return;
                    if (isPress) {
                        savedIc_ = keyEvent.inputContext();
                    }
                    auto sym = static_cast<uint32_t>(keyEvent.key().sym());
                    // 只保留 ctrl/alt/shift/super/mod5；同时从 origKey 保留 Mod5/AltGr，
                    // 防止 Key::normalize() 丢掉 Mod5 后把普通 AltGr 组合误判成裸键。
                    // CapsLock 开着时每个事件都会多带 0x02，不参与快捷键身份比较。
                    auto states = (static_cast<uint32_t>(keyEvent.key().states()) &
                                   openless_hotkeys::kModifierMask) |
                                  (origStates & openless_hotkeys::kMod5Bit);
                    if (!isPress) {
                        if (physicalEnterFinish_.release(keyId)) {
                            consumeReleasedKey(keyEvent, physicalEnterFinish_.sym);
                            return;
                        }
                        if (physicalTranslation_.release(keyId)) {
                            translationModifierEvent(physicalTranslation_.sym, physicalTranslation_.states, false);
                        }
                        if (physicalDictation_.release(keyId)) {
                            dictationTriggerHeld_ = dictationTriggerCombined_ = false;
                            dictationKeyEvent(physicalDictation_.sym, physicalDictation_.states, false);
                            consumeReleasedKey(keyEvent, physicalDictation_.sym);
                            return;
                        }
                        if (physicalSwitchStyle_.release(keyId)) {
                            if (!switchStyleCombined_) {
                                switchStyleEvent(physicalSwitchStyle_.sym, physicalSwitchStyle_.states, true);
                            }
                            switchStyleCombined_ = false;
                            consumeReleasedKey(keyEvent, physicalSwitchStyle_.sym);
                            return;
                        }
                        if (physicalSkipAutoStyle_.release(keyId)) {
                            if (!skipAutoStyleCombined_) {
                                skipAutoStyleEvent(physicalSkipAutoStyle_.sym, physicalSkipAutoStyle_.states, true);
                            }
                            skipAutoStyleCombined_ = false;
                            consumeReleasedKey(keyEvent, physicalSkipAutoStyle_.sym);
                            return;
                        }
                        if (physicalQa_.release(keyId)) {
                            qaShortcutEvent(physicalQa_.sym, physicalQa_.states, false);
                            consumeReleasedKey(keyEvent, physicalQa_.sym);
                            return;
                        }
                        if (physicalQuickNote_.release(keyId)) {
                            quickNoteEvent(physicalQuickNote_.sym, physicalQuickNote_.states, false);
                            consumeReleasedKey(keyEvent, physicalQuickNote_.sym);
                            return;
                        }
                        if (physicalSelectionPolish_.release(keyId)) {
                            selectionPolishEvent(physicalSelectionPolish_.sym, physicalSelectionPolish_.states, false);
                            consumeReleasedKey(keyEvent, physicalSelectionPolish_.sym);
                            return;
                        }
                        if (physicalOpenApp_.release(keyId)) {
                            openAppEvent(physicalOpenApp_.sym, physicalOpenApp_.states, false);
                            consumeReleasedKey(keyEvent, physicalOpenApp_.sym);
                            return;
                        }
                        if (physicalStylePack_.release(keyId)) {
                            stylePackHotkeyEvent(physicalStylePack_.sym, physicalStylePack_.states, false);
                            consumeReleasedKey(keyEvent, physicalStylePack_.sym);
                            return;
                        }
                    }
                    if (isPress && repeat) {
                        if (physicalDictation_.holds(keyId)) {
                            consumeReleasedKey(keyEvent, physicalDictation_.sym);
                            return;
                        }
                        if (physicalTranslation_.holds(keyId)) {
                            return;
                        }
                        for (const auto *latch : {
                                 &physicalEnterFinish_,
                                 &physicalSwitchStyle_, &physicalSkipAutoStyle_,
                                 &physicalQa_, &physicalQuickNote_,
                                 &physicalSelectionPolish_, &physicalOpenApp_,
                                 &physicalStylePack_}) {
                            if (latch->holds(keyId)) {
                                consumeReleasedKey(keyEvent, latch->sym);
                                return;
                            }
                        }
                    }
                    if (isPress && !repeat) {
                        if (physicalTranslation_.held && !physicalTranslation_.holds(keyId) &&
                            isModifierKeySym(physicalTranslation_.sym)) {
                            releaseTranslationLatch();
                        }
                        if (physicalSwitchStyle_.held && !physicalSwitchStyle_.holds(keyId) &&
                            sym != switchStyleRawSym_) {
                            switchStyleCombined_ = true;
                        }
                        if (physicalSkipAutoStyle_.held && !physicalSkipAutoStyle_.holds(keyId) &&
                            sym != skipAutoStyleRawSym_) {
                            skipAutoStyleCombined_ = true;
                        }
                    }

                    // 命中判定统一走 hotkey_match.h：字母大小写折叠 + US 布局
                    // base/shifted 视为同一物理键（前端把 Shift 折进 keysym）。
                    const auto hit = [&](uint32_t registeredSym,
                                         uint32_t registeredStates) {
                        return openless_hotkeys::matches(
                            sym, states, registeredSym, registeredStates);
                    };
                    // 只有非修饰键才允许吞掉事件。吞掉 Shift_L/Ctrl_L 会让该修饰键
                    // 在整个桌面消失（Shift+字母打不出大写就是这么来的）。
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


                    uint32_t dsym = 0;
                    uint32_t dstates = 0;
                    if (triggerRawSym_ != 0) {
                        if (hit(triggerRawSym_, triggerRawStates_)) {
                            dsym = triggerRawSym_;
                            dstates = triggerRawStates_;
                        }
                    } else {
                        for (const auto &hk : triggerKeyList_) {
                            const auto hkSym = static_cast<uint32_t>(hk.sym());
                            const auto hkStates = static_cast<uint32_t>(hk.states());
                            if (hit(hkSym, hkStates)) {
                                dsym = hkSym;
                                dstates = hkStates;
                                break;
                            }
                        }
                    }
                    if (dsym != 0) {
                        if (!isPress) {
                            return;
                        }
                        if (repeat) {
                            consume(dsym);
                            return;
                        }
                        // A lost release must never finish a clean tap.
                        interruptDictation();
                        dictationTriggerHeld_ = isModifierKeySym(dsym);
                        dictationTriggerCombined_ = false;
                        FCITX_LOGC(openless, Debug)
                            << "Dictation hotkey sym=" << dsym;
                        physicalDictation_.down(keyId, dsym, dstates);
                        dictationKeyEvent(dsym, dstates, true);
                        consume(dsym);
                        return;
                    }
                    const bool translationMatched = openless_hotkeys::translationMatches(
                        sym, states, translationRawSym_, translationRawStates_,
                        dictationTriggerHeld_ ? physicalDictation_.sym : 0);
                    if (isPress && !repeat && dictationTriggerHeld_ &&
                        !physicalDictation_.holds(keyId) && !dictationTriggerCombined_ &&
                        !openless_hotkeys::lockKey(sym) && !translationMatched) {
                        FCITX_LOGC(openless, Debug)
                            << "Dictation hotkey combined";
                        dictationTriggerCombined_ = true;
                        dictationKeyCombined(0u, 0u, true);
                    }
                    if (isPress && qaRawSym_ != 0 && hit(qaRawSym_, qaRawStates_)) {
                        if (!repeat) {
                            selectionIc_ = keyEvent.inputContext();
                            FCITX_LOGC(openless, Debug)
                                << "QA shortcut sym=0x" << std::hex << sym << std::dec
                                << " states=0x" << std::hex << states;
                        }
                        triggerLatchedAction(
                            physicalQa_, keyId, qaRawSym_, qaRawStates_, repeat,
                            keyEvent, qaRawSym_,
                            [this](uint32_t s, uint32_t st, bool p) {
                                qaShortcutEvent(s, st, p);
                            });
                        return;
                    }
                    if (isPress && quickNoteRawSym_ != 0 &&
                        hit(quickNoteRawSym_, quickNoteRawStates_)) {
                        triggerLatchedAction(
                            physicalQuickNote_, keyId, quickNoteRawSym_,
                            quickNoteRawStates_, repeat, keyEvent,
                            quickNoteRawSym_,
                            [this](uint32_t s, uint32_t st, bool p) {
                                quickNoteEvent(s, st, p);
                            });
                        return;
                    }
                    if (isPress && selectionPolishRawSym_ != 0 &&
                        hit(selectionPolishRawSym_, selectionPolishRawStates_)) {
                        if (!repeat) {
                            selectionIc_ = keyEvent.inputContext();
                            FCITX_LOGC(openless, Debug)
                                << "Selection polish shortcut";
                        }
                        triggerLatchedAction(
                            physicalSelectionPolish_, keyId,
                            selectionPolishRawSym_, selectionPolishRawStates_,
                            repeat, keyEvent, selectionPolishRawSym_,
                            [this](uint32_t s, uint32_t st, bool p) {
                                selectionPolishEvent(s, st, p);
                            });
                        return;
                    }
                    if (isPress && translationMatched && !repeat) {
                        releaseTranslationLatch();
                        const auto translationStates =
                            translationRawStates_ & openless_hotkeys::kModifierMask;
                        FCITX_LOGC(openless, Debug)
                            << "Translation modifier: sym=" << translationRawSym_
                            << " states=" << translationStates;
                        physicalTranslation_.down(
                            keyId, translationRawSym_, translationStates);
                        translationModifierEvent(
                            translationRawSym_, translationStates, true);
                    }
                    if (isPress && switchStyleRawSym_ != 0 &&
                        hit(switchStyleRawSym_, switchStyleRawStates_)) {
                        if (repeat) {
                            consume(switchStyleRawSym_);
                            return;
                        }
                        physicalSwitchStyle_.down(keyId, sym, states);
                        if (isModifierKeySym(switchStyleRawSym_) && switchStyleRawStates_ == 0) {
                            switchStyleCombined_ = false;
                        } else {
                            // Combo fires on press; keep combined true so release never re-emits.
                            switchStyleCombined_ = true;
                            switchStyleEvent(sym, states, true);
                        }
                        consume(switchStyleRawSym_);
                        return;
                    }
                    if (isPress && skipAutoStyleRawSym_ != 0 &&
                        hit(skipAutoStyleRawSym_, skipAutoStyleRawStates_)) {
                        if (repeat) {
                            consume(skipAutoStyleRawSym_);
                            return;
                        }
                        physicalSkipAutoStyle_.down(keyId, sym, states);
                        if (isModifierKeySym(skipAutoStyleRawSym_) && skipAutoStyleRawStates_ == 0) {
                            skipAutoStyleCombined_ = false;
                        } else {
                            skipAutoStyleCombined_ = true;
                            skipAutoStyleEvent(sym, states, true);
                        }
                        consume(skipAutoStyleRawSym_);
                        return;
                    }
                    if (isPress && openAppRawSym_ != 0 &&
                        hit(openAppRawSym_, openAppRawStates_)) {
                        triggerLatchedAction(
                            physicalOpenApp_, keyId, sym, states, repeat,
                            keyEvent, openAppRawSym_,
                            [this](uint32_t s, uint32_t st, bool p) {
                                openAppEvent(s, st, p);
                            });
                        return;
                    }
                    if (isPress) {
                        for (const auto &[packId, packSym, packStates] : stylePackHotkeys_) {
                            if (packSym != 0 && hit(packSym, packStates)) {
                                triggerLatchedAction(
                                    physicalStylePack_, keyId, sym, states,
                                    repeat, keyEvent, packSym,
                                    [this](uint32_t s, uint32_t st, bool p) {
                                        stylePackHotkeyEvent(s, st, p);
                                    });
                                return;
                            }
                        }
                    }
                    if (recordingEnterFinish_ && !dictationTriggerHeld_ && isPress &&
                        !repeat && sym == FcitxKey_Return && states == 0) {
                        physicalEnterFinish_.down(keyId, sym, 0u);
                        recordingEnterFinishEvent(sym, 0u, true);
                        keyEvent.filterAndAccept();
                        return;
                    }
                }));

        eventHandlers_.push_back(instance_->watchEvent(EventType::InputContextFocusOut,
            EventWatcherPhase::PreInputMethod, [this](Event &) {
                releaseLatchedHotkeys();
                ++focusEpoch_;
            }));
        // Reusing a field after a password transition must not revive a prior target.
        for (const auto type : {EventType::InputContextDestroyed, EventType::InputContextCapabilityChanged}) {
            eventHandlers_.push_back(instance_->watchEvent(type, EventWatcherPhase::Default,
                [this, type](Event &event) {
                    auto *ic = static_cast<InputContextEvent &>(event).inputContext();
                    if (type == EventType::InputContextDestroyed || sensitive(ic)) {
                        revokeTargets(ic);
                    }
                }));
        }

        FCITX_LOGC(openless, Info) << "OpenLess plugin loaded";
    }

    ~OpenLess() = default;

    // Let the focused shortcut editor receive the physical events unchanged.
    // Unique-name lifetime, not a sticky global boolean, handles a crashed UI backend.
    void beginShortcutCapture() {
        recordingEnterFinish_ = false;
        releaseLatchedHotkeys();
        captureOwner_ = currentMessage()->sender();
        captureWatch_ = captureWatcher_->watchService(captureOwner_,
            [this](const std::string &name, const std::string &, const std::string &owner) {
                if (name == captureOwner_ && owner.empty()) captureOwner_.clear();
            });
    }

    fcitx::InputContext *activeSelectionIc() const {
        if (selectionIc_ && selectionIc_->hasFocus()) {
            return selectionIc_;
        }
        fcitx::InputContext *focused = nullptr;
        instance_->inputContextManager().foreachFocused([&](InputContext *ic) {
            focused = ic;
            return false;
        });
        if (focused && focused->hasFocus()) {
            return focused;
        }
        return selectionIc_;
    }

    std::string captureSelectionTarget(const std::string &ticket) {
        auto *ic = activeSelectionIc();
        if (ticket.empty() ||
            (ic && ic->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive))) {
            return std::string();
        }
        const fcitx::SurroundingText emptySurrounding;
        const auto &surrounding = ic ? ic->surroundingText() : emptySurrounding;
        std::string text = readSelectionText(surrounding, ic);
        if (text.empty()) {
            FCITX_LOGC(openless, Debug)
                << "CaptureSelectionTarget: no selection (surrounding invalid or empty, "
                   "PRIMARY empty)";
            return std::string();
        }
        FCITX_LOGC(openless, Debug)
            << "CaptureSelectionTarget: captured " << text.size()
            << " chars (surrounding valid=" << surrounding.isValid() << ")";
        selectionTargets_[ticket] = {
            ic, text, std::string(), surrounding.text(),
            surrounding.cursor(), surrounding.anchor(), surrounding.isValid()};
        return text;
    }

    std::string captureFocusedSelectionTarget(const std::string &ticket) {
        auto *ic = activeSelectionIc();
        if (ticket.empty() || !ic || !ic->hasFocus() ||
            ic->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)) {
            return {};
        }
        const auto &surrounding = ic->surroundingText();
        if (!surrounding.isValid()) return {};
        const auto text = surrounding.selectedText();
        if (text.empty()) return {};
        selectionTargets_[ticket] = {ic, text, {}, surrounding.text(),
                                     surrounding.cursor(), surrounding.anchor(), true};
        return text;
    }

    enum Capture : int32_t { Missing = -1, Blocked = 0, WholeText = 1, Observable = 2 };
    enum Submission : int32_t { Revoked = 0, Dispatched = 1, Unsupported = -1 };

    int32_t captureDictationTarget(const std::string &ticket) {
        return captureInput(ticket, savedIc_);
    }

    int32_t captureInput(const std::string &ticket, InputContext *ic) {
        if (!ic) return Missing;
        if (!captureDictationContext(ticket, ic)) return Blocked;
        MaterialPosition check;
        return replaceMaterialPosition(dictationTargets_.at(ticket).before, "", check)
            ? Observable : WholeText;
    }

    bool captureDictationContext(const std::string &ticket, InputContext *ic,
                                 TargetPurpose purpose = TargetPurpose::Dictation) {
        if (ticket.empty() || !ic || retiredDictationTickets_.count(ticket) ||
            dictationTargets_.size() >= 256 || sensitive(ic)) {
            return false;
        }
        // A session keeps its own native target even when later key events
        // update savedIc_. Destruction invalidates the ticket instead of
        // redirecting the remaining transcript to a different application.
        return dictationTargets_.emplace(ticket, DictationTarget{ic, focusEpoch_, purpose, materialPosition(ic), std::nullopt}).second;
    }

    int32_t captureFocusedDictationTarget(const std::string &ticket) {
        bool blocked = false;
        auto *ic = focusedInputContext(&blocked);
        return blocked ? Blocked : captureInput(ticket, ic);
    }

    InputContext *focusedInputContext(bool *blocked = nullptr) {
        // Don't report the last hotkey context as the current app. A passive
        // query also works if no OpenLess hotkey has been used in this session.
        InputContext *result = nullptr;
        instance_->inputContextManager().foreachFocused([&](InputContext *ic) {
            if (result) {
                if (blocked) *blocked = true;
                result = nullptr;
                return false;
            }
            result = ic;
            return true;
        });
        if (result && sensitive(result)) {
            if (blocked) *blocked = true;
            return nullptr;
        }
        return result;
    }

    std::string focusedInputProgram() {
        auto *ic = focusedInputContext();
        return ic ? ic->program() : std::string();
    }

    std::string dictationTargetProgram(const std::string &ticket) {
        const auto *target = activeTarget(ticket);
        return target ? target->context->program() : std::string();
    }

    std::string dictationTargetSurrounding(const std::string &ticket) {
        const auto *target = activeTarget(ticket);
        return surroundingTextFor(target ? target->context : nullptr);
    }

    int32_t commitDictationTarget(const std::string &ticket, const std::string &text) {
        auto *target = activeTarget(ticket);
        if (!target || target->expected || target->pending != Pending::None) return Revoked;
        if (text.empty() || !validInput(text)) return Unsupported;
        // A commitString call queues a client event. Block another edit
        // until the client reports the expected surrounding text.
        target->before = materialPosition(target->context);
        MaterialPosition expected;
        if (replaceMaterialPosition(target->before, text, expected)) {
            target->expected = std::move(expected);
        }
        target->pending = Pending::Dictation;
        target->context->commitString(text);
        return Dispatched;
    }

    bool sendReturnDictationTarget(const std::string &ticket) {
        const auto *target = activeTarget(ticket);
        if (!target || target->expected || target->pending != Pending::None ||
            !sameMaterialPosition(target->before, materialPosition(target->context))) return false;
        return forwardShortcut(*target->context, Key(FcitxKey_Return, KeyStates{}));
    }

    // Ask retains its original field while the composer owns focus. Only a
    // matching range can consume the ticket, and dispatch is not a receipt.
    bool captureAskTarget(const std::string &ticket) {
        if (!captureDictationContext(ticket, focusedInputContext(), TargetPurpose::Ask)) return false;
        MaterialPosition checked;
        if (replaceMaterialPosition(dictationTargets_.at(ticket).before, "", checked)) return true;
        cancelDictationTarget(ticket);
        return false;
    }

    std::string askTargetSelection(const std::string &ticket) {
        const auto *target = activeTarget(ticket, TargetPurpose::Ask);
        if (!target) return {};
        const auto &p = target->before;
        const auto first = utf8::nextNChar(p.text.begin(), std::min(p.cursor, p.anchor));
        const auto last = utf8::nextNChar(p.text.begin(), std::max(p.cursor, p.anchor));
        return std::string(first, last);
    }

    bool commitAskTarget(const std::string &ticket, const std::string &text, bool replace) {
        auto *target = activeTarget(ticket, TargetPurpose::Ask);
        if (!target || target->expected || !validInput(text) ||
            !sameMaterialPosition(target->before, materialPosition(target->context))) return false;
        const bool selected = target->before.cursor != target->before.anchor;
        if (replace != selected) return false;
        MaterialPosition expected;
        if (!replaceMaterialPosition(target->before, text, expected)) return false;
        target->expected = std::move(expected);
        target->context->commitString(text);
        return true;
    }

    int32_t askTargetStatus(const std::string &ticket) {
        const auto *target = activeTarget(ticket, TargetPurpose::Ask);
        if (!target || !target->expected) return -1;
        const auto current = materialPosition(target->context);
        if (sameMaterialPosition(*target->expected, current)) return 1;
        return sameMaterialPosition(target->before, current) ? 0 : -1;
    }

    bool cancelDictationTarget(const std::string &ticket) {
        retireTicket(ticket);
        return dictationTargets_.erase(ticket) > 0;
    }

    bool beginMaterialDelivery(const std::string &ticket) {
        auto *target = activeTarget(ticket);
        if (!target || target->expected || target->pending != Pending::None ||
            !sameMaterialPosition(target->before, materialPosition(target->context))) return false;
        target->expected = target->before;
        return true;
    }

    // 1 = expected range, 0 = still awaiting text, -1 = changed or revoked.
    int32_t materialTargetStatus(const std::string &ticket) {
        auto *target = activeTarget(ticket);
        if (!target || !target->expected || !target->expected->valid) return -1;
        const auto current = materialPosition(target->context);
        if (!sameMaterialPosition(*target->expected, current)) {
            if (!sameMaterialPosition(target->before, current)) return -1;
            if (target->pending == Pending::Text || target->pending == Pending::Dictation) return 0;
            if (target->pending != Pending::Image) return -1;
            // An ignored image keeps its original range for the following path.
            target->expected = current;
        }
        if (target->pending == Pending::Dictation) {
            target->before = std::move(*target->expected);
            target->expected.reset();
        }
        target->pending = Pending::None;
        return 1;
    }

    bool commitDictationMaterial(const std::string &ticket, const std::string &text) {
        auto *ic = prepareMaterial(ticket, text, Pending::Text);
        if (!ic) return false;
        ic->commitString(text);
        return true;
    }

    bool pasteDictationTarget(const std::string &ticket) {
        auto *ic = prepareMaterial(ticket, "\xef\xbf\xbc", Pending::Image);
        return ic && forwardShortcut(*ic, Key(FcitxKey_v, KeyState::Ctrl));
    }

    int32_t applySelectionTarget(const std::string &ticket,
                              const std::string &source,
                              const std::string &replacement) {
        // The ticket is the Core session generation. Never fall back to the
        // current focus here: a preview may have focused the OpenLess window,
        // and writing there would corrupt a different application.
        auto found = selectionTargets_.find(ticket);
        if (found == selectionTargets_.end() || source != found->second.source ||
            replacement.empty() || !found->second.replacement.empty() || !validInput(replacement)) {
            return Revoked;
        }
        auto *ic = found->second.inputContext;
        if (ic && sensitive(ic)) return Revoked;
        if (!ic || !found->second.surroundingValid || found->second.cursor == found->second.anchor) {
            // PRIMARY is a readable snapshot, never an editable range.
            bool secure = false;
            instance_->inputContextManager().foreachFocused([&](InputContext *focused) {
                secure = sensitive(focused);
                return !secure;
            });
            return secure ? Revoked : Unsupported;
        }
        const auto &surrounding = ic->surroundingText();
        const auto &captured = found->second;
        // PRIMARY can outlive the selection, and the same selected string may
        // occur at several offsets. Only the original IC's complete surrounding
        // snapshot proves that this exact range is still the intended target.
        // Without surrounding-text support, preview/read remains possible but
        // destructive replacement must fail safely.
        if (!surrounding.isValid() ||
            captured.surroundingText != surrounding.text() ||
            captured.cursor != surrounding.cursor() ||
            captured.anchor != surrounding.anchor() ||
            surrounding.selectedText() != source) {
            return Revoked;
        }
        ic->commitString(replacement);
        found->second.replacement = replacement;
        return Dispatched;
    }

    int32_t applyFocusedSelectionTarget(const std::string &ticket,
                                     const std::string &source,
                                     const std::string &replacement) {
        const auto found = selectionTargets_.find(ticket);
        if (found == selectionTargets_.end() || !found->second.inputContext ||
            !found->second.inputContext->hasFocus() ||
            found->second.inputContext->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)) {
            return Revoked;
        }
        return applySelectionTarget(ticket, source, replacement);
    }

    int32_t selectionTargetStatus(const std::string &ticket) {
        const auto found = selectionTargets_.find(ticket);
        if (found == selectionTargets_.end()) return -1;
        const auto &captured = found->second;
        if (captured.replacement.empty() || !captured.inputContext || sensitive(captured.inputContext)) return -1;
        const MaterialPosition before{captured.surroundingText, captured.cursor,
                                      captured.anchor, captured.surroundingValid};
        MaterialPosition expected;
        if (!replaceMaterialPosition(before, captured.replacement, expected)) return -1;
        const auto current = materialPosition(captured.inputContext);
        if (sameMaterialPosition(before, current)) return 0;
        return sameMaterialPosition(expected, current) ? 1 : -1;
    }

    bool revertSelectionTarget(const std::string &ticket) {
        if (selectionTargetStatus(ticket) != 1) return false;
        const auto found = selectionTargets_.find(ticket);
        auto *ic = found->second.inputContext;
        const auto replacementChars = utf8::lengthValidated(found->second.replacement);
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

    void setHotkeyRaw(uint32_t sym, uint32_t states) {
        releaseLatchedHotkeys();
        triggerRawSym_ = sym;
        triggerRawStates_ = states;
        Key key(static_cast<KeySym>(sym),
                static_cast<KeyStates>(states));
        config_.triggerKey.setValue(key.isValid() ? KeyList{key} : KeyList{});
        updateConfigFile([&](RawConfig &raw) {
            config_.save(raw);
            openless_hotkeys::setDictationRawFields(raw, sym, states);
        });
        rebuildTriggerKeys();
    }

    void setQuickNoteHotkeyRaw(uint32_t sym, uint32_t states) {
        releaseLatch(physicalQuickNote_, [this](uint32_t s, uint32_t st, bool p) {
            quickNoteEvent(s, st, p);
        });
        quickNoteRawSym_ = sym;
        quickNoteRawStates_ = states;
        persistRawHotkey("QuickNote", sym, states);
    }

    void setQaHotkeyRaw(uint32_t sym, uint32_t states) {
        releaseLatch(physicalQa_, [this](uint32_t s, uint32_t st, bool p) {
            qaShortcutEvent(s, st, p);
        });
        qaRawSym_ = sym;
        qaRawStates_ = states;
        persistRawHotkey("Qa", sym, states);
        FCITX_LOGC(openless, Info)
            << "SetQaHotkeyRaw: sym=" << sym << " states=" << states;
    }

    void setSelectionPolishHotkeyRaw(uint32_t sym, uint32_t states) {
        releaseLatch(physicalSelectionPolish_, [this](uint32_t s, uint32_t st, bool p) {
            selectionPolishEvent(s, st, p);
        });
        selectionPolishRawSym_ = sym;
        selectionPolishRawStates_ = states;
        persistRawHotkey("SelectionPolish", sym, states);
        FCITX_LOGC(openless, Info)
            << "SetSelectionPolishHotkeyRaw: sym=" << sym << " states=" << states;
    }

    void setTranslationHotkeyRaw(uint32_t sym, uint32_t states) {
        releaseTranslationLatch();
        translationRawSym_ = sym;
        translationRawStates_ = states;
        persistRawHotkey("Translation", sym, states);
        FCITX_LOGC(openless, Info)
            << "SetTranslationHotkeyRaw: sym=" << sym << " states=" << states;
    }

    void setSwitchStyleHotkeyRaw(uint32_t sym, uint32_t states) {
        physicalSwitchStyle_.clear();
        switchStyleCombined_ = false;
        switchStyleRawSym_ = sym;
        switchStyleRawStates_ = states;
        persistRawHotkey("SwitchStyle", sym, states);
    }

    void setSkipAutoStyleHotkeyRaw(uint32_t sym, uint32_t states) {
        physicalSkipAutoStyle_.clear();
        skipAutoStyleCombined_ = false;
        skipAutoStyleRawSym_ = sym;
        skipAutoStyleRawStates_ = states;
        persistRawHotkey("SkipAutoStyle", sym, states);
    }

    void setOpenAppHotkeyRaw(uint32_t sym, uint32_t states) {
        releaseLatch(physicalOpenApp_, [this](uint32_t s, uint32_t st, bool p) {
            openAppEvent(s, st, p);
        });
        openAppRawSym_ = sym;
        openAppRawStates_ = states;
        persistRawHotkey("OpenApp", sym, states);
    }

    void setRecordingEnterFinish(bool enabled) {
        recordingEnterFinish_ = enabled;
    }

    void setStylePackHotkeys(
        const std::vector<dbus::DBusStruct<std::string, uint32_t, uint32_t>> &bindings) {
        releaseLatch(physicalStylePack_, [this](uint32_t s, uint32_t st, bool p) {
            stylePackHotkeyEvent(s, st, p);
        });
        stylePackHotkeys_.clear();
        stylePackHotkeys_.reserve(std::min<size_t>(bindings.size(),128));
        for (const auto &binding : bindings) {
            if (stylePackHotkeys_.size() >= 128) break;
            if (std::get<0>(binding.data()).size() > 256) continue;
            stylePackHotkeys_.push_back(binding.data());
        }
        updateConfigFile([&](RawConfig &raw) {
            raw.setValueByPath("StylePackHotkeyCount", std::to_string(stylePackHotkeys_.size()));
            for (size_t index = 0; index < stylePackHotkeys_.size(); ++index) {
                const auto prefix = "StylePackHotkey" + std::to_string(index);
                raw.setValueByPath(prefix + "Id", std::get<0>(stylePackHotkeys_[index]));
                raw.setValueByPath(prefix + "Sym", std::to_string(std::get<1>(stylePackHotkeys_[index])));
                raw.setValueByPath(prefix + "States", std::to_string(std::get<2>(stylePackHotkeys_[index])));
            }
        });
    }

    std::string getSelectionText() {
        auto *ic = activeSelectionIc();
        const fcitx::SurroundingText empty;
        return readSelectionText(ic ? ic->surroundingText() : empty, ic);
    }

    std::string readSelectionText(const fcitx::SurroundingText &surrounding, InputContext *ic) {
        if (ic && sensitive(ic)) return {};
        if (surrounding.isValid()) {
            const auto selected = surrounding.selectedText();
            if (!selected.empty()) return selected;
        }
        // A missing or non-text offer must not resurrect an older PRIMARY cache.
        const auto primary = primarySelectionReader_();
        if (primary.status == openless_selection::PrimarySelectionStatus::Text) return primary.text;
        return {};
    }

    std::string getFocusedSurroundingText() {
        return surroundingTextFor(focusedInputContext());
    }

    std::string surroundingTextFor(InputContext *ic) {
        constexpr char kSep = '\x1f';
        if (!ic) {
            return std::string("0") + kSep + std::string() + kSep + "0" + kSep + "0" + kSep;
        }
        const std::string program = ic->program();
        if (ic->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)) {
            return std::string("0") + kSep + program + kSep + "0" + kSep + "0" + kSep;
        }
        const auto &surrounding = ic->surroundingText();
        const bool valid = surrounding.isValid();
        if (!valid) {
            FCITX_LOGC(openless, Debug)
                << "GetFocusedSurroundingText: invalid for program=" << program;
            return std::string("0") + kSep + program + kSep + "0" + kSep + "0" + kSep;
        }
        return std::string("1") + kSep + program + kSep +
               std::to_string(surrounding.cursor()) + kSep +
               std::to_string(surrounding.anchor()) + kSep + surrounding.text();
    }

    bool setClipboardText(const std::string &text) {
        auto *clipboard = instance_->addonManager().addon("clipboard");
        if (!clipboard) {
            FCITX_LOGC(openless, Debug)
                << "SetClipboardText: clipboard addon not loaded";
            return false;
        }
        // setClipboardV2(name, text, password) 是 fcitx5 5.1.16 才加的；更老的
        // 发行版只有 setClipboard(name, text)。版本由 CMake 传进来，避免在
        // 「命名空间 + 结构体」这套声明宏上做 SFINAE。
#if OPENLESS_FCITX_CLIPBOARD_V2
        clipboard->call<IClipboard::setClipboardV2>("openless", text, false);
#else
        clipboard->call<IClipboard::setClipboard>("openless", text);
#endif
        // 读回校验：KWin 下后台进程没有输入事件序列时，setClipboard 会**静默
        // 失败**（不报错，但选区内容不变）。这里如实返回 false，避免调用方以为
        // 成功了。宿主应改用自己窗口的剪贴板 API。
        const std::string readback =
            clipboard->call<IClipboard::clipboard>(nullptr);
        if (readback != text) {
            FCITX_LOGC(openless, Debug)
                << "SetClipboardText: clipboard not updated (readback mismatch)";
            return false;
        }
        return true;
    }

    FCITX_OBJECT_VTABLE_METHOD(captureDictationTarget, "CaptureDictationTarget", "s", "i");
    FCITX_OBJECT_VTABLE_METHOD(captureFocusedDictationTarget, "CaptureFocusedDictationTarget", "s", "i");
    FCITX_OBJECT_VTABLE_METHOD(dictationTargetProgram, "DictationTargetProgram", "s", "s");
    FCITX_OBJECT_VTABLE_METHOD(focusedInputProgram, "GetFocusedInputProgram", "", "s");
    FCITX_OBJECT_VTABLE_METHOD(dictationTargetSurrounding, "DictationTargetSurrounding", "s", "s");
    FCITX_OBJECT_VTABLE_METHOD(commitDictationTarget, "CommitDictationTarget", "ss", "i");
    FCITX_OBJECT_VTABLE_METHOD(sendReturnDictationTarget, "SendReturnDictationTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(cancelDictationTarget, "CancelDictationTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(captureAskTarget, "CaptureAskTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(askTargetSelection, "AskTargetSelection", "s", "s");
    FCITX_OBJECT_VTABLE_METHOD(commitAskTarget, "CommitAskTarget", "ssb", "b");
    FCITX_OBJECT_VTABLE_METHOD(askTargetStatus, "AskTargetStatus", "s", "i");
    FCITX_OBJECT_VTABLE_METHOD(pasteDictationTarget, "PasteDictationTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(beginMaterialDelivery, "BeginMaterialDelivery", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(materialTargetStatus, "MaterialTargetStatus", "s", "i");
    FCITX_OBJECT_VTABLE_METHOD(commitDictationMaterial, "CommitDictationMaterial", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(captureSelectionTarget, "CaptureSelectionTarget", "s", "s");
    FCITX_OBJECT_VTABLE_METHOD(captureFocusedSelectionTarget, "CaptureFocusedSelectionTarget", "s", "s");
    FCITX_OBJECT_VTABLE_METHOD(applySelectionTarget, "ApplySelectionTarget", "sss", "i");
    FCITX_OBJECT_VTABLE_METHOD(applyFocusedSelectionTarget, "ApplyFocusedSelectionTarget", "sss", "i");
    FCITX_OBJECT_VTABLE_METHOD(selectionTargetStatus, "SelectionTargetStatus", "s", "i");
    FCITX_OBJECT_VTABLE_METHOD(revertSelectionTarget, "RevertSelectionTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(rekeySelectionTarget, "RekeySelectionTarget", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(cancelSelectionTarget, "CancelSelectionTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(beginShortcutCapture, "BeginShortcutCapture", "", "");
    FCITX_OBJECT_VTABLE_METHOD(setHotkeyRaw, "SetHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setQaHotkeyRaw, "SetQaHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setQuickNoteHotkeyRaw, "SetQuickNoteHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setSelectionPolishHotkeyRaw, "SetSelectionPolishHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setTranslationHotkeyRaw, "SetTranslationHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setSwitchStyleHotkeyRaw, "SetSwitchStyleHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setSkipAutoStyleHotkeyRaw, "SetSkipAutoStyleHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setOpenAppHotkeyRaw, "SetOpenAppHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setRecordingEnterFinish, "SetRecordingEnterFinish", "b", "");
    FCITX_OBJECT_VTABLE_METHOD(setStylePackHotkeys, "SetStylePackHotkeys", "a(suu)", "");
    FCITX_OBJECT_VTABLE_METHOD(getSelectionText, "GetSelectionText", "", "s");
    FCITX_OBJECT_VTABLE_METHOD(getFocusedSurroundingText, "GetFocusedSurroundingText", "", "s");
    FCITX_OBJECT_VTABLE_METHOD(setClipboardText, "SetClipboardText", "s", "b");
    FCITX_OBJECT_VTABLE_SIGNAL(dictationKeyEvent, "DictationKeyEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(dictationKeyCombined, "DictationKeyCombined", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(qaShortcutEvent, "QaShortcutEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(quickNoteEvent, "QuickNoteEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(selectionPolishEvent, "SelectionPolishEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(translationModifierEvent, "TranslationModifierEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(switchStyleEvent, "SwitchStyleEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(skipAutoStyleEvent, "SkipAutoStyleEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(openAppEvent, "OpenAppEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(recordingEnterFinishEvent, "RecordingEnterFinishEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(stylePackHotkeyEvent, "StylePackHotkeyEvent", "uub");

    Instance *instance() { return instance_; }

    void reloadConfig() override {
        recordingEnterFinish_ = false;
        releaseLatchedHotkeys();
        readAsIni(config_, configFile());
        // 加载原始 sym/states（含既有 CustomDictationKey 配置升级读取）
        RawConfig raw;
        readAsIni(raw, configFile());
        {
            auto *v = raw.valueByPath("TriggerRawSym");
            triggerRawSym_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        {
            auto *v = raw.valueByPath("TriggerRawStates");
            triggerRawStates_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        {
            auto *v = raw.valueByPath("QaRawSym");
            qaRawSym_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        {
            auto *v = raw.valueByPath("QaRawStates");
            qaRawStates_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        {
            auto *v = raw.valueByPath("QuickNoteRawSym");
            quickNoteRawSym_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        {
            auto *v = raw.valueByPath("QuickNoteRawStates");
            quickNoteRawStates_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        {
            auto *v = raw.valueByPath("SelectionPolishRawSym");
            selectionPolishRawSym_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        {
            auto *v = raw.valueByPath("SelectionPolishRawStates");
            selectionPolishRawStates_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        {
            auto *v = raw.valueByPath("TranslationRawSym");
            translationRawSym_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        {
            auto *v = raw.valueByPath("TranslationRawStates");
            translationRawStates_ = v ? openless_hotkeys::parseRaw(*v) : 0;
        }
        loadRawHotkey(raw, "SwitchStyle", switchStyleRawSym_, switchStyleRawStates_);
        loadRawHotkey(raw, "SkipAutoStyle", skipAutoStyleRawSym_, skipAutoStyleRawStates_);
        loadRawHotkey(raw, "OpenApp", openAppRawSym_, openAppRawStates_);
        stylePackHotkeys_.clear();
        if (auto *countValue = raw.valueByPath("StylePackHotkeyCount")) {
            const auto count = std::min<size_t>(
                openless_hotkeys::parseRaw(*countValue), 128);
            for (size_t index = 0; index < count; ++index) {
                const auto prefix = "StylePackHotkey" + std::to_string(index);
                auto *id = raw.valueByPath(prefix + "Id");
                auto *sym = raw.valueByPath(prefix + "Sym");
                auto *states = raw.valueByPath(prefix + "States");
                if (id && sym && states && !id->empty() && id->size() <= 256) {
                    stylePackHotkeys_.emplace_back(
                        *id, openless_hotkeys::parseRaw(*sym),
                        openless_hotkeys::parseRaw(*states));
                }
            }
        }
        rebuildTriggerKeys();
        if (openless_hotkeys::applyLegacyDictationKey(
                raw, triggerRawSym_, triggerRawStates_,
                [](const std::string &text, uint32_t &sym, uint32_t &states) {
                    Key key(text);
                    if (!key.isValid()) {
                        return false;
                    }
                    sym = static_cast<uint32_t>(key.sym());
                    states = static_cast<uint32_t>(key.states());
                    return true;
                })) {
            triggerKeyList_.clear();
        }
    }

    const Configuration *getConfig() const override {
        return &config_;
    }

    void setConfig(const RawConfig &rawConfig) override {
        releaseLatchedHotkeys();
        config_.load(rawConfig, true);
        updateConfigFile([&](RawConfig &raw) {
            config_.save(raw);
        });
        rebuildTriggerKeys();
    }

private:
    // The native-boundary contract fixture supplies real in-process IC handles
    // without synthesizing DBus signals or touching the user's input devices.
    friend struct OpenLessInputTargetContract;

    struct SelectionTarget {
        InputContext *inputContext;
        std::string source;
        std::string replacement;
        // Keep an owned value snapshot, not the live fcitx object: Ubuntu 22.04's
        // Fcitx 5.0.14 SurroundingText is neither copyable nor movable. Plain
        // values also keep the captured range unchanged as the client updates
        // its live context or Core transfers this ticket from QA to a preview.
        std::string surroundingText;
        // Fcitx cursor/anchor offsets count Unicode characters, not UTF-8 bytes;
        // preserve those units for both stale-range checks and undo placement.
        unsigned int cursor;
        unsigned int anchor;
        bool surroundingValid;
    };
    static bool sensitive(InputContext *ic) {
        return ic->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive);
    }

    static bool validInput(const std::string &text) {
        return text.size() <= 256 * 1024 && text.find('\0') == std::string::npos &&
               utf8::lengthValidated(text) != utf8::INVALID_LENGTH;
    }

    void retireTicket(const std::string &ticket) {
        if (!retiredDictationTickets_.insert(ticket).second) return;
        retiredDictationOrder_.push_back(ticket);
        if (retiredDictationOrder_.size() > 1024) {
            retiredDictationTickets_.erase(retiredDictationOrder_.front());
            retiredDictationOrder_.pop_front();
        }
    }

    void revokeTargets(InputContext *ic) {
        if (ic == savedIc_) savedIc_ = nullptr;
        if (ic == selectionIc_) selectionIc_ = nullptr;
        std::erase_if(selectionTargets_, [ic](const auto &item) {
            return item.second.inputContext == ic;
        });
        std::erase_if(dictationTargets_, [this, ic](const auto &item) {
            if (item.second.context != ic) return false;
            retireTicket(item.first);
            return true;
        });
    }

    DictationTarget *activeTarget(const std::string &ticket,
                                   TargetPurpose purpose = TargetPurpose::Dictation) {
        const auto found = dictationTargets_.find(ticket);
        if (found == dictationTargets_.end()) return nullptr;
        auto &target = found->second;
        if (target.purpose != purpose || sensitive(target.context)) return nullptr;
        if (purpose == TargetPurpose::Dictation &&
            (!target.context->hasFocus() || target.epoch != focusEpoch_)) return nullptr;
        return &target;
    }

    InputContext *prepareMaterial(const std::string &ticket, const std::string &text, Pending pending) {
        if (!validInput(text) || materialTargetStatus(ticket) != 1) return nullptr;
        auto &target = dictationTargets_.at(ticket);
        if (!target.expected) return nullptr;
        MaterialPosition next;
        if (!replaceMaterialPosition(*target.expected, text, next)) return nullptr;
        target.before = std::move(*target.expected);
        target.expected = std::move(next);
        target.pending = pending;
        return target.context;
    }

    static bool forwardShortcut(InputContext &ic, const Key &key) {
        ic.forwardKey(key, false);
        ic.forwardKey(key, true);
        return true;
    }

    static MaterialPosition materialPosition(InputContext *context) {
        const auto &s = context->surroundingText();
        if (s.text().size() > 256 * 1024) return {}; // Bounded local continuity proof; otherwise recover through clipboard.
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
        // X11 modifier keysyms.  CapsLock is included to match the desktop hook's
        // treatment of lock keys: pressing it alongside a trigger must not abort
        // dictation as if it were a printable companion key.
        return openless_hotkeys::isModifierSym(sym);
    }

    /// 诊断用：打印「修饰位与某个已注册热键一致、但键不同」的按键。
    /// Ctrl+Shift+; 过去正是因为前端把 level 折进 keysym（到达 ':' 而注册的是 ';'）
    /// 而永远匹配不上；这条日志让同类问题不必再靠猜。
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
            {"skip_auto_style", skipAutoStyleRawSym_, skipAutoStyleRawStates_},
            {"open_app", openAppRawSym_, openAppRawStates_},
        };
        for (const auto &[packId, packSym, packStates] : stylePackHotkeys_) {
            entries.push_back({"style_pack", packSym, packStates});
        }
        const auto now = std::chrono::steady_clock::now();
        // 近失只看「除 Shift 外的修饰位」是否一致，理由有两个：
        //   1. 屏蔽掉 CapsLock 之类的锁定位，否则开着 CapsLock 时这里会 continue
        //      掉每一条，近失日志永远不会打（就是这么丢的）；
        //   2. Shift 位可能被前端折进符号里（见 hotkey_match.h 的 `matches`）。
        // 再用「符号是同一物理键」把「用户按了别的键」滤掉（按 Ctrl+C 不会因为
        // 存在 Ctrl+Shift+S 绑定而刷日志）。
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
            // Info 而不是 Debug：fcitx5 默认级别是 Info，写 Debug 等于永远看不到
            // （这正是「按了没反应、日志里也什么都没有」的原因之一）。已限速 1 次/秒。
            FCITX_LOGC(openless, Info)
                << "hotkey near miss: " << entry.name
                << " registered sym=0x" << std::hex << entry.sym << std::dec
                << " states=0x" << std::hex << entry.states << std::dec
                << " but the key arrived as sym=0x" << std::hex << sym << std::dec
                << " states=0x" << std::hex << states;
            return;
        }
    }

    /// 逐键诊断开关：环境变量 OPENLESS_HOTKEY_TRACE=1，或建一个标记文件
    /// ~/.config/fcitx5/openless-hotkey-trace（改完 5 秒内生效，无需重启 fcitx5）。
    /// 打开后每次按键都会打一行 (sym, states)，用来回答「按这个键插件到底看到了什么」。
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

    static void consumeReleasedKey(KeyEvent &event, uint32_t sym) {
        if (openless_hotkeys::shouldConsume(sym)) {
            event.filterAndAccept();
        }
    }
    template <typename EmitFn>
    void releaseLatch(openless_hotkeys::PressLatch &latch, EmitFn &&emit) {
        if (latch.clear() && isRegistered()) {
            emit(latch.sym, latch.states, false);
        }
    }

    template <typename EmitFn>
    void triggerLatchedAction(openless_hotkeys::PressLatch &latch,
                                     uint32_t keyId,
                                     uint32_t sym,
                                     uint32_t states,
                                     bool repeat,
                                     KeyEvent &event,
                                     uint32_t consumeSym,
                                     EmitFn &&emit) {
        if (repeat) {
            consumeReleasedKey(event, consumeSym);
            return;
        }
        releaseLatch(latch, emit);
        latch.down(keyId, sym, states);
        emit(sym, states, true);
        consumeReleasedKey(event, consumeSym);
    }

    void releaseTranslationLatch() {
        // A synthetic release must not complete an independent Shift tap.
        if (physicalTranslation_.clear() && isRegistered()) {
            translationModifierEvent(0, 0, false);
        }
    }

    void interruptDictation() {
        if (physicalDictation_.clear() && isRegistered()) {
            if (!dictationTriggerCombined_) {
                dictationKeyCombined(0u, 0u, true);
            }
            dictationKeyEvent(
                physicalDictation_.sym, physicalDictation_.states, false);
        }
        dictationTriggerHeld_ = false;
        dictationTriggerCombined_ = false;
    }

    void releaseLatchedHotkeys() {
        interruptDictation();
        releaseTranslationLatch();
        releaseLatch(physicalQa_, [this](uint32_t s, uint32_t st, bool p) {
            qaShortcutEvent(s, st, p);
        });
        releaseLatch(physicalQuickNote_, [this](uint32_t s, uint32_t st, bool p) {
            quickNoteEvent(s, st, p);
        });
        releaseLatch(physicalSelectionPolish_, [this](uint32_t s, uint32_t st, bool p) {
            selectionPolishEvent(s, st, p);
        });
        releaseLatch(physicalOpenApp_, [this](uint32_t s, uint32_t st, bool p) {
            openAppEvent(s, st, p);
        });
        releaseLatch(physicalStylePack_, [this](uint32_t s, uint32_t st, bool p) {
            stylePackHotkeyEvent(s, st, p);
        });
        physicalSwitchStyle_.clear();
        physicalSkipAutoStyle_.clear();
        physicalEnterFinish_.clear();
        switchStyleCombined_ = false;
        skipAutoStyleCombined_ = false;
    }

    template <typename MutateFn>
    void updateConfigFile(MutateFn &&mutate) {
        openless_hotkeys::updateConfig<RawConfig>(
            [this](RawConfig &raw) { readAsIni(raw, configFile()); },
            [this](RawConfig &raw) { safeSaveAsIni(raw, configFile()); },
            std::forward<MutateFn>(mutate));
    }

    void rebuildTriggerKeys() {
        triggerKeyList_ = config_.triggerKey.value();
    }

    void persistRawHotkey(const std::string &name, uint32_t sym,
                          uint32_t states) {
        updateConfigFile([&](RawConfig &raw) {
            raw.setValueByPath(name + "RawSym", std::to_string(sym));
            raw.setValueByPath(name + "RawStates", std::to_string(states));
        });
    }

    static void loadRawHotkey(RawConfig &raw, const std::string &name,
                              uint32_t &sym, uint32_t &states) {
        auto *symValue = raw.valueByPath(name + "RawSym");
        auto *statesValue = raw.valueByPath(name + "RawStates");
        sym = symValue ? openless_hotkeys::parseRaw(*symValue) : 0;
        states = statesValue ? openless_hotkeys::parseRaw(*statesValue) : 0;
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
    uint32_t skipAutoStyleRawSym_;
    uint32_t skipAutoStyleRawStates_;
    bool switchStyleCombined_ = false;
    bool skipAutoStyleCombined_ = false;
    uint32_t openAppRawSym_;
    uint32_t openAppRawStates_;
    std::vector<std::tuple<std::string, uint32_t, uint32_t>> stylePackHotkeys_;
    std::unique_ptr<dbus::ServiceWatcher> captureWatcher_;
    std::unique_ptr<dbus::ServiceWatcherEntry> captureWatch_;
    std::string captureOwner_;
    openless_hotkeys::CaptureKeys captureKeys_;
    openless_hotkeys::PressLatch physicalDictation_, physicalTranslation_,
        physicalSwitchStyle_, physicalSkipAutoStyle_, physicalQa_,
        physicalQuickNote_, physicalSelectionPolish_, physicalOpenApp_,
        physicalStylePack_, physicalEnterFinish_;
    bool recordingEnterFinish_ = false;
    uint64_t focusEpoch_ = 0;
    bool dictationTriggerHeld_;
    bool dictationTriggerCombined_;
    /// 近似未命中诊断日志的限速时间戳（见 logHotkeyNearMiss）。
    std::chrono::steady_clock::time_point lastNearMissLog_{};
    // Capture the hotkey context on the Fcitx main loop. A ticket loses
    // authority on a focus change or InputContextDestroyed.
    InputContext *savedIc_;
    /// QA/Selection 快捷键按下时的原输入上下文。该指针只能由 fcitx5 主事件循环
    /// 访问，并在 InputContextDestroyed 中与所有关联 ticket 一起失效。
    InputContext *selectionIc_;
    /// 读一次合成器上的当前 PRIMARY 选区（见 primary_selection.h）。契约用例通过
    /// OpenLessInputTargetContract::setPrimaryReader 注入固定结果，因此测试不依赖
    /// 真实合成器或剪贴板内容。
    std::function<openless_selection::PrimarySelectionSnapshot()>
        primarySelectionReader_;
    /// Core session UUID -> Host 原生目标。map 只保存 effect 所需的句柄和回滚文本；
    /// Preview/Apply/Completed/Cancelled 状态仍由 Core 独占。
    std::unordered_map<std::string, SelectionTarget> selectionTargets_;
    std::unordered_map<std::string, DictationTarget> dictationTargets_;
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

} // namespace fcitx

FCITX_ADDON_FACTORY(fcitx::OpenLessFactory);
