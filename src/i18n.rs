//! Translations: `t` for plain strings, `tf` for ones with arguments.

use gpui::SharedString;
use serde_json::Value;
use std::{
    fmt::Display,
    sync::{
        atomic::{AtomicBool, Ordering},
        LazyLock,
    },
};

static ENGLISH: LazyLock<Value> =
    LazyLock::new(|| parse(include_str!("../assets/locales/en.json")));
static TURKISH: LazyLock<Value> =
    LazyLock::new(|| parse(include_str!("../assets/locales/tr.json")));
static IS_TURKISH: AtomicBool = AtomicBool::new(false);

fn parse(text: &str) -> Value {
    serde_json::from_str(text).expect("generated locale file")
}

pub fn set_language(language: &str) {
    IS_TURKISH.store(language == "tr", Ordering::Relaxed);
}

pub fn language() -> &'static str {
    if IS_TURKISH.load(Ordering::Relaxed) {
        "tr"
    } else {
        "en"
    }
}

fn find<'a>(locale: &'a Value, key: &str) -> Option<&'a Value> {
    key.split('.')
        .try_fold(locale, |value, part| value.get(part))
}

/// Falls back to English.
pub fn value(key: &str) -> Option<&'static Value> {
    let current: &'static Value = if language() == "tr" {
        &TURKISH
    } else {
        &ENGLISH
    };
    find(current, key).or_else(|| find(&ENGLISH, key))
}

pub fn t(key: &str) -> SharedString {
    match value(key).and_then(Value::as_str) {
        Some(text) => SharedString::from(text),
        None => SharedString::from(key.to_owned()),
    }
}

/// Fills `{0}`, `{1}`… using the plural form of the first argument.
pub fn tf(key: &str, arguments: &[&dyn Display]) -> SharedString {
    let arguments: Vec<String> = arguments.iter().map(|a| a.to_string()).collect();
    let template = value(key).and_then(|value| {
        let form = match arguments.first().map(String::as_str) {
            Some("0") => "zero",
            Some("1") => "one",
            _ => "other",
        };
        value
            .get(form)
            .or_else(|| value.get("other"))
            .unwrap_or(value)
            .as_str()
    });
    let mut text = template.unwrap_or(key).to_owned();
    for (index, argument) in arguments.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), argument);
    }
    text.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_fill_in_arguments_and_pick_the_form() {
        set_language("en");
        assert_eq!(
            t("gallery.sidebar.openFolder"),
            t("gallery.sidebar.openFolder")
        );
        assert_eq!(tf("gallery.transfer.queue", &[&0]), "Queue");
        assert_eq!(tf("gallery.transfer.queue", &[&3]), "Queue · 3");
        assert_eq!(tf("gallery.transfer.error", &[&1]), "1 error");
        assert_eq!(tf("gallery.transfer.error", &[&2]), "2 errors");
        assert_eq!(t("no.such.key"), "no.such.key");
        assert!(value("transfers.title").is_some());
    }
}
