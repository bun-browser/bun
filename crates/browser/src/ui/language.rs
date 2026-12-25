use bun_core::settings::normalize_language;
use std::{collections::HashMap, sync::LazyLock};

type Catalog = HashMap<String, String>;

macro_rules! languages {
    ($($tag:literal => $name:literal),+ $(,)?) => {
        pub const LANGUAGES:&[(&str,&str)] = &[$(($tag,$name)),+];
        fn catalog(tag:&str) -> &'static Catalog {
            match tag {
                $($tag => {
                    static TRANSLATIONS: LazyLock<Catalog> = LazyLock::new(|| {
                        serde_json::from_str(include_str!(concat!("../../../../assets/locales/",$tag,".json")))
                            .expect("validated language catalogue")
                    });
                    &TRANSLATIONS
                },)+
                _ => catalog("en"),
            }
        }
    };
}

languages! {
    "en"=>"English", "zh-CN"=>"简体中文", "hi"=>"हिन्दी", "es"=>"Español",
    "ar"=>"العربية", "fr"=>"Français", "bn"=>"বাংলা", "ru"=>"Русский",
    "pt-BR"=>"Português (Brasil)", "ur"=>"اردو", "id"=>"Bahasa Indonesia", "de"=>"Deutsch",
    "ja"=>"日本語", "sw"=>"Kiswahili", "mr"=>"मराठी", "te"=>"తెలుగు", "tr"=>"Türkçe",
    "ta"=>"தமிழ்", "ko"=>"한국어", "vi"=>"Tiếng Việt", "fa"=>"فارسی", "it"=>"Italiano",
    "th"=>"ไทย", "pl"=>"Polski", "uk"=>"Українська", "nl"=>"Nederlands",
    "ms"=>"Bahasa Melayu", "fil"=>"Filipino", "gu"=>"ગુજરાતી", "kn"=>"ಕನ್ನಡ",
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Language(&'static str);

impl Language {
    pub fn new(preference: &str) -> Self {
        let mut tag = normalize_language(preference);
        if tag == "system" {
            for locale in sys_locale::get_locales() {
                tag = normalize_language(locale.split(['-', '_']).next().unwrap_or_default());
                if tag != "system" {
                    break;
                }
            }
        }
        Self(
            LANGUAGES
                .iter()
                .find(|(code, _)| *code == tag)
                .map_or("en", |pair| pair.0),
        )
    }

    pub fn code(self) -> &'static str {
        self.0
    }
    pub fn rtl(self) -> bool {
        matches!(self.0, "ar" | "ur" | "fa")
    }
    pub fn dir(self) -> &'static str {
        if self.rtl() {
            "rtl"
        } else {
            "ltr"
        }
    }

    pub fn t(self, key: &str) -> &str {
        catalog(self.0)
            .get(key)
            .filter(|v| !v.is_empty())
            .or_else(|| {
                static PRIVACY_RU: LazyLock<Catalog> = LazyLock::new(|| {
                    serde_json::from_str(include_str!("../../../../assets/privacy.ru.json"))
                        .expect("privacy translations")
                });
                (self.0 == "ru").then(|| PRIVACY_RU.get(key)).flatten()
            })
            .or_else(|| catalog("en").get(key))
            .map_or(key, String::as_str)
    }

    pub fn n(self, key: &str, count: impl std::fmt::Display) -> String {
        self.t(key).replace("{n}", &count.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    General,
    Appearance,
    Widgets,
    Transfer,
    Privacy,
    Shortcuts,
    Help,
    About,
}

impl Section {
    pub const ALL: [Self; 8] = [
        Self::General,
        Self::Appearance,
        Self::Widgets,
        Self::Transfer,
        Self::Privacy,
        Self::Shortcuts,
        Self::Help,
        Self::About,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Appearance => "Appearance",
            Self::Widgets => "Widgets",
            Self::Transfer => "Transfer & Backup",
            Self::Privacy => "Privacy & Security",
            Self::Shortcuts => "Shortcuts",
            Self::Help => "Help & Guide",
            Self::About => "About",
        }
    }
}
