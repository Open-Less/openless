#[derive(Debug, PartialEq, Eq)]
pub enum KeyboardLayout {
    Keyboard,
    Ime,
    Unknown,
}

pub fn classify(hkl: u32, imm_is_ime: impl FnOnce() -> bool) -> KeyboardLayout {
    let language_id = hkl as u16;
    let device = (hkl >> 16) as u16;
    let primary_language = language_id & 0x03ff;
    if hkl == 0 || primary_language == 0 {
        return KeyboardLayout::Unknown;
    }
    if matches!(primary_language, 0x04 | 0x11 | 0x12) || device & 0xf000 == 0xe000 {
        return KeyboardLayout::Ime;
    }
    // Standard English HKLs encode the keyboard and language in the two words.
    // An IMM query in this process cannot override that foreign thread's HKL.
    if primary_language == 0x09 && matches!(device, 0x0409 | 0x0809 | 0x1809) {
        return KeyboardLayout::Keyboard;
    }
    if imm_is_ime() {
        KeyboardLayout::Ime
    } else {
        KeyboardLayout::Keyboard
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn observed_english_layouts_allow_writeback() {
        for hkl in [0x0409_0409, 0x1809_1809, 0x0809_0809] {
            assert_eq!(
                classify(hkl, || panic!("standard English HKL")),
                KeyboardLayout::Keyboard
            );
        }
    }

    #[test]
    fn protects_ime_and_unavailable_layouts() {
        for hkl in [0x0804_0804, 0x0411_0411, 0x0412_0412, 0xe001_0409] {
            assert_eq!(classify(hkl, || false), KeyboardLayout::Ime);
        }
        assert_eq!(classify(0x0407_0407, || true), KeyboardLayout::Ime);
        assert_eq!(classify(0x0407_0407, || false), KeyboardLayout::Keyboard);
        for hkl in [0, 0xf001_2000] {
            assert_eq!(classify(hkl, || false), KeyboardLayout::Unknown);
        }
    }
}
