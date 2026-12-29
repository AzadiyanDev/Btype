use crate::types::{CustomReplacement, DigitPolicy, PostProcConfig};

const ZWNJ: char = '\u{200C}';

const PREFIX_STOPWORDS: &[&str] = &["و", "یا", "که", "در", "به", "از", "با", "را", "تا", "هم"];
const SUFFIX_BLOCKED_PREV: &[&str] = &["و", "یا", "که", "در", "به", "از", "با", "را"];

const PLURAL_DEGREE_SUFFIXES: &[&str] = &[
    "ها",
    "های",
    "هایی",
    "هایم",
    "هایت",
    "هایش",
    "هایمان",
    "هایتان",
    "هایشان",
    "تر",
    "ترین",
];

const SILENT_HE_ENCLITICS: &[&str] = &["ام", "ای", "ایم", "اید", "اند", "اش", "ات", "اشان"];

/// Common Persian words ending in consonant (non-silent) `ه` that MUST NOT fuse with `است`.
const NON_SILENT_HE_WORDS: &[&str] = &[
    "ماه",
    "راه",
    "شاه",
    "کوه",
    "ده",
    "به",
    "نه",
    "چاه",
    "گاه",
    "آگاه",
    "گناه",
    "پناه",
    "سیاه",
    "کوتاه",
    "نگاه",
    "سپاه",
    "کلاه",
    "گیاه",
    "همراه",
    "اشتباه",
];

/// Leading tokens that MUST be held back by `LivePrefixLock` when sitting at the
/// lockable frontier so Persian `می‌`/`نمی‌` prefixes and 2-word voice commands never split.
const HOLDBACK_PREFIXES: &[&str] = &[
    "می",
    "نمی",
    "کلمه",
    "خط",
    "سر",
    "پاراگراف",
    "علامت",
    "دو",
    "literal",
    "new",
    "full",
    "question",
    "exclamation",
];

/// Returns `true` if `token` should be held back for 1 additional word before live OS injection.
pub fn is_holdback_prefix(token: &str) -> bool {
    let trimmed = token.trim();
    HOLDBACK_PREFIXES
        .iter()
        .any(|p| trimmed.eq_ignore_ascii_case(p))
}

/// Audit record returned alongside post-processed text to support Studio raw-text toggle / undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostProcResult {
    pub raw: String,
    pub formatted: String,
    pub applied_commands: Vec<String>,
}

/// Microsecond-level `O(n)` single-pass Persian & English post-processor (zero regexes).
#[derive(Debug, Clone)]
pub struct PersianPostProcessor {
    config: PostProcConfig,
}

impl Default for PersianPostProcessor {
    fn default() -> Self {
        Self::new(PostProcConfig::default())
    }
}

impl PersianPostProcessor {
    pub fn new(config: PostProcConfig) -> Self {
        Self { config }
    }

    pub fn config(&self) -> &PostProcConfig {
        &self.config
    }

    pub fn update_config(&mut self, config: PostProcConfig) {
        self.config = config;
    }

    /// Processes a streaming `Partial.open` slice (suppresses trailing standalone voice-command
    /// mutation on the final token while still applying character and ZWNJ normalization).
    pub fn process_streaming(&self, words: &[String]) -> Vec<String> {
        let joined = words.join(" ");
        let res = self.process_internal(&joined, true);
        split_preserving_newlines(&res.formatted)
    }

    /// Processes a finalized utterance string into formatted text + audit record.
    pub fn process_utterance(&self, raw: &str) -> PostProcResult {
        self.process_internal(raw, false)
    }

    fn process_internal(&self, raw: &str, streaming: bool) -> PostProcResult {
        let canonical = canonicalize_chars(raw, self.config.digit_policy);
        let mut tokens: Vec<String> = canonical
            .split([' ', '\t'])
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();

        // Step 1: Bilingual Persian <-> ASCII boundary spacing on glued tokens
        let mut spaced_tokens: Vec<String> = Vec::with_capacity(tokens.len());
        for tok in tokens.drain(..) {
            if is_url_or_email(&tok) {
                spaced_tokens.push(tok);
            } else {
                split_bilingual_boundaries(&tok, &mut spaced_tokens);
            }
        }

        // Step 2: Reversible Voice Commands (with "کلمه " / "literal " escape)
        let mut applied_commands = Vec::new();
        let after_cmds = if self.config.voice_commands_enabled {
            apply_voice_commands(&spaced_tokens, streaming, &mut applied_commands)
        } else {
            spaced_tokens
        };

        // Step 3: Idempotent Persian ZWNJ normalization
        let after_zwnj = if self.config.zwnj_enabled {
            apply_zwnj_rules(&after_cmds, self.config.zwnj_ast_after_he)
        } else {
            after_cmds
        };

        // Step 4: Clean punctuation & bracket spacing
        let assembled = assemble_with_punctuation(&after_zwnj);

        // Step 5: User-defined custom phrase replacements (exact token/phrase boundary match)
        let formatted = if self.config.custom_replacements.is_empty() {
            assembled
        } else {
            apply_custom_replacements(&assembled, &self.config.custom_replacements)
        };

        PostProcResult {
            raw: raw.to_string(),
            formatted,
            applied_commands,
        }
    }
}

/// Folds Arabic/Persian variants and digits into canonical Persian form for SQLite FTS5 search.
pub fn fold_for_search(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for ch in input.chars() {
        match ch {
            '\u{064A}' | '\u{0649}' => out.push('\u{06CC}'), // ي / ى -> ی
            '\u{0643}' => out.push('\u{06A9}'),              // ك -> ک
            '\u{0660}'..='\u{0669}' => {
                // Arabic-Indic ٠-٩ -> ASCII 0-9 for uniform folding
                let d = (ch as u32) - 0x0660;
                out.push(char::from_u32('0' as u32 + d).unwrap_or(ch));
            }
            '\u{06F0}'..='\u{06F9}' => {
                // Persian ۰-۹ -> ASCII 0-9 for uniform folding
                let d = (ch as u32) - 0x06F0;
                out.push(char::from_u32('0' as u32 + d).unwrap_or(ch));
            }
            ZWNJ => out.push(' '),
            other => {
                for lc in other.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
}

fn canonicalize_chars(input: &str, digit_policy: DigitPolicy) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_zwnj = false;

    for ch in input.chars() {
        let mapped = match ch {
            '\u{064A}' | '\u{0649}' => '\u{06CC}', // ي / ى -> ی
            '\u{0643}' => '\u{06A9}',              // ك -> ک
            '\u{0660}'..='\u{0669}' => {
                let d = (ch as u32) - 0x0660;
                match digit_policy {
                    DigitPolicy::AsciiDigits => char::from_u32('0' as u32 + d).unwrap_or(ch),
                    DigitPolicy::PreserveModel | DigitPolicy::PersianDigits => {
                        char::from_u32(0x06F0 + d).unwrap_or(ch)
                    }
                }
            }
            '\u{06F0}'..='\u{06F9}' => {
                let d = (ch as u32) - 0x06F0;
                match digit_policy {
                    DigitPolicy::AsciiDigits => char::from_u32('0' as u32 + d).unwrap_or(ch),
                    DigitPolicy::PreserveModel | DigitPolicy::PersianDigits => ch,
                }
            }
            '0'..='9' => {
                let d = (ch as u32) - ('0' as u32);
                match digit_policy {
                    DigitPolicy::PersianDigits => char::from_u32(0x06F0 + d).unwrap_or(ch),
                    DigitPolicy::PreserveModel | DigitPolicy::AsciiDigits => ch,
                }
            }
            other => other,
        };

        if mapped == ZWNJ {
            if prev_zwnj {
                continue;
            }
            prev_zwnj = true;
            out.push(ZWNJ);
        } else {
            prev_zwnj = false;
            out.push(mapped);
        }
    }

    // Strip orphan ZWNJs adjacent to whitespace or punctuation
    let chars: Vec<char> = out.chars().collect();
    let mut cleaned = String::with_capacity(out.len());
    for (i, &ch) in chars.iter().enumerate() {
        if ch == ZWNJ {
            let prev_ok = i > 0 && is_persian_letter(chars[i - 1]);
            let next_ok = i + 1 < chars.len() && is_persian_letter(chars[i + 1]);
            if !(prev_ok && next_ok) {
                continue;
            }
        }
        cleaned.push(ch);
    }
    cleaned
}

#[inline]
fn is_persian_letter(ch: char) -> bool {
    matches!(
        ch,
        '\u{0621}'..='\u{063A}'
            | '\u{0641}'..='\u{064A}'
            | '\u{067E}'
            | '\u{0686}'
            | '\u{0698}'
            | '\u{06A9}'
            | '\u{06AF}'
            | '\u{06C0}'
            | '\u{06CC}'
    )
}

#[inline]
fn is_url_or_email(tok: &str) -> bool {
    tok.contains("://") || tok.contains('@') || tok.starts_with("www.")
}

fn split_bilingual_boundaries(tok: &str, out: &mut Vec<String>) {
    let mut cur = String::new();
    let mut prev_script: u8 = 0; // 0=other, 1=persian, 2=ascii_alnum

    for ch in tok.chars() {
        let cur_script = if is_persian_letter(ch) {
            1
        } else if ch.is_ascii_alphanumeric() {
            2
        } else {
            0
        };

        if ((prev_script == 1 && cur_script == 2) || (prev_script == 2 && cur_script == 1))
            && !cur.is_empty()
        {
            out.push(std::mem::take(&mut cur));
        }
        cur.push(ch);
        if cur_script != 0 {
            prev_script = cur_script;
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
}

fn apply_voice_commands(
    tokens: &[String],
    streaming: bool,
    applied: &mut Vec<String>,
) -> Vec<String> {
    let mut out = Vec::with_capacity(tokens.len());
    let mut i = 0usize;

    while i < tokens.len() {
        let cur = tokens[i].as_str();
        let next = tokens.get(i + 1).map(String::as_str);

        // Literal escape: "کلمه <word>" or "literal <word>"
        if (cur == "کلمه" || cur.eq_ignore_ascii_case("literal")) && next.is_some() {
            if let Some(escaped) = next {
                out.push(escaped.to_string());
                i += 2;
                continue;
            }
        }

        // In streaming mode, avoid rewriting the very last token if it might be a partial command
        if streaming && i + 1 == tokens.len() {
            out.push(cur.to_string());
            i += 1;
            continue;
        }

        // 2-word commands first
        if let Some(nxt) = next {
            let two_word = match (cur, nxt) {
                ("علامت", "سوال") | ("علامت", "سؤال") => Some("؟"),
                ("علامت", "تعجب") => Some("!"),
                ("دو", "نقطه") => Some(":"),
                ("خط", "جدید") | ("سر", "خط") => Some("\n"),
                ("پاراگراف", "جدید") => Some("\n\n"),
                _ => match (
                    cur.to_ascii_lowercase().as_str(),
                    nxt.to_ascii_lowercase().as_str(),
                ) {
                    ("full", "stop") => Some("."),
                    ("question", "mark") => Some("?"),
                    ("exclamation", "mark") => Some("!"),
                    ("new", "line") => Some("\n"),
                    ("new", "paragraph") => Some("\n\n"),
                    _ => None,
                },
            };
            if let Some(rep) = two_word {
                applied.push(format!("{cur} {nxt} -> {rep:?}"));
                out.push(rep.to_string());
                i += 2;
                continue;
            }
        }

        // 1-word commands
        let one_word = match cur {
            "نقطه" => Some("."),
            "ویرگول" => Some("،"),
            _ => match cur.to_ascii_lowercase().as_str() {
                "period" => Some("."),
                "comma" => Some(","),
                _ => None,
            },
        };
        if let Some(rep) = one_word {
            applied.push(format!("{cur} -> {rep:?}"));
            out.push(rep.to_string());
            i += 1;
            continue;
        }

        out.push(cur.to_string());
        i += 1;
    }

    out
}

fn apply_zwnj_rules(tokens: &[String], zwnj_ast_after_he: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(tokens.len());
    let mut i = 0usize;

    while i < tokens.len() {
        let cur = tokens[i].as_str();

        // Rule A: Verbal prefixes ("می" | "نمی") + SPACE + Persian word (not stopword)
        if (cur == "می" || cur == "نمی") && i + 1 < tokens.len() {
            let nxt = tokens[i + 1].as_str();
            let starts_persian = nxt.chars().next().is_some_and(is_persian_letter);
            if starts_persian && !PREFIX_STOPWORDS.contains(&nxt) {
                let mut combined = String::with_capacity(cur.len() + 3 + nxt.len());
                combined.push_str(cur);
                combined.push(ZWNJ);
                combined.push_str(nxt);
                out.push(combined);
                i += 2;
                continue;
            }
        }

        // Rule B: Suffixes & silent-he enclitics attached to previous emitted token
        if let Some(prev) = out.last_mut() {
            let prev_last_char = prev.chars().last();
            let prev_is_persian = prev_last_char.is_some_and(is_persian_letter);
            let prev_not_blocked = !SUFFIX_BLOCKED_PREV.contains(&prev.as_str());

            let attach_plural_degree =
                prev_is_persian && prev_not_blocked && PLURAL_DEGREE_SUFFIXES.contains(&cur);

            let prev_ends_silent_he =
                prev_last_char == Some('ه') && !NON_SILENT_HE_WORDS.contains(&prev.as_str());
            let attach_enclitic = prev_ends_silent_he && SILENT_HE_ENCLITICS.contains(&cur);
            let attach_ast = prev_ends_silent_he && zwnj_ast_after_he && cur == "است";

            if attach_plural_degree || attach_enclitic || attach_ast {
                prev.push(ZWNJ);
                prev.push_str(cur);
                i += 1;
                continue;
            }
        }

        out.push(cur.to_string());
        i += 1;
    }

    out
}

fn is_closing_punct(tok: &str) -> bool {
    matches!(
        tok,
        "،" | "؛" | "؟" | "." | "," | ";" | "?" | "!" | ":" | ")" | "]" | "»"
    )
}

fn is_opening_bracket(tok: &str) -> bool {
    matches!(tok, "(" | "[" | "«")
}

fn assemble_with_punctuation(tokens: &[String]) -> String {
    let mut out = String::new();
    let mut after_newline = true;
    let mut after_open_bracket = false;

    for tok in tokens {
        if tok == "\n" || tok == "\n\n" {
            out.push_str(tok);
            after_newline = true;
            after_open_bracket = false;
            continue;
        }

        if is_closing_punct(tok) {
            out.push_str(tok);
            after_newline = false;
            after_open_bracket = false;
            continue;
        }

        if !out.is_empty() && !after_newline && !after_open_bracket {
            out.push(' ');
        }

        out.push_str(tok);
        after_newline = false;
        after_open_bracket = is_opening_bracket(tok);
    }

    out
}

fn split_preserving_newlines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    text.split(' ')
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

fn is_word_boundary_char(ch: char) -> bool {
    ch.is_whitespace() || is_closing_punct(&ch.to_string()) || is_opening_bracket(&ch.to_string())
}

fn apply_custom_replacements(text: &str, rules: &[CustomReplacement]) -> String {
    let mut current = text.to_string();
    for rule in rules {
        let needle_raw = rule.from.trim();
        if needle_raw.is_empty() {
            continue;
        }
        let needle = canonicalize_chars(needle_raw, DigitPolicy::PreserveModel);
        if needle.is_empty() {
            continue;
        }
        let replacement = rule.to.trim();
        let needle_lower = needle.to_lowercase();
        let mut out = String::with_capacity(current.len());
        let chars: Vec<(usize, char)> = current.char_indices().collect();
        let mut ci = 0usize;

        while ci < chars.len() {
            let (byte_pos, ch) = chars[ci];
            let at_start = ci == 0 || is_word_boundary_char(chars[ci - 1].1);
            if at_start {
                let slice = &current[byte_pos..];
                // Try matching the same number of characters as `needle_lower`
                let n_chars = needle_lower.chars().count();
                if ci + n_chars <= chars.len() {
                    let end_byte = if ci + n_chars == chars.len() {
                        current.len()
                    } else {
                        chars[ci + n_chars].0
                    };
                    let end_ok = ci + n_chars == chars.len()
                        || is_word_boundary_char(chars[ci + n_chars].1);
                    if end_ok && slice[..end_byte - byte_pos].to_lowercase() == needle_lower {
                        out.push_str(replacement);
                        ci += n_chars;
                        continue;
                    }
                }
            }
            out.push(ch);
            ci += 1;
        }
        current = out;
    }
    current
}
