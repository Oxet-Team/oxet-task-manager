//! How well a name fits what someone typed.

/// How well `name` fits, where 0 is best. `also` has other words to find it
/// by, which count less. `None` if a typed word is in neither.
pub fn match_rank(typed: &str, name: &str, also: &str) -> Option<u8> {
    let [typed, name, also] = [typed, name, also].map(str::to_lowercase);
    let words: Vec<&str> = typed.split_whitespace().collect();
    let typed = words.join(" ");
    if typed.is_empty() || name == typed {
        return Some(0);
    }
    if name.starts_with(&typed) {
        return Some(1);
    }
    let rank = |word: &&str| {
        let fits = |text: &str, start: u8| {
            let mut found = text.match_indices(*word).peekable();
            found.peek()?;
            let starts_word = found.any(|(at, _)| {
                let before = text[..at].chars().next_back();
                !before.is_some_and(char::is_alphanumeric)
            });
            Some(if starts_word { start } else { start + 1 })
        };
        // A process ID is part of longer ones, so all of it has to count more.
        let whole = also.split_whitespace().any(|other| other == *word);
        fits(&name, 2)
            .or_else(|| whole.then_some(4))
            .or_else(|| fits(&also, 5))
    };
    // The word that fits worst decides.
    words
        .iter()
        .map(rank)
        .try_fold(0, |worst, rank| Some(worst.max(rank?)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The names that fit, best first.
    fn find<'a>(typed: &str, names: &[(&'a str, &str)]) -> Vec<&'a str> {
        let mut found: Vec<(u8, &str)> = names
            .iter()
            .filter_map(|(name, also)| Some((match_rank(typed, name, also)?, *name)))
            .collect();
        found.sort_by_key(|(rank, _)| *rank);
        found.into_iter().map(|(_, name)| name).collect()
    }

    #[test]
    fn the_closest_name_is_first() {
        let names = [
            ("Weekend task", ""),
            ("Restart", "end"),
            ("End task", ""),
            ("Show the end", ""),
            ("END", ""),
            ("Pause", ""),
        ];
        assert_eq!(
            find("end", &names),
            ["END", "End task", "Show the end", "Weekend task", "Restart"]
        );
    }

    #[test]
    fn every_typed_word_has_to_fit_in_any_order() {
        let names = [("End process tree", ""), ("End task", "")];
        assert_eq!(find("tree end", &names), ["End process tree"]);
        assert_eq!(find("  end   ta ", &names), ["End task"]);
        assert!(find("end nothing", &names).is_empty());
    }

    #[test]
    fn a_word_can_be_in_the_name_and_another_beside_it() {
        let names = [
            ("Google Chrome", "chrome.exe 4120"),
            ("Google Chrome", "chrome.exe 88"),
        ];
        assert_eq!(find("chrome 41", &names).len(), 1);
        assert_eq!(find("chrome.exe", &names).len(), 2);
        assert_eq!(
            match_rank("4120", "Google Chrome", "chrome.exe 4120"),
            Some(4)
        );
        assert_eq!(match_rank("412", "Port 1412", ""), Some(3));
    }

    #[test]
    fn a_whole_word_beside_the_name_beats_a_part_of_one() {
        let names = [
            ("Phone", "phone.exe 6928"),
            ("Service", "service.exe 1692"),
            ("Ping", "ping.exe 692"),
        ];
        assert_eq!(find("692", &names), ["Ping", "Phone", "Service"]);
    }

    #[test]
    fn letters_of_other_languages_work() {
        assert_eq!(match_rank("ÉDI", "Éditeur", ""), Some(1));
        assert_eq!(match_rank("ფა", "ფაილი", ""), Some(1));
        // One letter becomes two in small letters.
        assert!(match_rank("i", "İstanbul", "").is_some());
    }

    #[test]
    fn nothing_typed_fits_everything() {
        assert_eq!(match_rank("  ", "Pause", ""), Some(0));
    }
}
