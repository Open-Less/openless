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
 *    GetSurroundingText() -> s           — 焦点输入上下文的光标上下文：
 *                                          text=应用自报的全文，cursor/anchor=字符偏移，
 *                                          valid=应用是否支持 surrounding text，
 *                                          program=应用程序名（用于敏感应用门禁）。
 *                                          Linux 的光标上下文与自动学词都以它为准，
 *                                          不支持 surrounding text 的应用返回 valid=0。
 *                                          编码：`valid\x1fprogram\x1fcursor\x1fanchor\x1ftext`
 *                                          （偏移是字符数，text 在最后一段，可含任意字符）。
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
          lessComputerRawSym_(0),
          lessComputerRawStates_(0),
          lessComputerPanelRawSym_(0),
          lessComputerPanelRawStates_(0),
          lessComputerQuickRawSym_(0),
          lessComputerQuickRawStates_(0),
          hasCustomDictationKey_(false),
          dictationTriggerHeld_(false),
          dictationTriggerCombined_(false),
          savedIc_(nullptr),
          selectionIc_(nullptr),
          primarySelectionReader_(openless_selection::readPrimarySelection),
          selectionCacheReader_([this]() { return readPrimaryWithProbeFallback(); }) {

        // 1. 读取配置
        reloadConfig();

        // 2. 注册 DBus 接口
        auto *dbusMod = instance_->addonManager().addon("dbus", true);
        if (dbusMod) {
            auto *bus = dbusMod->call<IDBusModule::bus>();
            if (bus) {
                captureWatcher_ = std::make_unique<dbus::ServiceWatcher>(*bus);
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

        // 3. 快捷键事件监听。
        // PreInputMethod 在引擎 InputMethod 阶段之前运行，
        // filterAndAccept() 设 filtered+accepted → 引擎跳过 commit → 字符不泄漏。
        eventHandlers_.push_back(
            instance_->watchEvent(
                EventType::InputContextKeyEvent,
                EventWatcherPhase::PreInputMethod,
                [this](Event &event) {
                    auto &keyEvent = static_cast<KeyEvent &>(event);
                    const auto keyId = keyEvent.origKey().code() ? static_cast<uint32_t>(keyEvent.origKey().code())
                        : 0x80000000u | static_cast<uint32_t>(keyEvent.origKey().sym());
                    const bool repeat = !openless_hotkeys::shouldNotifyAction(true, static_cast<uint32_t>(keyEvent.origKey().states()));
                    if (captureKeys_.passThrough(!captureOwner_.empty(), keyId, keyEvent.isRelease(), repeat)) return;
                    if (!keyEvent.isRelease()) {
                        savedIc_ = keyEvent.inputContext();
                    }
                    auto sym = static_cast<uint32_t>(keyEvent.key().sym());
                    // 只保留 ctrl/alt/shift/super（与 fcitx 的 Key::normalize() 一致）。
                    // CapsLock 开着时每个事件都会多带 0x02，下面那些直接比较 states 的
                    // 分支（自定义组合键 / triggerKeyList_ / 合并键）会全部失效。
                    auto states = static_cast<uint32_t>(keyEvent.key().states()) &
                                  openless_hotkeys::kModifierMask;
                    bool isPress = !keyEvent.isRelease();
                    if (!isPress && physicalDictation_.release(keyId)) {
                        dictationTriggerHeld_ = dictationTriggerCombined_ = false;
                        dictationKeyEvent(physicalDictation_.sym, physicalDictation_.states, false);
                        consumeReleasedKey(keyEvent, physicalDictation_.sym);
                        return;
                    }
                    if (!isPress && physicalTranslation_.release(keyId)) {
                        translationModifierEvent(physicalTranslation_.sym, physicalTranslation_.states, false);
                    }
                    if (isPress) {
                        if (switchStyleHeld_ && sym != switchStyleRawSym_) switchStyleCombined_ = true;
                        if (skipAutoStyleHeld_ && sym != skipAutoStyleRawSym_) skipAutoStyleCombined_ = true;
                        if (lessComputerHeld_ && sym != lessComputerRawSym_ && !lessComputerCombined_) {
                            lessComputerCombined_ = true;
                            lessComputerCombinedEvent(sym, states, true);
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


                    // 自定义组合键：Alt 状态下字母 sym 可能大写（A vs a），归一化比较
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
                        if (isPress) physicalDictation_.down(keyId, static_cast<uint32_t>(customDictationKey_.sym()), static_cast<uint32_t>(customDictationKey_.states()));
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
                        // 修复崩溃: raw 路径(SetHotkeyRaw)匹配时若 triggerRawStates_==0,
                        // 原代码会无条件取 triggerKeyList_[0];而 raw 模式常伴随空 KeyList
                        // (见 openless.conf: TriggerKey= 为空), 对空 vector 取下标 [0]
                        // 是未定义行为, 直接导致 fcitx5 段错误 (Key::states 读野指针)。
                        // 修正: 只有 KeyList 路径匹配时才访问列表, raw 路径直接用 raw 值。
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
                        if (isPress) physicalDictation_.down(keyId, dsym, dstates);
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
                        if (openless_hotkeys::shouldNotifyAction(isPress,
                                static_cast<uint32_t>(keyEvent.origKey().states()))) {
                            selectionPolishEvent(selectionPolishRawSym_, selectionPolishRawStates_, isPress);
                        }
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
                        if (isPress) physicalTranslation_.down(keyId,sym,states);
                        translationModifierEvent(sym, states, isPress);
                    }
                    if (switchStyleRawSym_ != 0 &&
                        hit(switchStyleRawSym_, switchStyleRawStates_)) {
                        const bool repeat = !openless_hotkeys::shouldNotifyAction(isPress, static_cast<uint32_t>(keyEvent.origKey().states())) && isPress;
                        if (isModifierKeySym(switchStyleRawSym_) && switchStyleRawStates_ == 0) {
                            if (isPress && !repeat) { switchStyleHeld_ = true; switchStyleCombined_ = false; }
                            if (!isPress) {
                                if (switchStyleHeld_ && !switchStyleCombined_) switchStyleEvent(sym, states, true);
                                switchStyleHeld_ = false;
                            }
                        } else if (isPress && !repeat) switchStyleEvent(sym, states, true);
                        consume(switchStyleRawSym_);
                        return;
                    }
                    if (skipAutoStyleRawSym_ != 0 && hit(skipAutoStyleRawSym_, skipAutoStyleRawStates_)) {
                        const bool repeat = !openless_hotkeys::shouldNotifyAction(isPress, static_cast<uint32_t>(keyEvent.origKey().states())) && isPress;
                        if (isModifierKeySym(skipAutoStyleRawSym_) && skipAutoStyleRawStates_ == 0) {
                            if (isPress && !repeat) { skipAutoStyleHeld_ = true; skipAutoStyleCombined_ = false; }
                            if (!isPress) {
                                if (skipAutoStyleHeld_ && !skipAutoStyleCombined_) skipAutoStyleEvent(sym, states, true);
                                skipAutoStyleHeld_ = false;
                            }
                        } else if (isPress && !repeat) skipAutoStyleEvent(sym, states, true);
                        consume(skipAutoStyleRawSym_);
                        return;
                    }
                    if (openAppRawSym_ != 0 &&
                        hit(openAppRawSym_, openAppRawStates_)) {
                        openAppEvent(sym, states, isPress);
                        consume(openAppRawSym_);
                        return;
                    }
                    if (lessComputerRawSym_ != 0 &&
                        hit(lessComputerRawSym_, lessComputerRawStates_)) {
                        const bool repeat = !openless_hotkeys::shouldNotifyAction(isPress, static_cast<uint32_t>(keyEvent.origKey().states())) && isPress;
                        if (isModifierKeySym(lessComputerRawSym_) && lessComputerRawStates_ == 0) {
                            if (isPress && !repeat) { lessComputerHeld_ = true; lessComputerCombined_ = false; }
                            if (!isPress) { lessComputerHeld_ = false; lessComputerEvent(sym, states, false); }
                        } else if (!repeat) {
                            lessComputerHeld_ = isPress;
                            if (isPress) lessComputerCombined_ = false;
                            lessComputerEvent(sym, states, isPress);
                        }
                        consume(lessComputerRawSym_);
                        return;
                    }
                    if (lessComputerPanelRawSym_ != 0 &&
                        hit(lessComputerPanelRawSym_, lessComputerPanelRawStates_) && isPress) {
                        lessComputerPanelEvent(sym, states, true);
                        consume(lessComputerPanelRawSym_);
                        return;
                    }
                    if (lessComputerQuickRawSym_ != 0 &&
                        hit(lessComputerQuickRawSym_, lessComputerQuickRawStates_) && isPress &&
                        openless_hotkeys::shouldNotifyAction(true, static_cast<uint32_t>(keyEvent.origKey().states()))) {
                        lessComputerQuickEvent(sym, states, true);
                        consume(lessComputerQuickRawSym_);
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

        for (auto type : {EventType::InputContextReset, EventType::InputContextCapabilityAboutToChange}) {
            eventHandlers_.push_back(instance_->watchEvent(type, EventWatcherPhase::PreInputMethod,
                [this](Event &event) {
                    auto *ic = static_cast<InputContextEvent &>(event).inputContext();
                    if (event.type() == EventType::InputContextCapabilityAboutToChange &&
                        static_cast<CapabilityEvent &>(event).newFlags().testAny(followBlockedFlags())) {
                        for (const auto &[ticket, target] : dictationTargets_) {
                            if (target == ic) followEligible_.erase(ticket);
                        }
                    }
                    if (!previewIc_) return;
                    const auto source = dictationTargets_.find(previewTicket_);
                    if (ic == previewIc_ || (source != dictationTargets_.end() && source->second == ic)) clearPreview();
                }));
        }
        eventHandlers_.push_back(instance_->watchEvent(EventType::InputContextSurroundingTextUpdated,
            EventWatcherPhase::PreInputMethod, [this](Event &event) {
                if (!previewIc_ || static_cast<InputContextEvent &>(event).inputContext() != previewIc_) return;
                if (!previewPositionMatches(previewTicket_, previewIc_, previewOriginal_)) clearPreview();
            }));
        eventHandlers_.push_back(instance_->watchEvent(EventType::InputContextFocusIn,
            EventWatcherPhase::PreInputMethod, [this](Event &event) {
                auto *gained = static_cast<InputContextEvent &>(event).inputContext();
                // A reused native context can now represent a different field with
                // identical surrounding text. A later blur must not revive the ticket.
                for (const auto &[ticket, target] : dictationTargets_) {
                    if (target == gained) dictationFocus_.at(ticket).refocused = true;
                }
                if (previewIc_ && gained != previewIc_) clearPreview();
            }));
        eventHandlers_.push_back(instance_->watchEvent(EventType::InputContextFocusOut,
            EventWatcherPhase::PreInputMethod, [this](Event &event) {
                auto *lost = static_cast<InputContextEvent &>(event).inputContext();
                onDictationFocusOut(lost);
                if (lost == previewIc_) clearPreview();
                if (physicalDictation_.held) {
                    // Focus changes can lose the key-up, but are not a second key.
                    // Combined would cancel an already started dictation.
                    dictationKeyEvent(physicalDictation_.sym,physicalDictation_.states,false);
                }
                if (physicalTranslation_.held) translationModifierEvent(physicalTranslation_.sym,physicalTranslation_.states,false);
                if (lessComputerHeld_ && lessComputerRawSym_ != 0) {
                    lessComputerEvent(lessComputerRawSym_, lessComputerRawStates_, false);
                }
                resetDictationTriggerState();
                switchStyleHeld_ = skipAutoStyleHeld_ = false;
                lessComputerHeld_ = lessComputerCombined_ = false;
            }));
        // 4. 监听 InputContext 销毁事件，自动清空 savedIc_ 避免野指针
        eventHandlers_.push_back(
            instance_->watchEvent(
                EventType::InputContextDestroyed,
                EventWatcherPhase::Default,
                [this](Event &event) {
                    auto &icEvent = static_cast<InputContextEvent &>(event);
                    if (icEvent.inputContext() == previewIc_) {
                        clearPreview(false); // never call into a dying frontend
                    } else if (previewIc_) {
                        const auto source = dictationTargets_.find(previewTicket_);
                        if (source != dictationTargets_.end() && source->second == icEvent.inputContext()) clearPreview();
                    }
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
                            // Qt and browser clients can recreate an IC between capture and
                            // final delivery. Keep no pointer, program or surrounding text.
                            if (followEligible_.erase(it->first) && !materialTargets_.count(it->first) &&
                                !it->second->capabilityFlags().testAny(followBlockedFlags()) &&
                                detachedLocal_.size() < 256) {
                                detachedLocal_[it->first] = std::chrono::steady_clock::now() + std::chrono::minutes(5);
                            }
                            dictationFocus_.erase(it->first);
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

    ~OpenLess() override { clearPreview(); }

    // Let the focused shortcut editor receive the physical events unchanged.
    // Unique-name lifetime, not a sticky global boolean, handles a crashed UI backend.
    void beginShortcutCapture() {
        captureOwner_ = currentMessage()->sender();
        dictationTriggerHeld_ = switchStyleHeld_ = skipAutoStyleHeld_ = false;
        lessComputerHeld_ = lessComputerCombined_ = false;
        captureWatch_ = captureWatcher_->watchService(captureOwner_,
            [this](const std::string &name, const std::string &, const std::string &owner) {
                if (name == captureOwner_ && owner.empty()) captureOwner_.clear();
            });
    }

    // ---- DBus 方法 ----
    // 返回 bool，让调用方区分“无焦点输入上下文”的安全失败和实际提交成功。

    bool commitText(const std::string &text) {
        // Never write into password or sensitive input contexts, even through
        // the legacy non-ticket API.
        if (savedIc_ && savedIc_->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)) {
            return false;
        }
        // 优先使用快捷键按下时保存的输入上下文（savedIc_），
        // 此时用户在目标 app 中，此后胶囊窗口抢焦点不影响提交。
        // 若 savedIc_ 为空则兜底用 foreachFocused。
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
            // A DBus call must not bring down the fcitx5 host when the target
            // application has no focused input context (for example during
            // startup or in a headless session).  The Rust adapter observes
            // the successful method return and can use its own capability or
            // clipboard fallback policy; fcitx5 remains alive either way.
            return false;
        }
        if (ic->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)) {
            return false;
        }
        ic->commitString(text);
        FCITX_LOGC(openless, Debug)
            << "CommitText: success bytes=" << text.size();
        return true;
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
        // 只走输入法：直接问 fcitx5 的 clipboard addon 要 PRIMARY —— 和“读剪贴板”
        // 完全同一条路径（`IClipboard::primary(ic)`），并且把**当前输入上下文**
        // 传进去，让它按该客户端的 data-device 取，而不是我们自己去合成器开
        // ext-data-control（KWin 特有）、也不是读 addon 的字符串缓存。
        //
        // 之前的实现有三条来源（合成器探针 / 缓存 / 应用自报的 surrounding），
        // 互相抢答，出现「拿到的是上一次的选区」这种不准确的情况。现在只留一条。
        // 契约用例通过 `setSelectionCacheReader` 注入固定值，替代 clipboard addon；
        // 运行时没有注入，就走 addon 的 PRIMARY 读取。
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

    bool captureDictationTarget(const std::string &ticket) {
        return captureDictationContext(ticket, savedIc_);
    }

    static CapabilityFlags followBlockedFlags() {
        return CapabilityFlags(CapabilityFlag::PasswordOrSensitive) | CapabilityFlag::Disable | CapabilityFlag::Terminal;
    }

    bool captureDictationContext(const std::string &ticket, InputContext *ic) {
        const auto now = std::chrono::steady_clock::now();
        for (auto it = detachedLocal_.begin(); it != detachedLocal_.end();) {
            if (it->second <= now) it = detachedLocal_.erase(it);
            else ++it;
        }
        if (ticket.empty() || !ic || retiredDictationTickets_.count(ticket) || detachedLocal_.count(ticket) ||
            dictationTargets_.size() >= 256 ||
            ic->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)) {
            return false;
        }
        // A session keeps its own native target even when later key events
        // update savedIc_. Only local final delivery may use a detached ticket.
        if (!dictationTargets_.emplace(ticket, ic).second) return false;
        if (!ic->capabilityFlags().testAny(followBlockedFlags()) && ordinaryProgram(ic->program())) {
            followEligible_.insert(ticket);
        }
        dictationInitial_[ticket] = materialPosition(ic);
        const bool focused = ic == focusedInputContext();
        dictationFocus_[ticket] = {focused, focused && withoutSurrounding(ic)};
        return true;
    }

    bool captureFocusedDictationTarget(const std::string &ticket) {
        return captureDictationContext(ticket, focusedInputContext());
    }

    InputContext *focusedInputContext() {
        // Don't report the last hotkey context as the current app. A passive
        // query also works if no OpenLess hotkey has been used in this session.
        InputContext *result = nullptr;
        instance_->inputContextManager().foreachFocused([&](InputContext *ic) {
            if (result) { result = nullptr; return false; } // Multiple seats/contexts.
            result = ic;
            return true;
        });
        if (result && result->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)) {
            return nullptr;
        }
        return result;
    }

    std::string focusedInputProgram() {
        auto *ic = focusedInputContext();
        return ic ? ic->program() : std::string();
    }

    std::string dictationTargetProgram(const std::string &ticket) {
        const auto found = dictationTargets_.find(ticket);
        return found == dictationTargets_.end() ? std::string() : found->second->program();
    }

    std::string dictationTargetSurrounding(const std::string &ticket) {
        const auto found = dictationTargets_.find(ticket);
        return surroundingTextFor(found == dictationTargets_.end() ? nullptr : found->second);
    }

    // One focused inline composition, never a committed partial. Fcitx uses
    // toStringForCommit on focus loss; DontCommit also protects event ordering
    // where the frontend handles focus loss before our watcher runs.
    static TextFormatFlags previewFormat() {
        return TextFormatFlags(TextFormatFlag::DontCommit) | TextFormatFlag::Underline;
    }
    bool ownsPreview(InputContext *ic) const {
        if (!ic || ic != previewIc_) return false;
        const auto &shown = ic->inputPanel().clientPreedit();
        return shown.size() == 1 && shown.stringAt(0) == previewText_ &&
            shown.formatAt(0) == previewFormat() && shown.cursor() == static_cast<int>(previewText_.size());
    }
    void clearPreview(bool notify = true) {
        auto *ic = previewIc_;
        const bool ours = ownsPreview(ic);
        previewIc_ = nullptr;
        previewOriginal_ = false;
        previewTicket_.clear();
        previewText_.clear();
        if (ours) {
            ic->inputPanel().setClientPreedit(Text{});
            if (notify) ic->updatePreedit();
        }
    }
    static bool composing(InputContext *ic) {
        const auto &panel = ic->inputPanel();
        return !panel.preedit().empty() || panel.candidateList() ||
            !panel.auxUp().empty() || !panel.auxDown().empty();
    }
    void onDictationFocusOut(InputContext *lost) {
        // Independent focus groups can overlap. Keep continuity only for an
        // unaffected editor with the exact captured caret; never restore it.
        for (auto &[ticket, focus] : dictationFocus_) {
            if (!focus.continuous) continue;
            auto *source = dictationTargets_.at(ticket);
            if (source == lost || !source->hasFocus() || !followEligible_.count(ticket) ||
                source->capabilityFlags().testAny(followBlockedFlags())) {
                focus.continuous = false;
                continue;
            }
            const auto &before = dictationInitial_.at(ticket);
            const auto &now = source->surroundingText();
            focus.continuous = before.valid && before.cursor == before.anchor && now.isValid() &&
                now.cursor() == before.cursor && now.anchor() == before.anchor && now.text() == before.text;
        }
    }
    bool originalFocus(const std::string &ticket) {
        const auto source = dictationTargets_.find(ticket);
        const auto focus = dictationFocus_.find(ticket);
        return source != dictationTargets_.end() && focus != dictationFocus_.end() &&
            focus->second.continuous && source->second == focusedInputContext();
    }
    // A client without surrounding-text support can still display DontCommit
    // preedit. A lost, oversized or advertised-but-missing snapshot is different.
    static bool withoutSurrounding(InputContext *ic) {
        const auto &s = ic->surroundingText();
        return !ic->capabilityFlags().testAny(CapabilityFlag::SurroundingText) &&
            !s.isValid() && s.text().empty() && !s.cursor() && !s.anchor();
    }
    bool previewWithoutSurrounding(const std::string &ticket, InputContext *ic) {
        return followEligible_.count(ticket) && originalFocus(ticket) &&
            dictationFocus_.at(ticket).startedWithoutSurrounding && withoutSurrounding(ic);
    }
    bool previewPositionMatches(const std::string &ticket, InputContext *ic, bool original) {
        const auto &s = ic->surroundingText();
        if (s.cursor() != s.anchor()) return false;
        if (!s.isValid()) return previewWithoutSurrounding(ticket, ic);
        if (!original) return true;
        const auto &initial = dictationInitial_.at(ticket);
        return initial.valid && initial.cursor == s.cursor() && initial.anchor == s.anchor() &&
            initial.text == s.text();
    }
    bool updateOriginalDictationPreedit(const std::string &ticket, const std::string &text) {
        if (!text.empty() && !originalFocus(ticket)) {
            if (previewTicket_ == ticket) clearPreview();
            return false;
        }
        return updateDictationPreeditImpl(ticket, text, true);
    }
    bool updateDictationPreedit(const std::string &ticket, const std::string &text) {
        return updateDictationPreeditImpl(ticket, text, false);
    }
    bool updateDictationPreeditImpl(const std::string &ticket, const std::string &text, bool original) {
        const auto source = dictationTargets_.find(ticket);
        if (source == dictationTargets_.end() || materialTargets_.count(ticket)) return false;
        if (text.empty()) {
            if (previewTicket_ == ticket) clearPreview();
            return true;
        }
        if (previewIc_ && previewTicket_ != ticket) return false;
        auto *ic = focusedInputContext();
        const auto blocked = followBlockedFlags();
        // Generic preedit can resume in the same IC with a snapshot. It may
        // neither follow focus to another window nor revive a snapshotless draft.
        if (!ic || source->second != ic ||
            (!dictationInitial_.at(ticket).valid && !dictationFocus_.at(ticket).continuous) ||
            ic->capabilityFlags().testAny(blocked) || !ic->capabilityFlags().testAny(CapabilityFlag::Preedit) ||
            !ordinaryProgram(ic->program()) ||
            (previewIc_ && previewIc_ != ic) || composing(ic) ||
            (!ic->inputPanel().clientPreedit().empty() && !ownsPreview(ic)) ||
            text.size() > 256 * 1024 || text.find('\0') != std::string::npos ||
            utf8::lengthValidated(text) == utf8::INVALID_LENGTH) {
            clearPreview();
            return false;
        }
        MaterialPosition checked;
        if (!previewPositionMatches(ticket, ic, original) ||
            (ic->surroundingText().isValid() && !replaceMaterialPosition(materialPosition(ic), "", checked))) {
            clearPreview();
            return false;
        }
        Text shown(text, previewFormat());
        shown.setCursor(static_cast<int>(text.size()));
        previewIc_ = ic;
        previewOriginal_ = original;
        previewTicket_ = ticket;
        previewText_ = text;
        ic->inputPanel().setClientPreedit(shown);
        ic->updatePreedit();
        return true;
    }

    // Only local, final plain dictation may follow focus. Resolve and dispatch
    // on the same Fcitx event turn: no second DBus commit or program-name race.
    bool commitLocalDictationTarget(const std::string &ticket, const std::string &text) {
        return commitFinalDictation(ticket, text, true);
    }
    bool commitOriginalDictationTarget(const std::string &ticket, const std::string &text) {
        return commitFinalDictation(ticket, text, false);
    }
    bool commitFinalDictation(const std::string &ticket, const std::string &text, bool follow) {
        if (previewTicket_ == ticket) clearPreview();
        const auto source = dictationTargets_.find(ticket);
        const auto initial = dictationInitial_.find(ticket);
        const auto focus = dictationFocus_.find(ticket);
        const auto reject = [](const char *reason) {
            FCITX_LOGC(openless, Warn) << "CommitLocalDictationTarget rejected: " << reason;
            return false;
        };
        if (materialTargets_.count(ticket)) return reject("material_ticket");
        if (!follow && !originalFocus(ticket)) return reject("original_focus_lost");
        auto *original = source == dictationTargets_.end() ? nullptr : source->second;
        if (!original) {
            const auto detached = detachedLocal_.find(ticket);
            if (detached == detachedLocal_.end()) return reject("target_missing");
            if (detached->second <= std::chrono::steady_clock::now()) return reject("target_expired");
        } else if (initial == dictationInitial_.end() || focus == dictationFocus_.end()) {
            return reject("snapshot_missing");
        }
        auto *current = focusedInputContext();
        if (!current) return reject("focus_unavailable_or_sensitive");
        if (composing(current) || !current->inputPanel().clientPreedit().empty()) return reject("composing");
        const auto blocked = CapabilityFlags(CapabilityFlag::PasswordOrSensitive) | CapabilityFlag::Disable;
        if ((original && original->capabilityFlags().testAny(blocked)) ||
            current->capabilityFlags().testAny(blocked)) return reject("blocked_context");
        const auto &s = current->surroundingText();
        const bool sameContext = original == current;
        const bool unchanged = sameContext && focus->second.continuous &&
            !initial->second.oversized && s.text().size() <= 256 * 1024 &&
            sameDictationPosition(initial->second, materialPosition(current));
        if (!unchanged) {
            // A large document has no retained text snapshot. Require the same
            // continuously focused context and captured caret in strict mode.
            if (!follow && (!initial->second.oversized || s.text().size() <= 256 * 1024 ||
                !s.isValid() || initial->second.cursor != s.cursor() || initial->second.anchor != s.anchor()))
                return reject("original_position_changed");
            if ((original && !followEligible_.count(ticket)) || !ordinaryProgram(current->program()) ||
                current->capabilityFlags().testAny(followBlockedFlags())) return reject("unsafe_follow");
            if (!s.isValid()) {
                // Only explicit local delivery may resume in the same IC without
                // a snapshot. Never infer a caret in a different IC.
                if (!sameContext || !focus->second.startedWithoutSurrounding || !withoutSurrounding(current))
                    return reject("caret_unavailable");
            } else {
                if (s.cursor() != s.anchor()) return reject("new_selection");
                // For plain insertion only, validate in place even when the
                // document is too large to retain as a replacement snapshot.
                const auto length = utf8::lengthValidated(s.text());
                if (length == utf8::INVALID_LENGTH || s.cursor() > length) return reject("invalid_caret");
            }
        }
        if (text.size() > 256 * 1024 || text.find('\0') != std::string::npos ||
            utf8::lengthValidated(text) == utf8::INVALID_LENGTH) return reject("invalid_payload");
        cancelDictationTarget(ticket); // consume before dispatch, including reentrant calls
        current->commitString(text);
        return true;
    }

    bool commitDictationTarget(const std::string &ticket, const std::string &text) {
        if (previewTicket_ == ticket) clearPreview();
        auto found = dictationTargets_.find(ticket);
        const auto captured = dictationInitial_.find(ticket);
        // Fixed reason codes only: never log a ticket, program, offset or payload.
        const auto reject = [](const char *reason) {
            FCITX_LOGC(openless, Warn) << "CommitDictationTarget rejected: " << reason;
            return false;
        };
        if (found == dictationTargets_.end()) return reject("target_missing");
        if (found->second->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive))
            return reject("sensitive");
        if (captured == dictationInitial_.end()) return reject("snapshot_missing");
        if (materialTargets_.count(ticket)) return reject("material_ticket");
        if (dictationFocus_.at(ticket).refocused) return reject("target_refocused");
        // Legacy background delivery requires a real snapshot. Two missing
        // snapshots prove nothing about a field after focus has changed.
        if (!captured->second.valid) return commitOriginalDictationTarget(ticket, text);
        const auto current = materialPosition(found->second);
        if (!sameMaterialPosition(captured->second, current)) {
            if (!current.valid) return reject("surrounding_lost");
            if (captured->second.text != current.text) return reject("surrounding_changed");
            return reject("range_changed");
        }
        if (text.size() > 256 * 1024) return reject("payload_too_large");
        if (text.find('\0') != std::string::npos) return reject("payload_nul");
        if (utf8::lengthValidated(text) == utf8::INVALID_LENGTH) return reject("payload_invalid_utf8");
        auto *ic = found->second;
        cancelDictationTarget(ticket); // consume before the frontend can reenter
        ic->commitString(text);
        return true;
    }

    // Standalone Ask keeps an invocation-bound target while its own composer
    // has focus. Unlike ordinary dictation, every write compares the complete
    // original surrounding range and consumes the ticket before dispatch.
    bool captureAskTarget(const std::string &ticket) {
        if (!captureFocusedDictationTarget(ticket)) return false;
        followEligible_.erase(ticket);
        const auto &position = dictationInitial_.at(ticket);
        MaterialPosition checked;
        if (!replaceMaterialPosition(position, "", checked)) {
            cancelDictationTarget(ticket);
            return false;
        }
        return true;
    }

    std::string askTargetSelection(const std::string &ticket) {
        const auto found = dictationInitial_.find(ticket);
        if (found == dictationInitial_.end()) return {};
        const auto &p = found->second;
        const auto first = utf8::nextNChar(p.text.begin(), std::min(p.cursor, p.anchor));
        const auto last = utf8::nextNChar(p.text.begin(), std::max(p.cursor, p.anchor));
        return std::string(first, last);
    }

    bool commitAskTarget(const std::string &ticket, const std::string &text, bool replace) {
        const auto target = dictationTargets_.find(ticket);
        const auto before = dictationInitial_.find(ticket);
        if (target == dictationTargets_.end() || before == dictationInitial_.end() || materialTargets_.count(ticket) ||
            target->second->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive) ||
            !sameMaterialPosition(before->second, materialPosition(target->second)) ||
            text.size() > 256 * 1024 || text.find('\0') != std::string::npos ||
            utf8::lengthValidated(text) == utf8::INVALID_LENGTH) return false;
        const bool selected = before->second.cursor != before->second.anchor;
        // CommitString replaces a native selection. Never turn an Insert into
        // an accidental destructive replacement of an incidental selection.
        if (replace != selected) return false;
        MaterialPosition expected;
        if (!replaceMaterialPosition(before->second, text, expected)) return false;
        auto *ic = target->second;
        // Keep only a receipt, never another write permit. A true method reply
        // acknowledges dispatch; the host must also observe the postimage.
        materialTargets_[ticket] = {expected, before->second, 1};
        ic->commitString(text);
        return true;
    }

    int32_t askTargetStatus(const std::string &ticket) {
        const auto target = dictationTargets_.find(ticket);
        const auto receipt = materialTargets_.find(ticket);
        if (target == dictationTargets_.end() || receipt == materialTargets_.end() ||
            target->second->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)) return -1;
        const auto current = materialPosition(target->second);
        if (sameMaterialPosition(current, receipt->second.expected)) return 1;
        return sameMaterialPosition(current, receipt->second.before) ? 0 : -1;
    }

    bool cancelDictationTarget(const std::string &ticket) {
        if (previewTicket_ == ticket) clearPreview();
        if (retiredDictationTickets_.insert(ticket).second) {
            retiredDictationOrder_.push_back(ticket);
            while (retiredDictationOrder_.size() > 1024) { retiredDictationTickets_.erase(retiredDictationOrder_.front()); retiredDictationOrder_.pop_front(); }
        }
        dictationFocus_.erase(ticket);
        dictationInitial_.erase(ticket);
        materialTargets_.erase(ticket);
        followEligible_.erase(ticket);
        const bool detached = detachedLocal_.erase(ticket) > 0;
        return dictationTargets_.erase(ticket) > 0 || detached;
    }

    bool beginMaterialDelivery(const std::string &ticket) {
        if (previewTicket_ == ticket) clearPreview();
        const auto target = dictationTargets_.find(ticket);
        const auto captured = dictationInitial_.find(ticket);
        if (target == dictationTargets_.end() || captured == dictationInitial_.end() ||
            !sameMaterialPosition(captured->second, materialPosition(target->second))) return false;
        materialTargets_[ticket] = {captured->second, captured->second, 0};
        return true;
    }

    // 1 = verified expected range, 0 = prior state awaiting a text receipt,
    // -1 = invalid/changed. Merely reusing the same InputContext is insufficient.
    int32_t materialTargetStatus(const std::string &ticket) {
        const auto target = dictationTargets_.find(ticket);
        const auto found = materialTargets_.find(ticket);
        if (target == dictationTargets_.end() || found == materialTargets_.end()) return -1;
        auto &state = found->second;
        const auto current = materialPosition(target->second);
        if (sameMaterialPosition(state.expected, current)) { state.pending = 0; return 1; }
        if (state.pending == 1 && sameMaterialPosition(state.before, current)) return 0;
        if (state.pending == 2 && sameMaterialPosition(state.before, current)) {
            // The image may have been ignored. This preserves the verified
            // range, without claiming that image content was consumed.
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
        // Forward only to the exact captured InputContext. This acknowledges
        // dispatch; the host always appends a path because consumption is unknown.
        const Key paste(FcitxKey_v, KeyState::Ctrl);
        found->second->forwardKey(paste, false);
        found->second->forwardKey(paste, true);
        return true;
    }

    bool applySelectionTarget(const std::string &ticket,
                              const std::string &source,
                              const std::string &replacement) {
        // The ticket is the Core session generation. Never fall back to the
        // current focus here: a preview may have focused the OpenLess window,
        // and writing there would corrupt a different application.
        auto found = selectionTargets_.find(ticket);
        if (found == selectionTargets_.end() || source != found->second.source ||
            replacement.empty()) {
            return false;
        }
        auto *ic = found->second.inputContext;
        if (!ic) {
            // 没有输入上下文（选区来自 PRIMARY）：只读预览，替换必须安全失败。
            return false;
        }
        const auto &surrounding = ic->surroundingText();
        const auto &captured = found->second;
        // PRIMARY can outlive the selection, and the same selected string may
        // occur at several offsets. Only the original IC's complete surrounding
        // snapshot proves that this exact range is still the intended target.
        // Without surrounding-text support, preview/read remains possible but
        // destructive replacement must fail safely.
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

    bool applyFocusedSelectionTarget(const std::string &ticket,
                                     const std::string &source,
                                     const std::string &replacement) {
        const auto found = selectionTargets_.find(ticket);
        if (found == selectionTargets_.end() || !found->second.inputContext ||
            !found->second.inputContext->hasFocus() ||
            found->second.inputContext->capabilityFlags().testAny(fcitx::CapabilityFlag::PasswordOrSensitive)) {
            return false;
        }
        return applySelectionTarget(ticket, source, replacement);
    }

    bool revertSelectionTarget(const std::string &ticket) {
        auto found = selectionTargets_.find(ticket);
        if (found == selectionTargets_.end() || found->second.replacement.empty()) {
            return false;
        }
        auto *ic = found->second.inputContext;
        if (!ic) {
            // 没有输入上下文时谈不上「撤销替换」。
            return false;
        }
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
        // 切换预设修饰键时清空自定义组合键，避免双发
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
        // KeyList 路径激活时清空 raw 路径，避免优先级冲突
        triggerRawSym_ = 0;
        triggerRawStates_ = 0;
        safeSaveAsIni(config_, configFile());
        // 同时清除磁盘上残留的 TriggerRawSym/TriggerRawStates（旧 raw 模式的持久化值），
        // 防止下次 fcitx5 重启 reloadConfig 重新加载旧 raw 热键覆盖新配置。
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
        // 切换预设修饰键时清空自定义组合键，避免双发
        hasCustomDictationKey_ = false;
        resetDictationTriggerState();
        triggerRawSym_ = sym;
        triggerRawStates_ = states;
        // 同时尝试维护 KeyList（如果 sym 可转为有效 key）
        Key key(static_cast<KeySym>(sym),
                static_cast<KeyStates>(states));
        if (key.isValid()) {
            KeyList keys = {key};
            config_.triggerKey.setValue(keys);
        } else {
            // 修饰键无法用 KeyList 表达，清空 KeyList 避免误匹配
            config_.triggerKey.setValue(KeyList{});
        }
        // 合并写入 config 和 raw sym/states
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
        // 有自定义键时清空已有 raw+keylist 路径，避免双发
        triggerRawSym_ = 0;
        triggerRawStates_ = 0;
        config_.triggerKey.setValue(KeyList{});
        // 同时持久化清空 TriggerRawSym/TriggerRawStates，防止 fcitx5 重启后从 INI 加载旧值
        {
            RawConfig raw;
            readAsIni(raw, configFile());
            config_.save(raw);
            raw.setValueByPath("TriggerRawSym", "0");
            raw.setValueByPath("TriggerRawStates", "0");
            // Persist the actual custom binding, not only removal of the old
            // raw binding, so an independent fcitx5 restart retains the key.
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

    void setSkipAutoStyleHotkeyRaw(uint32_t sym, uint32_t states) {
        skipAutoStyleRawSym_ = sym;
        skipAutoStyleRawStates_ = states;
        persistRawHotkey("SkipAutoStyle", sym, states);
    }

    void setOpenAppHotkeyRaw(uint32_t sym, uint32_t states) {
        openAppRawSym_ = sym;
        openAppRawStates_ = states;
        persistRawHotkey("OpenApp", sym, states);
    }

    void setLessComputerHotkeyRaw(uint32_t sym, uint32_t states) {
        lessComputerRawSym_ = sym;
        lessComputerRawStates_ = states;
        persistRawHotkey("LessComputer", sym, states);
    }

    void setLessComputerPanelHotkeyRaw(uint32_t sym, uint32_t states) {
        lessComputerPanelRawSym_ = sym;
        lessComputerPanelRawStates_ = states;
        persistRawHotkey("LessComputerPanel", sym, states);
    }

    void setLessComputerQuickHotkeyRaw(uint32_t sym, uint32_t states) {
        lessComputerQuickRawSym_ = sym;
        lessComputerQuickRawStates_ = states;
        persistRawHotkey("LessComputerQuick", sym, states);
    }

    void setStylePackHotkeys(
        const std::vector<dbus::DBusStruct<std::string, uint32_t, uint32_t>> &bindings) {
        stylePackHotkeys_.clear();
        stylePackHotkeys_.reserve(std::min<size_t>(bindings.size(),128));
        for (const auto &binding : bindings) {
            if (stylePackHotkeys_.size() >= 128) break;
            if (std::get<0>(binding.data()).size() > 256) continue;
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

    /// 读当前 PRIMARY 选区文本。空字符串表示“没有可用的文本选区”。
    ///
    /// 探针可用时以合成器为准，并且**不再**回退到 clipboard addon 的缓存：那份缓存
    /// 在新选区没有 text mime 时会保留上一次的文本（fcitx5 waylandclipboard.cpp 的
    /// receiveRealData 直接 return、回调不触发），用它就是把旧选区当成当前选区。
    /// 探针不可用（X11 会话、合成器不提供 ext-data-control）或数据没读完时，才退回
    /// 缓存——那是本机唯一还能用的来源。
    std::string getSelectionText() {
        // 与 `captureSelectionTarget` 走同一条读取路径。
        auto *ic = activeSelectionIc();
        const fcitx::SurroundingText emptySurrounding;
        const auto &surrounding = ic ? ic->surroundingText() : emptySurrounding;
        const std::string text = readSelectionText(surrounding, ic);
        FCITX_LOGC(openless, Debug)
            << "GetSelectionText: " << text.size() << " chars";
        return text;
    }

    /// 读取当前选区：**输入法本来就看得见输入框**。
    ///
    /// 1. 客户端通过 `text-input-v3` / GTK / Qt 上报的 surrounding text 里，
    ///    `anchor != cursor` 就是选区（键盘选中也有，且带精确偏移）——
    ///    Chrome / Electron / VS Code / LibreOffice / GTK-Qt 应用都属这一类。
    /// 2. 无 surrounding 时，合成复制快捷键默认禁用；必须显式 opt-in，
    ///    且绝不向终端或敏感输入框发送快捷键。
    std::string readSelectionText(const fcitx::SurroundingText &surrounding,
                                  fcitx::InputContext *ic) {
        if (surrounding.isValid()) {
            const std::string selected = surrounding.selectedText();
            if (!selected.empty()) {
                return selected;
            }
        }
        if (selectionCacheReader_) {
            return selectionCacheReader_();
        }
        return copySelectionFromClient(ic ? ic->program() : std::string());
    }

    /// 让焦点应用执行一次「复制」，从剪贴板读回选区内容。
    ///
    /// 只在 surrounding text 不可用时调用；读回后尽力恢复原剪贴板（Wayland 下
    /// 只有拥有键盘焦点的客户端能真正写选区，所以恢复是 best-effort）。
    static bool syntheticCopyAllowed(const std::string &program, const char *optIn) {
        return optIn && std::string(optIn) == "1" && ordinaryProgram(program);
    }

    static bool ordinaryProgram(const std::string &program) {
        if (program.find_first_not_of(" \t\r\n") == std::string::npos) {
            return false;
        }
        std::string lowered = program;
        std::transform(lowered.begin(), lowered.end(), lowered.begin(),
                       [](unsigned char c) { return std::tolower(c); });
        static const std::vector<std::string> blocked = {
            "terminal", "konsole", "alacritty", "kitty", "kgx", "wezterm",
            "foot", "xterm", "urxvt", "tilix", "terminator", "contour", "rio",
            "guake", "yakuake", "putty", "tmux", "screen", "suckless.st",
            "ghostty", "ptyxis", "tabby", "terminology", "cosmic-term", "warp", "eterm", "mlterm", "rxvt",
            "keepass", "1password", "bitwarden", "lastpass", "dashlane",
        };
        const auto basename = lowered.substr(lowered.find_last_of('/') + 1);
        if (basename == "st" || basename == "org.suckless.st") {
            return false;
        }
        return std::none_of(blocked.begin(), blocked.end(), [&](const auto &name) {
            return lowered.find(name) != std::string::npos;
        });
    }

    std::string copySelectionFromClient(const std::string &) {
        // Never wait for a client clipboard reply on Fcitx's dispatch thread:
        // that same thread must process the event delivering the reply.
        return {};
    }
    /// 焦点输入上下文的 surrounding text。应用不支持时 `valid=false`。
    ///
    /// 为什么走 IME 而不是 AT-SPI：我们本来就在输入链路里（提交文字用的就是这个
    /// input context），应用自报的光标位置比遍历无障碍树可靠得多，也不需要额外权限。
    std::string getSurroundingText() {
        auto *ic = savedIc_;
        if (!ic) {
            auto &mgr = instance_->inputContextManager();
            mgr.foreachFocused([&](InputContext *focusedIc) {
                ic = focusedIc;
                return false;
            });
        }
        return surroundingTextFor(ic);
    }

    std::string getFocusedSurroundingText() {
        return surroundingTextFor(savedIc_ && savedIc_->hasFocus() ? savedIc_ : nullptr);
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
                << "GetSurroundingText: invalid for program=" << program;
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

    FCITX_OBJECT_VTABLE_METHOD(commitText, "CommitText", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(captureDictationTarget, "CaptureDictationTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(captureFocusedDictationTarget, "CaptureFocusedDictationTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(dictationTargetProgram, "DictationTargetProgram", "s", "s");
    FCITX_OBJECT_VTABLE_METHOD(focusedInputProgram, "GetFocusedInputProgram", "", "s");
    FCITX_OBJECT_VTABLE_METHOD(dictationTargetSurrounding, "DictationTargetSurrounding", "s", "s");
    FCITX_OBJECT_VTABLE_METHOD(updateDictationPreedit, "UpdateDictationPreedit", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(commitOriginalDictationTarget, "CommitOriginalDictationTarget", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(updateOriginalDictationPreedit, "UpdateOriginalDictationPreedit", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(commitLocalDictationTarget, "CommitLocalDictationTarget", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(commitDictationTarget, "CommitDictationTarget", "ss", "b");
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
    FCITX_OBJECT_VTABLE_METHOD(applySelectionTarget, "ApplySelectionTarget", "sss", "b");
    FCITX_OBJECT_VTABLE_METHOD(applyFocusedSelectionTarget, "ApplyFocusedSelectionTarget", "sss", "b");
    FCITX_OBJECT_VTABLE_METHOD(revertSelectionTarget, "RevertSelectionTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(rekeySelectionTarget, "RekeySelectionTarget", "ss", "b");
    FCITX_OBJECT_VTABLE_METHOD(cancelSelectionTarget, "CancelSelectionTarget", "s", "b");
    FCITX_OBJECT_VTABLE_METHOD(beginShortcutCapture, "BeginShortcutCapture", "", "");
    FCITX_OBJECT_VTABLE_METHOD(setHotkey, "SetHotkey", "as", "");
    FCITX_OBJECT_VTABLE_METHOD(setHotkeyRaw, "SetHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setCustomDictationTrigger, "SetCustomDictationTrigger", "s", "");
    FCITX_OBJECT_VTABLE_METHOD(setQaHotkeyRaw, "SetQaHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setQuickNoteHotkeyRaw, "SetQuickNoteHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setSelectionPolishHotkeyRaw, "SetSelectionPolishHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setTranslationHotkeyRaw, "SetTranslationHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setSwitchStyleHotkeyRaw, "SetSwitchStyleHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setSkipAutoStyleHotkeyRaw, "SetSkipAutoStyleHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setOpenAppHotkeyRaw, "SetOpenAppHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setLessComputerHotkeyRaw, "SetLessComputerHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setLessComputerPanelHotkeyRaw, "SetLessComputerPanelHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setLessComputerQuickHotkeyRaw, "SetLessComputerQuickHotkeyRaw", "uu", "");
    FCITX_OBJECT_VTABLE_METHOD(setStylePackHotkeys, "SetStylePackHotkeys", "a(suu)", "");
    FCITX_OBJECT_VTABLE_METHOD(getSelectionText, "GetSelectionText", "", "s");
    FCITX_OBJECT_VTABLE_METHOD(getSurroundingText, "GetSurroundingText", "", "s");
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
    FCITX_OBJECT_VTABLE_SIGNAL(lessComputerEvent, "LessComputerEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(lessComputerCombinedEvent, "LessComputerCombinedEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(lessComputerPanelEvent, "LessComputerPanelEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(lessComputerQuickEvent, "LessComputerQuickEvent", "uub");
    FCITX_OBJECT_VTABLE_SIGNAL(stylePackHotkeyEvent, "StylePackHotkeyEvent", "uub");

    Instance *instance() { return instance_; }

    void reloadConfig() override {
        resetDictationTriggerState();
        readAsIni(config_, configFile());
        // 加载原始 sym/states（由 SetHotkeyRaw / SetQaHotkeyRaw / SetTranslationHotkeyRaw 写入的持久化键值）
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
        loadRawHotkey(raw, "LessComputer", lessComputerRawSym_, lessComputerRawStates_);
        loadRawHotkey(raw, "LessComputerPanel", lessComputerPanelRawSym_, lessComputerPanelRawStates_);
        loadRawHotkey(raw, "LessComputerQuick", lessComputerQuickRawSym_, lessComputerQuickRawStates_);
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
    // The native-boundary contract fixture supplies real in-process IC handles
    // without synthesizing DBus signals or touching the user's input devices.
    friend struct OpenLessInputTargetContract;

    /// 优先用合成器探针读取 PRIMARY 新鲜值；仅在探针不可用或读超时时
    /// 回退到 fcitx5 clipboard addon 缓存，避免选中非文本后复用过期缓存。
    std::string readPrimaryWithProbeFallback() {
        if (primarySelectionReader_) {
            const auto snapshot = primarySelectionReader_();
            using Status = openless_selection::PrimarySelectionStatus;
            switch (snapshot.status) {
            case Status::Text:
                return snapshot.text;
            case Status::NoSelection:
            case Status::NoText:
                return std::string();
            case Status::Unsupported:
            case Status::ReadFailed:
                break;
            }
        }
        return cachedPrimarySelection();
    }

    /// clipboard addon 的 PRIMARY 缓存。**可能过期**，只作为探针不可用时的兜底。
    std::string cachedPrimarySelection() {
        auto *clipboard = instance_->addonManager().addon("clipboard");
        if (!clipboard) {
            FCITX_LOGC(openless, Debug)
                << "GetSelectionText: clipboard addon not loaded";
            return std::string();
        }
        // primary() 签名接收 const InputContext*，clipboard 模块实现中未使用该参数
        // （读的是全局 primary_ 缓存），这里传 nullptr 即可。
        std::string text = clipboard->call<IClipboard::primary>(nullptr);
        FCITX_LOGC(openless, Debug)
            << "GetSelectionText: cached " << text.size() << " chars";
        return text;
    }

    /// 选区来源诊断：一行说清“用了哪个来源、探针看到什么、与应用自报的是否一致”。
    /// “选区文本过期”过去只能靠猜，这条日志让它可查（Debug 级，默认不打印）。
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
    struct MaterialPosition { std::string text; unsigned cursor = 0; unsigned anchor = 0; bool valid = false; bool oversized = false; };
    struct MaterialState { MaterialPosition expected; MaterialPosition before; int pending = 0; };
    static MaterialPosition materialPosition(InputContext *context) {
        const auto &s = context->surroundingText();
        if (s.text().size() > 256 * 1024) return {{}, s.cursor(), s.anchor(), false, true}; // Not a missing surrounding-text capability.
        return {s.text(), s.cursor(), s.anchor(), s.isValid()};
    }
    static bool sameMaterialPosition(const MaterialPosition &a, const MaterialPosition &b) {
        return a.valid && b.valid && a.text == b.text && a.cursor == b.cursor && a.anchor == b.anchor;
    }
    // GTK3 Wayland clients may expose no surrounding text. Ordinary dictation
    // still has an invocation-bound native input context, while material and
    // selection replacement continue to require a valid continuity proof.
    static bool sameDictationPosition(const MaterialPosition &captured, const MaterialPosition &current) {
        return (!captured.valid && !current.valid) || sameMaterialPosition(captured, current);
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
            {"less_computer", lessComputerRawSym_, lessComputerRawStates_},
            {"less_computer_panel", lessComputerPanelRawSym_, lessComputerPanelRawStates_},
            {"less_computer_quick", lessComputerQuickRawSym_, lessComputerQuickRawStates_},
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

    static void consumeReleasedKey(KeyEvent &event,uint32_t sym) { if (openless_hotkeys::shouldConsume(sym)) event.filterAndAccept(); }
    void resetDictationTriggerState() {
        physicalDictation_.held = physicalTranslation_.held = false;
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
    bool switchStyleHeld_ = false;
    bool switchStyleCombined_ = false;
    bool skipAutoStyleHeld_ = false;
    bool skipAutoStyleCombined_ = false;
    uint32_t openAppRawSym_;
    uint32_t openAppRawStates_;
    uint32_t lessComputerRawSym_;
    uint32_t lessComputerRawStates_;
    uint32_t lessComputerPanelRawSym_;
    uint32_t lessComputerPanelRawStates_;
    uint32_t lessComputerQuickRawSym_;
    uint32_t lessComputerQuickRawStates_;
    bool lessComputerHeld_ = false;
    bool lessComputerCombined_ = false;
    std::vector<std::tuple<std::string, uint32_t, uint32_t>> stylePackHotkeys_;
    Key customDictationKey_;
    bool hasCustomDictationKey_;
    std::unique_ptr<dbus::ServiceWatcher> captureWatcher_;
    std::unique_ptr<dbus::ServiceWatcherEntry> captureWatch_;
    std::string captureOwner_;
    openless_hotkeys::CaptureKeys captureKeys_;
    openless_hotkeys::PressLatch physicalDictation_, physicalTranslation_;
    InputContext *previewIc_ = nullptr;
    bool previewOriginal_ = false;
    std::string previewTicket_, previewText_;
    struct DictationFocus { bool continuous; bool startedWithoutSurrounding; bool refocused = false; };
    std::unordered_map<std::string, DictationFocus> dictationFocus_;
    std::unordered_set<std::string> followEligible_;
    std::unordered_map<std::string, std::chrono::steady_clock::time_point> detachedLocal_;
    bool dictationTriggerHeld_;
    bool dictationTriggerCombined_;
    /// 近似未命中诊断日志的限速时间戳（见 logHotkeyNearMiss）。
    std::chrono::steady_clock::time_point lastNearMissLog_{};
    /// 快捷键按下时保存的输入上下文指针，用于 commitText 在失焦后仍能提交文字。
    /// 事件处理线程和 DBus 处理线程都是 fcitx5 主事件循环，无竞态。
    /// 通过 InputContextDestroyed 事件监听 IC 销毁时自动清空指针。
    InputContext *savedIc_;
    /// QA/Selection 快捷键按下时的原输入上下文。该指针只能由 fcitx5 主事件循环
    /// 访问，并在 InputContextDestroyed 中与所有关联 ticket 一起失效。
    InputContext *selectionIc_;
    /// 读一次合成器上的当前 PRIMARY 选区（见 primary_selection.h）。契约用例通过
    /// OpenLessInputTargetContract::setPrimaryReader 注入固定结果，因此测试不依赖
    /// 真实合成器或剪贴板内容。
    std::function<openless_selection::PrimarySelectionSnapshot()>
        primarySelectionReader_;
    /// 正在执行「让应用自己复制」的兜底，防止重入。
    bool copyInFlight_ = false;
    /// clipboard addon 的 PRIMARY 缓存读取，**只**作为“探针不可用”时的最后一级
    /// 兜底（边界见 captureSelectionTarget）。契约用例注入固定值。
    std::function<std::string()> selectionCacheReader_;
    /// Core session UUID -> Host 原生目标。map 只保存 effect 所需的句柄和回滚文本；
    /// Preview/Apply/Completed/Cancelled 状态仍由 Core 独占。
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

} // namespace fcitx

FCITX_ADDON_FACTORY(fcitx::OpenLessFactory);
