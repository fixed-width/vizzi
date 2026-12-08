use super::HumpRank;
use icu_properties::{
    CodePointMapData,
    props::{GeneralCategory, GeneralCategoryGroup},
};
use std::borrow::Cow;
use unicase::UniCase;

pub(super) struct Humps {
    needle: Vec<char>,
    starts: Vec<Option<usize>>,
    ascii: bool,
    case_sensitive: bool,
}

impl Humps {
    pub(super) fn new(input: &str, case_sensitive: bool) -> Option<Self> {
        let mut chars = input.chars();
        if is_mark(chars.next()?) || chars.as_str().is_empty() || !input.chars().all(is_word_char) {
            return None;
        }
        let folded = if case_sensitive {
            Cow::Borrowed(input)
        } else {
            Cow::Owned(UniCase::new(input).to_folded_case())
        };
        let needle: Vec<_> = folded.chars().collect();
        Some(Self {
            starts: vec![None; needle.len()],
            needle,
            ascii: folded.is_ascii(),
            case_sensitive,
        })
    }

    pub(super) fn rank(&mut self, name: &str) -> Option<HumpRank> {
        if self.ascii && name.is_ascii() && !self.ascii_subsequence(name) {
            return None;
        }
        self.starts.fill(None);
        let mut furthest = 0;
        let mut word_index = 0;
        let mut best = None;
        let mut score_word = |word| {
            if let Some(start_word) = self.match_word(word, word_index, &mut furthest) {
                let rank = HumpRank {
                    word_span: word_index - start_word + 1,
                    start_word,
                };
                if rank.word_span == 1 {
                    return Some(rank);
                }
                best = Some(best.map_or(rank, |previous| rank.min(previous)));
            }
            word_index += 1;
            None
        };
        for part in name.split(|ch| !is_word_char(ch)) {
            let mut chars = part
                .char_indices()
                .filter(|&(_, ch)| !is_mark(ch))
                .peekable();
            let Some((mut start, mut previous)) = chars.next() else {
                continue;
            };
            while let Some((end, current)) = chars.next() {
                let next = chars.peek().map(|&(_, ch)| ch);
                if starts_word(previous, current, next) {
                    if let Some(rank) = score_word(&part[start..end]) {
                        return Some(rank);
                    }
                    start = end;
                }
                previous = current;
            }
            if let Some(rank) = score_word(&part[start..]) {
                return Some(rank);
            }
        }
        best
    }

    fn ascii_subsequence(&self, name: &str) -> bool {
        let mut bytes = name.bytes();
        self.needle
            .iter()
            .all(|&expected| bytes.any(|actual| self.fold_ascii(char::from(actual)) == expected))
    }

    fn match_word(&mut self, word: &str, word_index: usize, furthest: &mut usize) -> Option<usize> {
        let folded =
            (!self.case_sensitive && !word.is_ascii()).then(|| UniCase::new(word).to_folded_case());
        let word = folded.as_deref().unwrap_or(word);
        self.starts[0] = Some(word_index);
        let mut completed_start = None;
        // Descending offsets let each prefix use this word once.
        for start in (0..=*furthest).rev() {
            let Some(start_word) = self.starts[start] else {
                continue;
            };
            let length = word
                .chars()
                .zip(&self.needle[start..])
                .take_while(|&(actual, &expected)| self.fold_ascii(actual) == expected)
                .count();
            let mut end = start + length;
            if end == self.needle.len() {
                completed_start = completed_start.max(Some(start_word));
                end -= 1;
            }
            // A later start gives this prefix the shortest span at any future word.
            for reached in &mut self.starts[start + 1..=end] {
                *reached = (*reached).max(Some(start_word));
            }
            *furthest = (*furthest).max(end);
        }
        completed_start
    }

    fn fold_ascii(&self, ch: char) -> char {
        if self.case_sensitive {
            ch
        } else {
            ch.to_ascii_lowercase()
        }
    }
}

fn starts_word(previous: char, current: char, next: Option<char>) -> bool {
    previous.is_numeric() != current.is_numeric()
        || current.is_uppercase()
            && (previous.is_lowercase()
                || previous.is_uppercase() && next.is_some_and(char::is_lowercase))
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || is_mark(ch)
}

fn is_mark(ch: char) -> bool {
    !ch.is_ascii()
        && GeneralCategoryGroup::Mark.contains(CodePointMapData::<GeneralCategory>::new().get(ch))
}
