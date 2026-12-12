//! Text a program wrote in more than one language: the `Text` values of `std/core`.
//!
//! The compiler's own words come from the catalogs; a theory's come from the program, as
//! English and a map of translations. Such a text rides in a [`crate::Message`] argument
//! like any other and is resolved by the [`crate::Catalog`] that renders the message, so
//! the language is chosen where the message is shown, not where it was made.

/// English, always there, and the translations the program gave, by language code.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Default)]
pub struct Localized {
    pub en: String,
    pub translations: Vec<(String, String)>,
}

/// Marks an argument as an encoded [`Localized`]. Control characters cannot come from a
/// catalog, and a program's strings that hold them are only misread, never unsafe.
const START: char = '\u{2}';
const ENTRY: char = '\u{1e}';
const SEPARATOR: char = '\u{1d}';

/// Whether a language code asked for is served by one a text has: exactly, or by its
/// language part (`ja-JP` and `ja_JP.UTF-8` by `ja`). Case does not matter.
pub fn language_matches(wanted: &str, offered: &str) -> bool {
    let normalize = |code: &str| code.replace('_', "-").to_ascii_lowercase();
    let wanted = normalize(wanted.split('.').next().unwrap_or(wanted));
    let offered = normalize(offered);
    wanted == offered || wanted.split('-').next() == Some(offered.as_str())
}

impl Localized {
    /// English only.
    pub fn plain(text: impl Into<String>) -> Localized {
        Localized {
            en: text.into(),
            translations: Vec::new(),
        }
    }

    /// The text for a language: its own translation, the one for its language part, or
    /// English.
    pub fn pick(&self, language: &str) -> &str {
        let exact = self
            .translations
            .iter()
            .find(|(code, _)| code.replace('_', "-").eq_ignore_ascii_case(&language.replace('_', "-")));
        exact
            .or_else(|| self.translations.iter().find(|(code, _)| language_matches(language, code)))
            .map(|(_, text)| text.as_str())
            .unwrap_or(&self.en)
    }

    /// Reads back an argument made by [`crate::Message::localized`]; any other string
    /// is English only.
    pub fn from_argument(argument: &str) -> Localized {
        Localized::decode(argument).unwrap_or_else(|| Localized::plain(argument))
    }

    pub(crate) fn encode(&self) -> String {
        let mut out = String::new();
        out.push(START);
        out.push_str(&self.en);
        for (code, text) in &self.translations {
            out.push(ENTRY);
            out.push_str(code);
            out.push(SEPARATOR);
            out.push_str(text);
        }
        out
    }

    pub(crate) fn decode(text: &str) -> Option<Localized> {
        let rest = text.strip_prefix(START)?;
        let mut parts = rest.split(ENTRY);
        let en = parts.next().unwrap_or_default().to_string();
        let translations = parts
            .filter_map(|entry| {
                let (code, text) = entry.split_once(SEPARATOR)?;
                Some((code.to_string(), text.to_string()))
            })
            .collect();
        Some(Localized { en, translations })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn picks_a_language_or_english() {
        let text = Localized {
            en: "the root is not in the key".into(),
            translations: vec![("ja".into(), "ルートがキーにありません".into()), ("pt-BR".into(), "a fundamental".into())],
        };
        assert_eq!(text.pick("ja"), "ルートがキーにありません");
        assert_eq!(text.pick("ja_JP.UTF-8"), "ルートがキーにありません");
        assert_eq!(text.pick("pt_br"), "a fundamental");
        assert_eq!(text.pick("de"), "the root is not in the key");
        assert_eq!(Localized::decode(&text.encode()), Some(text));
        assert_eq!(Localized::decode("plain"), None);
    }
}
