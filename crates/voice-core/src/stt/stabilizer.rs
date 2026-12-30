use crate::postproc::{
    is_attaching_persian_suffix, is_attaching_voice_command, is_single_word_voice_command,
    is_trailing_filler_or_stutter, should_holdback_frontier_prefix, split_preserving_newlines,
    PersianPostProcessor,
};
use crate::types::{CommitGranularity, PostProcConfig, RawSttEvent, SttWord, TranscriptDelta};
use std::time::{Duration, Instant};

const LAG_WORDS: usize = 1;
const MIN_AGREEMENT: u8 = 2;
const DWELL_LOCK_MS: u64 = 240;
const PAUSE_DWELL_LOCK_MS: u64 = 200;
const PAUSE_VAD_SILENT_MS: u32 = 350;
const ANCHOR_SEARCH_RADIUS: usize = 4;

enum FrontierMatch {
    Exact(usize),
    TrailingAttach {
        frontier: usize,
        new_word: String,
        suffix: String,
        diverged: bool,
    },
    Anchor {
        frontier: usize,
        diverged: bool,
    },
}

/// Streaming stabilizer converting raw engine events into append-only OS injection deltas
/// and structured UI transcript updates.
///
/// Uses **Normalized Frontier-Anchor Alignment** so retroactive punctuation, spelling edits,
/// or ZWNJ token-count shifts never stall live word streaming, and promotes unrevised open words
/// via dwell time (`poll_dwell_commit`) even when the engine deduplicates identical `Partial` frames.
///
/// Enforces the **Append-Only OS Cursor Invariant**: external OS apps never receive
/// destructive synthetic Backspaces; `Replace` updates Studio/History only.
pub struct StreamingStabilizer {
    session_id: String,
    granularity: CommitGranularity,
    postproc: PersianPostProcessor,
    utterance_id: u64,
    detected_language: Option<String>,
    /// Exact post-processed tokens already injected into the external OS cursor for the current utterance.
    injected_words: Vec<String>,
    /// Normalized matching keys parallel to `injected_words`.
    injected_norm: Vec<String>,
    /// Whether the current active utterance inherited mid-sentence carried words from a partial freeze.
    started_with_carry: bool,
    /// Frontier-relative previous suffix (`norm_open[frontier..]`) for Local Agreement tracking.
    suffix_prev: Vec<String>,
    /// Consecutive agreement counts strictly relative to `frontier`.
    suffix_stability: Vec<u8>,
    /// First-seen timestamps strictly relative to `frontier` for dwell-time promotion.
    suffix_first_seen: Vec<Instant>,
    /// Pending trailing suffix attachment on `injected_words.last()`: `(suffix, new_word, agreement, first_seen)`.
    pending_attach: Option<(String, String, u8, Instant)>,
    /// Last diverged prefix `norm_open[..frontier]` for which `divergence_detected` was reported.
    last_anchored_prefix: Vec<String>,
    /// Cached latest partial state so `poll_dwell_commit` can promote words without duplicate Partials.
    last_norm_open: Vec<String>,
    last_norm_tail: Vec<String>,
    last_frontier: usize,
    last_tail_non_empty: bool,
    last_latency_ms: u32,
    /// Accumulated committed session utterances (for Studio / History).
    committed_utterances: Vec<String>,
    /// Incrementally maintained formatted cache of `committed_utterances`.
    committed_prefix_cache: String,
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
            injected_norm: Vec::new(),
            started_with_carry: false,
            suffix_prev: Vec::new(),
            suffix_stability: Vec::new(),
            suffix_first_seen: Vec::new(),
            pending_attach: None,
            last_anchored_prefix: Vec::new(),
            last_norm_open: Vec::new(),
            last_norm_tail: Vec::new(),
            last_frontier: 0,
            last_tail_non_empty: false,
            last_latency_ms: 0,
            committed_utterances: Vec::new(),
            committed_prefix_cache: String::new(),
            last_draft_open: String::new(),
            last_draft_tail: String::new(),
        }
    }

    pub fn update_postproc_config(&mut self, cfg: PostProcConfig) {
        self.postproc.update_config(cfg);
    }

    /// Returns `true` when un-injected open words or a pending trailing attachment are waiting
    /// in `LivePrefixLock` mode and may be promoted via `poll_dwell_commit`.
    pub fn has_pending_draft(&self) -> bool {
        self.granularity == CommitGranularity::LivePrefixLock
            && (self.pending_attach.is_some() || self.last_norm_open.len() > self.last_frontier)
    }

    pub fn full_committed_text(&self) -> String {
        if self.injected_words.is_empty() {
            return self.committed_prefix_cache.clone();
        }
        let live = join_formatted_tokens(&self.injected_words);
        if self.committed_prefix_cache.is_empty() {
            return live;
        }
        if live.is_empty() {
            return self.committed_prefix_cache.clone();
        }
        let mut out = String::with_capacity(self.committed_prefix_cache.len() + 1 + live.len());
        out.push_str(&self.committed_prefix_cache);
        if out.ends_with('\n') && live.starts_with("\n• ") {
            out.push_str(&live[1..]);
            return out;
        }
        if !ends_with_no_space_after(&out)
            && !live.starts_with('\n')
            && !live.starts_with('\t')
            && !starts_with_closing_punct(&live)
        {
            out.push(' ');
        }
        out.push_str(&live);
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

    /// Promotes unrevised open words (or a pending trailing suffix attachment) whose dwell time
    /// has elapsed, breaking engine `Partial` display deduplication during pauses or steady speech.
    pub fn poll_dwell_commit(
        &mut self,
        now: Instant,
        vad_silent_ms: u32,
    ) -> Option<TranscriptDelta> {
        if self.granularity != CommitGranularity::LivePrefixLock {
            return None;
        }
        if self.pending_attach.is_none() && self.last_norm_open.len() <= self.last_frontier {
            return None;
        }

        let in_pause = vad_silent_ms >= PAUSE_VAD_SILENT_MS;
        let dwell_threshold = Duration::from_millis(if in_pause {
            PAUSE_DWELL_LOCK_MS
        } else {
            DWELL_LOCK_MS
        });

        let mut delta_buf = String::new();

        // 1. Check pending trailing attachment first so we never advance past it out-of-order.
        if let Some((suffix, new_word, count, first_seen)) = self.pending_attach.clone() {
            if count >= MIN_AGREEMENT || now.duration_since(first_seen) >= dwell_threshold {
                delta_buf.push_str(&suffix);
                if let Some(last_w) = self.injected_words.last_mut() {
                    *last_w = new_word;
                }
                if let (Some(last_w), Some(last_n)) =
                    (self.injected_words.last(), self.injected_norm.last_mut())
                {
                    *last_n = normalize_match_token(last_w);
                }
                if !self.last_anchored_prefix.is_empty() && self.last_frontier > 0 {
                    if let (Some(tok), Some(ap_last)) = (
                        self.last_norm_open.get(self.last_frontier - 1),
                        self.last_anchored_prefix.last_mut(),
                    ) {
                        *ap_last = tok.clone();
                    }
                }
                self.pending_attach = None;
            } else {
                return None;
            }
        }

        // 2. Promote consecutive dwell-ready words from `last_norm_open[last_frontier..limit]`.
        let lag = if self.last_tail_non_empty || in_pause {
            0
        } else {
            LAG_WORDS
        };
        let limit = self.compute_lock_limit(
            &self.last_norm_open,
            &self.last_norm_tail,
            self.last_frontier,
            lag,
        );

        if limit > self.last_frontier {
            let max_rel = limit - self.last_frontier;
            let mut newly_locked = Vec::new();
            for rel in 0..max_rel {
                let stab = self.suffix_stability.get(rel).copied().unwrap_or(0);
                let elapsed = self
                    .suffix_first_seen
                    .get(rel)
                    .map(|t| now.duration_since(*t))
                    .unwrap_or_default();
                if stab >= MIN_AGREEMENT || elapsed >= dwell_threshold {
                    newly_locked.push(self.last_norm_open[self.last_frontier + rel].clone());
                } else {
                    break;
                }
            }

            if !newly_locked.is_empty() {
                let prior = if !delta_buf.is_empty() {
                    PriorSpacing {
                        had_prior: true,
                        no_space: ends_with_no_space_after(&delta_buf),
                        ends_newline: delta_buf.ends_with('\n'),
                    }
                } else {
                    self.prior_spacing_state()
                };
                delta_buf.push_str(&format_append_delta(&newly_locked, prior));
                self.commit_locked_suffix_tokens(&newly_locked);
            }
        }

        if delta_buf.is_empty() {
            return None;
        }

        let rem = if self.last_frontier <= self.last_norm_open.len() {
            &self.last_norm_open[self.last_frontier..]
        } else {
            &[]
        };
        self.last_draft_open = join_formatted_tokens(rem);

        Some(TranscriptDelta {
            session_id: self.session_id.clone(),
            utterance_id: self.utterance_id,
            committed_delta: Some(delta_buf),
            full_committed: self.full_committed_text(),
            draft_open: self.last_draft_open.clone(),
            draft_tail: self.last_draft_tail.clone(),
            detected_language: self.detected_language.clone(),
            is_replace: false,
            divergence_detected: false,
            latency_ms: self.last_latency_ms,
        })
    }

    fn handle_partial(
        &mut self,
        open: &[SttWord],
        tail: &[SttWord],
        latency_ms: u32,
    ) -> TranscriptDelta {
        let now = Instant::now();
        let open_at_sentence_start = !self.started_with_carry
            && (self.committed_prefix_cache.is_empty()
                || ends_with_sentence_terminal(&self.committed_prefix_cache));
        let open_raw: Vec<String> = words_to_tokens(open);
        let norm_open = self
            .postproc
            .process_streaming_with_sentence_start(&open_raw, open_at_sentence_start);

        let tail_raw: Vec<String> = words_to_tokens(tail);
        let norm_tail = self.postproc.process_streaming(&tail_raw);

        let resolution = self.resolve_frontier(&norm_open);
        let mut frontier;
        let mut divergence_detected = false;
        let mut delta_buf = String::new();
        let mut attachment_blocking = false;

        match resolution {
            FrontierMatch::Exact(f) => {
                frontier = f;
                self.pending_attach = None;
                self.last_anchored_prefix.clear();
            }
            FrontierMatch::TrailingAttach {
                frontier: f,
                new_word,
                suffix,
                diverged,
            } => {
                frontier = f;
                if diverged {
                    divergence_detected = self.record_divergence_shift(&norm_open[..frontier]);
                } else {
                    self.last_anchored_prefix.clear();
                }

                if self.granularity == CommitGranularity::LivePrefixLock {
                    let (count, first_seen) = match &self.pending_attach {
                        Some((prev_suf, _, prev_cnt, prev_t)) if prev_suf == &suffix => {
                            (prev_cnt.saturating_add(1), *prev_t)
                        }
                        _ => (1, now),
                    };
                    if count >= MIN_AGREEMENT
                        || now.duration_since(first_seen) >= Duration::from_millis(DWELL_LOCK_MS)
                    {
                        delta_buf.push_str(&suffix);
                        if let Some(last_w) = self.injected_words.last_mut() {
                            *last_w = new_word;
                        }
                        if let (Some(last_w), Some(last_n)) =
                            (self.injected_words.last(), self.injected_norm.last_mut())
                        {
                            *last_n = normalize_match_token(last_w);
                        }
                        self.pending_attach = None;
                    } else {
                        self.pending_attach = Some((suffix, new_word, count, first_seen));
                        attachment_blocking = true;
                    }
                } else {
                    self.pending_attach = None;
                }
            }
            FrontierMatch::Anchor {
                frontier: f,
                diverged,
            } => {
                frontier = f;
                self.pending_attach = None;
                if diverged {
                    divergence_detected = self.record_divergence_shift(&norm_open[..frontier]);
                }
            }
        }

        // Update frontier-relative stability counters & dwell timestamps over `norm_open[frontier..]`.
        let suffix_slice = if frontier <= norm_open.len() {
            &norm_open[frontier..]
        } else {
            &[]
        };
        let mut new_stability = vec![1_u8; suffix_slice.len()];
        let mut new_first_seen = vec![now; suffix_slice.len()];
        let common = suffix_slice.len().min(self.suffix_prev.len());
        for i in 0..common {
            if suffix_slice[i] == self.suffix_prev[i] {
                new_stability[i] = self
                    .suffix_stability
                    .get(i)
                    .copied()
                    .unwrap_or(1)
                    .saturating_add(1);
                new_first_seen[i] = self.suffix_first_seen.get(i).copied().unwrap_or(now);
            } else {
                break;
            }
        }
        self.suffix_prev = suffix_slice.to_vec();
        self.suffix_stability = new_stability;
        self.suffix_first_seen = new_first_seen;

        if self.granularity == CommitGranularity::LivePrefixLock && !attachment_blocking {
            // When `tail` has words, `open` is already >= 320 ms behind live audio.
            let lag = if !norm_tail.is_empty() { 0 } else { LAG_WORDS };
            let limit = self.compute_lock_limit(&norm_open, &norm_tail, frontier, lag);

            if limit > frontier {
                let dwell_threshold = Duration::from_millis(DWELL_LOCK_MS);
                let max_rel = limit - frontier;
                let mut newly_locked = Vec::new();
                for rel in 0..max_rel {
                    let stab = self.suffix_stability.get(rel).copied().unwrap_or(0);
                    let elapsed = self
                        .suffix_first_seen
                        .get(rel)
                        .map(|t| now.duration_since(*t))
                        .unwrap_or_default();
                    if stab >= MIN_AGREEMENT || elapsed >= dwell_threshold {
                        newly_locked.push(norm_open[frontier + rel].clone());
                    } else {
                        break;
                    }
                }

                if !newly_locked.is_empty() {
                    let prior = if !delta_buf.is_empty() {
                        PriorSpacing {
                            had_prior: true,
                            no_space: ends_with_no_space_after(&delta_buf),
                            ends_newline: delta_buf.ends_with('\n'),
                        }
                    } else {
                        self.prior_spacing_state()
                    };
                    delta_buf.push_str(&format_append_delta(&newly_locked, prior));
                    self.last_frontier = frontier;
                    self.commit_locked_suffix_tokens(&newly_locked);
                    frontier = self.last_frontier;
                }
            }
        }

        // Persist latest partial view for `poll_dwell_commit`
        self.last_norm_open = norm_open;
        self.last_norm_tail = norm_tail;
        self.last_frontier = frontier;
        self.last_tail_non_empty = !self.last_norm_tail.is_empty();
        self.last_latency_ms = latency_ms;

        let remaining_open = if frontier <= self.last_norm_open.len() {
            &self.last_norm_open[frontier..]
        } else {
            &[]
        };
        self.last_draft_open = join_formatted_tokens(remaining_open);
        self.last_draft_tail = join_formatted_tokens(&self.last_norm_tail);

        let committed_delta = if delta_buf.is_empty() {
            None
        } else {
            Some(delta_buf)
        };

        TranscriptDelta {
            session_id: self.session_id.clone(),
            utterance_id: self.utterance_id,
            committed_delta,
            full_committed: self.full_committed_text(),
            draft_open: self.last_draft_open.clone(),
            draft_tail: self.last_draft_tail.clone(),
            detected_language: self.detected_language.clone(),
            is_replace: false,
            divergence_detected,
            latency_ms,
        }
    }

    fn handle_commit(&mut self, words: &[SttWord], latency_ms: u32) -> TranscriptDelta {
        let joined_raw = join_stt_words(words);
        let post = self.postproc.process_utterance(&joined_raw);
        let norm_commit = split_preserving_newlines(&post.formatted);
        let norm_commit_keys: Vec<String> = norm_commit
            .iter()
            .map(|s| normalize_match_token(s))
            .collect();

        // TinyASR can freeze just the beginning of a long open region (and re-capitalize via
        // `cap_first()`). Use normalized prefix matching so already-typed words carry cleanly.
        let (carry_words, carry_norm) = if !norm_commit.is_empty()
            && self.injected_words.len() > norm_commit.len()
            && self
                .injected_norm
                .iter()
                .zip(norm_commit_keys.iter())
                .all(|(a, b)| a == b)
        {
            let cw = self.injected_words.split_off(norm_commit.len());
            let cn = self.injected_norm.split_off(norm_commit.len());
            (cw, cn)
        } else {
            (Vec::new(), Vec::new())
        };

        let prior = self.prior_spacing_state();
        let injected_prefix_str = join_formatted_tokens(&self.injected_words);
        let mut divergence_detected = false;

        let committed_delta = if !carry_words.is_empty() {
            // Words after `norm_commit` are already present at the external OS cursor; never
            // append punctuation or suffixes onto `norm_commit` after them.
            if !post.formatted.eq_ignore_ascii_case(&injected_prefix_str) {
                divergence_detected = true;
            }
            None
        } else if !self.injected_words.is_empty()
            && starts_with_ignore_ascii_case(&post.formatted, &injected_prefix_str)
        {
            // Fast path: exact or ASCII case-insensitive string prefix handles fused closing
            // punctuation ("دنیا."), voice-command newlines ("سلام\nخوبی"), and TinyASR
            // `cap_first()` case refinement without false divergence or dropped suffixes.
            let suffix = &post.formatted[injected_prefix_str.len()..];
            if suffix.is_empty() {
                None
            } else {
                Some(suffix.to_string())
            }
        } else if self.injected_words.is_empty() {
            if norm_commit.is_empty() {
                None
            } else {
                Some(format_append_delta(&norm_commit, prior))
            }
        } else {
            // Normalized frontier-anchor alignment prevents both duplicated and dropped tail words
            // when earlier words diverged or capitalization changed on commit.
            match self.resolve_frontier(&norm_commit) {
                FrontierMatch::Exact(frontier) => {
                    if frontier < norm_commit.len() {
                        Some(format_append_delta(&norm_commit[frontier..], prior))
                    } else {
                        None
                    }
                }
                FrontierMatch::TrailingAttach {
                    frontier,
                    suffix,
                    diverged,
                    ..
                } => {
                    divergence_detected = diverged;
                    let mut out = suffix;
                    if frontier < norm_commit.len() {
                        let tail_prior = PriorSpacing {
                            had_prior: true,
                            no_space: ends_with_no_space_after(&out),
                            ends_newline: out.ends_with('\n'),
                        };
                        out.push_str(&format_append_delta(&norm_commit[frontier..], tail_prior));
                    }
                    if out.is_empty() {
                        None
                    } else {
                        Some(out)
                    }
                }
                FrontierMatch::Anchor { frontier, diverged } => {
                    divergence_detected = diverged;
                    if frontier < norm_commit.len() {
                        Some(format_append_delta(&norm_commit[frontier..], prior))
                    } else {
                        None
                    }
                }
            }
        };

        if !post.formatted.is_empty() {
            append_utterance_to_cache(&mut self.committed_prefix_cache, &post.formatted);
            self.committed_utterances.push(post.formatted);
        }

        // Reset per-utterance streaming state for the next utterance
        let finished_utterance_id = self.utterance_id;
        self.utterance_id += 1;
        self.started_with_carry = !carry_words.is_empty();
        self.injected_words = carry_words;
        self.injected_norm = carry_norm;
        self.suffix_prev.clear();
        self.suffix_stability.clear();
        self.suffix_first_seen.clear();
        self.pending_attach = None;
        self.last_anchored_prefix.clear();
        self.last_norm_open.clear();
        self.last_norm_tail.clear();
        self.last_frontier = 0;
        self.last_tail_non_empty = false;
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
        self.committed_prefix_cache.clear();
        if !post.formatted.is_empty() {
            append_utterance_to_cache(&mut self.committed_prefix_cache, &post.formatted);
            self.committed_utterances.push(post.formatted);
        }
        self.injected_words.clear();
        self.injected_norm.clear();
        self.started_with_carry = false;
        self.suffix_prev.clear();
        self.suffix_stability.clear();
        self.suffix_first_seen.clear();
        self.pending_attach = None;
        self.last_anchored_prefix.clear();
        self.last_norm_open.clear();
        self.last_norm_tail.clear();
        self.last_frontier = 0;
        self.last_tail_non_empty = false;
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

    /// Resets per-utterance streaming state across a proactive STT session rollover (`!emits_eou`)
    /// where a brand-new `SttSession` restarts at token index `0`. Preserves accumulated session
    /// history (`committed_utterances` / `committed_prefix_cache`) so spacing and `full_committed`
    /// stay seamless while preventing stale `injected_words` / `carry_words` from shadowing words
    /// in the next segment.
    pub fn reset_for_rollover(&mut self, committed_during_finish: bool) {
        if !committed_during_finish && !self.injected_words.is_empty() {
            let carried = join_formatted_tokens(&self.injected_words);
            if !carried.is_empty() {
                append_utterance_to_cache(&mut self.committed_prefix_cache, &carried);
                self.committed_utterances.push(carried);
            }
            self.utterance_id += 1;
        }
        self.injected_words.clear();
        self.injected_norm.clear();
        self.started_with_carry = false;
        self.suffix_prev.clear();
        self.suffix_stability.clear();
        self.suffix_first_seen.clear();
        self.pending_attach = None;
        self.last_anchored_prefix.clear();
        self.last_norm_open.clear();
        self.last_norm_tail.clear();
        self.last_frontier = 0;
        self.last_tail_non_empty = false;
        self.last_draft_open.clear();
        self.last_draft_tail.clear();
    }

    fn resolve_frontier(&self, norm_open: &[String]) -> FrontierMatch {
        let k = self.injected_words.len();
        if k == 0 {
            return FrontierMatch::Exact(0);
        }

        // 1. Exact or ASCII case-only prefix match (harmless case refinement such as TinyASR
        // `cap_first()` on commit never triggers a spurious divergence banner)
        if k <= norm_open.len()
            && self
                .injected_words
                .iter()
                .zip(&norm_open[..k])
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            return FrontierMatch::Exact(k);
        }

        // 2. Trailing attachment on the last injected word with intact (or case-only) earlier prefix
        if k - 1 < norm_open.len()
            && self.injected_words[..k - 1]
                .iter()
                .zip(&norm_open[..k - 1])
                .all(|(a, b)| a.eq_ignore_ascii_case(b))
        {
            let prev_last = &self.injected_words[k - 1];
            let cand_last = &norm_open[k - 1];
            if starts_with_ignore_ascii_case(cand_last, prev_last)
                && cand_last.len() > prev_last.len()
            {
                return FrontierMatch::TrailingAttach {
                    frontier: k,
                    new_word: cand_last.clone(),
                    suffix: cand_last[prev_last.len()..].to_string(),
                    diverged: false,
                };
            }
        }

        // 3. Fuzzy normalized frontier-anchor search within `[k - 4 ..= k + 4]`
        let open_norm: Vec<String> = norm_open.iter().map(|s| normalize_match_token(s)).collect();
        let win_start = k.saturating_sub(ANCHOR_SEARCH_RADIUS);
        let win_end = (k + ANCHOR_SEARCH_RADIUS).min(norm_open.len());

        let mut candidate_ends: Vec<usize> = (win_start..=win_end).collect();
        candidate_ends.sort_by_key(|&end| end.abs_diff(k));

        let last_injected = &self.injected_words[k - 1];

        for gram in [3usize, 2, 1] {
            if k < gram {
                continue;
            }
            let anchor = &self.injected_norm[k - gram..k];
            for &end in &candidate_ends {
                if end < gram {
                    continue;
                }
                let start = end - gram;
                // 3a. Exact normalized n-gram anchor match
                if open_norm[start..end] == anchor[..] {
                    let cand_last = &norm_open[end - 1];
                    if starts_with_ignore_ascii_case(cand_last, last_injected)
                        && cand_last.len() > last_injected.len()
                    {
                        return FrontierMatch::TrailingAttach {
                            frontier: end,
                            new_word: cand_last.clone(),
                            suffix: cand_last[last_injected.len()..].to_string(),
                            diverged: true,
                        };
                    }
                    return FrontierMatch::Anchor {
                        frontier: end,
                        diverged: true,
                    };
                }

                // 3b. Normalized prefix attachment on the anchor's final token (e.g. "کتاب" -> "کتاب‌های")
                if open_norm[start..end - 1] == anchor[..gram - 1]
                    && open_norm[end - 1].starts_with(anchor[gram - 1].as_str())
                    && open_norm[end - 1].len() > anchor[gram - 1].len()
                {
                    let cand_last = &norm_open[end - 1];
                    if starts_with_ignore_ascii_case(cand_last, last_injected)
                        && cand_last.len() > last_injected.len()
                    {
                        return FrontierMatch::TrailingAttach {
                            frontier: end,
                            new_word: cand_last.clone(),
                            suffix: cand_last[last_injected.len()..].to_string(),
                            diverged: true,
                        };
                    }
                    return FrontierMatch::Anchor {
                        frontier: end,
                        diverged: true,
                    };
                }
            }
        }

        // 4. Fallback if completely rewritten: stay aligned near `k` so streaming never freezes.
        FrontierMatch::Anchor {
            frontier: k.min(norm_open.len()),
            diverged: true,
        }
    }

    fn record_divergence_shift(&mut self, prefix: &[String]) -> bool {
        if self.last_anchored_prefix.as_slice() != prefix {
            self.last_anchored_prefix = prefix.to_vec();
            true
        } else {
            false
        }
    }

    fn compute_lock_limit(
        &self,
        norm_open: &[String],
        norm_tail: &[String],
        frontier: usize,
        lag: usize,
    ) -> usize {
        let mut limit = norm_open.len().saturating_sub(lag);
        let cmds_enabled = self.postproc.config().voice_commands_enabled;
        let zwnj_enabled = self.postproc.config().zwnj_enabled;
        let fillers_enabled = self.postproc.config().remove_filler_words;

        while limit > frontier {
            let candidate = &norm_open[limit - 1];
            let next_tok = norm_open
                .get(limit)
                .or_else(|| norm_tail.first())
                .map(String::as_str);
            let hold_prefix =
                should_holdback_frontier_prefix(candidate, next_tok, cmds_enabled, zwnj_enabled);
            let hold_ellipsis = candidate.ends_with("...");
            // When `lag == 0`, `norm_open.last()` may be an unconverted trailing 1-word voice
            // command (skipped by `process_streaming`); never inject its literal spoken word.
            let hold_trailing_cmd =
                limit == norm_open.len() && cmds_enabled && is_single_word_voice_command(candidate);
            // When `lag == 0`, `norm_open.last()` may also be a trailing filler or uncollapsed
            // stutter duplicate (skipped by `process_streaming`); hold it back until resolved.
            let hold_trailing_filler = limit == norm_open.len()
                && fillers_enabled
                && is_trailing_filler_or_stutter(norm_open, limit - 1);
            // Hold back if the immediately following open token is an attaching Persian suffix,
            // or if `limit` sits at the end of `open` and `tail[0]` is a suffix or attaching command.
            let hold_next_open_suffix = zwnj_enabled
                && limit < norm_open.len()
                && is_attaching_persian_suffix(&norm_open[limit]);
            let hold_next_tail_attach = limit == norm_open.len()
                && norm_tail.first().is_some_and(|t| {
                    (zwnj_enabled && is_attaching_persian_suffix(t))
                        || (cmds_enabled && is_attaching_voice_command(t))
                });

            if hold_prefix
                || hold_ellipsis
                || hold_trailing_cmd
                || hold_trailing_filler
                || hold_next_open_suffix
                || hold_next_tail_attach
            {
                limit -= 1;
            } else {
                break;
            }
        }

        limit
    }

    fn prior_spacing_state(&self) -> PriorSpacing {
        if let Some(last) = self.injected_words.last() {
            PriorSpacing {
                had_prior: true,
                no_space: ends_with_no_space_after(last),
                ends_newline: last.ends_with('\n'),
            }
        } else if !self.committed_prefix_cache.is_empty() {
            PriorSpacing {
                had_prior: true,
                no_space: ends_with_no_space_after(&self.committed_prefix_cache),
                ends_newline: self.committed_prefix_cache.ends_with('\n'),
            }
        } else {
            PriorSpacing::default()
        }
    }

    fn commit_locked_suffix_tokens(&mut self, newly_locked: &[String]) {
        let count = newly_locked.len();
        self.injected_words.extend(newly_locked.iter().cloned());
        self.injected_norm
            .extend(newly_locked.iter().map(|s| normalize_match_token(s)));
        if !self.last_anchored_prefix.is_empty() {
            self.last_anchored_prefix
                .extend(newly_locked.iter().cloned());
        }
        let drain_prev = count.min(self.suffix_prev.len());
        self.suffix_prev.drain(..drain_prev);
        let drain_stab = count.min(self.suffix_stability.len());
        self.suffix_stability.drain(..drain_stab);
        let drain_seen = count.min(self.suffix_first_seen.len());
        self.suffix_first_seen.drain(..drain_seen);
        self.last_frontier += count;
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

/// Normalizes a token into a canonical frontier-alignment key:
/// strips leading/trailing punctuation (`،؛؟.,!?:»«"'()[]…`), folds Arabic `ي/ى→ی` & `ك→ک`,
/// strips ZWNJ `\u{200C}`, and lowercases.
fn normalize_match_token(token: &str) -> String {
    if matches!(token, "\n" | "\n\n" | "\n• " | "\t") {
        return token.to_string();
    }
    let trimmed = token.trim_matches(|c: char| {
        matches!(
            c,
            '،' | '؛'
                | '؟'
                | '.'
                | ','
                | ';'
                | '!'
                | '?'
                | ':'
                | '»'
                | '«'
                | '"'
                | '\''
                | '('
                | ')'
                | '['
                | ']'
                | '…'
        )
    });
    let source = if trimmed.is_empty() {
        token.trim()
    } else {
        trimmed
    };

    let mut out = String::with_capacity(source.len());
    for ch in source.chars() {
        match ch {
            '\u{200C}' => continue,
            '\u{064A}' | '\u{0649}' => out.push('\u{06CC}'),
            '\u{0643}' => out.push('\u{06A9}'),
            other => {
                for lc in other.to_lowercase() {
                    out.push(lc);
                }
            }
        }
    }
    out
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

#[derive(Debug, Clone, Copy, Default)]
struct PriorSpacing {
    had_prior: bool,
    no_space: bool,
    ends_newline: bool,
}

#[inline]
fn starts_with_ignore_ascii_case(haystack: &str, prefix: &str) -> bool {
    haystack.len() >= prefix.len()
        && haystack.as_bytes()[..prefix.len()].eq_ignore_ascii_case(prefix.as_bytes())
}

fn ends_with_sentence_terminal(s: &str) -> bool {
    if s.ends_with('\n') || s.ends_with("\n• ") || s.ends_with("• ") {
        return true;
    }
    let trimmed = s.trim_end_matches([')', ']', '»', '"', ' ']);
    trimmed.ends_with(['.', '!', '?', '؟', '…'])
}

fn ends_with_no_space_after(s: &str) -> bool {
    s.ends_with('\n')
        || s.ends_with('\t')
        || s.ends_with(' ')
        || s.ends_with(['(', '[', '«', '#', '@', '/'])
}

fn starts_with_closing_punct(s: &str) -> bool {
    s.chars().next().is_some_and(|c| {
        matches!(
            c,
            '.' | ',' | '،' | '؛' | '؟' | '?' | '!' | ':' | '…' | ')' | ']' | '»' | '/'
        )
    })
}

fn append_utterance_to_cache(cache: &mut String, utterance: &str) {
    if cache.ends_with('\n') && utterance.starts_with("\n• ") {
        cache.push_str(&utterance[1..]);
        return;
    }
    if !cache.is_empty()
        && !ends_with_no_space_after(cache)
        && !utterance.starts_with('\n')
        && !utterance.starts_with('\t')
        && !starts_with_closing_punct(utterance)
    {
        cache.push(' ');
    }
    cache.push_str(utterance);
}

fn join_formatted_tokens(tokens: &[String]) -> String {
    format_append_delta(tokens, PriorSpacing::default())
}

fn format_append_delta(tokens: &[String], prior: PriorSpacing) -> String {
    let mut out = String::new();
    for (idx, tok) in tokens.iter().enumerate() {
        if tok == "\n• " {
            let at_fresh_line = if idx == 0 {
                !prior.had_prior || prior.ends_newline
            } else {
                out.is_empty() || out.ends_with('\n')
            };
            if at_fresh_line {
                out.push_str("• ");
            } else {
                out.push_str(tok);
            }
            continue;
        }

        let no_space_before = tok.starts_with('\n')
            || tok == "\t"
            || tok == "/"
            || matches!(
                tok.as_str(),
                "." | "," | "،" | "؛" | "؟" | "?" | "!" | ":" | "…" | ")" | "]" | "»"
            );
        let need_space = if idx == 0 {
            prior.had_prior && !prior.no_space && !no_space_before
        } else {
            !no_space_before && !ends_with_no_space_after(&out)
        };
        if need_space {
            out.push(' ');
        }
        out.push_str(tok);
    }
    out
}
