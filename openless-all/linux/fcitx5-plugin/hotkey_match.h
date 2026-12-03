// Pure matching rules for the fcitx5 OpenLess hotkeys.
#pragma once

#include <cstdint>

namespace openless_hotkeys {

constexpr uint32_t kShiftBit = 0x01;

/// Modifier mask kept by fcitx5 `Key::normalize()` (Shift, Ctrl, Alt, Super).
constexpr uint32_t kModifierMask = 0x01u | 0x04u | 0x08u | 0x40u;

/// Read fcitx::KeyState::Repeat from the original, unnormalized event states.
inline bool shouldNotifyAction(bool isPress, uint32_t originalStates) {
    return !isPress || (originalStates & (1u << 31)) == 0;
}

inline bool isModifierSym(uint32_t sym) { return sym >= 0xffe1 && sym <= 0xffee; }

/// Match US-layout base <-> shifted symbol pairs (mirrors `settings.rs::primary_keysym`).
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

/// Fold ASCII lowercase letters to uppercase.
inline uint32_t foldSym(uint32_t sym) {
    if (sym >= 'a' && sym <= 'z') {
        return sym - 32;
    }
    return sym;
}

inline bool symMatches(uint32_t eventSym, uint32_t registeredSym) {
    const uint32_t event = foldSym(eventSym);
    const uint32_t registered = foldSym(registeredSym);
    if (event == registered) {
        return true;
    }
    if (isModifierSym(event) || isModifierSym(registered)) {
        return false;
    }
    return isShiftPair(event, registered);
}

/// Match the four modifier bits (Shift, Ctrl, Alt, Super), masking out Lock/virtual bits.
inline bool statesMatch(uint32_t eventStates, uint32_t registeredStates) {
    return (eventStates & kModifierMask) == (registeredStates & kModifierMask);
}

/// Match a binding across letter-case folding and shifted US symbol pairs.
inline bool matches(uint32_t eventSym, uint32_t eventStates,
                    uint32_t registeredSym, uint32_t registeredStates) {
    if (registeredSym == 0) {
        return false;
    }
    const uint32_t event = foldSym(eventSym);
    const uint32_t registered = foldSym(registeredSym);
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

/// Never consume modifier-only bindings so normal typing keeps working.
inline bool shouldConsume(uint32_t registeredSym) {
    return !isModifierSym(registeredSym);
}

}
