//! Fixed rules applied to what whisper heard, before anything is pasted:
//! spoken commands ("new line", "comma", "scratch that"), the user's exact
//! replacements ("git hub" → "GitHub") and snippets ("my address" → the
//! address). Unlike the dictionary hint these always apply, and need no model.

use serde::{Deserialize, Serialize};

/// "When whisper writes `heard`, write `write` instead." Missing fields read
/// as empty (and such rules are ignored), so one bad entry in settings.json
/// can't throw away the whole list.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Rule {
    pub heard: String,
    pub write: String,
}

fn is_cjk(c: char) -> bool {
    matches!(c as u32, 0x3040..=0x30FF | 0x3400..=0x9FFF | 0xAC00..=0xD7AF | 0xFF00..=0xFFEF)
}

fn same(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() && !is_cjk(c)
}

fn is_apostrophe(c: char) -> bool {
    c == '\'' || c == '’'
}

/// Does the gap before `text[k]` fall inside a word? Apostrophes ("don't")
/// and decimal points ("3.5") don't end words.
fn inside_word(text: &[char], k: usize) -> bool {
    let at = |i: usize| text.get(i).copied();
    let word = |i: Option<usize>| i.and_then(at).is_some_and(is_word_char);
    let digit = |i: Option<usize>| i.and_then(at).is_some_and(|c| c.is_ascii_digit());
    let (before, here, after) = (k.checked_sub(1), Some(k), Some(k + 1));
    let before2 = k.checked_sub(2);
    (word(before) && word(here))
        || (at(k).is_some_and(is_apostrophe) && word(before) && word(after))
        || (before.and_then(at).is_some_and(is_apostrophe) && word(before2) && word(here))
        || (at(k) == Some('.') && digit(before) && digit(after))
        || (before.and_then(at) == Some('.') && digit(before2) && digit(here))
}

/// Length in chars of a match of `heard` at `text[at..]`: letters compared
/// ignoring case, any run of spaces matching any run of spaces, and whole
/// words only (except in scripts written without spaces).
fn match_at(text: &[char], at: usize, heard: &[char]) -> Option<usize> {
    if heard.first().is_some_and(|c| is_word_char(*c)) && inside_word(text, at) {
        return None;
    }
    let (mut i, mut j) = (at, 0);
    while j < heard.len() {
        if heard[j].is_whitespace() {
            if i >= text.len() || !text[i].is_whitespace() {
                return None;
            }
            while i < text.len() && text[i].is_whitespace() {
                i += 1;
            }
            while j < heard.len() && heard[j].is_whitespace() {
                j += 1;
            }
            continue;
        }
        if i >= text.len() || !same(text[i], heard[j]) {
            return None;
        }
        i += 1;
        j += 1;
    }
    if heard.last().is_some_and(|c| is_word_char(*c)) && inside_word(text, i) {
        return None;
    }
    Some(i - at)
}

fn contains(text: &str, heard: &str) -> bool {
    let (text, heard): (Vec<char>, Vec<char>) = (text.chars().collect(), heard.trim().chars().collect());
    !heard.is_empty() && (0..text.len()).any(|i| match_at(&text, i, &heard).is_some())
}

/// Applies every rule in one pass, longest `heard` first, so a rule's output
/// is never matched again (a rule "Git" → "Git LFS" can't snowball).
/// Snippets also swallow the full stop whisper put after the trigger, when
/// the snippet brings its own ending.
fn apply(text: &str, rules: &[Rule], snippet: bool) -> String {
    let mut rules: Vec<(Vec<char>, &str)> = rules
        .iter()
        .map(|r| (r.heard.trim().chars().collect::<Vec<_>>(), r.write.as_str()))
        .filter(|(h, _)| !h.is_empty())
        .collect();
    if rules.is_empty() {
        return text.to_string();
    }
    rules.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    'outer: while i < chars.len() {
        for (heard, write) in &rules {
            if let Some(len) = match_at(&chars, i, heard) {
                i += len;
                let next = chars.get(i).copied();
                let write = write.trim_end();
                if snippet && next == Some(',') && write.ends_with('.') {
                    // "my address, please": the speaker's comma wins over the
                    // snippet's own full stop.
                    out.push_str(&write[..write.len() - 1]);
                } else {
                    out.push_str(write);
                    let own_ending = write.contains('\n') || write.ends_with(['.', '!', '?']);
                    if snippet && own_ending && next == Some('.') {
                        i += 1;
                    }
                }
                continue 'outer;
            }
        }
        out.push(chars[i]);
        i += 1;
    }
    out
}

pub fn replace(text: &str, rules: &[Rule]) -> String {
    apply(text, rules, false)
}

/// For a model's output: the rules again, except ones whose result contains
/// what they match ("Claude code" → "Claude Code"), which would apply twice.
/// Catches a misspelling the model brought back or introduced.
pub fn replace_again(text: &str, rules: &[Rule]) -> String {
    let safe: Vec<Rule> = rules
        .iter()
        .filter(|r| !r.write.to_lowercase().contains(&r.heard.trim().to_lowercase()))
        .cloned()
        .collect();
    apply(text, &safe, false)
}

/// Expands the snippets whose trigger the user actually said (`spoken`, the
/// text before any model), so a model rephrasing into "my address" can't
/// insert one by accident.
pub fn expand_snippets(text: &str, spoken: &str, snippets: &[Rule]) -> String {
    let said: Vec<Rule> = snippets.iter().filter(|s| contains(spoken, &s.heard)).cloned().collect();
    apply(text, &said, true)
}

// ---------- Spoken commands ----------

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Word(String),
    Punct(char),
    Break(usize),
}

const TRAILING: [char; 6] = [',', '.', ';', ':', '!', '?'];

fn tokenize(text: &str) -> Vec<Token> {
    let mut tokens = Vec::new();
    for chunk in text.split_whitespace() {
        let body = chunk.trim_end_matches(TRAILING);
        if !body.is_empty() {
            tokens.push(Token::Word(body.to_string()));
        }
        tokens.extend(chunk[body.len()..].chars().map(Token::Punct));
    }
    tokens
}

fn render(tokens: &[Token]) -> String {
    let mut out = String::new();
    for t in tokens {
        match t {
            Token::Word(w) => {
                if !out.is_empty() && !out.ends_with('\n') {
                    out.push(' ');
                }
                out.push_str(w);
            }
            Token::Punct(p) => out.push(*p),
            Token::Break(n) => {
                out.truncate(out.trim_end_matches(' ').len());
                out.extend(std::iter::repeat_n('\n', *n));
            }
        }
    }
    out.trim_end_matches(' ').to_string()
}

/// Words after which "period", "colon", "new line"… are ordinary words
/// ("the trial period", "a new line of products"), not commands.
const ORDINARY_AFTER: &[&str] = &[
    "the", "a", "an", "this", "that", "my", "your", "his", "her", "our", "their", "trial", "grace", "waiting",
    "cooling", "same", "each", "per", "free", "billing", "payment", "first", "last", "next", "whole", "time",
];

enum Command {
    Mark(char),
    Break(usize),
    ScratchThat,
}

/// A word as the commands see it: its text, and whether whisper heard a
/// pause after it (punctuation follows, or it ends the dictation).
struct Spoken {
    text: String,
    pause_after: bool,
}

/// The command starting at `words[i]`, and how many words it spans.
fn command(words: &[Spoken], i: usize) -> Option<(Command, usize)> {
    let w = |k: usize| words.get(i + k).map(|s| s.text.to_lowercase()).unwrap_or_default();
    let pair = (w(0), w(1));
    let found = match (pair.0.as_str(), pair.1.as_str()) {
        ("new", "paragraph") => (Command::Break(2), 2),
        ("new", "line") => (Command::Break(1), 2),
        ("newline", _) => (Command::Break(1), 1),
        ("scratch", "that") => (Command::ScratchThat, 2),
        ("question", "mark") => (Command::Mark('?'), 2),
        ("exclamation", "mark" | "point") => (Command::Mark('!'), 2),
        ("full", "stop") => (Command::Mark('.'), 2),
        ("period", _) => (Command::Mark('.'), 1),
        ("comma", _) => (Command::Mark(','), 1),
        ("colon", _) => (Command::Mark(':'), 1),
        ("semicolon", _) => (Command::Mark(';'), 1),
        _ => return None,
    };
    let previous = i.checked_sub(1).and_then(|p| words.get(p)).map(|s| s.text.to_lowercase());
    if !matches!(found.0, Command::ScratchThat) && previous.is_some_and(|p| ORDINARY_AFTER.contains(&p.as_str())) {
        return None;
    }
    // "Period" and "colon" are everyday words too ("the Victorian period
    // was"); only take them as commands where the speaker paused after them.
    let ambiguous = matches!(pair.0.as_str(), "period" | "colon");
    if ambiguous && !words[i].pause_after {
        return None;
    }
    Some(found)
}

fn ends_sentence(t: &Token) -> bool {
    matches!(t, Token::Punct('.' | '!' | '?') | Token::Break(_))
}

/// Capitalises a sentence's first word, leaving words that already carry
/// their own capitals ("iPhone", "eBay") or are addresses alone.
fn capitalize(word: &mut String) {
    if word.chars().skip(1).any(char::is_uppercase) || word.contains(['@', '/']) {
        return;
    }
    let mut chars = word.chars();
    if let Some(first) = chars.next() {
        if first.is_lowercase() {
            *word = first.to_uppercase().collect::<String>() + chars.as_str();
        }
    }
}

/// Carries out "new line", "new paragraph", spoken punctuation and "scratch
/// that" (which removes the sentence before it). Text without commands comes
/// back exactly as it was.
pub fn spoken_commands(text: &str) -> String {
    let tokens = tokenize(text);
    let words: Vec<Spoken> = tokens
        .iter()
        .enumerate()
        .filter_map(|(k, t)| match t {
            Token::Word(w) => Some(Spoken {
                text: w.clone(),
                pause_after: !matches!(tokens.get(k + 1), Some(Token::Word(_))),
            }),
            _ => None,
        })
        .collect();
    if !(0..words.len()).any(|i| command(&words, i).is_some()) {
        return text.to_string();
    }

    let mut out: Vec<Token> = Vec::new();
    let mut word_index = 0;
    let mut skip_words = 0;
    let mut skip_punct = false;
    let mut cap_next = false;
    for token in tokens {
        match token {
            Token::Word(mut word) => {
                let i = word_index;
                word_index += 1;
                if skip_words > 0 {
                    skip_words -= 1;
                    continue;
                }
                skip_punct = false;
                let Some((cmd, span)) = command(&words, i) else {
                    if cap_next {
                        capitalize(&mut word);
                        cap_next = false;
                    }
                    out.push(Token::Word(word));
                    continue;
                };
                skip_words = span - 1;
                // Whisper's own punctuation around a command is just the pause.
                skip_punct = true;
                match cmd {
                    Command::Mark(mark) => {
                        // A comma or full stop whisper put at the pause gives
                        // way to the spoken mark. Real punctuation stays: an
                        // abbreviation's dot ("p.m."), or a "?" or "!" (which
                        // already ends the sentence a spoken "period" would).
                        let abbreviation = matches!(out.iter().rev().nth(1), Some(Token::Word(w)) if w.contains('.'));
                        match out.last() {
                            Some(Token::Punct('?' | '!')) if mark == '.' => {}
                            Some(Token::Punct('?' | '!')) => out.push(Token::Punct(mark)),
                            Some(Token::Punct('.')) if abbreviation => out.push(Token::Punct(mark)),
                            Some(Token::Punct(',' | '.' | ';' | ':')) => {
                                out.pop();
                                out.push(Token::Punct(mark));
                            }
                            Some(_) => out.push(Token::Punct(mark)),
                            None => {}
                        }
                        cap_next = matches!(mark, '.' | '!' | '?');
                    }
                    Command::Break(n) => {
                        if !out.is_empty() {
                            out.push(Token::Break(n));
                        }
                        cap_next = true;
                    }
                    Command::ScratchThat => {
                        // Drop what ended the last sentence (its full stop,
                        // or a line break said just before), then the
                        // sentence itself.
                        while matches!(out.last(), Some(Token::Punct(_) | Token::Break(_))) {
                            out.pop();
                        }
                        while out.last().is_some_and(|t| !ends_sentence(t)) {
                            out.pop();
                        }
                        cap_next = true;
                    }
                }
            }
            Token::Punct(p) => {
                if !skip_punct {
                    out.push(Token::Punct(p));
                }
            }
            Token::Break(_) => {}
        }
    }
    render(&out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rule(heard: &str, write: &str) -> Rule {
        Rule { heard: heard.into(), write: write.into() }
    }

    #[test]
    fn replacements_match_whole_words_ignoring_case() {
        let rules = [rule("git hub", "GitHub"), rule("tex", "TeX")];
        assert_eq!(replace("Push it to Git  hub and tex.", &rules), "Push it to GitHub and TeX.");
        assert_eq!(replace("Texas is far", &rules), "Texas is far");
    }

    #[test]
    fn replacements_never_feed_back_into_themselves() {
        let rules = [rule("Git", "Git LFS")];
        assert_eq!(replace("Git is slow", &rules), "Git LFS is slow");
    }

    #[test]
    fn longer_rules_win() {
        let rules = [rule("claude", "Claude"), rule("claude code", "Claude Code")];
        assert_eq!(replace("open claude code now", &rules), "open Claude Code now");
    }

    #[test]
    fn replacements_work_in_japanese() {
        let rules = [rule("らーしゅ", "ラーシュ")];
        assert_eq!(replace("これはらーしゅです", &rules), "これはラーシュです");
    }

    #[test]
    fn replacements_respect_contractions_and_decimals() {
        assert_eq!(replace("I can't say, can", &[rule("can", "CAN")]), "I can't say, CAN");
        assert_eq!(replace("about 3.5 or 3 of them", &[rule("3", "three")]), "about 3.5 or three of them");
    }

    #[test]
    fn replace_again_skips_rules_that_would_apply_twice() {
        let rules = [rule("Git", "Git LFS"), rule("large files", "LFS")];
        assert_eq!(replace_again("Git LFS and large files", &rules), "Git LFS and LFS");
    }

    #[test]
    fn snippets_expand_and_take_whispers_full_stop() {
        let snippets = [rule("my address", "1 Main St\nSpringfield.")];
        let said = "Ship it to my address.";
        assert_eq!(expand_snippets(said, said, &snippets), "Ship it to 1 Main St\nSpringfield.");
        let short = [rule("my email", "me@example.com")];
        assert_eq!(expand_snippets("It's my email.", "It's my email.", &short), "It's me@example.com.");
        // A comma after the trigger is the speaker's, not a sentence end.
        let said = "Send my address, please";
        assert_eq!(expand_snippets(said, said, &snippets), "Send 1 Main St\nSpringfield, please");
    }

    #[test]
    fn snippets_only_expand_when_spoken() {
        let snippets = [rule("my address", "1 Main St")];
        // A model wrote the trigger phrase; the speaker never said it.
        assert_eq!(expand_snippets("Here is my address", "Here's where I live", &snippets), "Here is my address");
    }

    #[test]
    fn new_line_and_paragraph() {
        assert_eq!(spoken_commands("Hi team, new line. Thanks for the notes."), "Hi team,\nThanks for the notes.");
        assert_eq!(spoken_commands("First part. New paragraph, second part"), "First part.\n\nSecond part");
    }

    #[test]
    fn spoken_punctuation() {
        assert_eq!(spoken_commands("Are you coming question mark"), "Are you coming?");
        assert_eq!(spoken_commands("Milk comma eggs comma bread period"), "Milk, eggs, bread.");
        assert_eq!(spoken_commands("Done period. Next we ship"), "Done. Next we ship");
    }

    #[test]
    fn ordinary_uses_are_left_alone() {
        let text = "The trial period ends soon, and a new line of products ships.";
        assert_eq!(spoken_commands(text), text);
        assert_eq!(spoken_commands("No commands here, at all."), "No commands here, at all.");
        let text = "The Victorian period was long, and a 30-day period follows.";
        assert_eq!(spoken_commands(text), text);
    }

    #[test]
    fn real_punctuation_survives_spoken_marks() {
        assert_eq!(spoken_commands("Done! Period."), "Done!");
        assert_eq!(spoken_commands("See you at 5 p.m. comma OK"), "See you at 5 p.m., OK");
        assert_eq!(spoken_commands("Wait, what? Comma"), "Wait, what?,");
    }

    #[test]
    fn capitals_are_only_added_where_missing() {
        assert_eq!(spoken_commands("Notes new line iPhone first"), "Notes\niPhone first");
        assert_eq!(spoken_commands("Notes new line apples"), "Notes\nApples");
    }

    #[test]
    fn scratch_that_removes_the_last_sentence() {
        assert_eq!(spoken_commands("I'll come Tuesday. Scratch that. I'll come Wednesday."), "I'll come Wednesday.");
        assert_eq!(spoken_commands("Hello there. Bad idea, scratch that, see you soon."), "Hello there. See you soon.");
        assert_eq!(spoken_commands("Hello new line scratch that world"), "World");
    }
}
