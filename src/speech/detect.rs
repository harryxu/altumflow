use crate::Language;

pub(super) fn language(text: &str) -> Language {
    let sample: String = text.chars().take(512).collect();
    let mut han = false;
    for c in sample.chars() {
        match c {
            '\u{3040}'..='\u{30ff}' | '\u{ff66}'..='\u{ff9f}' => return Language::Japanese,
            '\u{ac00}'..='\u{d7af}' | '\u{1100}'..='\u{11ff}' | '\u{3130}'..='\u{318f}' => {
                return Language::Korean;
            }
            '\u{3400}'..='\u{9fff}' => han = true,
            _ => {}
        }
    }
    if han {
        return Language::Chinese;
    }
    let lower = sample.to_lowercase();
    if lower.contains(['ä', 'ö', 'ü', 'ß']) {
        return Language::German;
    }
    if lower.contains([
        'à', 'â', 'ç', 'é', 'è', 'ê', 'ë', 'î', 'ï', 'ô', 'ù', 'û', 'œ',
    ]) {
        return Language::French;
    }
    for word in lower.split(|c: char| !c.is_alphabetic()) {
        match word {
            "bonjour" | "merci" | "salut" | "une" | "les" | "des" | "vous" | "je" | "nous"
            | "dans" | "pour" | "avec" => return Language::French,
            "hallo" | "danke" | "guten" | "ich" | "wir" | "ist" | "der" | "das" | "ein"
            | "eine" | "und" | "nicht" => return Language::German,
            _ => {}
        }
    }
    Language::English
}
