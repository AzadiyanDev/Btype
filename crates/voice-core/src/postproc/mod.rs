use crate::types::{CustomReplacement, DigitPolicy, PostProcConfig, WritingStyle};

const ZWNJ: char = '\u{200C}';

const PREFIX_STOPWORDS: &[&str] = &["و", "یا", "که", "در", "به", "از", "با", "را", "تا", "هم"];
const BI_STOPWORDS: &[&str] = &[
    "و",
    "یا",
    "که",
    "در",
    "به",
    "از",
    "با",
    "را",
    "تا",
    "هم",
    "این",
    "آن",
    "من",
    "تو",
    "او",
    "ما",
    "شما",
    "آنها",
    "آن\u{200C}ها",
    "است",
    "بود",
    "شد",
    "شده",
    "شود",
    "هست",
    "نیست",
    "می",
    "نمی",
];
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
    "تری",
    "ترین",
];

const SILENT_HE_ENCLITICS: &[&str] = &["ام", "ای", "ایم", "اید", "اند", "اش", "ات", "اشان", "ایست"];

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
    "گروه",
    "توجیه",
    "تشبیه",
    "تنبیه",
    "رفاه",
    "گواه",
    "تباه",
    "انبوه",
    "شکوه",
    "اندوه",
    "پژوه",
    "زره",
    "گره",
];

/// Productive consonant-`ه` compound endings (`دانشگاه`, `فروشگاه`, `پادشاه`, `خیرخواه`, `خبرنگاه`, ...).
const NON_SILENT_HE_SUFFIXES: &[&str] = &["گاه", "شاه", "خواه", "نگاه", "پژوه"];

/// Universally accepted Persian Academy `به` + adverbial ZWNJ second words.
const BE_ZWNJ_SECOND: &[&str] = &[
    "طور",
    "طوری",
    "صورت",
    "ویژه",
    "خصوص",
    "عنوان",
    "راحتی",
    "سادگی",
    "سرعت",
    "زودی",
    "تازگی",
    "درستی",
    "خوبی",
    "شدت",
    "کلی",
    "ندرت",
    "علاوه",
    "رغم",
    "محض",
    "مراتب",
    "نحوی",
    "عبارت",
    "اصطلاح",
    "روز",
    "روزرسانی",
    "موقع",
    "مناسبت",
    "سختی",
    "آسانی",
    "راستی",
    "نوعی",
    "اندازه",
];

const HICH_ZWNJ_SECOND: &[&str] = &[
    "کس", "کسی", "چیز", "چیزی", "وقت", "کدام", "یک", "گونه", "گاه", "جا",
];

const DEMONSTRATIVE_ZWNJ_SECOND: &[&str] = &["طور", "طوری", "گونه", "قدر"];

/// Unambiguous English hesitation fillers (ASCII case-insensitive).
const ENGLISH_FILLERS: &[&str] = &["um", "uh", "uhh", "umm", "erm", "hmm"];

/// Unambiguous Persian hesitation fillers (elongated forms only for `اوم`/`هوم` so loanwords like
/// `"دکمه هوم"` stay intact).
const PERSIAN_FILLERS: &[&str] = &[
    "اممم",
    "امم",
    "آممم",
    "آمم",
    "اومم",
    "اوممم",
    "هومم",
    "هوممم",
    "آآآ",
    "ااا",
];

/// Legitimate Persian reduplications that MUST NOT be collapsed as duplicate stutters.
const PERSIAN_REDUPLICATIONS: &[&str] = &[
    "کم", "آرام", "تند", "خوب", "دانه", "دونه", "تکه", "ذره", "قطره", "رفته", "گاه", "پشت", "تک",
    "یکی", "خرد", "نرم", "یواش", "هزار", "سال", "روز", "شب", "جدا", "پاره", "ریز", "درشت", "گام",
    "قدم", "نم", "لنگ", "دسته", "موج", "صف", "نفس", "سریع", "خیلی",
];

/// Canonical developer, technical, and brand terms (matched case-insensitively).
const TECH_VOCABULARY: &[&str] = &[
    "GitHub",
    "GitLab",
    "JavaScript",
    "TypeScript",
    "WebGL",
    "WebGL2",
    "OpenAI",
    "ChatGPT",
    "Claude",
    "Gemini",
    "Next.js",
    "Node.js",
    "React",
    "PostgreSQL",
    "SQLite",
    "MongoDB",
    "GraphQL",
    "macOS",
    "iOS",
    "iPhone",
    "iPad",
    "YouTube",
    "LinkedIn",
    "WhatsApp",
    "Telegram",
    "Docker",
    "Kubernetes",
    "Linux",
    "Wayland",
    "Windows",
    "Python",
    "Rust",
    "Tauri",
    "Btype",
    "API",
    "URL",
    "HTTP",
    "HTTPS",
    "JSON",
    "YAML",
    "HTML",
    "CSS",
    "SQL",
    "CPU",
    "GPU",
    "RAM",
    "SDK",
    "CLI",
    "UI",
    "UX",
    "AI",
    "LLM",
    "SSH",
    "JWT",
    "OAuth",
    "UTF-8",
    "npm",
    "pnpm",
];

/// Lowercase brands that auto-capitalization must not title-case at sentence start.
const LOWERCASE_BRANDS: &[&str] = &["npm", "pnpm"];

const PERSIAN_INTERROGATIVES: &[&str] = &[
    "آیا",
    "چرا",
    "چطور",
    "چگونه",
    "کجا",
    "کجاست",
    "چقدر",
    "کدام",
    "مگر",
    "کی",
];

const ENGLISH_INTERROGATIVES: &[&str] = &[
    "what",
    "what's",
    "where",
    "where's",
    "when",
    "when's",
    "why",
    "why's",
    "how",
    "how's",
    "who",
    "who's",
    "whom",
    "whose",
    "which",
    "is",
    "isn't",
    "are",
    "aren't",
    "was",
    "wasn't",
    "were",
    "weren't",
    "do",
    "don't",
    "does",
    "doesn't",
    "did",
    "didn't",
    "can",
    "can't",
    "could",
    "couldn't",
    "will",
    "won't",
    "would",
    "wouldn't",
    "should",
    "shouldn't",
    "have",
    "haven't",
    "has",
    "hasn't",
];

/// Leading tokens that MUST be held back by `LivePrefixLock` when sitting at the
/// lockable frontier so Persian `می‌`/`نمی‌`/`بی‌` prefixes and 2-word voice commands never split.
const HOLDBACK_PREFIXES: &[&str] = &[
    "می",
    "نمی",
    "بی",
    "کلمه",
    "نقطه",
    "علامت",
    "دو",
    "سه",
    "خط",
    "سر",
    "پاراگراف",
    "ات",
    "پرانتز",
    "گیومه",
    "باز",
    "بسته",
    "نقل",
    "براکت",
    "بولت",
    "آیتم",
    "مورد",
    "literal",
    "full",
    "question",
    "exclamation",
    "em",
    "at",
    "open",
    "close",
    "new",
    "bullet",
    "tab",
];

/// 2-word voice command pairs `(first, second)` used both for streaming holdback lookahead
/// and synchronization with `apply_voice_commands`.
const TWO_WORD_VOICE_COMMANDS: &[(&str, &str)] = &[
    ("نقطه", "ویرگول"),
    ("علامت", "سوال"),
    ("علامت", "سؤال"),
    ("علامت", "تعجب"),
    ("دو", "نقطه"),
    ("سه", "نقطه"),
    ("خط", "تیره"),
    ("ات", "ساین"),
    ("پرانتز", "باز"),
    ("پرانتز", "بسته"),
    ("گیومه", "باز"),
    ("باز", "گیومه"),
    ("گیومه", "بسته"),
    ("بسته", "گیومه"),
    ("نقل", "قول"),
    ("براکت", "باز"),
    ("براکت", "بسته"),
    ("خط", "جدید"),
    ("سر", "خط"),
    ("پاراگراف", "جدید"),
    ("بولت", "پوینت"),
    ("آیتم", "جدید"),
    ("مورد", "جدید"),
    ("full", "stop"),
    ("question", "mark"),
    ("exclamation", "mark"),
    ("exclamation", "point"),
    ("em", "dash"),
    ("at", "sign"),
    ("open", "parenthesis"),
    ("open", "paren"),
    ("close", "parenthesis"),
    ("close", "paren"),
    ("open", "guillemet"),
    ("close", "guillemet"),
    ("open", "quote"),
    ("close", "quote"),
    ("open", "bracket"),
    ("close", "bracket"),
    ("new", "line"),
    ("new", "paragraph"),
    ("bullet", "point"),
    ("new", "bullet"),
    ("tab", "key"),
];

/// Returns `true` if `token` should be held back for 1 additional word before live OS injection.
pub fn is_holdback_prefix(token: &str) -> bool {
    let trimmed = token.trim();
    HOLDBACK_PREFIXES
        .iter()
        .any(|p| trimmed.eq_ignore_ascii_case(p))
}

/// Lookahead-aware holdback check for `LivePrefixLock`:
/// - True ZWNJ prefixes (`می`, `نمی`, `بی`) and literal escape starters (`کلمه`, `literal`) hold back
///   unconditionally when their respective feature is enabled.
/// - 2-word voice command starters (e.g., `دو`, `سه`, `پرانتز`, `open`, `at`) hold back when no next
///   token is known yet, OR when the tentative next token could still complete a 2-word command.
///   This avoids delaying ordinary phrases like `"یک دو سه چهار"` or `"at home"` while never splitting
///   2-word commands mid-stream.
pub(crate) fn should_holdback_frontier_prefix(
    first: &str,
    tentative_next: Option<&str>,
    cmds_enabled: bool,
    zwnj_enabled: bool,
) -> bool {
    let t = first.trim();
    if zwnj_enabled && matches!(t, "می" | "نمی" | "بی") {
        return true;
    }
    if !cmds_enabled {
        return false;
    }
    if t == "کلمه" || t.eq_ignore_ascii_case("literal") {
        return true;
    }
    let Some(next_raw) = tentative_next else {
        return is_holdback_prefix(t);
    };
    let next = next_raw.trim();
    if next.is_empty() {
        return is_holdback_prefix(t);
    }
    TWO_WORD_VOICE_COMMANDS
        .iter()
        .any(|(cmd_first, cmd_second)| {
            t.eq_ignore_ascii_case(cmd_first) && starts_with_ignore_ascii_case(cmd_second, next)
        })
}

#[inline]
fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    if haystack.is_ascii() && prefix.is_ascii() {
        let h = haystack.as_bytes();
        let p = prefix.as_bytes();
        p.len() <= h.len() && h[..p.len()].eq_ignore_ascii_case(p)
    } else {
        haystack.starts_with(prefix)
    }
}

/// Returns `true` if `token` is a standalone Persian suffix or enclitic that attaches with ZWNJ
/// to the preceding word (`ها`, `های`, ..., `تر`, `تری`, `ترین`, `ام`, ..., `ایست`, `است`).
pub fn is_attaching_persian_suffix(token: &str) -> bool {
    let t = token.trim();
    PLURAL_DEGREE_SUFFIXES.contains(&t) || SILENT_HE_ENCLITICS.contains(&t) || t == "است"
}

/// Returns `true` if `token` is a spoken punctuation/newline/formatting voice command token.
pub fn is_voice_command_token(token: &str) -> bool {
    let t = token.trim();
    matches!(
        t,
        "نقطه"
            | "ویرگول"
            | "کاما"
            | "سمیکالن"
            | "اسلش"
            | "هشتگ"
            | "علامت"
            | "دو"
            | "سه"
            | "خط"
            | "سر"
            | "پاراگراف"
            | "ات"
            | "پرانتز"
            | "گیومه"
            | "باز"
            | "بسته"
            | "نقل"
            | "براکت"
            | "بولت"
            | "آیتم"
            | "مورد"
    ) || t.eq_ignore_ascii_case("period")
        || t.eq_ignore_ascii_case("comma")
        || t.eq_ignore_ascii_case("semicolon")
        || t.eq_ignore_ascii_case("colon")
        || t.eq_ignore_ascii_case("ellipsis")
        || t.eq_ignore_ascii_case("dash")
        || t.eq_ignore_ascii_case("slash")
        || t.eq_ignore_ascii_case("hashtag")
        || t.eq_ignore_ascii_case("full")
        || t.eq_ignore_ascii_case("question")
        || t.eq_ignore_ascii_case("exclamation")
        || t.eq_ignore_ascii_case("em")
        || t.eq_ignore_ascii_case("at")
        || t.eq_ignore_ascii_case("open")
        || t.eq_ignore_ascii_case("close")
        || t.eq_ignore_ascii_case("new")
        || t.eq_ignore_ascii_case("bullet")
        || t.eq_ignore_ascii_case("tab")
}

/// Returns `true` if `word` is a standalone 1-word voice command (excludes 2-word-only starters
/// like `"at"`, `"new"`, `"open"`, `"دو"`, `"سه"` so lookahead can release them immediately).
pub(crate) fn is_single_word_voice_command(word: &str) -> bool {
    let t = word.trim();
    matches!(t, "نقطه" | "ویرگول" | "کاما" | "سمیکالن" | "اسلش" | "هشتگ")
        || t.eq_ignore_ascii_case("period")
        || t.eq_ignore_ascii_case("comma")
        || t.eq_ignore_ascii_case("semicolon")
        || t.eq_ignore_ascii_case("colon")
        || t.eq_ignore_ascii_case("ellipsis")
        || t.eq_ignore_ascii_case("dash")
        || t.eq_ignore_ascii_case("slash")
        || t.eq_ignore_ascii_case("hashtag")
}

/// Returns `true` if `word` is a closing or no-leading-space voice command / punctuation token
/// that attaches directly onto the immediately preceding token.
pub(crate) fn is_attaching_voice_command(word: &str) -> bool {
    let t = word.trim();
    is_closing_punct(t)
        || t == "/"
        || matches!(t, "نقطه" | "ویرگول" | "کاما" | "سمیکالن" | "اسلش")
        || t.eq_ignore_ascii_case("period")
        || t.eq_ignore_ascii_case("comma")
        || t.eq_ignore_ascii_case("semicolon")
        || t.eq_ignore_ascii_case("colon")
        || t.eq_ignore_ascii_case("ellipsis")
        || t.eq_ignore_ascii_case("slash")
}

fn is_two_word_voice_command(first: &str, second: &str) -> bool {
    TWO_WORD_VOICE_COMMANDS
        .iter()
        .any(|(a, b)| first.eq_ignore_ascii_case(a) && second.eq_ignore_ascii_case(b))
}

/// Returns `true` if `tokens[idx]` is a trailing filler word or an uncollapsed alphabetic stutter
/// duplicate of `tokens[idx - 1]` (excluding preserved Persian reduplications and literal escapes).
pub(crate) fn is_trailing_filler_or_stutter(tokens: &[String], idx: usize) -> bool {
    let Some(tok) = tokens.get(idx) else {
        return false;
    };
    let prev_is_escape =
        idx >= 1 && (tokens[idx - 1] == "کلمه" || tokens[idx - 1].eq_ignore_ascii_case("literal"));
    if !prev_is_escape && is_filler_token(tok) {
        return true;
    }
    if idx >= 1 && is_alphabetic_word_token(tok) {
        let prev_was_escaped_word = idx >= 2
            && (tokens[idx - 2] == "کلمه" || tokens[idx - 2].eq_ignore_ascii_case("literal"));
        if !prev_was_escaped_word
            && !prev_is_escape
            && tokens_equal_case_insensitive(&tokens[idx - 1], tok)
            && !PERSIAN_REDUPLICATIONS.contains(&tok.as_str())
        {
            return true;
        }
    }
    false
}

/// Returns `true` if `token` is an attaching Persian suffix or spoken voice command that may fuse
/// onto the immediately preceding token.
pub fn is_attaching_suffix_or_command(token: &str) -> bool {
    is_attaching_persian_suffix(token) || is_voice_command_token(token)
}

#[inline]
fn is_non_silent_he_word(word: &str) -> bool {
    NON_SILENT_HE_WORDS.contains(&word)
        || NON_SILENT_HE_SUFFIXES
            .iter()
            .any(|suffix| word.ends_with(suffix))
}

/// Style-aware effective typography policy derived from `PostProcConfig`.
#[derive(Debug, Clone, Copy)]
struct EffectivePolicy {
    digit_policy: DigitPolicy,
    persian_punctuation: bool,
    force_ascii_punctuation: bool,
    auto_capitalize: bool,
    auto_end_punctuation: bool,
}

impl EffectivePolicy {
    fn from_config(cfg: &PostProcConfig) -> Self {
        let is_code = cfg.writing_style == WritingStyle::Code;
        Self {
            digit_policy: if is_code {
                DigitPolicy::AsciiDigits
            } else {
                cfg.digit_policy
            },
            persian_punctuation: cfg.persian_punctuation_enabled && !is_code,
            force_ascii_punctuation: is_code,
            auto_capitalize: cfg.auto_capitalize_enabled && !is_code,
            auto_end_punctuation: cfg.auto_end_punctuation && !is_code,
        }
    }
}

/// Audit record returned alongside post-processed text to support Studio raw-text toggle / undo.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PostProcResult {
    pub raw: String,
    pub formatted: String,
    pub applied_commands: Vec<String>,
}

#[derive(Debug, Clone)]
struct CompiledReplacement {
    needle_lower: String,
    needle_char_count: usize,
    replacement: String,
    replacement_char_count: usize,
}

fn compile_replacements(
    rules: &[CustomReplacement],
    digit_policy: DigitPolicy,
) -> Vec<CompiledReplacement> {
    let mut compiled = Vec::with_capacity(rules.len());
    for rule in rules {
        let needle_raw = rule.from.trim();
        if needle_raw.is_empty() {
            continue;
        }
        let needle = canonicalize_chars(needle_raw, digit_policy);
        if needle.is_empty() {
            continue;
        }
        let needle_lower = needle.to_lowercase();
        let needle_char_count = needle_lower.chars().count();
        if needle_char_count == 0 {
            continue;
        }
        let replacement = rule.to.trim().to_string();
        let replacement_char_count = replacement.chars().count();
        compiled.push(CompiledReplacement {
            needle_lower,
            needle_char_count,
            replacement,
            replacement_char_count,
        });
    }
    compiled
}

/// Microsecond-level `O(n)` single-pass Persian & English post-processor (zero regexes).
#[derive(Debug, Clone)]
pub struct PersianPostProcessor {
    config: PostProcConfig,
    compiled_replacements: Vec<CompiledReplacement>,
}

impl Default for PersianPostProcessor {
    fn default() -> Self {
        Self::new(PostProcConfig::default())
    }
}

impl PersianPostProcessor {
    pub fn new(config: PostProcConfig) -> Self {
        let digit_policy = EffectivePolicy::from_config(&config).digit_policy;
        let compiled_replacements = compile_replacements(&config.custom_replacements, digit_policy);
        Self {
            config,
            compiled_replacements,
        }
    }

    pub fn config(&self) -> &PostProcConfig {
        &self.config
    }

    pub fn update_config(&mut self, config: PostProcConfig) {
        let digit_policy = EffectivePolicy::from_config(&config).digit_policy;
        self.compiled_replacements =
            compile_replacements(&config.custom_replacements, digit_policy);
        self.config = config;
    }

    /// Processes a streaming `Partial.open` slice (suppresses trailing standalone voice-command
    /// mutation, filler deletion on the final token, utterance-initial auto-cap, and auto
    /// end-of-sentence punctuation while still applying character and ZWNJ normalization).
    pub fn process_streaming(&self, words: &[String]) -> Vec<String> {
        self.process_streaming_with_sentence_start(words, false)
    }

    /// Processes a streaming `Partial` slice with explicit control over whether index `0` sits
    /// at a sentence start (allowing live English sentence-initial capitalization without
    /// capitalizing mid-sentence carry slices or `tail` windows).
    pub fn process_streaming_with_sentence_start(
        &self,
        words: &[String],
        at_sentence_start: bool,
    ) -> Vec<String> {
        let joined = words.join(" ");
        let res = self.process_internal(&joined, true, at_sentence_start);
        split_preserving_newlines(&res.formatted)
    }

    /// Processes a finalized utterance string into formatted text + audit record.
    pub fn process_utterance(&self, raw: &str) -> PostProcResult {
        self.process_internal(raw, false, true)
    }

    fn process_internal(
        &self,
        raw: &str,
        streaming: bool,
        initial_sentence_start: bool,
    ) -> PostProcResult {
        let policy = EffectivePolicy::from_config(&self.config);

        // Step 0: Character canonicalization, invisible/tatweel cleanup, digit policy, ZWNJ hygiene
        let canonical = canonicalize_chars(raw, policy.digit_policy);
        let mut tokens = split_preserving_newlines(&canonical);

        // Step 1: Bilingual Persian <-> ASCII boundary spacing on glued tokens
        let mut spaced_tokens: Vec<String> = Vec::with_capacity(tokens.len());
        for tok in tokens.drain(..) {
            if is_structural_token(&tok) || is_protected_technical_token(&tok) {
                spaced_tokens.push(tok);
            } else {
                split_bilingual_boundaries(&tok, &mut spaced_tokens);
            }
        }

        // Step 2: Optional filler word & accidental duplicate stutter cleanup
        let after_fillers = if self.config.remove_filler_words {
            apply_filler_and_stutter_cleanup(&spaced_tokens, streaming)
        } else {
            spaced_tokens
        };

        // Step 3: Expanded reversible voice commands (with "کلمه " / "literal " escape)
        let mut applied_commands = Vec::new();
        let after_cmds = if self.config.voice_commands_enabled {
            apply_voice_commands(&after_fillers, streaming, &mut applied_commands)
        } else {
            after_fillers
        };

        // Step 4: Idempotent Persian ZWNJ & Academy compound normalization
        let after_zwnj = if self.config.zwnj_enabled {
            apply_zwnj_rules(
                &after_cmds,
                self.config.zwnj_ast_after_he,
                self.config.persian_compounds_enabled,
            )
        } else {
            after_cmds
        };

        // Step 5: English contractions & canonical technical vocabulary casing
        let mut after_english = after_zwnj;
        if self.config.english_contractions_enabled || self.config.tech_vocabulary_enabled {
            apply_english_lexical_rules(
                &mut after_english,
                self.config.english_contractions_enabled,
                self.config.tech_vocabulary_enabled,
            );
        }

        // Step 6: Context-aware Persian punctuation localization (or forced ASCII in Code style)
        if policy.force_ascii_punctuation {
            force_ascii_punctuation(&mut after_english);
        } else if policy.persian_punctuation {
            localize_persian_punctuation(&mut after_english);
        }

        // Step 7: Auto-capitalization (sentence starts, post-newline, standalone "I")
        if policy.auto_capitalize {
            apply_auto_capitalization(&mut after_english, initial_sentence_start);
        }

        // Step 8: Clean punctuation, bracket, guillemet, quote, bullet & tab assembly
        let mut assembled = assemble_with_punctuation(&after_english);

        // Step 9: Smart auto end-of-sentence punctuation (finalized utterances only)
        if !streaming && policy.auto_end_punctuation {
            apply_auto_end_punctuation(&mut assembled);
        }

        // Step 10: User-defined custom phrase replacements (pre-compiled, exact boundary match)
        let formatted = if self.compiled_replacements.is_empty() {
            assembled
        } else {
            apply_custom_replacements(&assembled, &self.compiled_replacements)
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
            '\u{0640}' | '\u{200B}' | '\u{FEFF}' | '\u{00AD}' => continue,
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

/// Single-pass zero-intermediate-Vec character canonicalization and orphan ZWNJ removal.
fn canonicalize_chars(input: &str, digit_policy: DigitPolicy) -> String {
    let mut out = String::with_capacity(input.len());
    let mut prev_was_persian = false;
    let mut pending_zwnj = false;

    for ch in input.chars() {
        // Strip CR (`\r`), tatweel/kashida, zero-width space, BOM, soft hyphen
        if matches!(ch, '\r' | '\u{0640}' | '\u{200B}' | '\u{FEFF}' | '\u{00AD}') {
            continue;
        }

        let mapped = match ch {
            '\u{00A0}' | '\u{2009}' => ' ', // NBSP / thin space -> ASCII space
            '\u{064A}' | '\u{0649}' => '\u{06CC}', // ي / ى -> ی
            '\u{0643}' => '\u{06A9}',       // ك -> ک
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
            if prev_was_persian {
                pending_zwnj = true;
            }
            continue;
        }

        let cur_is_persian = is_persian_letter(mapped);
        if pending_zwnj {
            if cur_is_persian {
                out.push(ZWNJ);
            }
            pending_zwnj = false;
        }

        out.push(mapped);
        prev_was_persian = cur_is_persian;
    }

    out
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
fn is_structural_token(tok: &str) -> bool {
    matches!(tok, "\n" | "\n\n" | "\n• " | "\t")
}

#[inline]
fn is_protected_technical_token(tok: &str) -> bool {
    if tok.contains("://")
        || tok.contains('@')
        || tok.starts_with("www.")
        || tok.starts_with('/')
        || tok.starts_with("./")
        || tok.starts_with("../")
        || tok.starts_with("~/")
        || tok.starts_with("--")
    {
        return true;
    }
    let bytes = tok.as_bytes();
    // Short CLI flags like `-v`, `-O`
    if bytes.len() >= 2 && bytes[0] == b'-' && bytes[1].is_ascii_alphabetic() {
        return true;
    }
    // Windows paths like `C:\Users\...` or `D:/...`
    if bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/')
    {
        return true;
    }
    false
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
        prev_script = cur_script;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
}

fn is_filler_token(tok: &str) -> bool {
    let trimmed = tok.trim_end_matches([',', '،']);
    if trimmed.is_empty() {
        return false;
    }
    PERSIAN_FILLERS.contains(&trimmed)
        || ENGLISH_FILLERS
            .iter()
            .any(|f| trimmed.eq_ignore_ascii_case(f))
}

#[inline]
fn is_alphabetic_word_token(tok: &str) -> bool {
    tok.chars()
        .any(|c| is_persian_letter(c) || c.is_ascii_alphabetic())
}

fn tokens_equal_case_insensitive(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    if a.is_ascii() && b.is_ascii() {
        return a.eq_ignore_ascii_case(b);
    }
    a.chars()
        .flat_map(char::to_lowercase)
        .eq(b.chars().flat_map(char::to_lowercase))
}

fn apply_filler_and_stutter_cleanup(tokens: &[String], streaming: bool) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(tokens.len());

    for (i, tok) in tokens.iter().enumerate() {
        let is_last_streaming = streaming && i + 1 == tokens.len();
        if is_last_streaming {
            out.push(tok.clone());
            continue;
        }

        // Preserve literal-escaped words untouched
        let prev_is_escape = out
            .last()
            .is_some_and(|p| p == "کلمه" || p.eq_ignore_ascii_case("literal"));
        if !prev_is_escape && is_filler_token(tok) {
            continue;
        }

        // Collapse accidental consecutive duplicate alphabetic word stutters while preserving
        // Persian reduplications and repeated digits/numbers (phone numbers, OTPs).
        let prev_was_escaped_word = out.len() >= 2
            && (out[out.len() - 2] == "کلمه" || out[out.len() - 2].eq_ignore_ascii_case("literal"));
        if !prev_was_escaped_word && is_alphabetic_word_token(tok) {
            if let Some(prev) = out.last() {
                if tokens_equal_case_insensitive(prev, tok)
                    && !PERSIAN_REDUPLICATIONS.contains(&tok.as_str())
                {
                    continue;
                }
            }
        }

        out.push(tok.clone());
    }

    out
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

        // Literal escape: "کلمه <cmd|filler>" or "literal <cmd|filler>"
        // Only consumes the escape word when `next` is a voice command (1-word or starts a valid
        // 2-word command with `next_next`) or a filler token so everyday phrases like
        // "این کلمه درست است" and "a literal translation" remain intact.
        if cur == "کلمه" || cur.eq_ignore_ascii_case("literal") {
            if let Some(escaped) = next {
                let next_next = tokens.get(i + 2).map(String::as_str);
                let is_escapable = is_single_word_voice_command(escaped)
                    || is_filler_token(escaped)
                    || next_next.is_some_and(|nn| is_two_word_voice_command(escaped, nn));
                if is_escapable {
                    out.push(escaped.to_string());
                    i += 2;
                    continue;
                }
            }
        }

        // In streaming mode, avoid rewriting the very last token if it might be a partial command
        if streaming && i + 1 == tokens.len() {
            out.push(cur.to_string());
            i += 1;
            continue;
        }

        // 2-word commands first (zero-alloc case-insensitive ASCII matching)
        if let Some(nxt) = next {
            let two_word = match (cur, nxt) {
                ("نقطه", "ویرگول") => Some("؛"),
                ("علامت", "سوال") | ("علامت", "سؤال") => Some("؟"),
                ("علامت", "تعجب") => Some("!"),
                ("دو", "نقطه") => Some(":"),
                ("سه", "نقطه") => Some("…"),
                ("خط", "تیره") => Some("—"),
                ("ات", "ساین") => Some("@"),
                ("پرانتز", "باز") => Some("("),
                ("پرانتز", "بسته") => Some(")"),
                ("گیومه", "باز") | ("باز", "گیومه") => Some("«"),
                ("گیومه", "بسته") | ("بسته", "گیومه") => Some("»"),
                ("نقل", "قول") => Some("\""),
                ("براکت", "باز") => Some("["),
                ("براکت", "بسته") => Some("]"),
                ("خط", "جدید") | ("سر", "خط") => Some("\n"),
                ("پاراگراف", "جدید") => Some("\n\n"),
                ("بولت", "پوینت") | ("آیتم", "جدید") | ("مورد", "جدید") => {
                    Some("\n• ")
                }
                _ if cur.eq_ignore_ascii_case("full") && nxt.eq_ignore_ascii_case("stop") => {
                    Some(".")
                }
                _ if cur.eq_ignore_ascii_case("question") && nxt.eq_ignore_ascii_case("mark") => {
                    Some("?")
                }
                _ if cur.eq_ignore_ascii_case("exclamation")
                    && (nxt.eq_ignore_ascii_case("mark") || nxt.eq_ignore_ascii_case("point")) =>
                {
                    Some("!")
                }
                _ if cur.eq_ignore_ascii_case("em") && nxt.eq_ignore_ascii_case("dash") => {
                    Some("—")
                }
                _ if cur.eq_ignore_ascii_case("at") && nxt.eq_ignore_ascii_case("sign") => {
                    Some("@")
                }
                _ if cur.eq_ignore_ascii_case("open")
                    && (nxt.eq_ignore_ascii_case("parenthesis")
                        || nxt.eq_ignore_ascii_case("paren")) =>
                {
                    Some("(")
                }
                _ if cur.eq_ignore_ascii_case("close")
                    && (nxt.eq_ignore_ascii_case("parenthesis")
                        || nxt.eq_ignore_ascii_case("paren")) =>
                {
                    Some(")")
                }
                _ if cur.eq_ignore_ascii_case("open") && nxt.eq_ignore_ascii_case("guillemet") => {
                    Some("«")
                }
                _ if cur.eq_ignore_ascii_case("close") && nxt.eq_ignore_ascii_case("guillemet") => {
                    Some("»")
                }
                _ if (cur.eq_ignore_ascii_case("open") || cur.eq_ignore_ascii_case("close"))
                    && nxt.eq_ignore_ascii_case("quote") =>
                {
                    Some("\"")
                }
                _ if cur.eq_ignore_ascii_case("open") && nxt.eq_ignore_ascii_case("bracket") => {
                    Some("[")
                }
                _ if cur.eq_ignore_ascii_case("close") && nxt.eq_ignore_ascii_case("bracket") => {
                    Some("]")
                }
                _ if cur.eq_ignore_ascii_case("new") && nxt.eq_ignore_ascii_case("line") => {
                    Some("\n")
                }
                _ if cur.eq_ignore_ascii_case("new") && nxt.eq_ignore_ascii_case("paragraph") => {
                    Some("\n\n")
                }
                _ if (cur.eq_ignore_ascii_case("bullet") && nxt.eq_ignore_ascii_case("point"))
                    || (cur.eq_ignore_ascii_case("new") && nxt.eq_ignore_ascii_case("bullet")) =>
                {
                    Some("\n• ")
                }
                _ if cur.eq_ignore_ascii_case("tab") && nxt.eq_ignore_ascii_case("key") => {
                    Some("\t")
                }
                _ => None,
            };
            if let Some(rep) = two_word {
                applied.push(format!("{cur} {nxt} -> {rep:?}"));
                out.push(rep.to_string());
                i += 2;
                continue;
            }
        }

        // 1-word commands (zero-alloc case-insensitive ASCII matching)
        let one_word = if cur == "نقطه" || cur.eq_ignore_ascii_case("period") {
            Some(".")
        } else if cur == "ویرگول" || cur == "کاما" {
            Some("،")
        } else if cur == "سمیکالن" {
            Some("؛")
        } else if cur == "اسلش" || cur.eq_ignore_ascii_case("slash") {
            Some("/")
        } else if cur == "هشتگ" || cur.eq_ignore_ascii_case("hashtag") {
            Some("#")
        } else if cur.eq_ignore_ascii_case("comma") {
            Some(",")
        } else if cur.eq_ignore_ascii_case("semicolon") {
            Some(";")
        } else if cur.eq_ignore_ascii_case("colon") {
            Some(":")
        } else if cur.eq_ignore_ascii_case("ellipsis") {
            Some("…")
        } else if cur.eq_ignore_ascii_case("dash") {
            Some("—")
        } else {
            None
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

/// Splits trailing closing punctuation from a word stem (e.g., `"طور،"` -> `("طور", "،")`).
#[inline]
fn split_trailing_closing_punct(tok: &str) -> (&str, &str) {
    let trimmed = tok.trim_end_matches(|c: char| {
        matches!(
            c,
            '،' | '؛' | '؟' | '.' | ',' | ';' | '?' | '!' | ':' | '…' | ')' | ']' | '»' | '"'
        )
    });
    (trimmed, &tok[trimmed.len()..])
}

/// Splits leading and trailing non-word affixes for English lexical / casing rules.
#[inline]
fn split_token_affixes(tok: &str) -> (&str, &str, &str) {
    let after_lead = tok.trim_start_matches(['(', '[', '«', '"']);
    let lead_len = tok.len() - after_lead.len();
    let core = after_lead.trim_end_matches([
        ',', '.', ';', ':', '!', '?', '،', '؛', '؟', '…', ')', ']', '»', '"',
    ]);
    let trail_start = lead_len + core.len();
    (&tok[..lead_len], core, &tok[trail_start..])
}

fn is_academy_two_word_zwnj_compound(first: &str, second_stem: &str) -> bool {
    if second_stem.is_empty() {
        return false;
    }
    match first {
        "بی" => {
            second_stem.chars().next().is_some_and(is_persian_letter)
                && second_stem.chars().count() >= 2
                && !BI_STOPWORDS.contains(&second_stem)
        }
        "به" => BE_ZWNJ_SECOND.contains(&second_stem),
        "هیچ" => HICH_ZWNJ_SECOND.contains(&second_stem),
        "این" | "آن" | "همین" | "همان" => {
            DEMONSTRATIVE_ZWNJ_SECOND.contains(&second_stem)
        }
        "برنامه" => matches!(second_stem, "نویسی" | "نویس" | "نویسان" | "ریزی"),
        "نرم" | "سخت" => matches!(second_stem, "افزار" | "افزاری" | "افزارها" | "افزارهای"),
        "وب" => matches!(
            second_stem,
            "سایت" | "سایتی" | "سایتها" | "سایت\u{200C}ها" | "اپلیکیشن"
        ),
        "پیش" => matches!(second_stem, "فرض" | "نمایش" | "نویس" | "پردازش"),
        "پس" => matches!(second_stem, "پردازش" | "زمینه"),
        "فوق" => second_stem == "العاده",
        "بین" => matches!(second_stem, "المللی" | "الملل"),
        "قابل" => matches!(
            second_stem,
            "توجه"
                | "اعتماد"
                | "قبول"
                | "دسترس"
                | "فهم"
                | "استفاده"
                | "اجرا"
                | "حمل"
        ),
        "هم" => matches!(second_stem, "زمان" | "زمانی" | "چنین" | "راستا" | "گام"),
        "چند" => matches!(second_stem, "زبانه" | "منظوره" | "نخی" | "سکویی"),
        "تک" => second_stem == "نخی",
        "درون" | "برون" => second_stem == "خطی",
        "کاربر" => second_stem == "پسند",
        "علاوه" => second_stem == "بر",
        "دست" => second_stem == "کم",
        "پیام" => second_stem == "رسان",
        "جست" => second_stem == "وجو",
        "گفت" => second_stem == "وگو",
        "خوش" => matches!(second_stem, "آمد" | "آمدید" | "حال" | "حالم"),
        "سپاس" => matches!(second_stem, "گزار" | "گزارم" | "گزاریم"),
        _ => false,
    }
}

fn apply_zwnj_rules(
    tokens: &[String],
    zwnj_ast_after_he: bool,
    persian_compounds_enabled: bool,
) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(tokens.len());
    let mut i = 0usize;

    while i < tokens.len() {
        let cur = tokens[i].as_str();

        // Rule A: Verbal prefixes ("می" | "نمی") + SPACE + Persian word (not stopword)
        if (cur == "می" || cur == "نمی") && i + 1 < tokens.len() {
            let nxt = tokens[i + 1].as_str();
            let (nxt_stem, _) = split_trailing_closing_punct(nxt);
            let starts_persian = nxt_stem.chars().next().is_some_and(is_persian_letter);
            if starts_persian && !PREFIX_STOPWORDS.contains(&nxt_stem) {
                let mut combined = String::with_capacity(cur.len() + 3 + nxt.len());
                combined.push_str(cur);
                combined.push(ZWNJ);
                combined.push_str(nxt);
                out.push(combined);
                i += 2;
                continue;
            }
        }

        // Rule C: Academy Persian 3-word and 2-word ZWNJ compounds
        if persian_compounds_enabled {
            if i + 2 < tokens.len() {
                let mid = tokens[i + 1].as_str();
                let third = tokens[i + 2].as_str();
                let (third_stem, third_trail) = split_trailing_closing_punct(third);
                let three_word = match (cur, mid, third_stem) {
                    ("به", "روز", "رسانی") => Some("به\u{200C}روزرسانی"),
                    ("جست", "و", "جو") => Some("جست\u{200C}وجو"),
                    ("گفت", "و", "گو") => Some("گفت\u{200C}وگو"),
                    _ => None,
                };
                if let Some(base) = three_word {
                    let mut combined = String::with_capacity(base.len() + third_trail.len());
                    combined.push_str(base);
                    combined.push_str(third_trail);
                    out.push(combined);
                    i += 3;
                    continue;
                }
            }

            if i + 1 < tokens.len() {
                let nxt = tokens[i + 1].as_str();
                let (nxt_stem, nxt_trail) = split_trailing_closing_punct(nxt);
                if cur == "به\u{200C}روز" && nxt_stem == "رسانی" {
                    let mut combined = String::with_capacity(cur.len() + nxt.len());
                    combined.push_str("به\u{200C}روزرسانی");
                    combined.push_str(nxt_trail);
                    out.push(combined);
                    i += 2;
                    continue;
                }
                if is_academy_two_word_zwnj_compound(cur, nxt_stem) {
                    let mut combined = String::with_capacity(cur.len() + 3 + nxt.len());
                    combined.push_str(cur);
                    combined.push(ZWNJ);
                    combined.push_str(nxt);
                    out.push(combined);
                    i += 2;
                    continue;
                }
            }
        }

        // Rule B: Suffixes & silent-he enclitics attached to previous emitted token
        if let Some(prev) = out.last_mut() {
            let (cur_stem, _) = split_trailing_closing_punct(cur);
            let prev_last_char = prev.chars().last();
            let prev_is_persian = prev_last_char.is_some_and(is_persian_letter);
            let prev_not_blocked = !SUFFIX_BLOCKED_PREV.contains(&prev.as_str());

            let attach_plural_degree =
                prev_is_persian && prev_not_blocked && PLURAL_DEGREE_SUFFIXES.contains(&cur_stem);

            let prev_ends_silent_he =
                prev_last_char == Some('ه') && !is_non_silent_he_word(prev.as_str());
            let attach_enclitic = prev_ends_silent_he && SILENT_HE_ENCLITICS.contains(&cur_stem);
            let attach_ast = prev_ends_silent_he && zwnj_ast_after_he && cur_stem == "است";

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

/// Maps unambiguous un-apostrophized or lowercase-`i` English contractions (zero heap alloc lookup).
/// Returns `(canonical_replacement, always_capitalize_first)`.
fn lookup_english_contraction(core: &str) -> Option<(&'static str, bool)> {
    if !core.is_ascii() || core.len() < 2 || core.len() > 10 {
        return None;
    }
    let mut lower = [0u8; 10];
    for (idx, b) in core.bytes().enumerate() {
        lower[idx] = b.to_ascii_lowercase();
    }
    match &lower[..core.len()] {
        b"im" | b"i'm" => Some(("I'm", true)),
        b"ive" | b"i've" => Some(("I've", true)),
        b"i'd" => Some(("I'd", true)),
        b"i'll" => Some(("I'll", true)),
        b"dont" => Some(("don't", false)),
        b"doesnt" => Some(("doesn't", false)),
        b"didnt" => Some(("didn't", false)),
        b"cant" => Some(("can't", false)),
        b"couldnt" => Some(("couldn't", false)),
        b"wouldnt" => Some(("wouldn't", false)),
        b"shouldnt" => Some(("shouldn't", false)),
        b"wont" => Some(("won't", false)),
        b"isnt" => Some(("isn't", false)),
        b"arent" => Some(("aren't", false)),
        b"wasnt" => Some(("wasn't", false)),
        b"werent" => Some(("weren't", false)),
        b"hasnt" => Some(("hasn't", false)),
        b"havent" => Some(("haven't", false)),
        b"hadnt" => Some(("hadn't", false)),
        b"theyre" => Some(("they're", false)),
        b"youre" => Some(("you're", false)),
        b"youve" => Some(("you've", false)),
        b"weve" => Some(("we've", false)),
        b"theyve" => Some(("they've", false)),
        b"thats" => Some(("that's", false)),
        b"whats" => Some(("what's", false)),
        b"youll" => Some(("you'll", false)),
        b"theyll" => Some(("they'll", false)),
        _ => None,
    }
}

fn lookup_tech_vocabulary(core: &str) -> Option<&'static str> {
    if !core.is_ascii() || core.is_empty() {
        return None;
    }
    TECH_VOCABULARY
        .iter()
        .copied()
        .find(|term| core.eq_ignore_ascii_case(term))
}

fn apply_english_lexical_rules(
    tokens: &mut [String],
    contractions_enabled: bool,
    tech_vocab_enabled: bool,
) {
    let mut prev_is_sigil = false;
    for tok in tokens.iter_mut() {
        if is_prefix_sigil(tok) {
            prev_is_sigil = true;
            continue;
        }
        if is_structural_token(tok) || is_protected_technical_token(tok) {
            prev_is_sigil = false;
            continue;
        }
        let skip_tech = prev_is_sigil;
        prev_is_sigil = false;

        let (lead, core, trail) = split_token_affixes(tok);
        if core.is_empty() || !core.is_ascii() {
            continue;
        }

        if contractions_enabled && !skip_tech {
            if let Some((canonical, fixed_case)) = lookup_english_contraction(core) {
                let first_upper = core.as_bytes()[0].is_ascii_uppercase();
                let mut rebuilt = String::with_capacity(lead.len() + canonical.len() + trail.len());
                rebuilt.push_str(lead);
                if !fixed_case && first_upper {
                    let mut chars = canonical.chars();
                    if let Some(first_ch) = chars.next() {
                        rebuilt.push(first_ch.to_ascii_uppercase());
                        rebuilt.push_str(chars.as_str());
                    }
                } else {
                    rebuilt.push_str(canonical);
                }
                rebuilt.push_str(trail);
                *tok = rebuilt;
                continue;
            }
        }

        if tech_vocab_enabled && !skip_tech {
            if let Some(canonical) = lookup_tech_vocabulary(core) {
                if core != canonical {
                    let mut rebuilt =
                        String::with_capacity(lead.len() + canonical.len() + trail.len());
                    rebuilt.push_str(lead);
                    rebuilt.push_str(canonical);
                    rebuilt.push_str(trail);
                    *tok = rebuilt;
                }
            }
        }
    }
}

fn token_has_alphabetic_word(tok: &str) -> bool {
    tok.chars()
        .any(|c| is_persian_letter(c) || c.is_ascii_alphabetic())
}

fn adjacent_context_is_persian(tokens: &[String], idx: usize) -> bool {
    // Prefer the nearest preceding alphabetic word
    for prev in tokens[..idx].iter().rev() {
        if is_structural_token(prev) {
            break;
        }
        if token_has_alphabetic_word(prev) {
            return prev.chars().any(is_persian_letter);
        }
    }
    // Fallback to nearest following alphabetic word if none precedes
    for next in &tokens[idx + 1..] {
        if is_structural_token(next) {
            break;
        }
        if token_has_alphabetic_word(next) {
            return next.chars().any(is_persian_letter);
        }
    }
    false
}

fn localize_persian_punctuation(tokens: &mut [String]) {
    for i in 0..tokens.len() {
        let tok = tokens[i].as_str();
        if is_structural_token(tok) || is_protected_technical_token(tok) {
            continue;
        }

        if matches!(tok, "," | ";" | "?") {
            if adjacent_context_is_persian(tokens, i) {
                tokens[i] = match tok {
                    "," => "،".to_string(),
                    ";" => "؛".to_string(),
                    "?" => "؟".to_string(),
                    _ => unreachable!(),
                };
            }
            continue;
        }

        // Trailing `,`, `;`, `?` directly attached to a token containing a Persian letter
        if tok.chars().any(is_persian_letter) {
            let mut changed = false;
            let mut chars: Vec<char> = tok.chars().collect();
            let mut idx = chars.len();
            while idx > 0 {
                idx -= 1;
                match chars[idx] {
                    ',' => {
                        chars[idx] = '،';
                        changed = true;
                    }
                    ';' => {
                        chars[idx] = '؛';
                        changed = true;
                    }
                    '?' => {
                        chars[idx] = '؟';
                        changed = true;
                    }
                    ')' | ']' | '»' | '"' => continue,
                    _ => break,
                }
            }
            if changed {
                tokens[i] = chars.into_iter().collect();
            }
        }
    }
}

fn force_ascii_punctuation(tokens: &mut [String]) {
    for tok in tokens.iter_mut() {
        if is_structural_token(tok) {
            continue;
        }
        if tok.contains(['،', '؛', '؟']) {
            let replaced: String = tok
                .chars()
                .map(|c| match c {
                    '،' => ',',
                    '؛' => ';',
                    '؟' => '?',
                    other => other,
                })
                .collect();
            *tok = replaced;
        }
    }
}

#[inline]
fn has_internal_uppercase(core: &str) -> bool {
    core.chars().skip(1).any(|c| c.is_ascii_uppercase())
}

#[inline]
fn is_code_like_identifier(core: &str) -> bool {
    if core.contains('_') || core.contains('/') {
        return true;
    }
    let bytes = core.as_bytes();
    for i in 1..bytes.len().saturating_sub(1) {
        if bytes[i] == b'.' && bytes[i + 1].is_ascii_alphanumeric() {
            return true;
        }
    }
    false
}

fn ends_with_terminal_punct(tok: &str) -> bool {
    let trimmed = tok.trim_end_matches([')', ']', '»', '"']);
    trimmed.ends_with(['.', '!', '?', '؟', '…'])
}

fn apply_auto_capitalization(tokens: &mut [String], initial_sentence_start: bool) {
    let mut sentence_start = initial_sentence_start;

    for tok in tokens.iter_mut() {
        if matches!(tok.as_str(), "\n" | "\n\n" | "\n• " | "•") {
            sentence_start = true;
            continue;
        }
        if tok == "\t" {
            sentence_start = false;
            continue;
        }
        if matches!(tok.as_str(), "(" | "[" | "«" | "\"") {
            continue;
        }
        if matches!(tok.as_str(), ")" | "]" | "»") {
            continue;
        }
        if matches!(tok.as_str(), "#" | "@") {
            sentence_start = false;
            continue;
        }
        if matches!(tok.as_str(), "." | "!" | "?" | "؟" | "…") {
            sentence_start = true;
            continue;
        }
        if matches!(tok.as_str(), "," | "،" | ";" | "؛" | ":" | "—" | "/") {
            sentence_start = false;
            continue;
        }

        let protected =
            is_protected_technical_token(tok) || tok.starts_with('#') || tok.starts_with('@');

        if !protected {
            let (lead, core, trail) = split_token_affixes(tok);
            if core == "i" {
                let mut rebuilt = String::with_capacity(tok.len());
                rebuilt.push_str(lead);
                rebuilt.push('I');
                rebuilt.push_str(trail);
                *tok = rebuilt;
            } else if sentence_start
                && core.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
                && !has_internal_uppercase(core)
                && !is_code_like_identifier(core)
                && !LOWERCASE_BRANDS.contains(&core)
            {
                let mut rebuilt = String::with_capacity(tok.len());
                rebuilt.push_str(lead);
                let mut chars = core.chars();
                if let Some(first_ch) = chars.next() {
                    rebuilt.push(first_ch.to_ascii_uppercase());
                    rebuilt.push_str(chars.as_str());
                }
                rebuilt.push_str(trail);
                *tok = rebuilt;
            }
        }

        sentence_start = ends_with_terminal_punct(tok);
    }
}

fn is_closing_punct(tok: &str) -> bool {
    matches!(
        tok,
        "،" | "؛" | "؟" | "." | "," | ";" | "?" | "!" | ":" | "…" | ")" | "]" | "»"
    )
}

fn is_opening_bracket(tok: &str) -> bool {
    matches!(tok, "(" | "[" | "«")
}

fn is_prefix_sigil(tok: &str) -> bool {
    matches!(tok, "#" | "@")
}

fn assemble_with_punctuation(tokens: &[String]) -> String {
    let mut out = String::new();
    let mut no_space_next = true;
    let mut in_quote = false;

    for tok in tokens {
        if tok == "\n" || tok == "\n\n" {
            out.push_str(tok);
            no_space_next = true;
            if tok == "\n\n" {
                in_quote = false;
            }
            continue;
        }

        if tok == "\n• " {
            if out.is_empty() || out.ends_with('\n') {
                out.push_str("• ");
            } else {
                out.push_str("\n• ");
            }
            no_space_next = true;
            continue;
        }

        if tok == "\t" {
            out.push('\t');
            no_space_next = true;
            continue;
        }

        if tok == "/" {
            out.push('/');
            no_space_next = true;
            continue;
        }

        if tok == "\"" {
            if !in_quote {
                if !out.is_empty() && !no_space_next {
                    out.push(' ');
                }
                out.push('"');
                no_space_next = true;
                in_quote = true;
            } else {
                out.push('"');
                no_space_next = false;
                in_quote = false;
            }
            continue;
        }

        if is_closing_punct(tok) {
            out.push_str(tok);
            no_space_next = false;
            continue;
        }

        if !out.is_empty() && !no_space_next {
            out.push(' ');
        }

        out.push_str(tok);
        if tok.bytes().filter(|&b| b == b'"').count() % 2 == 1 {
            in_quote = !in_quote;
        }
        no_space_next = is_opening_bracket(tok) || is_prefix_sigil(tok);
    }

    out
}

fn apply_auto_end_punctuation(text: &mut String) {
    if text.is_empty() {
        return;
    }
    let Some(last_ch) = text.chars().last() else {
        return;
    };
    if matches!(
        last_ch,
        '.' | '!'
            | '?'
            | '؟'
            | ':'
            | ';'
            | '؛'
            | ','
            | '،'
            | '…'
            | '\n'
            | '('
            | '['
            | '«'
            | '#'
            | '@'
            | '»'
            | ')'
            | ']'
            | '"'
            | '•'
            | '\t'
            | ' '
            | '—'
            | '/'
    ) {
        return;
    }

    // Isolate the final sentence (after the last newline or terminal punctuation)
    let sentence_start = text
        .rfind(['\n', '.', '!', '?', '؟', '…'])
        .map_or(0, |idx| {
            idx + text[idx..].chars().next().map_or(1, char::len_utf8)
        });
    let mut sentence = text[sentence_start..].trim();
    if let Some(stripped) = sentence.strip_prefix("• ") {
        sentence = stripped.trim_start();
    }

    let mut words = sentence.split_whitespace();
    let Some(first_word_raw) = words.next() else {
        return;
    };
    // Require at least 2 words in the final sentence before adding terminal punctuation
    if words.next().is_none() {
        return;
    }

    let mut persian_letters = 0usize;
    let mut latin_letters = 0usize;
    for ch in sentence.chars() {
        if is_persian_letter(ch) {
            persian_letters += 1;
        } else if ch.is_ascii_alphabetic() {
            latin_letters += 1;
        }
    }

    let (_, first_core, _) = split_token_affixes(first_word_raw);
    if persian_letters >= latin_letters && persian_letters > 0 {
        if PERSIAN_INTERROGATIVES.contains(&first_core) {
            text.push('؟');
        } else {
            text.push('.');
        }
    } else if latin_letters > 0 {
        if ENGLISH_INTERROGATIVES
            .iter()
            .any(|q| first_core.eq_ignore_ascii_case(q))
        {
            text.push('?');
        } else {
            text.push('.');
        }
    } else {
        text.push('.');
    }
}

/// Splits formatted text into space-delimited tokens while isolating `"\n"`, `"\n\n"`,
/// `"\n• "`, and `"\t"` as standalone tokens so structural voice commands never fuse adjacent
/// words across stabilizer ticks or re-runs.
pub(crate) fn split_preserving_newlines(text: &str) -> Vec<String> {
    if text.is_empty() {
        return Vec::new();
    }
    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] == b' ' {
            i += 1;
            continue;
        }
        if text[i..].starts_with("\n\n") {
            tokens.push("\n\n".to_string());
            i += 2;
            continue;
        }
        if text[i..].starts_with("\n• ") {
            tokens.push("\n• ".to_string());
            i += "\n• ".len();
            continue;
        }
        if bytes[i] == b'\n' {
            tokens.push("\n".to_string());
            i += 1;
            continue;
        }
        if bytes[i] == b'\t' {
            tokens.push("\t".to_string());
            i += 1;
            continue;
        }

        let start = i;
        while i < bytes.len() && !matches!(bytes[i], b' ' | b'\n' | b'\t') {
            i += 1;
        }
        tokens.push(text[start..i].to_string());
    }
    tokens
}

#[inline]
fn is_word_boundary_char(ch: char) -> bool {
    ch.is_whitespace()
        || matches!(
            ch,
            '،' | '؛'
                | '؟'
                | '.'
                | ','
                | ';'
                | '?'
                | '!'
                | ':'
                | '…'
                | '—'
                | ')'
                | ']'
                | '»'
                | '('
                | '['
                | '«'
                | '"'
                | '/'
                | '•'
        )
}

fn apply_custom_replacements(text: &str, rules: &[CompiledReplacement]) -> String {
    let mut current = text.to_string();
    for rule in rules {
        let mut out = String::with_capacity(current.len());
        let chars: Vec<(usize, char)> = current.char_indices().collect();
        let mut ci = 0usize;
        let mut changed = false;

        while ci < chars.len() {
            let (byte_pos, ch) = chars[ci];
            let at_start = ci == 0 || is_word_boundary_char(chars[ci - 1].1);

            // Guard against non-idempotent re-expansion when `rule.replacement` already contains
            // or starts with `rule.needle` (e.g., "با سلام" -> "با سلام و احترام").
            if at_start
                && rule.replacement_char_count >= rule.needle_char_count
                && rule.replacement_char_count > 0
                && ci + rule.replacement_char_count <= chars.len()
            {
                let rep_end_idx = ci + rule.replacement_char_count;
                let rep_end_ok =
                    rep_end_idx == chars.len() || is_word_boundary_char(chars[rep_end_idx].1);
                if rep_end_ok {
                    let rep_end_byte = if rep_end_idx == chars.len() {
                        current.len()
                    } else {
                        chars[rep_end_idx].0
                    };
                    if current[byte_pos..rep_end_byte] == rule.replacement {
                        out.push_str(&rule.replacement);
                        ci = rep_end_idx;
                        continue;
                    }
                }
            }

            if at_start && ci + rule.needle_char_count <= chars.len() {
                let end_idx = ci + rule.needle_char_count;
                let end_ok = end_idx == chars.len() || is_word_boundary_char(chars[end_idx].1);
                if end_ok {
                    let end_byte = if end_idx == chars.len() {
                        current.len()
                    } else {
                        chars[end_idx].0
                    };
                    let candidate = &current[byte_pos..end_byte];
                    if candidate
                        .chars()
                        .flat_map(char::to_lowercase)
                        .eq(rule.needle_lower.chars())
                    {
                        out.push_str(&rule.replacement);
                        ci = end_idx;
                        changed = true;
                        continue;
                    }
                }
            }
            out.push(ch);
            ci += 1;
        }
        if changed {
            current = out;
        }
    }
    current
}
