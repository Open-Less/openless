// Contract for the hotkey matching table. Pure functions, no fcitx5 instance,
// no display: every case below was measured against fcitx::Key's own
// normalization before it was encoded here.
#include "hotkey_match.h"

#include <cassert>
#include <cstdio>
#include <map>
#include <string>
#include <vector>

using openless_hotkeys::applyLegacyDictationKey;
using openless_hotkeys::matches;
using openless_hotkeys::setDictationRawFields;
using openless_hotkeys::shouldConsume;
using openless_hotkeys::shouldNotifyAction;
using openless_hotkeys::symMatches;
using openless_hotkeys::updateConfig;

static constexpr uint32_t kCtrl = 0x04;
static constexpr uint32_t kAlt = 0x08;
static constexpr uint32_t kSuper = 0x40;
static constexpr uint32_t kShift = 0x01;
static constexpr uint32_t kCapsLock = 0x02;
static constexpr uint32_t kNumLock = 0x10;
static constexpr uint32_t kMod3 = 0x20;
static constexpr uint32_t kMod5 = 0x80;
static constexpr uint32_t kRepeat = 1u << 31;

static void expect(bool actual, const char *what) {
    if (!actual) {
        std::fprintf(stderr, "FAIL: %s\n", what);
        assert(false);
    }
    std::printf("ok: %s\n", what);
}

int main() {
    using openless_hotkeys::translationMatches;
    constexpr uint32_t leftShift = 0xffe1, rightShift = 0xffe2, rightAlt = 0xffea;
    expect(!translationMatches(leftShift, kMod5, leftShift, 0, 0), "ordinary AltGr chord");
    expect(translationMatches(rightShift, kMod5, leftShift, 0, rightAlt), "held AltGr dictation");
    expect(!translationMatches(leftShift, kMod5 | kCtrl, leftShift, 0, rightAlt), "extra modifier");
    expect(!translationMatches(leftShift, kCtrl, 0, 0, 0xffe4), "translation disabled");
    assert(openless_hotkeys::parseRaw("0xffffffff") == 0xffffffffu);
    assert(openless_hotkeys::parseRaw("4294967295") == 0xffffffffu);
    for (const auto *bad : {"", "-1", "4294967296", "15garbage", "0x", " 15", "99999999999999999999999"}) assert(openless_hotkeys::parseRaw(bad) == 0);
    openless_hotkeys::PressLatch latch;
    latch.down(42, ';', kCtrl | kShift);
    assert(!latch.release(43)); // releasing a modifier does not steal primary
    assert(latch.release(42)); // primary up pairs even when modifiers are gone
    assert(!latch.release(42));
    openless_hotkeys::CaptureKeys capture;
    expect(capture.passThrough(true, 42, false, false), "recording forwards the bound key");
    expect(capture.passThrough(false, 42, false, true), "held key cannot trigger on close");
    expect(capture.passThrough(false, 42, true, false), "late release remains captured");
    expect(!capture.passThrough(false, 42, false, false), "fresh press resumes actions");
    expect(capture.passThrough(true, 42, false, false), "new capture starts");
    expect(!capture.passThrough(false, 42, false, false), "fresh press recovers from a missed release");
    // 1. The reported bug: Ctrl+Shift+; registered as ';' + Shift must fire
    //    when the frontend reports the level-applied ':' symbol.
    expect(matches(':', kCtrl | kShift, ';', kCtrl | kShift),
           "Ctrl+Shift+: matches registered ;+Ctrl+Shift (level-applied frontend)");
    expect(matches(';', kCtrl | kShift, ';', kCtrl | kShift),
           "Ctrl+Shift+; matches registered ;+Ctrl+Shift (unfolded frontend)");
    // Measured on the real desktop (plugin trace, KDE/Wayland): pressing
    // Ctrl+Shift+; delivers sym=0x3a (':') with states=0x04 — the Shift bit is
    // NOT in `states` because the frontend folded it into the symbol. This is
    // the case the shortcut was dying on, so it must match.
    expect(matches(':', kCtrl, ';', kCtrl | kShift),
           "Ctrl+Shift+; arrives as ':' with only Ctrl held (measured) and fires");
    expect(matches(':', kCtrl | kCapsLock, ';', kCtrl | kShift),
           "the same arrival still fires while CapsLock rides along");
    // The mirror direction stays strict: the shifted symbol must never satisfy
    // a binding that does not ask for Shift, otherwise Ctrl+; would steal it.
    expect(matches(':', kCtrl, ';', kCtrl) == false,
           "Ctrl+Shift+; does not fire a Ctrl+; binding");
    expect(matches(';', kCtrl, ';', kCtrl | kShift) == false,
           "Ctrl+; does not fire the Ctrl+Shift+; binding");

    // 2. Registration in the shifted form (host may pick either spelling).
    expect(matches(':', kCtrl | kShift, ':', kCtrl | kShift),
           "shifted spelling matches itself");
    expect(matches(';', kCtrl | kShift, ':', kCtrl | kShift),
           "base symbol matches a shifted registration");

    // 3. Letters: fcitx reports A-Z when a modifier is held, a-z otherwise.
    expect(matches('S', kCtrl | kShift, 's', kCtrl | kShift),
           "Ctrl+Shift+S matches registered s+Ctrl+Shift");
    expect(matches('s', kCtrl | kShift, 's', kCtrl | kShift),
           "lowercase event matches registered s+Ctrl+Shift");
    expect(matches('A', kAlt, 'a', kAlt), "Alt+A matches registered a+Alt");
    expect(matches('A', kAlt, 's', kAlt) == false, "Alt+A never matches s+Alt");

    // 4. Other symbol pairs on the same physical key.
    expect(matches('?', kCtrl | kShift, '/', kCtrl | kShift),
           "Ctrl+Shift+? matches registered /+Ctrl+Shift");
    expect(symMatches('?', '/') && symMatches('/', '?'),
           "symbol pair is symmetric");
    expect(symMatches(';', ';') && symMatches('/', '/'),
           "identical symbols match");
    expect(symMatches(';', '/') == false, "different symbols do not match");

    // 5. Bare modifiers are matched exactly and never folded into anything.
    expect(matches(0xffe3, 0, 0xffe3, 0),
           "bare Left Control matches its own registration");
    expect(matches(0xffe3, 0, 0xffe1, 0) == false,
           "Left Control never matches Shift");
    expect(matches(0xffe3, kCtrl, 0xffe3, 0) == false,
           "modifier with a stale modifier bit does not match");
    expect(shouldConsume(0xffe3) == false && shouldConsume(0xffe1) == false,
           "modifier-only bindings are never consumed");
    expect(shouldConsume(';') && shouldConsume(0xff0d),
           "normal keys are still consumed");

    // 6. Functional keys and empty registrations.
    expect(matches(0xff0d, kCtrl | kShift, 0xff0d, kCtrl | kShift),
           "Enter binding matches");
    expect(matches(0xff0d, kCtrl | kShift, 0xff0d, kCtrl) == false,
           "Enter does not match with a different modifier set");
    expect(matches(';', kCtrl, 0, 0) == false, "unregistered slot never matches");

    // 7. Lock / virtual state bits are not part of a shortcut's identity.
    //    Measured: with CapsLock on, every key event carried 0x02 on top of the
    //    real modifiers, so the exact comparison this replaced never fired for
    //    *any* binding (the QA shortcut was the visible casualty) — and the
    //    near-miss logger filtered on the same equality, so it stayed silent
    //    and the failure looked like "the key never arrived".
    expect(matches(':', kCtrl | kShift | kCapsLock, ';', kCtrl | kShift),
           "Ctrl+Shift+; still fires while CapsLock is on");
    expect(matches(':', kCtrl | kShift | kNumLock | kMod3, ';', kCtrl | kShift),
           "NumLock/Hyper on the event do not block the binding");
    expect(!matches(':', kCtrl | kShift | kMod5, ';', kCtrl | kShift),
           "Mod5/AltGr stays distinct from non-AltGr bindings");
    expect(matches('A', kAlt | kCapsLock, 'a', kAlt),
           "Alt+A still fires while CapsLock is on");
    expect(matches(';', kCtrl | kCapsLock, ';', kCtrl | kShift) == false,
           "CapsLock does not let Ctrl+; fire the Ctrl+Shift+; binding");
    expect(matches(0xffe3, kCapsLock, 0xffe3, 0),
           "a bare modifier binding ignores lock bits");
    expect(openless_hotkeys::statesMatch(kCtrl | kShift | kCapsLock, kCtrl | kShift),
           "statesMatch masks lock bits on both sides");
    expect(openless_hotkeys::statesMatch(kCapsLock, 0),
           "lock bits alone never change the modifier set");
    expect(openless_hotkeys::statesMatch(kCtrl | kShift, kCtrl) == false,
           "statesMatch still distinguishes real modifiers");
    expect(!openless_hotkeys::statesMatch(kMod5, 0) &&
               openless_hotkeys::statesMatch(kMod5, kMod5),
           "statesMatch keeps Mod5 (AltGr) distinct");

    // 7b. Right Alt compatibility with ISO_Level3_Shift (AltGr 0xfe03) and Mod5.
    expect(openless_hotkeys::isModifierSym(0xfe03) && !shouldConsume(0xfe03),
           "ISO_Level3_Shift is a modifier and is never swallowed");
    expect(matches(0xfe03, 0, 0xffea, 0) && matches(0xfe03, kMod5, 0xffea, 0),
           "ISO_Level3_Shift matches bare Right Alt with or without Mod5");
    expect(matches(0xfe03, 0, 0xfe03, 0) && matches(0xfe03, kMod5, 0xfe03, 0) &&
               matches(0xfe03, kMod5, 0xfe03, kMod5),
           "ISO_Level3_Shift matches its own binding regardless of self Mod5");
    expect(matches(0xffea, 0, 0xfe03, 0),
           "Right Alt matches an ISO_Level3_Shift binding");
    expect(!matches(0xfe03, 0, 0xffe9, 0) && !matches(0xfe03, kMod5, 0xffe9, 0) &&
               !matches(0xffe9, 0, 0xfe03, 0),
           "Left Alt never matches ISO_Level3_Shift");
    expect(!matches(0xfe03, kCtrl, 0xffea, 0) &&
               !matches(0xfe03, kCtrl | kMod5, 0xffea, 0) &&
               !matches(0xfe03, kAlt | kMod5, 0xffea, 0) &&
               !matches(0xfe03, kShift | kMod5, 0xffea, 0) &&
               !matches(0xfe03, kSuper | kMod5, 0xffea, 0) &&
               !matches(0xffea, kAlt, 0xfe03, 0) &&
               !matches(0xffea, kMod5, 0xffea, 0),
           "extra modifiers block bare Right Alt / AltGr matching");
    expect(!matches(0xffe1, kMod5, 0xffe1, 0) &&
               !matches(0xffe3, kMod5, 0xffe3, 0) &&
               !matches(0xffe9, kMod5, 0xffe9, 0) &&
               !matches('e', kMod5, 'e', 0) &&
               !matches(0x20ac, kMod5, 0x20ac, 0) &&
               !matches('@', kMod5, '@', 0) &&
               !matches('@', kMod5, '2', kShift) &&
               !matches('e', kAlt | kMod5, 'e', kAlt),
           "AltGr chords never misfire bare modifiers, bare keys, or Alt chords");
    expect(matches('e', kMod5, 'e', kMod5) && !matches('e', 0, 'e', kMod5),
           "explicit Mod5 binding requires Mod5");
    expect(symMatches(0xfe03, 0xffea) && symMatches(0xffea, 0xfe03) &&
               !symMatches(0xfe03, 0xffe9) && !symMatches(0xfe03, ';'),
           "symMatches maps only Right Alt and ISO_Level3_Shift");

    // 8. Repeat is inspected before normalizing away raw event state bits.
    expect(shouldNotifyAction(true, kCtrl | kShift),
           "an ordinary press is notified");
    expect(!shouldNotifyAction(true, kRepeat | kCtrl | kShift | kCapsLock),
           "a repeated press is suppressed even with modifiers and CapsLock");
    expect(shouldNotifyAction(false, kRepeat | kCtrl | kShift | kCapsLock),
           "a release is always notified even if its raw states include Repeat");

    struct Event {
        bool isPress;
        uint32_t states;
    };
    const Event gesture[] = {
        {true, kCtrl | kShift},
        {true, kCtrl | kShift | kRepeat},
        {true, kCtrl | kShift | kRepeat | kCapsLock},
        {false, kCtrl | kShift},
    };
    unsigned presses = 0;
    unsigned releases = 0;
    for (const auto &event : gesture) {
        if (shouldNotifyAction(event.isPress, event.states)) {
            event.isPress ? ++presses : ++releases;
        }
    }
    expect(presses == 1 && releases == 1,
           "a held gesture sends exactly one press and one release");
    expect(shouldNotifyAction(true, kCtrl | kShift),
           "a new press after release starts the next gesture");
    expect(shouldNotifyAction(true, kCtrl | kShift) &&
               !shouldNotifyAction(true, kCtrl | kShift | kRepeat) &&
               shouldNotifyAction(true, kCtrl | kShift),
           "a new non-repeat press still fires when the prior release was lost");

    // 9. PressLatch: Repeat keep-alive, modifier self-bit release, lost-release
    //    recovery, and interruption cleanup.
    {
        openless_hotkeys::PressLatch modLatch;
        struct Signal { uint32_t sym, states; bool press; };
        std::vector<Signal> emitted;
        auto onKey = [&](uint32_t keyId, uint32_t sym, uint32_t states,
                         bool isPress, uint32_t origStates,
                         uint32_t regSym, uint32_t regStates) {
            const bool isRepeat = !shouldNotifyAction(isPress, origStates);
            if (!isPress) {
                if (modLatch.release(keyId)) {
                    emitted.push_back({modLatch.sym, modLatch.states, false});
                }
                return;
            }
            if (isRepeat && modLatch.holds(keyId)) return;
            if (!matches(sym, states, regSym, regStates) || isRepeat) return;
            if (modLatch.clear()) {
                emitted.push_back({modLatch.sym, modLatch.states, false});
            }
            modLatch.down(keyId, regSym, regStates);
            emitted.push_back({regSym, regStates, true});
        };

        // Bare modifier press -> repeats keep alive -> release carrying own modifier bit pairs.
        onKey(37, 0xffe3, 0, true, 0, 0xffe3, 0);
        onKey(37, 0xffe3, kCtrl, true, kCtrl | kRepeat, 0xffe3, 0);
        onKey(37, 0xffe3, kCtrl | kCapsLock, true, kCtrl | kCapsLock | kRepeat, 0xffe3, 0);
        expect(emitted.size() == 1 && emitted[0].press && modLatch.holds(37),
               "modifier repeat keeps latch alive without duplicate press");
        onKey(37, 0xffe3, kCtrl | kShift, false, kCtrl | kShift, 0xffe3, 0);
        expect(emitted.size() == 2 && !emitted[1].press && !modLatch.held,
               "modifier release pairs even when states include the modifier bit and extra mods");

        // Lost release recovery closes the old latch before emitting the fresh press.
        emitted.clear();
        onKey(37, 0xffe3, 0, true, 0, 0xffe3, 0);
        onKey(37, 0xffe3, 0, true, 0, 0xffe3, 0);
        expect(emitted.size() == 3 && emitted[0].press && !emitted[1].press && emitted[2].press,
               "fresh press after lost release emits closing release before new press");
        expect(modLatch.clear() && !modLatch.clear(),
               "interruption clear releases once and leaves no latch");

        // Repeat after interruption must not restart a press.
        emitted.clear();
        onKey(37, 0xffe3, 0, true, kRepeat, 0xffe3, 0);
        expect(emitted.empty() && !modLatch.held,
               "repeat after interruption does not start a phantom press");
    }

    // 10. Ctrl+Shift/Alt/Meta + C/V never misfire dictation, while explicit
    //     translation or action bindings still match.
    for (uint32_t chord : {kCtrl | kShift, kCtrl | kAlt, kCtrl | kSuper}) {
        for (uint32_t letter : {'C', 'V'}) {
            expect(!matches(letter, chord, 'c', kCtrl),
                   "Ctrl+Shift/Alt/Meta+C/V does not match Ctrl+C dictation");
            expect(!matches(letter, chord, 'v', kCtrl),
                   "Ctrl+Shift/Alt/Meta+C/V does not match Ctrl+V dictation");
            expect(!matches(letter, chord, 0xffe3, 0),
                   "Ctrl+Shift/Alt/Meta+C/V does not match bare LeftControl dictation");
            expect(!matches(letter, chord, 0xffe1, 0),
                   "Ctrl+Shift/Alt/Meta+C/V does not match bare Shift dictation");
        }
    }
    expect(matches('C', kCtrl | kShift, 'c', kCtrl | kShift),
           "explicit Ctrl+Shift+C action/translation binding still matches");
    expect(matches('V', kCtrl | kAlt, 'v', kCtrl | kAlt),
           "explicit Ctrl+Alt+V action/translation binding still matches");
    expect(matches('C', kCtrl | kSuper, 'c', kCtrl | kSuper),
           "explicit Ctrl+Meta+C action/translation binding still matches");
    expect(!matches(0xffe1, kCtrl, 0xffe1, 0),
           "Shift pressed while Ctrl is held does not match bare Shift translation");

    // 11. Config update & legacy CustomDictationKey upgrade preserve all 8 other settings.
    {
        struct FakeRaw {
            std::map<std::string, std::string> values;
            const std::string *valueByPath(const std::string &path) {
                const auto it = values.find(path);
                return it == values.end() ? nullptr : &it->second;
            }
            void setValueByPath(const std::string &path, const std::string &val) {
                values[path] = val;
            }
        };
        FakeRaw disk;
        disk.values = {
            {"TriggerRawSym", "0"},
            {"TriggerRawStates", "0"},
            {"CustomDictationKey", "Control+Alt+space"},
            {"QaRawSym", "59"},
            {"QaRawStates", "5"},
            {"QuickNoteRawSym", "110"},
            {"QuickNoteRawStates", "12"},
            {"SelectionPolishRawSym", "120"},
            {"SelectionPolishRawStates", "8"},
            {"TranslationRawSym", "65505"},
            {"TranslationRawStates", "0"},
            {"SwitchStyleRawSym", "115"},
            {"SwitchStyleRawStates", "12"},
            {"SkipAutoStyleRawSym", "32"},
            {"SkipAutoStyleRawStates", "8"},
            {"OpenAppRawSym", "111"},
            {"OpenAppRawStates", "12"},
            {"StylePackHotkeyCount", "1"},
            {"StylePackHotkey0Id", "pack-a"},
            {"StylePackHotkey0Sym", "97"},
            {"StylePackHotkey0States", "8"},
        };
        const auto parseFake = [](const std::string &text, uint32_t &sym, uint32_t &states) {
            if (text == "Control+Alt+space") {
                sym = 0x20;
                states = kCtrl | kAlt | kCapsLock;
                return true;
            }
            return false;
        };
        uint32_t upgradedSym = 0, upgradedStates = 0;
        expect(applyLegacyDictationKey(disk, upgradedSym, upgradedStates, parseFake) &&
                   upgradedSym == 0x20 && upgradedStates == (kCtrl | kAlt),
               "legacy CustomDictationKey upgrades into normalized raw sym/states");

        updateConfig<FakeRaw>(
            [&](FakeRaw &raw) { raw = disk; },
            [&](FakeRaw &raw) { disk = raw; },
            [&](FakeRaw &raw) { setDictationRawFields(raw, 0xffe4, 0); });
        expect(disk.values["TriggerRawSym"] == "65508" &&
                   disk.values["TriggerRawStates"] == "0" &&
                   disk.values["CustomDictationKey"].empty(),
               "setDictationRawFields updates raw dictation and clears legacy CustomDictationKey");
        for (const auto &[k, v] : std::vector<std::pair<std::string, std::string>>{
                 {"QaRawSym", "59"}, {"QaRawStates", "5"},
                 {"QuickNoteRawSym", "110"}, {"QuickNoteRawStates", "12"},
                 {"SelectionPolishRawSym", "120"}, {"SelectionPolishRawStates", "8"},
                 {"TranslationRawSym", "65505"}, {"TranslationRawStates", "0"},
                 {"SwitchStyleRawSym", "115"}, {"SwitchStyleRawStates", "12"},
                 {"SkipAutoStyleRawSym", "32"}, {"SkipAutoStyleRawStates", "8"},
                 {"OpenAppRawSym", "111"}, {"OpenAppRawStates", "12"},
                 {"StylePackHotkeyCount", "1"}, {"StylePackHotkey0Id", "pack-a"},
                 {"StylePackHotkey0Sym", "97"}, {"StylePackHotkey0States", "8"}}) {
            expect(disk.values[k] == v, "config rewrite preserves unrelated hotkey setting");
        }
        uint32_t reloadedSym = openless_hotkeys::parseRaw(disk.values["TriggerRawSym"]);
        uint32_t reloadedStates = openless_hotkeys::parseRaw(disk.values["TriggerRawStates"]);
        expect(!applyLegacyDictationKey(disk, reloadedSym, reloadedStates, parseFake) &&
                   reloadedSym == 0xffe4 && reloadedStates == 0,
               "reload after SetHotkeyRaw keeps the new raw binding instead of reviving legacy key");

        // Invalid legacy key leaves existing raw values untouched.
        disk.values["CustomDictationKey"] = "not-a-key";
        expect(!applyLegacyDictationKey(disk, reloadedSym, reloadedStates, parseFake) &&
                   reloadedSym == 0xffe4 && reloadedStates == 0,
               "invalid legacy CustomDictationKey falls back without clobbering raw binding");
    }

    std::printf("hotkey_match contract passed\n");
    return 0;
}
