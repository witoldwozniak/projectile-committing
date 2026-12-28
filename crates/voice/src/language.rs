//! Which language a text is in, as far as the voices have to know.

/// Words that are frequent in one language and don't exist in the other.
const ENGLISH: &[&str] = &[
    "the", "is", "are", "and", "of", "it", "that", "this", "was", "for", "with", "you", "i", "i'll", "i'm", "it's",
    "in", "have", "has", "be", "not", "can", "what", "please", "now", "but", "an", "if", "your", "my", "we", "which",
];
const POLISH: &[&str] = &[
    "nie", "się", "jest", "na", "że", "w", "z", "i", "co", "jak", "ale", "już", "czy", "tak", "są", "dla", "od", "po",
    "za", "ten", "ta", "te", "tego", "był", "było", "teraz", "mam", "masz", "można", "który", "która", "które", "lub",
    "oraz",
];

/// `pl`, `en`, or none when nothing in it tells.
pub fn of(text: &str) -> Option<&'static str> {
    let (mut english, mut polish) = (0, 0);
    for word in text.split(|c: char| !c.is_alphanumeric() && c != '\'' && c != '’') {
        let word = word.to_lowercase().replace('’', "'");
        english += i32::from(ENGLISH.contains(&word.as_str()));
        polish += i32::from(POLISH.contains(&word.as_str()));
        polish += 2 * i32::from(word.contains(['ą', 'ć', 'ę', 'ł', 'ń', 'ó', 'ś', 'ź', 'ż']));
    }
    match english - polish {
        0 => None,
        1.. => Some("en"),
        _ => Some("pl"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn english_and_polish_are_told_apart() {
        assert_eq!(of("The tests pass now."), Some("en"));
        assert_eq!(of("I think it's fine."), Some("en"));
        assert_eq!(of("Otworzyłem pull requesta i czekam na review."), Some("pl"));
        assert_eq!(of("Test nie przechodzi."), Some("pl"));
        assert_eq!(of("OK."), None);
    }
}
