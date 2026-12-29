use crate::postproc::{is_holdback_prefix, PersianPostProcessor};
use crate::types::{CommitGranularity, PostProcConfig, RawSttEvent, SttWord, TranscriptDelta};

const LAG_WORDS: usize = 1;
const MIN_AGREEMENT: u8 = 2;

/// Streaming stabilizer converting raw engine events into append-only OS injection deltas
/// and structured UI transcript updates.
///
/// Enforces the **Append-Only OS Cursor Invariant**: external OS apps never receive
/// destructive synthetic Backspaces; `Replace` updates Studio/History only.
pub struct StreamingStabilizer {
    session_id: String,
    granularity: CommitGranularity,
    postproc: PersianPostProcessor,
    utterance_id: u64,
    detected_language: Option<String>,
    /// Words already injected into the external OS cursor for the current utterance.
    injected_words: Vec<String>,
    /// Previous `Partial.open` normalized word slice for Local Agreement tracking.
    prev_open: Vec<String>,
    stability_counts: Vec<u8>,
    /// Accumulated committed session text (for Studio / History).
    committed_utterances: Vec<String>,
    /// Currently visible un-injected portion of the active utterance (`open` / `tail`).
    last_draft_open: String,
    last_draft_tail: String,
}

impl StreamingStabilizer {
    pub fn new(
        session_id: impl Into<String>,
        granularity: CommitGranularity,
        postproc_cfg: PostProcConfig,
    ) -> Self {
        let resolved = match granularity {
            CommitGranularity::Auto => CommitGranularity::LivePrefixLock,
            other => other,
        };
        Self {
            session_id: session_id.into(),
            granularity: resolved,
            postproc: PersianPostProcessor::new(postproc_cfg),
            utterance_id: 1,
            detected_language: None,
            injected_words: Vec::new(),
            prev_open: Vec::new(),
            stability_counts: Vec::new(),
            committed_utterances: Vec::new(),
            last_draft_open: String::new(),
            last_draft_tail: String::new(),
        }
    }

    pub fn update_postproc_config(&mut self, cfg: PostProcConfig) {
        self.postproc.update_config(cfg);
    }

    pub fn full_committed_text(&self) -> String {
        let mut out = self.committed_utterances.join(" ");
        if !self.injected_words.is_empty() {
            let live = self.injected_words.join(" ");
            if !out.is_empty() && !live.is_empty() {
                out.push(' ');
            }
            out.push_str(&live);
        }
        out
    }

    /// Processes a single `RawSttEvent` and returns an optional `TranscriptDelta` to emit.
    pub fn handle_event(&mut self, event: RawSttEvent, latency_ms: u32) -> Option<TranscriptDelta> {
        match event {
            RawSttEvent::LanguageDetected(lang) => {
                self.detected_language = Some(lang);
                None
            }
            RawSttEvent::EndOfUtterance { .. } => None,
            RawSttEvent::Partial { open, tail } => {
                Some(self.handle_partial(&open, &tail, latency_ms))
            }
            RawSttEvent::Commit(words) => Some(self.handle_commit(&words, latency_ms)),
            RawSttEvent::Replace(words) => Some(self.handle_replace(&words, latency_ms)),
        }
    }

    fn handle_partial(
        &mut self,
        open: &[SttWord],
        tail: &[SttWord],
        latency_ms: u32,
    ) -> TranscriptDelta {
        let open_raw: Vec<String> = words_to_tokens(open);
        let norm_open = self.postproc.process_streaming(&open_raw);

        let tail_raw: Vec<String> = words_to_tokens(tail);
        let norm_tail = self.postproc.process_streaming(&tail_raw);

        // Update stability counters against previous `Partial.open`
        let mut new_counts = vec![1_u8; norm_open.len()];
        let common = norm_open.len().min(self.prev_open.len());
        for i in 0..common {
            if norm_open[i] == self.prev_open[i] {
                new_counts[i] = self
                    .stability_counts
                    .get(i)
                    .copied()
                    .unwrap_or(1)
                    .saturating_add(1);
            } else {
                break;
            }
        }
        self.prev_open = norm_open.clone();
        self.stability_counts = new_counts;

        let mut committed_delta: Option<String> = None;

        if self.granularity == CommitGranularity::LivePrefixLock {
            let mut limit = norm_open.len().saturating_sub(LAG_WORDS);

            // Persian prefix ("می", "نمی") & multi-word voice command holdback guard
            while limit > self.injected_words.len() && is_holdback_prefix(&norm_open[limit - 1]) {
                limit -= 1;
            }

            // Ensure prefix still matches already-injected words before advancing frontier
            let prefix_intact = self
                .injected_words
                .iter()
                .enumerate()
                .all(|(i, w)| norm_open.get(i).is_some_and(|nw| nw == w));

            if prefix_intact && limit > self.injected_words.len() {
                let mut newly_locked = Vec::new();
                for i in self.injected_words.len()..limit {
                    if self.stability_counts[i] >= MIN_AGREEMENT {
                        newly_locked.push(norm_open[i].clone());
                    } else {
                        break;
                    }
                }
                if !newly_locked.is_empty() {
                    let had_prior =
                        !self.committed_utterances.is_empty() || !self.injected_words.is_empty();
                    self.injected_words.extend(newly_locked.iter().cloned());
                    committed_delta = Some(format_append_delta(&newly_locked, had_prior));
                }
            }
        }

        let remaining_open = if self.injected_words.len() <= norm_open.len() {
            &norm_open[self.injected_words.len()..]
        } else {
            &[]
        };

        self.last_draft_open = remaining_open.join(" ");
        self.last_draft_tail = norm_tail.join(" ");

        TranscriptDelta {
            session_id: self.session_id.clone(),
            utterance_id: self.utterance_id,
            committed_delta,
            full_committed: self.full_committed_text(),
            draft_open: self.last_draft_open.clone(),
            draft_tail: self.last_draft_tail.clone(),
            detected_language: self.detected_language.clone(),
            is_replace: false,
            divergence_detected: false,
            latency_ms,
        }
    }

    fn handle_commit(&mut self, words: &[SttWord], latency_ms: u32) -> TranscriptDelta {
        let joined_raw = join_stt_words(words);
        let post = self.postproc.process_utterance(&joined_raw);
        let norm_commit: Vec<String> = post
            .formatted
            .split(' ')
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect();

        // TinyASR can freeze just the beginning of a long open region.
        // Keep the already typed suffix locked across that boundary.
        let carry = if !norm_commit.is_empty()
            && self.injected_words.len() > norm_commit.len()
            && self.injected_words.starts_with(&norm_commit)
        {
            self.injected_words.split_off(norm_commit.len())
        } else {
            Vec::new()
        };

        let had_prior_before_utterance = !self.committed_utterances.is_empty();
        let had_prior_in_os = had_prior_before_utterance || !self.injected_words.is_empty();

        // String-prefix fast path handles fused closing punctuation ("دنیا.") and
        // voice-command newlines ("سلام\nخوبی") without false divergence or dropped suffixes!
        let injected_prefix_str = self.injected_words.join(" ");
        let mut divergence_detected = false;
        let committed_delta = if !self.injected_words.is_empty()
            && post.formatted.starts_with(&injected_prefix_str)
        {
            let suffix = &post.formatted[injected_prefix_str.len()..];
            if suffix.is_empty() {
                None
            } else {
                Some(suffix.to_string())
            }
        } else {
            // Word-level Longest Common Prefix against already-injected words
            let lcp = self
                .injected_words
                .iter()
                .zip(norm_commit.iter())
                .take_while(|(a, b)| a == b)
                .count();

            let to_inject: Vec<String> = if lcp == self.injected_words.len() {
                norm_commit[lcp..].to_vec()
            } else {
                // Rare divergence: NEVER send synthetic Backspaces.
                divergence_detected = true;
                if norm_commit.len() > self.injected_words.len() {
                    norm_commit[self.injected_words.len()..].to_vec()
                } else {
                    Vec::new()
                }
            };

            if to_inject.is_empty() {
                None
            } else {
                Some(format_append_delta(&to_inject, had_prior_in_os))
            }
        };

        if !post.formatted.is_empty() {
            self.committed_utterances.push(post.formatted);
        }

        // Reset per-utterance streaming state for the next utterance
        let finished_utterance_id = self.utterance_id;
        self.utterance_id += 1;
        self.injected_words = carry;
        self.prev_open.clear();
        self.stability_counts.clear();
        self.last_draft_open.clear();
        self.last_draft_tail.clear();

        TranscriptDelta {
            session_id: self.session_id.clone(),
            utterance_id: finished_utterance_id,
            committed_delta,
            full_committed: self.full_committed_text(),
            draft_open: String::new(),
            draft_tail: String::new(),
            detected_language: self.detected_language.clone(),
            is_replace: false,
            divergence_detected,
            latency_ms,
        }
    }

    fn handle_replace(&mut self, words: &[SttWord], latency_ms: u32) -> TranscriptDelta {
        let joined_raw = join_stt_words(words);
        let post = self.postproc.process_utterance(&joined_raw);
        self.committed_utterances.clear();
        if !post.formatted.is_empty() {
            self.committed_utterances.push(post.formatted);
        }
        self.injected_words.clear();
        self.prev_open.clear();
        self.stability_counts.clear();
        self.last_draft_open.clear();
        self.last_draft_tail.clear();

        // STRICT INVARIANT: `Replace` NEVER injects into the external OS cursor (`committed_delta: None`).
        TranscriptDelta {
            session_id: self.session_id.clone(),
            utterance_id: self.utterance_id,
            committed_delta: None,
            full_committed: self.full_committed_text(),
            draft_open: String::new(),
            draft_tail: String::new(),
            detected_language: self.detected_language.clone(),
            is_replace: true,
            divergence_detected: false,
            latency_ms,
        }
    }
}

/// Generic Local Agreement-N stabilizer for future non-streaming chunked engines
/// (e.g., ONNX/GGML Whisper adapters with `capabilities().native_streaming == false`).
pub struct SlidingWindowStabilizer {
    min_agreement: usize,
    history: Vec<Vec<String>>,
    committed: Vec<String>,
}

impl SlidingWindowStabilizer {
    pub fn new(min_agreement: usize) -> Self {
        Self {
            min_agreement: min_agreement.max(2),
            history: Vec::new(),
            committed: Vec::new(),
        }
    }

    pub fn reset(&mut self) {
        self.history.clear();
        self.committed.clear();
    }

    /// Feeds the latest overlapping window transcript and returns `(open_agreed, tail_unagreed)`.
    pub fn push_window_hypothesis(&mut self, tokens: Vec<String>) -> RawSttEvent {
        self.history.push(tokens.clone());
        if self.history.len() > self.min_agreement {
            self.history.remove(0);
        }

        if self.history.len() == self.min_agreement {
            let min_len = self.history.iter().map(Vec::len).min().unwrap_or(0);
            let mut lcp = 0usize;
            for i in 0..min_len {
                let first = &self.history[0][i];
                if self.history.iter().all(|h| &h[i] == first) {
                    lcp = i + 1;
                } else {
                    break;
                }
            }
            if lcp > self.committed.len() {
                self.committed = self.history[0][..lcp].to_vec();
            }
        }

        let open: Vec<SttWord> = self
            .committed
            .iter()
            .map(|t| SttWord::simple(t.clone(), 0, 0))
            .collect();
        let tail_start = self.committed.len().min(tokens.len());
        let tail: Vec<SttWord> = tokens[tail_start..]
            .iter()
            .map(|t| SttWord::simple(t.clone(), 0, 0))
            .collect();

        RawSttEvent::Partial { open, tail }
    }

    /// Flushes remaining tail words on silence/end-of-segment.
    pub fn flush(&mut self) -> RawSttEvent {
        let final_tokens = self
            .history
            .last()
            .cloned()
            .unwrap_or_else(|| self.committed.clone());
        self.reset();
        RawSttEvent::Commit(
            final_tokens
                .into_iter()
                .map(|t| SttWord::simple(t, 0, 0))
                .collect(),
        )
    }
}

fn words_to_tokens(words: &[SttWord]) -> Vec<String> {
    let mut out: Vec<String> = Vec::with_capacity(words.len());
    for w in words {
        if w.join {
            if let Some(last) = out.last_mut() {
                last.push_str(&w.text);
                continue;
            }
        }
        out.push(w.text.clone());
    }
    out
}

fn join_stt_words(words: &[SttWord]) -> String {
    let mut out = String::new();
    for (i, w) in words.iter().enumerate() {
        if i > 0 && !w.join && !w.text.starts_with('\n') {
            out.push(' ');
        }
        out.push_str(&w.text);
    }
    out
}

fn format_append_delta(tokens: &[String], had_prior: bool) -> String {
    let mut out = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        let starts_punct_or_nl = tok.starts_with('\n')
            || matches!(
                tok.as_str(),
                "." | "," | "،" | "؛" | "؟" | "?" | "!" | ":" | ")" | "]" | "»"
            );
        let need_space = if idx == 0 {
            had_prior && !starts_punct_or_nl
        } else {
            !starts_punct_or_nl && !out.ends_with('\n')
        };
        if need_space {
            out.push(' ');
        }
        out.push_str(tok);
    }
    out
}
