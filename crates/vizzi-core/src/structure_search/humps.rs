use icu_properties::{
    CodePointMapData,
    props::{GeneralCategory, GeneralCategoryGroup},
};
use std::{borrow::Cow, cmp::Reverse};
use unicase::UniCase;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct HumpRank {
    skipped_words: usize,
    matched_capitals: Reverse<usize>,
    matched_words: usize,
    start_word: usize,
    reaches_end: Reverse<bool>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Prefix {
    end_without_gaps: usize,
    matched_capitals: usize,
    matched_words: Reverse<usize>,
}

pub(super) struct Humps {
    needle: Vec<char>,
    capitals: Vec<bool>,
    max_matched_capitals: usize,
    prefixes: Vec<Option<Prefix>>,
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
        let capitals = if input.chars().any(char::is_uppercase) {
            capital_positions(input, case_sensitive)
        } else {
            Vec::new()
        };
        let max_matched_capitals = capitals.iter().filter(|&&capital| capital).count();
        Some(Self {
            prefixes: vec![None; needle.len()],
            needle,
            capitals,
            max_matched_capitals,
            ascii: folded.is_ascii(),
            case_sensitive,
        })
    }

    pub(super) fn rank(&mut self, name: &str) -> Option<HumpRank> {
        if self.ascii && name.is_ascii() && !self.ascii_subsequence(name) {
            return None;
        }
        self.prefixes.fill(None);
        let mut furthest = 0;
        let mut word_index = 0;
        let mut best = None;
        let max_matched_capitals = Reverse(self.max_matched_capitals);
        let mut score_word = |word, at_name_end| {
            if let Some(rank) = self.match_word(word, word_index, at_name_end, &mut furthest) {
                if rank.matched_words == 1 && rank.matched_capitals == max_matched_capitals {
                    return Some(rank);
                }
                best = Some(best.map_or(rank, |previous| rank.min(previous)));
            }
            word_index += 1;
            None
        };
        let mut parts = name.split(|ch| !is_word_char(ch)).peekable();
        while let Some(part) = parts.next() {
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
                    if let Some(rank) = score_word(&part[start..end], false) {
                        return Some(rank);
                    }
                    start = end;
                }
                previous = current;
            }
            if let Some(rank) = score_word(&part[start..], parts.peek().is_none()) {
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

    fn match_word(
        &mut self,
        word: &str,
        word_index: usize,
        at_name_end: bool,
        furthest: &mut usize,
    ) -> Option<HumpRank> {
        let starts_with_capital = !self.capitals.is_empty() && word.starts_with(char::is_uppercase);
        let folded =
            (!self.case_sensitive && !word.is_ascii()).then(|| UniCase::new(word).to_folded_case());
        let word = folded.as_deref().unwrap_or(word);
        self.prefixes[0] = Some(Prefix {
            end_without_gaps: word_index,
            ..Prefix::default()
        });
        let mut best = None;
        // Descending offsets let each prefix use this word once.
        for start in (0..=*furthest).rev() {
            let Some(mut prefix) = self.prefixes[start] else {
                continue;
            };
            let length = word
                .chars()
                .zip(&self.needle[start..])
                .take_while(|&(actual, &expected)| self.fold_ascii(actual) == expected)
                .count();
            if length == 0 {
                continue;
            }
            if starts_with_capital && self.capitals.get(start) == Some(&true) {
                prefix.matched_capitals += 1;
            }
            prefix.end_without_gaps += 1;
            prefix.matched_words.0 += 1;
            let mut end = start + length;
            if end == self.needle.len() {
                let rank = HumpRank {
                    skipped_words: word_index + 1 - prefix.end_without_gaps,
                    matched_capitals: Reverse(prefix.matched_capitals),
                    matched_words: prefix.matched_words.0,
                    start_word: prefix.end_without_gaps - prefix.matched_words.0,
                    reaches_end: Reverse(at_name_end && word.chars().nth(length).is_none()),
                };
                best = Some(best.map_or(rank, |previous| rank.min(previous)));
                end -= 1;
            }
            // A larger end without gaps means fewer skipped words at any later completion.
            for reached in &mut self.prefixes[start + 1..=end] {
                *reached = (*reached).max(Some(prefix));
            }
            *furthest = (*furthest).max(end);
        }
        best
    }

    fn fold_ascii(&self, ch: char) -> char {
        if self.case_sensitive {
            ch
        } else {
            ch.to_ascii_lowercase()
        }
    }
}

fn capital_positions(input: &str, case_sensitive: bool) -> Vec<bool> {
    input
        .chars()
        .flat_map(|ch| {
            let width = if case_sensitive || ch.is_ascii() {
                1
            } else {
                let mut utf8 = [0; 4];
                UniCase::new(ch.encode_utf8(&mut utf8))
                    .to_folded_case()
                    .chars()
                    .count()
            };
            (0..width).map(move |offset| offset == 0 && ch.is_uppercase())
        })
        .collect()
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
