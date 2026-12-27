#![cfg(all(target_arch = "x86_64", any(windows, target_os = "linux")))]
use bun_browser::{
    shortcuts::Shortcut,
    ui::{Language, Section},
};
use bun_core::settings::SUPPORTED_LANGUAGES;

#[test]
fn context_menu_commands_are_translated() {
    let ru = Language::new("ru");
    for (key, label) in [
        ("Copy", "Копировать"),
        ("Cut", "Вырезать"),
        ("Paste", "Вставить"),
        ("Select all", "Выделить всё"),
        ("Copy link address", "Копировать адрес ссылки"),
        ("More actions", "Другие действия"),
        ("Open in new window", "Открыть в новом окне"),
        ("Open in new tab", "Открыть в новой вкладке"),
        ("Open link in new window", "Открыть ссылку в новом окне"),
        ("Add page to favorites", "Добавить страницу в избранное"),
    ] {
        assert_eq!(ru.t(key), label);
        for code in SUPPORTED_LANGUAGES {
            let translated = Language::new(code).t(key);
            assert!(!translated.is_empty());
            if code != "en" {
                assert_ne!(translated, key, "{code}");
            }
        }
    }
}

#[test]
fn support_identifies_the_usdt_network_in_every_language() {
    for code in SUPPORTED_LANGUAGES {
        let l = Language::new(code);
        for key in [
            "support.intro",
            "support.buttonHint",
            "docs.support.p1",
            "support.usdtQr",
        ] {
            let text = l.t(key);
            assert!(text.contains("USDT"), "{code}: {key}");
            assert!(text.contains("BNB Smart Chain (BEP-20)"), "{code}: {key}");
        }
        for term in ["USDT", "BEP-20", "BNB Smart Chain"] {
            assert!(Section::Appearance.matches(l, term), "{code}: {term}");
        }
    }
}

#[test]
fn download_help_and_errors_are_localized_for_every_supported_language() {
    for code in SUPPORTED_LANGUAGES {
        let l = Language::new(code);
        let help = l.t("docs.library.p2");
        for platform in ["Windows", "Linux"] {
            assert!(help.contains(platform), "{code}: missing {platform} limits");
        }
        for key in [
            "Automatic file downloads are disabled in MCP sessions",
            "Finish the profile transfer before starting a download",
            "No available filename in the downloads folder",
            "File unavailable",
        ] {
            if code != "en" {
                assert_ne!(l.t(key), key, "{code}: missing download error");
            }
        }
    }
}

#[test]
fn language_selection_resolves_local_catalogues_and_searches_translated_settings() {
    for code in SUPPORTED_LANGUAGES {
        let l = Language::new(code);
        assert_eq!(l.code(), code);
        assert_eq!(l.rtl(), matches!(code, "ar" | "ur" | "fa"));
        assert!(!l.t("docs.tabs.title").is_empty());
        assert!(!l.t("docs.tabs.title").starts_with("docs."));
        assert!(l.t("Blocked requests: {n}").contains("{n}"));
        assert_eq!(l.t("A missing caption"), "A missing caption");
    }
    let ru = Language::new("ru");
    assert_eq!(ru.t("Settings"), "Настройки");
    assert_eq!(ru.t("Save"), "Сохранить");
    assert_eq!(
        ru.t("Open a web page first"),
        "Сначала откройте веб-страницу"
    );
    assert_eq!(
        ru.t("Replace current settings and tabs?"),
        "Заменить текущие настройки и вкладки?"
    );
    assert!(Section::Appearance.matches(ru, "внеш"));
    assert!(Section::Privacy.matches(ru, "easylist"));
    for query in ["пароли", "фишинг", "PhishTank", "Firefox", "синхронизация"]
    {
        assert!(Section::Privacy.matches(ru, query), "{query}");
    }
    assert_eq!(ru.t("Maximum privacy"), "Максимальная приватность");
    assert!(!Section::General.matches(ru, "easylist"));
    assert!(Section::Appearance.matches(ru, "  hover "));
    assert!(Section::Appearance.matches(
        ru,
        ru.t("Otherwise they appear on hover and on the active tab")
    ));
    assert!(Section::Privacy.matches(ru, "microphone"));
    assert!(Section::Shortcuts.matches(ru, "omnibox"));
    assert!(Section::General.matches(ru, "kannada"));
    assert!(Section::Appearance.matches(ru, "button hover"));
    assert!(Section::Privacy.matches(ru, "custom rules"));
    assert!(Section::Privacy.matches(ru, "https quad9"));
    assert_eq!(Language::new("pt_PT").code(), "pt-BR");
}

#[test]
fn shell_and_native_key_events_choose_the_same_browser_commands() {
    assert_eq!(
        Shortcut::from_key("KeyT", true, false, false),
        Some(Shortcut::NewTab)
    );
    assert_eq!(Shortcut::from_key("T", false, false, false), None);
    assert_eq!(
        Shortcut::from_key("Tab", true, true, false),
        Some(Shortcut::Cycle(-1))
    );
    assert_eq!(
        Shortcut::from_key("Digit9", true, false, false),
        Some(Shortcut::Index(8))
    );
    assert_eq!(
        Shortcut::from_key("F3", false, true, false),
        Some(Shortcut::FindNext(false))
    );
    assert_eq!(
        Shortcut::from_key("KeyE", true, true, false),
        Some(Shortcut::Picker)
    );
    assert_eq!(
        Shortcut::from_key("ArrowLeft", false, false, true),
        Some(Shortcut::Back)
    );
    assert_eq!(Shortcut::from_key("KeyT", true, false, true), None);
    assert_eq!(Shortcut::from_key("KeyC", true, false, false), None);
}
