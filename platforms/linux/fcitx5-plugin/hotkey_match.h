// Pure matching rules for the fcitx5 OpenLess hotkeys.
//
// Why this exists (measured, not guessed):
//   fcitx5 hands the addon the *level-applied* key symbol — pressing
//   Ctrl+Shift+; arrives as sym=0x3a (':') on the Wayland frontend, while the
//   binding we registered was built from the base symbol 0x3b (';').
//   fcitx::Key::normalize() only folds the letter case (a-z -> A-Z) and drops
//   Shift for *symbols*; it does not map ';' to ':'. An exact
//   `sym == registered && states == registered` test therefore never fires for
//   any Shift+symbol shortcut (Ctrl+Shift+; and Ctrl+Shift+S were both dead).
//
// So compare on a folded pair: letters case-insensitively, US-layout
// base/shifted symbols as the same physical key, and allow the Shift bit to
// differ *only* when the two symbols are such a pair. That keeps Ctrl+; and
// Ctrl+Shift+; apart while accepting either frontend convention.
#pragma once

#include <cstdint>
#include <string>
#include <unordered_set>
#include <string_view>
#include <charconv>
#include <limits>
#include <utility>

namespace openless_hotkeys {

// No exceptions, prefixes/trailing junk or arbitrarily long numeric input.
inline uint32_t parseRaw(std::string_view text) noexcept {
    if (text.empty() || text.size() > 10) return 0;
    int base = 10;
    if (text.size() > 2 && text[0] == '0' && (text[1] == 'x' || text[1] == 'X')) { text.remove_prefix(2); base = 16; }
    uint32_t result = 0;
    const auto parsed = std::from_chars(text.data(), text.data() + text.size(), result, base);
    return parsed.ec == std::errc{} && parsed.ptr == text.data() + text.size() ? result : 0;
}
constexpr uint32_t kShiftBit = 0x01;
constexpr uint32_t kMod5Bit = 0x80;
constexpr uint32_t kAltRightSym = 0xffea;
constexpr uint32_t kIsoLevel3ShiftSym = 0xfe03;

/// Modifier bits that define a shortcut's identity (see fcitx-utils/keysym.h:
/// Shift 1<<0, Ctrl 1<<2, Alt 1<<3, Super 1<<6, Mod5/AltGr 1<<7).
/// CapsLock (1<<1), NumLock (1<<4), Hyper/Mod3 (1<<5) and the Gtk virtual
/// Super2/Hyper2/Meta bits are *not* part of a shortcut's identity: they ride
/// along on every key event and must not decide whether a hotkey fires.
/// Mod5 is kept so AltGr chords are never misread as bare keys or non-AltGr
/// bindings (the plugin also preserves Mod5 from `origKey()` in case
/// `Key::normalize()` drops it).
constexpr uint32_t kModifierMask = 0x01u | 0x04u | 0x08u | 0x40u | kMod5Bit;

/// Read fcitx::KeyState::Repeat from the original, unnormalized event states.
inline bool shouldNotifyAction(bool isPress, uint32_t originalStates) {
    return !isPress || (originalStates & (1u << 31)) == 0;
}

// Forward captured gestures (including the final key-up) to the editor. If
// focus changed and we missed a release, the next non-repeat press is fresh.
// Releases bind to the physical down key, not the current modifier mask.
// Releasing Ctrl before the primary used to lose the matching key-up forever.
struct PressLatch {
    uint32_t key = 0, sym = 0, states = 0;
    bool held = false;
    void down(uint32_t physical, uint32_t symbol, uint32_t mods) { key=physical; sym=symbol; states=mods; held=true; }
    bool holds(uint32_t physical) const noexcept { return held && key == physical; }
    bool release(uint32_t physical) { if (!held || key != physical) return false; held=false; return true; }
    bool clear() noexcept { if (!held) return false; held=false; return true; }
};

template <typename Raw>
inline void setDictationRawFields(Raw &raw, uint32_t sym, uint32_t states) {
    raw.setValueByPath("TriggerRawSym", std::to_string(sym));
    raw.setValueByPath("TriggerRawStates", std::to_string(states));
    raw.setValueByPath("CustomDictationKey", "");
}

template <typename Raw, typename ReadFn, typename SaveFn, typename MutateFn>
inline void updateConfig(ReadFn &&read, SaveFn &&save, MutateFn &&mutate) {
    Raw raw;
    read(raw);
    mutate(raw);
    save(raw);
}

template <typename Raw, typename ParseKeyFn>
inline bool applyLegacyDictationKey(Raw &raw, uint32_t &sym, uint32_t &states,
                                    ParseKeyFn &&parseKey) {
    auto *value = raw.valueByPath("CustomDictationKey");
    if (!value || value->empty()) {
        return false;
    }
    uint32_t parsedSym = 0;
    uint32_t parsedStates = 0;
    if (!parseKey(*value, parsedSym, parsedStates) || parsedSym == 0) {
        return false;
    }
    sym = parsedSym;
    states = parsedStates & kModifierMask;
    return true;
}
class CaptureKeys {
public:
    bool passThrough(bool capturing, uint32_t key, bool release, bool repeat) {
        if (release) return held_.erase(key) != 0 || capturing;
        if (capturing) { held_.insert(key); return true; }
        if (!repeat) held_.erase(key);
        return held_.count(key) != 0;
    }
private:
    std::unordered_set<uint32_t> held_;
};

/// X11 modifier keysyms (Shift_L … Hyper_R), CapsLock/ShiftLock, and AltGr.
inline bool isModifierSym(uint32_t sym) {
    return (sym >= 0xffe1 && sym <= 0xffee) || sym == kIsoLevel3ShiftSym;
}

/// On AltGr layouts, physical Right Alt emits ISO_Level3_Shift (0xfe03).
inline bool isRightAltCompat(uint32_t eventSym, uint32_t registeredSym) {
    return (eventSym == kIsoLevel3ShiftSym && registeredSym == kAltRightSym) ||
           (eventSym == kAltRightSym && registeredSym == kIsoLevel3ShiftSym);
}

/// US-layout base <-> shifted symbol pairs. Mirrors the host's table in
/// `linux-host/src/settings.rs::primary_keysym`; keep both in sync.
inline bool isShiftPair(uint32_t left, uint32_t right) {
    if (left == right) {
        return false;
    }
    static constexpr uint32_t kPairs[][2] = {
        {';', ':'}, {',', '<'}, {'.', '>'}, {'/', '?'}, {'\\', '|'},
        {'[', '{'}, {']', '}'}, {'\'', '"'}, {'`', '~'}, {'-', '_'},
        {'=', '+'}, {'1', '!'}, {'2', '@'}, {'3', '#'}, {'4', '$'},
        {'5', '%'}, {'6', '^'}, {'7', '&'}, {'8', '*'}, {'9', '('},
        {'0', ')'},
    };
    for (const auto &pair : kPairs) {
        if ((left == pair[0] && right == pair[1]) ||
            (left == pair[1] && right == pair[0])) {
            return true;
        }
    }
    return false;
}

/// Fold a symbol the way fcitx's own normalization does for letters: the
/// frontend may report either 'a' or 'A' for the same physical key.
inline uint32_t foldSym(uint32_t sym) {
    if (sym >= 'a' && sym <= 'z') {
        return sym - 32;
    }
    return sym;
}

inline bool symMatches(uint32_t eventSym, uint32_t registeredSym) {
    const uint32_t event = foldSym(eventSym);
    const uint32_t registered = foldSym(registeredSym);
    if (event == registered || isRightAltCompat(event, registered)) {
        return true;
    }
    // A bare modifier key must never be folded into another key.
    if (isModifierSym(event) || isModifierSym(registered)) {
        return false;
    }
    return isShiftPair(event, registered);
}

/// The four modifier bits must match exactly; every other state bit is noise.
///
/// Measured (trace, KDE/Wayland + this addon): whether Shift shows up in
/// `states` depends on the key kind — letters keep it (`Ctrl+Shift+S` arrives
/// as sym=0x53 states=0x05), symbols do not (`Ctrl+Shift+;` arrives as
/// sym=0x3a states=0x04, Shift folded into the level-applied symbol).
/// `matches` therefore treats the Shift bit as part of the identity only when
/// the symbol itself cannot distinguish the two (see `matches`).
///
/// Measured (CapsLock): with CapsLock on, every event carries `0x02` in
/// `states`, so `Ctrl+Shift+;` arrived as 0x07 while the binding was registered
/// as 0x05 — an exact comparison never fired for *any* shortcut, and the
/// near-miss logger (which filtered on the same equality) stayed silent too.
/// Masking to the modifier bits keeps Lock/NumLock/Mod3 out of the
/// decision while leaving Shift, Ctrl, Alt, Super and Mod5 (AltGr) exact.
inline bool statesMatch(uint32_t eventStates, uint32_t registeredStates) {
    return (eventStates & kModifierMask) == (registeredStates & kModifierMask);
}

/// Match a binding across both frontend conventions for Shift.
///
/// Measured on this desktop (plugin trace enabled, injected and real keys):
///   Ctrl+Shift+S -> sym=0x53 ('S') states=0x05  (Shift is in `states`)
///   Ctrl+Shift+; -> sym=0x3a (':') states=0x04  (Shift folded into the symbol)
/// The registration for `Ctrl+Shift+;` is sym=0x3b states=0x05, so a plain
/// `symMatches && statesMatch` never fired — the shortcut was dead while the
/// key *was* reaching the addon. Rules here:
///   * same symbol → every modifier bit must match (this is what keeps letter
///     bindings, and unshifted symbol bindings, exact);
///   * base/shifted symbol pair → only meaningful when the *binding* asks for
///     Shift; the event's Shift bit is then ignored, because the level-applied
///     symbol already carries that information. A binding that does not ask for
///     Shift is never satisfied by the shifted symbol, so Ctrl+; and
///     Ctrl+Shift+; stay distinguishable in both directions.
inline bool matches(uint32_t eventSym, uint32_t eventStates,
                    uint32_t registeredSym, uint32_t registeredStates) {
    if (registeredSym == 0) {
        return false;
    }
    const uint32_t event = foldSym(eventSym);
    const uint32_t registered = foldSym(registeredSym);
    if (event == kIsoLevel3ShiftSym &&
        (registered == kAltRightSym || registered == kIsoLevel3ShiftSym)) {
        // AltGr's own Mod5 bit may be present on press depending on frontend order.
        const uint32_t mask = kModifierMask & ~kMod5Bit;
        return (eventStates & mask) == (registeredStates & mask);
    }
    if (event == kAltRightSym && registered == kIsoLevel3ShiftSym) {
        return statesMatch(eventStates, registeredStates);
    }
    if (event == registered) {
        return statesMatch(eventStates, registeredStates);
    }
    if (isModifierSym(event) || isModifierSym(registered)) {
        return false;
    }
    if (!isShiftPair(event, registered)) {
        return false;
    }
    if ((registeredStates & kShiftBit) == 0) {
        return false;
    }
    const uint32_t mask = kModifierMask & ~kShiftBit;
    return (eventStates & mask) == (registeredStates & mask);
}

/// Only subtract a modifier that we actually saw go down for this
/// dictation. A normal Ctrl+Shift or AltGr+Shift chord must stay untouched.
inline uint32_t heldModifierMask(uint32_t sym) {
    switch (sym) {
    case 0xffe1: case 0xffe2: return kShiftBit;
    case 0xffe3: case 0xffe4: return 0x04u;
    case 0xffe9: return 0x08u;
    case kAltRightSym: return 0x08u | kMod5Bit;
    case kIsoLevel3ShiftSym: return kMod5Bit;
    case 0xffeb: case 0xffec: return 0x40u;
    default: return 0;
    }
}

inline bool lockKey(uint32_t sym) {
    return sym == 0xffe5 || sym == 0xffe6 || sym == 0xff7f || sym == 0xff14;
}

inline bool translationMatches(uint32_t sym, uint32_t states, uint32_t registered,
                               uint32_t modifiers, uint32_t heldDictation) {
    if (matches(sym, states, registered, modifiers)) {
        return true;
    }
    if (modifiers != 0 || !isModifierSym(registered)) {
        return false;
    }
    const auto other = states & ~heldModifierMask(heldDictation);
    if ((registered == 0xffe1 || registered == 0xffe2)
        && (sym == 0xffe1 || sym == 0xffe2)) {
        return statesMatch(other, 0);
    }
    return matches(sym, other, registered, 0);
}

/// A matched binding whose primary key is a modifier must never be consumed:
/// swallowing Shift_L/Ctrl_L makes the modifier vanish for every application
/// (pressing Shift+letter stopped producing uppercase system-wide). Those
/// bindings are observed only — the host still gets press/release events.
inline bool shouldConsume(uint32_t registeredSym) {
    return !isModifierSym(registeredSym);
}

} // namespace openless_hotkeys
