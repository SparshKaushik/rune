//! Linux and the BSDs: the system's Hunspell dictionary for the user's locale, read by
//! spellbook, else the US English one Rune carries (SCOWL's, as Debian ships it; see
//! `LICENSE-en_US.txt`). Chromium downloads the locale's dictionary instead.

use super::Backend;

struct Hunspell(spellbook::Dictionary);

const AFF: &str = include_str!("en_US.aff");
const DIC: &str = include_str!("en_US.dic");
const DIRS: [&str; 3] = ["/usr/share/hunspell", "/usr/share/myspell", "/usr/share/myspell/dicts"];

pub(super) fn checker() -> Option<Box<dyn Backend>> {
    let system = locale().and_then(|name| {
        DIRS.iter().find_map(|dir| {
            // Not UTF-8 (an older dictionary's `SET ISO8859-1`) fails to read and falls back.
            let read = |ext: &str| std::fs::read_to_string(format!("{dir}/{name}.{ext}")).ok();
            spellbook::Dictionary::new(&read("aff")?, &read("dic")?).ok()
        })
    });
    let dictionary = system.or_else(|| spellbook::Dictionary::new(AFF, DIC).ok())?;
    Some(Box::new(Hunspell(dictionary)))
}

/// The user's locale as Hunspell names its files (`en_US`), from `LC_ALL`, `LC_MESSAGES` or
/// `LANG`.
fn locale() -> Option<String> {
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .find_map(|key| std::env::var_os(key).and_then(|v| v.into_string().ok()).filter(|v| !v.is_empty()))
        .map(|v| v.split(|c: char| c == '.' || c == '@').next().unwrap_or_default().to_owned())
        .filter(|v| !v.is_empty() && v != "C" && v != "POSIX")
}

impl Backend for Hunspell {
    fn correct(&mut self, word: &str) -> bool {
        self.0.check(word)
    }

    fn suggest(&mut self, word: &str) -> Vec<String> {
        let mut out = Vec::new();
        self.0.suggest(word, &mut out);
        out
    }
}
