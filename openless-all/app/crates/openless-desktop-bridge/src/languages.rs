//! Bundled language catalog, localized display names, and normalized search keys.

use serde_json::Value;
use std::sync::OnceLock;

pub fn catalog() -> &'static [Value] {
    static CATALOG: OnceLock<Vec<Value>> = OnceLock::new();
    CATALOG.get_or_init(|| {
        serde_json::from_str(include_str!("../../../contract/language-catalog.json"))
            .expect("bundled language catalog")
    })
}

pub fn native_name(value: &str) -> &str {
    let value = value.trim();
    catalog()
        .iter()
        .find(|language| {
            language["nativeName"].as_str() == Some(value)
                || language["code"]
                    .as_str()
                    .is_some_and(|code| code.eq_ignore_ascii_case(value))
                || language["aliases"].as_array().is_some_and(|aliases| {
                    aliases.iter().any(|alias| {
                        alias
                            .as_str()
                            .is_some_and(|alias| alias.eq_ignore_ascii_case(value))
                    })
                })
        })
        .and_then(|language| language["nativeName"].as_str())
        .unwrap_or(value)
}

#[rustfmt::skip]
pub fn localized_names(locale: &str) -> &'static [(&'static str, &'static str)] {
    match locale {
        "zh-CN" => &[
            ("ar", "阿拉伯语"), ("bg", "保加利亚语"), ("pl", "波兰语"), ("fa", "波斯语"), ("da", "丹麦语"),
            ("de", "德语"), ("ru", "俄语"), ("fr", "法语"), ("zh-Hant", "繁体中文"), ("fil", "菲律宾语"), ("fi", "芬兰语"),
            ("ko", "韩语"), ("nl", "荷兰语"), ("ca", "加泰罗尼亚语"), ("zh-Hans", "简体中文"), ("cs", "捷克语"), ("hr", "克罗地亚语"),
            ("ro", "罗马尼亚语"), ("ms", "马来语"), ("bn", "孟加拉语"), ("pt", "葡萄牙语"), ("ja", "日语"),
            ("sv", "瑞典语"), ("nb", "书面挪威语"), ("sk", "斯洛伐克语"), ("te", "泰卢固语"), ("ta", "泰米尔语"),
            ("th", "泰语"), ("tr", "土耳其语"), ("ur", "乌尔都语"), ("uk", "乌克兰语"), ("es", "西班牙语"),
            ("he", "希伯来语"), ("el", "希腊语"), ("hu", "匈牙利语"), ("it", "意大利语"), ("hi", "印地语"),
            ("id", "印度尼西亚语"), ("en", "英语"), ("vi", "越南语"),
        ],
        "zh-TW" => &[
            ("tr", "土耳其文"), ("zh-Hant", "中文（繁體）"), ("zh-Hans", "中文（簡體）"), ("da", "丹麥文"),
            ("ja", "日文"), ("ca", "加泰蘭文"), ("hu", "匈牙利文"), ("id", "印尼文"), ("hi", "印地文"),
            ("es", "西班牙文"), ("hr", "克羅埃西亞文"), ("he", "希伯來文"), ("el", "希臘文"), ("ta", "坦米爾文"),
            ("bn", "孟加拉文"), ("fr", "法文"), ("fa", "波斯文"), ("pl", "波蘭文"), ("fi", "芬蘭文"),
            ("ar", "阿拉伯文"), ("ru", "俄文"), ("bg", "保加利亞文"), ("en", "英文"), ("nb", "書面挪威文"),
            ("th", "泰文"), ("te", "泰盧固文"), ("uk", "烏克蘭文"), ("ur", "烏都文"), ("ms", "馬來文"),
            ("cs", "捷克文"), ("nl", "荷蘭文"), ("sk", "斯洛伐克文"), ("fil", "菲律賓文"), ("vi", "越南文"),
            ("sv", "瑞典文"), ("it", "義大利文"), ("pt", "葡萄牙文"), ("de", "德文"), ("ko", "韓文"),
            ("ro", "羅馬尼亞文"),
        ],
        "ja" => &[
            ("ar", "アラビア語"), ("it", "イタリア語"), ("id", "インドネシア語"), ("uk", "ウクライナ語"),
            ("ur", "ウルドゥー語"), ("nl", "オランダ語"), ("ca", "カタロニア語"), ("el", "ギリシャ語"),
            ("hr", "クロアチア語"), ("sv", "スウェーデン語"), ("es", "スペイン語"), ("sk", "スロバキア語"),
            ("th", "タイ語"), ("ta", "タミル語"), ("cs", "チェコ語"), ("te", "テルグ語"), ("da", "デンマーク語"),
            ("de", "ドイツ語"), ("tr", "トルコ語"), ("nb", "ノルウェー語(ブークモール)"), ("hu", "ハンガリー語"),
            ("hi", "ヒンディー語"), ("fil", "フィリピノ語"), ("fi", "フィンランド語"), ("fr", "フランス語"),
            ("bg", "ブルガリア語"), ("vi", "ベトナム語"), ("he", "ヘブライ語"), ("fa", "ペルシア語"),
            ("bn", "ベンガル語"), ("pl", "ポーランド語"), ("pt", "ポルトガル語"), ("ms", "マレー語"),
            ("ro", "ルーマニア語"), ("ru", "ロシア語"), ("en", "英語"), ("ko", "韓国語"),
            ("zh-Hans", "中国語 (簡体字)"), ("zh-Hant", "中国語 (繁体字)"), ("ja", "日本語"),
        ],
        "ko" => &[
            ("el", "그리스어"), ("nl", "네덜란드어"), ("nb", "노르웨이어(보크말)"), ("da", "덴마크어"),
            ("de", "독일어"), ("ru", "러시아어"), ("ro", "루마니아어"), ("ms", "말레이어"), ("vi", "베트남어"),
            ("bn", "벵골어"), ("bg", "불가리아어"), ("sv", "스웨덴어"), ("es", "스페인어"), ("sk", "슬로바키아어"),
            ("ar", "아랍어"), ("en", "영어"), ("ur", "우르두어"), ("uk", "우크라이나어"), ("it", "이탈리아어"),
            ("id", "인도네시아어"), ("ja", "일본어"), ("zh-Hans", "중국어(간체)"), ("zh-Hant", "중국어(번체)"),
            ("cs", "체코어"), ("ca", "카탈로니아어"), ("hr", "크로아티아어"), ("ta", "타밀어"), ("th", "태국어"),
            ("te", "텔루구어"), ("tr", "튀르키예어"), ("fa", "페르시아어"), ("pt", "포르투갈어"), ("pl", "폴란드어"),
            ("fr", "프랑스어"), ("fi", "핀란드어"), ("fil", "필리핀어"), ("ko", "한국어"), ("hu", "헝가리어"),
            ("he", "히브리어"), ("hi", "힌디어"),
        ],
        "de" => &[
            ("ar", "Arabisch"), ("bn", "Bengalisch"), ("bg", "Bulgarisch"),
            ("zh-Hant", "Chinesisch (Traditionell)"), ("zh-Hans", "Chinesisch (Vereinfacht)"),
            ("da", "Dänisch"), ("de", "Deutsch"), ("en", "Englisch"), ("fil", "Filipino"),
            ("fi", "Finnisch"), ("fr", "Französisch"), ("el", "Griechisch"),
            ("he", "Hebräisch"), ("hi", "Hindi"), ("id", "Indonesisch"),
            ("it", "Italienisch"), ("ja", "Japanisch"), ("ca", "Katalanisch"),
            ("ko", "Koreanisch"), ("hr", "Kroatisch"), ("ms", "Malaiisch"),
            ("nl", "Niederländisch"), ("nb", "Norwegisch (Bokmål)"), ("fa", "Persisch"),
            ("pl", "Polnisch"), ("pt", "Portugiesisch"), ("ro", "Rumänisch"),
            ("ru", "Russisch"), ("sv", "Schwedisch"), ("sk", "Slowakisch"),
            ("es", "Spanisch"), ("ta", "Tamil"), ("te", "Telugu"), ("th", "Thailändisch"),
            ("cs", "Tschechisch"), ("tr", "Türkisch"), ("uk", "Ukrainisch"),
            ("hu", "Ungarisch"), ("ur", "Urdu"), ("vi", "Vietnamesisch"),
        ],
        "fr" => &[
            ("de", "allemand"), ("en", "anglais"), ("ar", "arabe"), ("bn", "bengali"),
            ("bg", "bulgare"), ("ca", "catalan"), ("zh-Hans", "chinois (simplifié)"),
            ("zh-Hant", "chinois (traditionnel)"), ("ko", "coréen"), ("hr", "croate"),
            ("da", "danois"), ("es", "espagnol"), ("fil", "filipino"), ("fi", "finnois"),
            ("fr", "français"), ("el", "grec"), ("he", "hébreu"), ("hi", "hindi"),
            ("hu", "hongrois"), ("id", "indonésien"), ("it", "italien"), ("ja", "japonais"),
            ("ms", "malais"), ("nl", "néerlandais"), ("nb", "norvégien bokmål"),
            ("ur", "ourdou"), ("fa", "persan"), ("pl", "polonais"), ("pt", "portugais"),
            ("ro", "roumain"), ("ru", "russe"), ("sk", "slovaque"), ("sv", "suédois"),
            ("ta", "tamoul"), ("cs", "tchèque"), ("te", "télougou"), ("th", "thaï"),
            ("tr", "turc"), ("uk", "ukrainien"), ("vi", "vietnamien"),
        ],
        "es" => &[
            ("de", "alemán"), ("ar", "árabe"), ("bn", "bengalí"), ("bg", "búlgaro"),
            ("ca", "catalán"), ("cs", "checo"), ("zh-Hans", "chino (simplificado)"),
            ("zh-Hant", "chino (tradicional)"), ("ko", "coreano"), ("hr", "croata"),
            ("da", "danés"), ("sk", "eslovaco"), ("es", "español"), ("fil", "filipino"),
            ("fi", "finés"), ("fr", "francés"), ("el", "griego"), ("he", "hebreo"),
            ("hi", "hindi"), ("hu", "húngaro"), ("id", "indonesio"), ("en", "inglés"),
            ("it", "italiano"), ("ja", "japonés"), ("ms", "malayo"), ("nl", "neerlandés"),
            ("nb", "noruego bokmal"), ("fa", "persa"), ("pl", "polaco"), ("pt", "portugués"),
            ("ro", "rumano"), ("ru", "ruso"), ("sv", "sueco"), ("th", "tailandés"),
            ("ta", "tamil"), ("te", "telugu"), ("tr", "turco"), ("uk", "ucraniano"),
            ("ur", "urdu"), ("vi", "vietnamita"),
        ],
        _ => &[
            ("ar", "Arabic"), ("bn", "Bangla"), ("bg", "Bulgarian"), ("ca", "Catalan"),
            ("zh-Hans", "Chinese (Simplified)"), ("zh-Hant", "Chinese (Traditional)"),
            ("hr", "Croatian"), ("cs", "Czech"), ("da", "Danish"), ("nl", "Dutch"),
            ("en", "English"), ("fil", "Filipino"), ("fi", "Finnish"), ("fr", "French"),
            ("de", "German"), ("el", "Greek"), ("he", "Hebrew"), ("hi", "Hindi"),
            ("hu", "Hungarian"), ("id", "Indonesian"), ("it", "Italian"), ("ja", "Japanese"),
            ("ko", "Korean"), ("ms", "Malay"), ("nb", "Norwegian Bokmål"), ("fa", "Persian"),
            ("pl", "Polish"), ("pt", "Portuguese"), ("ro", "Romanian"), ("ru", "Russian"),
            ("sk", "Slovak"), ("es", "Spanish"), ("sv", "Swedish"), ("ta", "Tamil"),
            ("te", "Telugu"), ("th", "Thai"), ("tr", "Turkish"), ("uk", "Ukrainian"),
            ("ur", "Urdu"), ("vi", "Vietnamese"),
        ],
    }
}

pub fn search_key(text: &str) -> String {
    text.trim()
        .to_lowercase()
        .chars()
        .filter_map(|ch| match ch {
            'ç' | 'č' => Some('c'),
            'ñ' => Some('n'),
            'ê' | 'ế' | 'ệ' | 'é' | 'è' => Some('e'),
            'й' => Some('и'),
            'ü' | 'ú' => Some('u'),
            'ї' => Some('і'),
            'š' => Some('s'),
            'å' | 'â' | 'ă' | 'à' | 'ä' | 'á' => Some('a'),
            'ά' => Some('α'),
            '（' => Some('('),
            '）' => Some(')'),
            'ビ' | 'ピ' => Some('ヒ'),
            'ド' => Some('ト'),
            'ダ' => Some('タ'),
            'ギ' => Some('キ'),
            'デ' => Some('テ'),
            'ペ' | 'ベ' => Some('ヘ'),
            'バ' => Some('ハ'),
            'グ' => Some('ク'),
            'ブ' => Some('フ'),
            'ガ' => Some('カ'),
            'ポ' => Some('ホ'),
            'ö' => Some('o'),
            'ï' | 'í' => Some('i'),
            '\u{300}'..='\u{36f}' => None,
            _ => Some(ch),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_aliases_and_normalizes_search_keys() {
        assert!(!catalog().is_empty());
        assert_eq!(search_key("Français"), "francais");
        assert_eq!(native_name("en"), "English");
    }
}
