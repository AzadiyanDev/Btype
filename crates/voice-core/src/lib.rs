pub mod audio;
pub mod dsp;
pub mod error;
pub mod pipeline;
pub mod postproc;
pub mod stt;
pub mod types;

pub use audio::{capture_ring_capacity, list_input_devices};
pub use dsp::{DspChain, PreRollBuffer, TelemetryExtractor, PREROLL_SAMPLES_16KHZ};
pub use error::{SttError, VoiceError};
pub use pipeline::{CorePipeline, PipelineEvent, TelemetryMailbox};
pub use postproc::{
    fold_for_search, is_attaching_suffix_or_command, is_holdback_prefix, PersianPostProcessor,
    PostProcResult,
};
#[cfg(feature = "tinyasr-engine")]
pub use stt::{inspect_tzf_header, TinyAsrEngine, TinyAsrLoadConfig, TzfHeaderInfo};
pub use stt::{MockSttEngine, SlidingWindowStabilizer, StreamingStabilizer, SttEngine, SttSession};
pub use types::*;

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::PI;
    use std::sync::Arc;
    use std::time::Duration;

    fn sine_wave(freq_hz: f32, sample_rate_hz: u32, len: usize, amp: f32) -> Vec<f32> {
        (0..len)
            .map(|i| amp * (2.0 * PI * freq_hz * (i as f32) / (sample_rate_hz as f32)).sin())
            .collect()
    }

    fn rms(samples: &[f32]) -> f32 {
        if samples.is_empty() {
            return 0.0;
        }
        (samples.iter().map(|s| s * s).sum::<f32>() / samples.len() as f32).sqrt()
    }

    #[test]
    fn ring_capacity_scales_power_of_two() {
        assert_eq!(capture_ring_capacity(16_000), 16_384);
        assert_eq!(capture_ring_capacity(44_100), 32_768);
        assert_eq!(capture_ring_capacity(48_000), 32_768);
        assert_eq!(capture_ring_capacity(96_000), 65_536);
    }

    #[test]
    fn preroll_preserves_exact_300ms_chronological_order_without_duplicates() {
        let mut preroll = PreRollBuffer::new();
        // Push 6000 sequential samples (wraps around 4800 capacity)
        let data: Vec<f32> = (0..6000).map(|i| i as f32).collect();
        preroll.push_slice(&data[..2000]);
        preroll.push_slice(&data[2000..6000]);
        assert_eq!(preroll.len(), PREROLL_SAMPLES_16KHZ);

        let mut drained = Vec::new();
        let count = preroll.drain_into(|s| drained.extend_from_slice(s));
        assert_eq!(count, PREROLL_SAMPLES_16KHZ);
        assert_eq!(drained.len(), PREROLL_SAMPLES_16KHZ);
        assert_eq!(drained[0], 1200.0);
        assert_eq!(*drained.last().unwrap(), 5999.0);
        assert!(preroll.is_empty());

        // Second drain must emit zero samples
        let mut second = Vec::new();
        assert_eq!(preroll.drain_into(|s| second.extend_from_slice(s)), 0);
        assert!(second.is_empty());
    }

    #[test]
    fn dsp_48k_to_16k_rnnoise_scaling_preserves_speech_and_attenuates_aliasing() {
        // -18 dBFS (~0.178 peak) voiced 300 Hz + 900 Hz harmonic speech-like tone at 48 kHz
        let len_48k = 48_000; // 1.0 s
        let mut voiced = vec![0.0_f32; len_48k];
        for (i, s) in voiced.iter_mut().enumerate() {
            let t = i as f32 / 48_000.0;
            *s = 0.12 * (2.0 * PI * 300.0 * t).sin() + 0.08 * (2.0 * PI * 900.0 * t).sin();
        }
        let in_rms = rms(&voiced);

        let mut chain = DspChain::new(48_000, true).expect("48k DSP init");
        assert!(chain.rnnoise_active());

        let mut out_all = Vec::new();
        for chunk in voiced.chunks(960) {
            let out = chain.process(chunk).expect("process");
            out_all.extend_from_slice(out.samples_16khz);
        }
        // Skip first 100 ms settling
        let steady = &out_all[1600..];
        let out_rms = rms(steady);
        // Must NOT mute normalized speech (which happens if x32768 scaling is forgotten!)
        assert!(
            out_rms > in_rms * 0.25,
            "RNNoise muted speech: in_rms={in_rms}, out_rms={out_rms}"
        );

        // Verify anti-aliasing: 12 kHz ultrasonic tone at 48 kHz must be strongly attenuated at 16 kHz
        let mut aa_chain = DspChain::new(48_000, false).expect("48k no-rnnoise init");
        let high_tone = sine_wave(12_000.0, 48_000, 24_000, 0.5);
        let mut aa_out = Vec::new();
        for chunk in high_tone.chunks(960) {
            let out = aa_chain.process(chunk).expect("process");
            aa_out.extend_from_slice(out.samples_16khz);
        }
        let aa_rms = rms(&aa_out[800..]);
        assert!(
            aa_rms < 0.005,
            "12 kHz tone aliased into 16 kHz passband: rms={aa_rms}"
        );
    }

    #[test]
    fn dsp_auto_bypasses_rnnoise_on_16k_hfp_mic() {
        let chain = DspChain::new(16_000, true).expect("16k DSP init");
        assert!(!chain.rnnoise_active());
    }

    #[test]
    fn telemetry_60hz_fft_separates_low_mid_high_bands() {
        let cfg = AudioConfig::default();

        let measure = |freq: f32| -> AudioTelemetry {
            let mut ext = TelemetryExtractor::new();
            // -12 dBFS (~0.355 peak) for 350 ms so EMA settles cleanly
            let sig = sine_wave(freq, 16_000, 5_600, 0.355);
            let mut last = AudioTelemetry::silent(PipelineState::Listening, 0, false);
            let mut frames = 0usize;
            ext.push_samples(
                &sig,
                None,
                false,
                &cfg,
                PipelineState::Listening,
                0,
                1000,
                |f| {
                    last = f;
                    frames += 1;
                },
            );
            // 5600 / (16000/60) = 21.0 exact frames!
            assert_eq!(frames, 21);
            last
        };

        let low_t = measure(150.0);
        assert!(
            low_t.low > 0.6 && low_t.mid < 0.15 && low_t.high < 0.15,
            "low={low_t:?}"
        );

        let mid_t = measure(1000.0);
        assert!(
            mid_t.mid > 0.6 && mid_t.low < 0.15 && mid_t.high < 0.15,
            "mid={mid_t:?}"
        );

        let high_t = measure(4500.0);
        assert!(
            high_t.high > 0.6 && high_t.low < 0.15 && high_t.mid < 0.15,
            "high={high_t:?}"
        );
    }

    #[test]
    fn persian_postprocessor_idempotent_zwnj_ast_guard_and_commands() {
        let pp = PersianPostProcessor::default();
        let raw = "اين كتاب است و من مي روم و رفته ام و برنامه‌نویسی ها و رفته است";
        let res1 = pp.process_utterance(raw);
        assert_eq!(
            res1.formatted,
            "این کتاب است و من می‌روم و رفته‌ام و برنامه‌نویسی‌ها و رفته‌است"
        );
        // Strict idempotency
        let res2 = pp.process_utterance(&res1.formatted);
        assert_eq!(res2.formatted, res1.formatted);

        // Voice commands + literal escape
        let cmd = pp.process_utterance("سلام ویرگول کلمه نقطه خط جدید تست نقطه");
        assert_eq!(cmd.formatted, "سلام، نقطه\nتست.");

        // Bilingual spacing & URL preservation (also attaches ZWNJ for "آماده" + "است")
        let bi = pp.process_utterance("نسخه2 آماده است https://example.com/v2");
        assert_eq!(bi.formatted, "نسخه 2 آماده‌است https://example.com/v2");

        // Non-silent consonant-ه guard ("ماه است", "راه است" must NOT get ZWNJ)
        let nonsilent = pp.process_utterance("این ماه است و این راه است");
        assert_eq!(nonsilent.formatted, "این ماه است و این راه است");

        // FTS5 search folding
        assert_eq!(fold_for_search("كتاب‌های ۱۲۳"), "کتاب های 123");

        // Custom replacements dictionary (Persian & Latin case-insensitive)
        let custom_pp = PersianPostProcessor::new(PostProcConfig {
            custom_replacements: vec![
                CustomReplacement {
                    from: "گیت هاب".into(),
                    to: "GitHub".into(),
                },
                CustomReplacement {
                    from: "vtot".into(),
                    to: "VtoT".into(),
                },
            ],
            ..PostProcConfig::default()
        });
        let replaced = custom_pp.process_utterance("پروژه vtot روی گیت هاب است");
        assert_eq!(replaced.formatted, "پروژه VtoT روی GitHub است");
    }

    #[test]
    fn live_prefix_lock_holds_back_persian_mi_and_never_injects_on_replace() {
        let mut stab = StreamingStabilizer::new(
            "s1",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );

        // Partial 1: ["من", "می", "خواهم"] (limit = 2 -> "می" held back -> only "من" seen once)
        let d1 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: vec![
                        SttWord::simple("من", 0, 100),
                        SttWord::simple("می", 100, 200),
                        SttWord::simple("خو", 200, 300),
                    ],
                    tail: vec![],
                },
                20,
            )
            .unwrap();
        assert!(d1.committed_delta.is_none());

        // Partial 2: same open -> "من" reaches agreement=2, "می" is STILL held back!
        let d2 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: vec![
                        SttWord::simple("من", 0, 100),
                        SttWord::simple("می", 100, 200),
                        SttWord::simple("خو", 200, 300),
                    ],
                    tail: vec![],
                },
                20,
            )
            .unwrap();
        assert_eq!(d2.committed_delta.as_deref(), Some("من"));

        // Commit finalizes "می‌خواهم" atomically with ZWNJ intact (and never duplicates "من")
        let d3 = stab
            .handle_event(
                RawSttEvent::Commit(vec![
                    SttWord::simple("من", 0, 100),
                    SttWord::simple("می", 100, 200),
                    SttWord::simple("خواهم", 200, 400),
                ]),
                25,
            )
            .unwrap();
        assert_eq!(d3.committed_delta.as_deref(), Some(" می‌خواهم"));
        assert_eq!(d3.full_committed, "من می‌خواهم");

        // Replace updates Studio/History ONLY, never emits OS injection delta
        let d4 = stab
            .handle_event(
                RawSttEvent::Replace(vec![
                    SttWord::simple("من", 0, 100),
                    SttWord::simple("می‌خواهم.", 100, 400),
                ]),
                10,
            )
            .unwrap();
        assert!(d4.is_replace);
        assert!(d4.committed_delta.is_none());
        assert_eq!(d4.full_committed, "من می‌خواهم.");
    }

    #[test]
    fn live_prefix_survives_partial_freeze_without_retyping_words() {
        let mut s = StreamingStabilizer::new(
            "live",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let words = |text: &str| -> Vec<SttWord> {
            text.split_whitespace()
                .map(|w| SttWord::simple(w, 0, 100))
                .collect()
        };
        let partial = || RawSttEvent::Partial {
            open: words("سلام به همه دوستان"),
            tail: vec![],
        };
        s.handle_event(partial(), 0);
        let live = s.handle_event(partial(), 0).unwrap();
        assert_eq!(live.committed_delta.as_deref(), Some("سلام به همه"));
        let frozen = s
            .handle_event(RawSttEvent::Commit(words("سلام به")), 0)
            .unwrap();
        assert!(frozen.committed_delta.is_none());
        assert_eq!(frozen.full_committed, "سلام به همه");
        let end = s
            .handle_event(RawSttEvent::Commit(words("همه دوستان")), 0)
            .unwrap();
        assert_eq!(end.committed_delta.as_deref(), Some(" دوستان"));
        assert_eq!(end.full_committed, "سلام به همه دوستان");
    }

    #[test]
    fn live_prefix_lock_preserves_fused_punctuation_and_newline_commands() {
        let mut stab = StreamingStabilizer::new(
            "s-punct",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        // Lock "سلام دنیا" over 2 agreeing partials
        let open = vec![
            SttWord::simple("سلام", 0, 100),
            SttWord::simple("دنیا", 100, 200),
            SttWord::simple("نقطه", 200, 300),
        ];
        let _ = stab.handle_event(
            RawSttEvent::Partial {
                open: open.clone(),
                tail: vec![],
            },
            15,
        );
        let d2 = stab
            .handle_event(RawSttEvent::Partial { open, tail: vec![] }, 15)
            .unwrap();
        assert_eq!(d2.committed_delta.as_deref(), Some("سلام دنیا"));

        // Commit fuses "." directly onto "دنیا" ("سلام دنیا.") — must inject "." with zero divergence!
        let d3 = stab
            .handle_event(
                RawSttEvent::Commit(vec![
                    SttWord::simple("سلام", 0, 100),
                    SttWord::simple("دنیا", 100, 200),
                    SttWord::simple("نقطه", 200, 300),
                ]),
                15,
            )
            .unwrap();
        assert!(!d3.divergence_detected);
        assert_eq!(d3.committed_delta.as_deref(), Some("."));
        assert_eq!(d3.full_committed, "سلام دنیا.");
    }

    #[test]
    fn sliding_window_stabilizer_agrees_after_two_windows() {
        let mut sw = SlidingWindowStabilizer::new(2);
        let e1 = sw.push_window_hypothesis(vec!["hello".into(), "world".into()]);
        if let RawSttEvent::Partial { open, tail } = e1 {
            assert!(open.is_empty());
            assert_eq!(tail.len(), 2);
        } else {
            panic!("expected partial");
        }
        let e2 = sw.push_window_hypothesis(vec!["hello".into(), "world".into(), "now".into()]);
        if let RawSttEvent::Partial { open, tail } = e2 {
            assert_eq!(open.len(), 2);
            assert_eq!(tail.len(), 1);
            assert_eq!(tail[0].text, "now");
        } else {
            panic!("expected partial");
        }
    }

    #[test]
    fn headless_end_to_end_pipeline_with_mock_engine() {
        let engine: Arc<dyn SttEngine> = Arc::new(MockSttEngine::new_persian_bilingual());
        let pipeline = CorePipeline::new(engine, AudioConfig::default());
        let rx_events = pipeline.event_receiver();
        let rx_tel = pipeline.telemetry_receiver();

        pipeline
            .start_external_session(SessionConfig::default(), 16_000)
            .expect("start external session");

        // Feed 2.5 seconds of audible speech-like tone at 16 kHz in 20 ms chunks
        let speech = sine_wave(440.0, 16_000, 40_000, 0.25);
        for chunk in speech.chunks(320) {
            pipeline
                .push_external_pcm(chunk, 16_000, 1)
                .expect("push pcm");
            std::thread::sleep(Duration::from_millis(1));
        }

        std::thread::sleep(Duration::from_millis(60));
        pipeline.stop_session();
        std::thread::sleep(Duration::from_millis(80));

        let mut got_telemetry = false;
        while rx_tel.try_recv().is_ok() {
            got_telemetry = true;
        }
        assert!(got_telemetry, "expected 60 Hz telemetry frames");

        let mut final_committed = String::new();
        let mut saw_draft = false;
        while let Ok(ev) = rx_events.try_recv() {
            if let PipelineEvent::Transcript(delta) = ev {
                if !delta.draft_open.is_empty() || !delta.draft_tail.is_empty() {
                    saw_draft = true;
                }
                if !delta.full_committed.is_empty() {
                    final_committed = delta.full_committed;
                }
            }
        }

        assert!(saw_draft, "expected live draft updates");
        assert!(
            final_committed.contains("می‌خواهم") && final_committed.contains("WebGL2"),
            "unexpected committed text: {final_committed}"
        );

        pipeline.shutdown();
    }

    #[cfg(feature = "tinyasr-engine")]
    #[test]
    fn tinyasr_loads_real_fa_tzf_and_silero_vad_when_staged() {
        let home = match std::env::var("HOME") {
            Ok(h) => std::path::PathBuf::from(h),
            Err(_) => return,
        };
        let models_dir = home.join(".local/share/vtot/models");
        let model_path = models_dir.join("fa.tzf.gz");
        let vad_path = models_dir.join("silero_vad.onnx");
        if !model_path.exists() || !vad_path.exists() {
            return;
        }

        let cache_dir = home.join(".cache/vtot/models");
        let engine = TinyAsrEngine::load(&TinyAsrLoadConfig {
            model_path,
            vad_path,
            cache_dir: Some(cache_dir),
            threads: 2,
        })
        .expect("TinyAsrEngine should load real fa.tzf.gz + silero_vad.onnx");

        assert_eq!(engine.header().magic, "TZF7");
        assert_eq!(engine.header().arch, "zapformer");
        assert!(engine
            .capabilities()
            .supported_languages
            .contains(&"fa".to_string()));
        assert!(engine.capabilities().built_in_vad);

        // Smoke test streaming push + finish on 0.5 s of silence
        let mut session = engine
            .create_session(&SessionConfig::default())
            .expect("create tinyasr session");
        let silence = vec![0.0_f32; 8_000];
        let _ = session.push_audio(&silence).expect("push silence");
        let _ = session.finish().expect("finish session");
    }

    #[test]
    fn retroactive_earlier_word_revision_does_not_stall_live_prefix_lock() {
        let mut stab = StreamingStabilizer::new(
            "s-retro",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let words = |text: &str| -> Vec<SttWord> {
            text.split_whitespace()
                .map(|w| SttWord::simple(w, 0, 100))
                .collect()
        };

        // Lock ["سلام", "به", "همه"] over 2 agreeing partials
        let init_open = words("سلام به همه دوستان");
        let _ = stab.handle_event(
            RawSttEvent::Partial {
                open: init_open.clone(),
                tail: vec![],
            },
            12,
        );
        let d2 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: init_open,
                    tail: vec![],
                },
                12,
            )
            .unwrap();
        assert_eq!(d2.committed_delta.as_deref(), Some("سلام به همه"));
        assert!(!d2.divergence_detected);

        // Word 0 retroactively revised ("سلام" -> "سلام،") while new words arrive!
        // Note: "دوستان" was already tracked as frontier-relative suffix with stability 2,
        // and "عزیز" reaches stability 2 on the next partial.
        let revised = words("سلام، به همه دوستان عزیز من");
        let d3 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: revised.clone(),
                    tail: vec![],
                },
                14,
            )
            .unwrap();
        assert!(d3.divergence_detected);
        // "دوستان" already had stability=2 relative to frontier, so it streams immediately
        // OR joins "عزیز" on the next agreeing frame — neither way stalls!
        let mut streamed = d3.committed_delta.unwrap_or_default();

        let d4 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: revised,
                    tail: vec![],
                },
                14,
            )
            .unwrap();
        // Divergence must be reported at most once per divergence shift
        assert!(!d4.divergence_detected);
        if let Some(delta) = d4.committed_delta {
            streamed.push_str(&delta);
        }
        assert_eq!(streamed, " دوستان عزیز");

        // Final commit emits ONLY remaining word " من" without duplicating earlier words
        let d5 = stab
            .handle_event(RawSttEvent::Commit(words("سلام، به همه دوستان عزیز من")), 15)
            .unwrap();
        assert_eq!(d5.committed_delta.as_deref(), Some(" من"));
        assert_eq!(d5.full_committed, "سلام، به همه دوستان عزیز من");
    }

    #[test]
    fn trailing_suffix_and_punctuation_attachment_emits_only_suffix_delta() {
        let mut stab = StreamingStabilizer::new(
            "s-attach",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let words = |text: &str| -> Vec<SttWord> {
            text.split_whitespace()
                .map(|w| SttWord::simple(w, 0, 100))
                .collect()
        };

        // Case A: Persian ZWNJ suffix attachment ("کتاب" -> "کتاب‌های")
        let p1 = words("این کتاب جدید");
        let _ = stab.handle_event(
            RawSttEvent::Partial {
                open: p1.clone(),
                tail: vec![],
            },
            10,
        );
        let d2 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: p1,
                    tail: vec![],
                },
                10,
            )
            .unwrap();
        assert_eq!(d2.committed_delta.as_deref(), Some("این کتاب"));

        // Subsequent partials fuse "های" onto "کتاب" -> "کتاب‌های"
        let p_fused = words("این کتاب‌های جدید خوب");
        let d3 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: p_fused.clone(),
                    tail: vec![],
                },
                10,
            )
            .unwrap();
        assert!(d3.committed_delta.is_none());

        let d4 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: p_fused,
                    tail: vec![],
                },
                10,
            )
            .unwrap();
        // Emits ONLY the suffix "\u{200C}های" (no leading space!) + next stable word " جدید"
        assert_eq!(d4.committed_delta.as_deref(), Some("\u{200C}های جدید"));
        assert!(!d4.divergence_detected);

        // Case B: Punctuation attachment ("دنیا" -> "دنیا.")
        let mut stab2 = StreamingStabilizer::new(
            "s-attach-punct",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let o1 = words("سلام دنیا خوب");
        let _ = stab2.handle_event(
            RawSttEvent::Partial {
                open: o1.clone(),
                tail: vec![],
            },
            10,
        );
        let l2 = stab2
            .handle_event(
                RawSttEvent::Partial {
                    open: o1,
                    tail: vec![],
                },
                10,
            )
            .unwrap();
        assert_eq!(l2.committed_delta.as_deref(), Some("سلام دنیا"));

        let o2 = words("سلام دنیا. خوب");
        let _ = stab2.handle_event(
            RawSttEvent::Partial {
                open: o2.clone(),
                tail: vec![],
            },
            10,
        );
        let l4 = stab2
            .handle_event(
                RawSttEvent::Partial {
                    open: o2,
                    tail: vec![],
                },
                10,
            )
            .unwrap();
        assert_eq!(l4.committed_delta.as_deref(), Some("."));
        assert!(!l4.divergence_detected);
    }

    #[test]
    fn poll_dwell_commit_promotes_words_without_duplicate_partial() {
        let mut stab = StreamingStabilizer::new(
            "s-dwell",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );

        // Single Partial (simulating TinyASR display deduplication where no 2nd identical Partial arrives)
        let d1 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: vec![
                        SttWord::simple("سلام", 0, 120),
                        SttWord::simple("دوستان", 120, 260),
                    ],
                    tail: vec![SttWord::simple("عزیز", 260, 400)],
                },
                10,
            )
            .unwrap();
        assert!(d1.committed_delta.is_none());
        assert!(stab.has_pending_draft());

        // Immediately after (0 ms dwell): nothing locked yet
        let now = std::time::Instant::now();
        assert!(stab.poll_dwell_commit(now, 0).is_none());

        // After 250 ms dwell with non-empty tail (`lag = 0`), both open words promote cleanly!
        let promoted = stab
            .poll_dwell_commit(now + Duration::from_millis(250), 0)
            .expect("expected dwell promotion after >= 240 ms");
        assert_eq!(promoted.committed_delta.as_deref(), Some("سلام دوستان"));
        assert_eq!(promoted.full_committed, "سلام دوستان");

        // Now test pause promotion with empty tail (`vad_silent_ms >= 350` sets `lag = 0`, dwell >= 200 ms)
        let mut stab_pause = StreamingStabilizer::new(
            "s-pause",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let _ = stab_pause.handle_event(
            RawSttEvent::Partial {
                open: vec![SttWord::simple("خوبی", 0, 150)],
                tail: vec![],
            },
            8,
        );
        let t_pause = std::time::Instant::now() + Duration::from_millis(210);
        // Without silence pause, single word is held back by LAG_WORDS = 1
        assert!(stab_pause.poll_dwell_commit(t_pause, 100).is_none());
        // During >= 350 ms silence pause, final word promotes smoothly!
        let pause_delta = stab_pause
            .poll_dwell_commit(t_pause, 400)
            .expect("expected pause dwell promotion");
        assert_eq!(pause_delta.committed_delta.as_deref(), Some("خوبی"));
    }

    #[test]
    fn proactive_rollover_clears_stale_injected_words_without_dropping_next_segment() {
        let mut stab = StreamingStabilizer::new(
            "s-rollover",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let words = |text: &str| -> Vec<SttWord> {
            text.split_whitespace()
                .map(|w| SttWord::simple(w, 0, 100))
                .collect()
        };

        // Segment 1 locks 3 words via two agreeing partials
        let p1 = RawSttEvent::Partial {
            open: words("یک دو سه چهار"),
            tail: vec![],
        };
        let _ = stab.handle_event(p1.clone(), 10);
        let d2 = stab.handle_event(p1, 10).unwrap();
        assert_eq!(d2.committed_delta.as_deref(), Some("یک دو سه"));

        // Rollover `finish()` emits a shorter commit (or no commit) before recreating SttSession
        let _ = stab.handle_event(RawSttEvent::Commit(words("یک دو")), 10);
        stab.reset_for_rollover(true);

        // Fresh segment 2 starts at index 0 — must NOT shadow/drop its first word!
        let seg2 = RawSttEvent::Partial {
            open: words("سلام دنیا خوب"),
            tail: vec![],
        };
        let _ = stab.handle_event(seg2.clone(), 10);
        let seg2_lock = stab.handle_event(seg2, 10).unwrap();
        assert_eq!(seg2_lock.committed_delta.as_deref(), Some(" سلام دنیا"));
    }

    #[test]
    fn partial_freeze_commit_with_carry_does_not_emit_punctuation_after_carried_words() {
        let mut stab = StreamingStabilizer::new(
            "s-carry-punct",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let words = |text: &str| -> Vec<SttWord> {
            text.split_whitespace()
                .map(|w| SttWord::simple(w, 0, 100))
                .collect()
        };

        // Inject "سلام دنیا خوب" live
        let p = RawSttEvent::Partial {
            open: words("سلام دنیا خوب بود"),
            tail: vec![],
        };
        let _ = stab.handle_event(p.clone(), 10);
        let d2 = stab.handle_event(p, 10).unwrap();
        assert_eq!(d2.committed_delta.as_deref(), Some("سلام دنیا خوب"));

        // Partial freeze adds period onto "دنیا" while "خوب" is already typed at OS cursor
        let frozen = stab
            .handle_event(RawSttEvent::Commit(words("سلام دنیا نقطه")), 10)
            .unwrap();
        assert!(
            frozen.committed_delta.is_none(),
            "must never inject '.' after already-typed carry word 'خوب'"
        );
        assert!(frozen.divergence_detected);

        // Following utterance continues cleanly after carried "خوب"
        let next = stab
            .handle_event(RawSttEvent::Commit(words("خوب بود")), 10)
            .unwrap();
        assert_eq!(next.committed_delta.as_deref(), Some(" بود"));
    }

    #[test]
    fn persian_postprocessor_expanded_consonant_he_guard_and_newline_tokens() {
        let pp = PersianPostProcessor::default();
        let res = pp.process_utterance("این دانشگاه است و آن فروشگاه است و او رفته‌است");
        assert_eq!(
            res.formatted,
            "این دانشگاه است و آن فروشگاه است و او رفته‌است"
        );
        let res2 = pp.process_utterance("این گروه است و این توجیه است و خانه آماده است");
        assert_eq!(
            res2.formatted,
            "این گروه است و این توجیه است و خانه آماده‌است"
        );

        // Newline voice commands must isolate "\n" as its own token during streaming
        let streamed =
            pp.process_streaming(&["سلام".into(), "خط".into(), "جدید".into(), "دنیا".into()]);
        assert_eq!(streamed, vec!["سلام", "\n", "دنیا"]);
        assert!(is_attaching_suffix_or_command("های"));
        assert!(is_attaching_suffix_or_command("نقطه"));
        assert!(!is_attaching_suffix_or_command("سلام"));
    }

    #[test]
    fn dsp_chain_flush_drains_buffered_tail_samples() {
        // 48 kHz + RNNoise: 300 samples (< 1 RNNoise 480-sample frame) stays buffered until flush()
        let mut chain = DspChain::new(48_000, true).expect("48k DSP init");
        let tail = sine_wave(440.0, 48_000, 300, 0.3);
        let before = chain.process(&tail).expect("process partial frame");
        assert!(
            before.samples_16khz.is_empty(),
            "expected partial 300-sample frame to remain buffered"
        );

        let flushed = chain.flush().expect("flush tail");
        assert!(
            flushed.samples_16khz.len() >= 100,
            "expected flush() to emit drained 16 kHz tail samples, got {}",
            flushed.samples_16khz.len()
        );

        // Second consecutive flush on empty buffers must emit zero samples
        let second = chain.flush().expect("second flush");
        assert!(second.samples_16khz.is_empty());
    }

    #[test]
    fn continuous_48khz_rnnoise_speech_emits_zero_spurious_listening_toggles() {
        let engine: Arc<dyn SttEngine> = Arc::new(MockSttEngine::new_persian_bilingual());
        let cfg = AudioConfig {
            rnnoise_enabled: true,
            vad_sensitivity: 0.6,
            vad_hangover_ms: 400,
            ..AudioConfig::default()
        };
        let pipeline = CorePipeline::new(engine, cfg);
        let rx_events = pipeline.event_receiver();

        pipeline
            .start_external_session(SessionConfig::default(), 48_000)
            .expect("start 48k external session");

        // Feed 0.8 s of continuous voiced 300+900 Hz harmonic speech in 480-sample (10 ms) ticks.
        // Every tick produces 160 samples at 16 kHz (< 267-sample telemetry hop), which previously
        // triggered ~40 Hz spurious StateChanged(Listening) storms!
        let mut speech = vec![0.0_f32; 38_400];
        for (i, s) in speech.iter_mut().enumerate() {
            let t = i as f32 / 48_000.0;
            *s = 0.16 * (2.0 * PI * 300.0 * t).sin() + 0.10 * (2.0 * PI * 900.0 * t).sin();
        }
        for chunk in speech.chunks(480) {
            pipeline
                .push_external_pcm(chunk, 48_000, 1)
                .expect("push 48k pcm");
            std::thread::sleep(Duration::from_millis(1));
        }

        std::thread::sleep(Duration::from_millis(40));
        pipeline.stop_session();
        std::thread::sleep(Duration::from_millis(80));

        let mut saw_speaking = false;
        let mut listening_after_speaking = 0usize;
        while let Ok(ev) = rx_events.try_recv() {
            if let PipelineEvent::StateChanged(st) = ev {
                match st {
                    PipelineState::Speaking => saw_speaking = true,
                    PipelineState::Listening if saw_speaking => listening_after_speaking += 1,
                    _ => {}
                }
            }
        }

        assert!(saw_speaking, "expected pipeline to enter Speaking state");
        assert_eq!(
            listening_after_speaking, 0,
            "spurious StateChanged(Listening) emitted {listening_after_speaking} times during continuous 48 kHz RNNoise speech"
        );

        pipeline.shutdown();
    }

    #[test]
    fn live_prefix_lock_handles_cap_first_partial_freeze_ellipsis_and_tail_suffix_holdback() {
        // 1. Capitalized partial freeze carry must NOT retype carried words
        let mut stab = StreamingStabilizer::new(
            "s-cap-freeze",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let words = |text: &str| -> Vec<SttWord> {
            text.split_whitespace()
                .map(|w| SttWord::simple(w, 0, 100))
                .collect()
        };
        let p = words("hello world today is");
        let _ = stab.handle_event(
            RawSttEvent::Partial {
                open: p.clone(),
                tail: vec![],
            },
            10,
        );
        let d2 = stab
            .handle_event(
                RawSttEvent::Partial {
                    open: p,
                    tail: vec![],
                },
                10,
            )
            .unwrap();
        assert_eq!(d2.committed_delta.as_deref(), Some("Hello world today"));

        // Partial freeze capitalizes "Hello" and freezes first 2 words -> "today" carries over
        let frozen = stab
            .handle_event(RawSttEvent::Commit(words("Hello world")), 10)
            .unwrap();
        assert!(frozen.committed_delta.is_none());
        assert!(!frozen.divergence_detected);

        // Next commit capitalizes "Today" via cap_first() -> must emit ONLY " is nice" with zero false divergence
        let end = stab
            .handle_event(RawSttEvent::Commit(words("Today is nice")), 10)
            .unwrap();
        assert_eq!(end.committed_delta.as_deref(), Some(" is nice"));
        assert!(!end.divergence_detected);

        // 2. TinyASR unfinished-pause ellipsis ("...") must be held back even when tail is non-empty
        let mut stab_ellipsis = StreamingStabilizer::new(
            "s-ellipsis",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let ell_open = words("سلام دنیا...");
        let ell_tail = words("بعد");
        let _ = stab_ellipsis.handle_event(
            RawSttEvent::Partial {
                open: ell_open.clone(),
                tail: ell_tail.clone(),
            },
            10,
        );
        let de = stab_ellipsis
            .handle_event(
                RawSttEvent::Partial {
                    open: ell_open,
                    tail: ell_tail,
                },
                10,
            )
            .unwrap();
        assert_eq!(de.committed_delta.as_deref(), Some("سلام"));

        // 3. Pending Persian suffix in tail holds back previous word when lag == 0
        let mut stab_suf = StreamingStabilizer::new(
            "s-tail-suf",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let so = words("این کتاب");
        let st = words("های");
        let _ = stab_suf.handle_event(
            RawSttEvent::Partial {
                open: so.clone(),
                tail: st.clone(),
            },
            10,
        );
        let ds = stab_suf
            .handle_event(RawSttEvent::Partial { open: so, tail: st }, 10)
            .unwrap();
        assert_eq!(ds.committed_delta.as_deref(), Some("این"));
    }

    #[test]
    fn bilingual_persian_english_editorial_typography_is_strictly_idempotent() {
        let pp = PersianPostProcessor::default();
        let raw = "به طور کلی من می خواهم روی github با typescript یک نرم افزار بی نظیر بنویسم , dont you think ?";
        let res1 = pp.process_utterance(raw);
        assert_eq!(
            res1.formatted,
            "به‌طور کلی من می‌خواهم روی GitHub با TypeScript یک نرم‌افزار بی‌نظیر بنویسم، don't you think?"
        );
        // Strict idempotency
        let res2 = pp.process_utterance(&res1.formatted);
        assert_eq!(res2.formatted, res1.formatted);

        // Academy Persian compounds, tatweel/invisible hygiene, ezafe-he preservation, and spaced phrases
        let raw_fa = "خانۀ من به صورت\u{00A0}ویژه هیچ کس بی دلیل در به روز رسانی سخت افزار پیش فرض و جست و جو و گفت و گو مشکـل ندارد و به دلیل کار به جای آن رفت";
        let fa1 = pp.process_utterance(raw_fa);
        assert_eq!(
            fa1.formatted,
            "خانۀ من به‌صورت ویژه هیچ‌کس بی‌دلیل در به‌روزرسانی سخت‌افزار پیش‌فرض و جست‌وجو و گفت‌وگو مشکل ندارد و به دلیل کار به جای آن رفت"
        );
        assert_eq!(
            pp.process_utterance(&fa1.formatted).formatted,
            fa1.formatted
        );
    }

    #[test]
    fn english_capitalization_contractions_and_tech_vocabulary_preserve_edge_cases() {
        let pp = PersianPostProcessor::default();

        // Sentence start, post-newline, standalone "I", contractions, and preserved brands/URLs/flags/paths/numbers
        let raw = "i think im ready and dont forget iPhone, macOS, npm, and https://example.com --verbose /usr/bin/btype C:\\Users\\demo foo_bar v1.1.0 10:30 3.14 1,000.\nnext line on github with typescript, webgl2, next.js, postgresql, and api";
        let res = pp.process_utterance(raw);
        assert_eq!(
            res.formatted,
            "I think I'm ready and don't forget iPhone, macOS, npm, and https://example.com --verbose /usr/bin/btype C:\\Users\\demo foo_bar v1.1.0 10:30 3.14 1,000.\nNext line on GitHub with TypeScript, WebGL2, Next.js, PostgreSQL, and API"
        );
        assert_eq!(
            pp.process_utterance(&res.formatted).formatted,
            res.formatted
        );

        // Ambiguous real English words must NEVER be mangled by contraction repair
        let safe = pp.process_utterance("well id ill were hell shell lets cant ive youre wont");
        assert_eq!(
            safe.formatted,
            "Well id ill were hell shell lets can't I've you're won't"
        );
        assert_eq!(
            pp.process_utterance(&safe.formatted).formatted,
            safe.formatted
        );

        // URL and camelCase brand at utterance start must NOT be uppercased
        assert_eq!(
            pp.process_utterance("https://example.com is online")
                .formatted,
            "https://example.com is online"
        );
        assert_eq!(
            pp.process_utterance("iPhone and macOS work well").formatted,
            "iPhone and macOS work well"
        );
    }

    #[test]
    fn smart_auto_end_punctuation_respects_language_style_and_streaming() {
        let formal_pp = PersianPostProcessor::new(PostProcConfig {
            writing_style: WritingStyle::Formal,
            auto_end_punctuation: true,
            ..PostProcConfig::default()
        });

        // Persian question -> ؟ (also applies silent-he ZWNJ for "آماده‌است")
        let fa_q = formal_pp.process_utterance("آیا همه چیز آماده است");
        assert_eq!(fa_q.formatted, "آیا همه چیز آماده‌است؟");
        assert_eq!(
            formal_pp.process_utterance(&fa_q.formatted).formatted,
            fa_q.formatted
        );

        // English questions -> ? (including contracted starter)
        let en_q = formal_pp.process_utterance("how are you doing today");
        assert_eq!(en_q.formatted, "How are you doing today?");
        assert_eq!(
            formal_pp.process_utterance(&en_q.formatted).formatted,
            en_q.formatted
        );
        assert_eq!(
            formal_pp.process_utterance("dont you agree").formatted,
            "Don't you agree?"
        );

        // Suffix additions: "تری" and "ایست"
        assert_eq!(
            formal_pp
                .process_utterance("این کتاب خوب تری است و خانه ایست")
                .formatted,
            "این کتاب خوب‌تری است و خانه‌ایست."
        );

        // Declarative statements -> .
        assert_eq!(
            formal_pp
                .process_utterance("این یک جمله خبری است")
                .formatted,
            "این یک جمله خبری است."
        );
        assert_eq!(
            formal_pp.process_utterance("this is a statement").formatted,
            "This is a statement."
        );

        // Single-word utterance must NOT receive auto end punctuation
        assert_eq!(formal_pp.process_utterance("سلام").formatted, "سلام");

        // Streaming mode must NEVER emit premature auto end punctuation
        let streamed = formal_pp.process_streaming(&[
            "آیا".into(),
            "همه".into(),
            "چیز".into(),
            "آماده".into(),
        ]);
        assert_eq!(streamed, vec!["آیا", "همه", "چیز", "آماده"]);

        // Casual honors explicit auto_end_punctuation toggle; Code still suppresses it
        let casual_pp = PersianPostProcessor::new(PostProcConfig {
            writing_style: WritingStyle::Casual,
            auto_end_punctuation: true,
            ..PostProcConfig::default()
        });
        assert_eq!(
            casual_pp.process_utterance("how are you doing").formatted,
            "How are you doing?"
        );
        let code_pp = PersianPostProcessor::new(PostProcConfig {
            writing_style: WritingStyle::Code,
            auto_end_punctuation: true,
            ..PostProcConfig::default()
        });
        assert_eq!(
            code_pp.process_utterance("how are you doing").formatted,
            "how are you doing"
        );
    }

    #[test]
    fn filler_and_stutter_cleanup_preserves_persian_reduplications_and_streaming_tail() {
        let pp = PersianPostProcessor::new(PostProcConfig {
            remove_filler_words: true,
            ..PostProcConfig::default()
        });

        let fa = pp.process_utterance("اممم من من کم کم و رفته رفته کد را تمام کردم");
        assert_eq!(fa.formatted, "من کم کم و رفته رفته کد را تمام کردم");
        assert_eq!(pp.process_utterance(&fa.formatted).formatted, fa.formatted);

        let en = pp.process_utterance("um uh the the quick brown fox");
        assert_eq!(en.formatted, "The quick brown fox");
        assert_eq!(pp.process_utterance(&en.formatted).formatted, en.formatted);

        // Streaming mode skips the final token so a partial syllable is never dropped prematurely
        let streamed = pp.process_streaming(&["سلام".into(), "اممم".into()]);
        assert_eq!(streamed, vec!["سلام", "اممم"]);
    }

    #[test]
    fn expanded_bilingual_voice_commands_quotes_bullets_and_streaming_holdback() {
        let pp = PersianPostProcessor::default();

        // OpenSpec scenario: guillemets + newline + bullet point
        let list = pp.process_utterance("گیومه باز سلام گیومه بسته خط جدید مورد جدید تست اول");
        assert_eq!(list.formatted, "«سلام»\n• تست اول");
        assert_eq!(
            pp.process_utterance(&list.formatted).formatted,
            list.formatted
        );

        // Parentheses, brackets, ellipsis, semicolon, em-dash, hashtag, at-sign, tab, quotes
        let rich = pp.process_utterance(
            "پرانتز باز تست پرانتز بسته نقطه ویرگول نقل قول سلام دنیا نقل قول سه نقطه خط تیره هشتگ rust ات ساین ali",
        );
        assert_eq!(rich.formatted, "(تست)؛ \"سلام دنیا\"… — #rust @ali");
        assert_eq!(
            pp.process_utterance(&rich.formatted).formatted,
            rich.formatted
        );

        let en_cmds = pp
            .process_utterance("open bracket item close bracket colon hello tab key world period");
        assert_eq!(en_cmds.formatted, "[Item]: hello\tworld.");
        assert_eq!(
            pp.process_utterance(&en_cmds.formatted).formatted,
            en_cmds.formatted
        );

        // Literal escape works across expanded Persian & English voice commands
        assert_eq!(
            pp.process_utterance("کلمه گیومه باز و literal comma تست")
                .formatted,
            "گیومه باز و comma تست"
        );

        // Verify holdback synchronization with StreamingStabilizer for 2-word commands
        assert!(is_holdback_prefix("گیومه"));
        assert!(is_holdback_prefix("پرانتز"));
        assert!(is_holdback_prefix("open"));
        assert!(is_holdback_prefix("بی"));

        let mut stab = StreamingStabilizer::new(
            "s-cmd-holdback",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let words = |text: &str| -> Vec<SttWord> {
            text.split_whitespace()
                .map(|w| SttWord::simple(w, 0, 100))
                .collect()
        };
        // "گیومه" at frontier with "باز" in tail must be held back until they form "«"
        let p = RawSttEvent::Partial {
            open: words("سلام گیومه"),
            tail: words("باز"),
        };
        let _ = stab.handle_event(p.clone(), 10);
        let d2 = stab.handle_event(p, 10).unwrap();
        assert_eq!(d2.committed_delta.as_deref(), Some("سلام"));

        let fin = stab
            .handle_event(
                RawSttEvent::Commit(words("سلام گیومه باز دنیا گیومه بسته خط جدید مورد جدید یک")),
                10,
            )
            .unwrap();
        assert_eq!(fin.committed_delta.as_deref(), Some(" «دنیا»\n• یک"));
        assert_eq!(fin.full_committed, "سلام «دنیا»\n• یک");
    }

    #[test]
    fn writing_style_code_and_decode_profile_and_config_backwards_compat() {
        let code_pp = PersianPostProcessor::new(PostProcConfig {
            writing_style: WritingStyle::Code,
            digit_policy: DigitPolicy::PersianDigits,
            persian_punctuation_enabled: true,
            auto_capitalize_enabled: true,
            auto_end_punctuation: true,
            ..PostProcConfig::default()
        });

        let res = code_pp.process_utterance("hello world , تست ۱۲۳، کدام؟");
        assert_eq!(res.formatted, "hello world, تست 123, کدام?");
        assert_eq!(
            code_pp.process_utterance(&res.formatted).formatted,
            res.formatted
        );

        assert_eq!(DecodeProfile::Fastest.beam_width(), 1);
        assert_eq!(DecodeProfile::Balanced.beam_width(), 2);
        assert_eq!(DecodeProfile::HighestAccuracy.beam_width(), 4);

        // Verify PostProcConfig default profile matches Standard typography contract
        let defaults = PostProcConfig::default();
        assert_eq!(defaults.writing_style, WritingStyle::Standard);
        assert!(defaults.zwnj_enabled);
        assert!(defaults.zwnj_ast_after_he);
        assert!(defaults.persian_compounds_enabled);
        assert!(defaults.persian_punctuation_enabled);
        assert_eq!(defaults.digit_policy, DigitPolicy::PreserveModel);
        assert!(defaults.auto_capitalize_enabled);
        assert!(defaults.english_contractions_enabled);
        assert!(defaults.tech_vocabulary_enabled);
        assert!(!defaults.auto_end_punctuation);
        assert!(!defaults.remove_filler_words);
        assert!(defaults.voice_commands_enabled);
        assert!(defaults.custom_replacements.is_empty());
    }

    #[test]
    fn review_fixes_b1_b2_b3_stutter_digits_live_holdback_and_english_cap_without_false_divergence()
    {
        // B1: Repeated digits (phone numbers, OTPs) must NEVER collapse under stutter cleanup
        let filler_pp = PersianPostProcessor::new(PostProcConfig {
            remove_filler_words: true,
            ..PostProcConfig::default()
        });
        assert_eq!(
            filler_pp.process_utterance("0 9 1 2 5 5 4 4").formatted,
            "0 9 1 2 5 5 4 4"
        );
        assert_eq!(
            filler_pp.process_utterance("۰ ۹ ۱ ۲ ۵ ۵ ۴ ۴").formatted,
            "۰ ۹ ۱ ۲ ۵ ۵ ۴ ۴"
        );
        assert_eq!(
            filler_pp
                .process_utterance("code is 9 9 8 8 ok ok")
                .formatted,
            "Code is 9 9 8 8 ok"
        );

        let words = |text: &str| -> Vec<SttWord> {
            text.split_whitespace()
                .map(|w| SttWord::simple(w, 0, 100))
                .collect()
        };

        // B2: LivePrefixLock holds back trailing filler & uncollapsed stutter duplicate when
        // remove_filler_words is enabled, while preserving Persian reduplications & digits
        let mut stab_filler = StreamingStabilizer::new(
            "s-b2-filler",
            CommitGranularity::LivePrefixLock,
            PostProcConfig {
                remove_filler_words: true,
                ..PostProcConfig::default()
            },
        );
        let p_filler = RawSttEvent::Partial {
            open: words("سلام اممم"),
            tail: words("خوبی"),
        };
        let _ = stab_filler.handle_event(p_filler.clone(), 10);
        let d_filler = stab_filler.handle_event(p_filler, 10).unwrap();
        assert_eq!(d_filler.committed_delta.as_deref(), Some("سلام"));

        let c_filler = stab_filler
            .handle_event(RawSttEvent::Commit(words("سلام اممم خوبی")), 10)
            .unwrap();
        assert_eq!(c_filler.committed_delta.as_deref(), Some(" خوبی"));
        assert!(!c_filler.divergence_detected);
        assert_eq!(c_filler.full_committed, "سلام خوبی");

        let mut stab_stutter = StreamingStabilizer::new(
            "s-b2-stutter",
            CommitGranularity::LivePrefixLock,
            PostProcConfig {
                remove_filler_words: true,
                ..PostProcConfig::default()
            },
        );
        let p_dup = RawSttEvent::Partial {
            open: words("the the"),
            tail: words("fox"),
        };
        let _ = stab_stutter.handle_event(p_dup.clone(), 10);
        let d_dup = stab_stutter.handle_event(p_dup, 10).unwrap();
        assert_eq!(d_dup.committed_delta.as_deref(), Some("The"));

        let c_dup = stab_stutter
            .handle_event(RawSttEvent::Commit(words("the the fox")), 10)
            .unwrap();
        assert_eq!(c_dup.committed_delta.as_deref(), Some(" fox"));
        assert!(!c_dup.divergence_detected);
        assert_eq!(c_dup.full_committed, "The fox");

        // Preserved Persian reduplication & numeric OTP must NOT be held back by B2
        let mut stab_redup = StreamingStabilizer::new(
            "s-b2-redup",
            CommitGranularity::LivePrefixLock,
            PostProcConfig {
                remove_filler_words: true,
                ..PostProcConfig::default()
            },
        );
        let p_redup = RawSttEvent::Partial {
            open: words("کم کم 5 5"),
            tail: words("رفت"),
        };
        let _ = stab_redup.handle_event(p_redup.clone(), 10);
        let d_redup = stab_redup.handle_event(p_redup, 10).unwrap();
        assert_eq!(d_redup.committed_delta.as_deref(), Some("کم کم 5 5"));

        // B3: Live English sentence-initial capitalization + zero spurious divergence on Commit
        let mut stab_en = StreamingStabilizer::new(
            "s-b3-en",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let p_en = RawSttEvent::Partial {
            open: words("hello world today"),
            tail: vec![],
        };
        let _ = stab_en.handle_event(p_en.clone(), 10);
        let d_en = stab_en.handle_event(p_en, 10).unwrap();
        assert_eq!(d_en.committed_delta.as_deref(), Some("Hello world"));
        assert!(!d_en.divergence_detected);

        let c_en = stab_en
            .handle_event(RawSttEvent::Commit(words("hello world today")), 10)
            .unwrap();
        assert_eq!(c_en.committed_delta.as_deref(), Some(" today"));
        assert!(!c_en.divergence_detected);
        assert_eq!(c_en.full_committed, "Hello world today");

        // Second utterance after non-terminal commit: streaming stays lowercase mid-sentence,
        // and Commit's capitalization must NOT trigger a false divergence banner
        let p_en2 = RawSttEvent::Partial {
            open: words("and tomorrow too"),
            tail: vec![],
        };
        let _ = stab_en.handle_event(p_en2.clone(), 10);
        let d_en2 = stab_en.handle_event(p_en2, 10).unwrap();
        assert_eq!(d_en2.committed_delta.as_deref(), Some(" and tomorrow"));
        assert!(!d_en2.divergence_detected);

        let c_en2 = stab_en
            .handle_event(RawSttEvent::Commit(words("And tomorrow too.")), 10)
            .unwrap();
        assert_eq!(c_en2.committed_delta.as_deref(), Some(" too."));
        assert!(!c_en2.divergence_detected);

        // Third utterance after terminal `.`: live streaming capitalizes sentence start immediately
        let p_en3 = RawSttEvent::Partial {
            open: words("final line now"),
            tail: vec![],
        };
        let _ = stab_en.handle_event(p_en3.clone(), 10);
        let d_en3 = stab_en.handle_event(p_en3, 10).unwrap();
        assert_eq!(d_en3.committed_delta.as_deref(), Some(" Final line"));
        assert!(!d_en3.divergence_detected);
    }

    #[test]
    fn review_fixes_m1_m2_m4_m5_m6_m7_m9_m10_m11_and_n6() {
        let pp = PersianPostProcessor::default();

        // M1: Prefix sigil `@` checked before protected technical tokens so `@github` stays lowercase
        assert_eq!(pp.process_utterance("at sign github").formatted, "@github");
        assert_eq!(pp.process_utterance("ات ساین github").formatted, "@github");
        assert_eq!(
            pp.process_utterance("contact @github").formatted,
            "Contact @github"
        );

        // M2: Custom replacement where `to` starts with `from` stays strictly idempotent,
        // while shortening rules still apply cleanly
        let expand_pp = PersianPostProcessor::new(PostProcConfig {
            custom_replacements: vec![
                CustomReplacement {
                    from: "با سلام".into(),
                    to: "با سلام و احترام".into(),
                },
                CustomReplacement {
                    from: "تست خیلی طولانی".into(),
                    to: "تست".into(),
                },
            ],
            ..PostProcConfig::default()
        });
        let r1 = expand_pp.process_utterance("با سلام دوستان");
        assert_eq!(r1.formatted, "با سلام و احترام دوستان");
        let r2 = expand_pp.process_utterance(&r1.formatted);
        assert_eq!(r2.formatted, "با سلام و احترام دوستان");
        assert_eq!(
            expand_pp
                .process_utterance("این تست خیلی طولانی است")
                .formatted,
            "این تست است"
        );

        // M4: Everyday 2-word-only starter tokens ("at", "دو", "سه") are NOT over-held once
        // lookahead disambiguates them, while genuine 2-word commands still hold back
        let words = |text: &str| -> Vec<SttWord> {
            text.split_whitespace()
                .map(|w| SttWord::simple(w, 0, 100))
                .collect()
        };
        let mut stab_at = StreamingStabilizer::new(
            "s-m4-at",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let p_at = RawSttEvent::Partial {
            open: words("i am at"),
            tail: words("home"),
        };
        let _ = stab_at.handle_event(p_at.clone(), 10);
        let d_at = stab_at.handle_event(p_at, 10).unwrap();
        assert_eq!(d_at.committed_delta.as_deref(), Some("I am at"));

        let mut stab_nums = StreamingStabilizer::new(
            "s-m4-nums",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let p_nums = RawSttEvent::Partial {
            open: words("یک دو سه"),
            tail: words("چهار"),
        };
        let _ = stab_nums.handle_event(p_nums.clone(), 10);
        let d_nums = stab_nums.handle_event(p_nums, 10).unwrap();
        assert_eq!(d_nums.committed_delta.as_deref(), Some("یک دو سه"));

        let mut stab_at_sign = StreamingStabilizer::new(
            "s-m4-atsign",
            CommitGranularity::LivePrefixLock,
            PostProcConfig::default(),
        );
        let p_at_sign = RawSttEvent::Partial {
            open: words("mail at"),
            tail: words("sign"),
        };
        let _ = stab_at_sign.handle_event(p_at_sign.clone(), 10);
        let d_at_sign = stab_at_sign.handle_event(p_at_sign, 10).unwrap();
        assert_eq!(d_at_sign.committed_delta.as_deref(), Some("Mail"));

        // M5: Windows CRLF (`\r\n`) must not break voice commands, ZWNJ, contractions, or auto-end
        assert_eq!(
            pp.process_utterance("سلام نقطه\r\nمی روم\r\ndont stop\r\n")
                .formatted,
            "سلام.\nمی‌روم\nDon't stop\n"
        );

        // M6: Guard "کلمه" / "literal" escape so everyday phrases stay intact
        assert_eq!(
            pp.process_utterance("این کلمه درست است").formatted,
            "این کلمه درست است"
        );
        assert_eq!(
            pp.process_utterance("a literal translation").formatted,
            "A literal translation"
        );
        assert_eq!(
            pp.process_utterance("کلمه نقطه و کلمه گیومه باز و literal comma")
                .formatted,
            "نقطه و گیومه باز و comma"
        );
        let filler_pp = PersianPostProcessor::new(PostProcConfig {
            remove_filler_words: true,
            ..PostProcConfig::default()
        });
        assert_eq!(
            filler_pp
                .process_utterance("say literal um please")
                .formatted,
            "Say um please"
        );

        // M7: Auto end punctuation skips trailing commas and opening delimiters/sigils
        let end_pp = PersianPostProcessor::new(PostProcConfig {
            auto_end_punctuation: true,
            ..PostProcConfig::default()
        });
        assert_eq!(
            end_pp.process_utterance("سلام دوستان،").formatted,
            "سلام دوستان،"
        );
        assert_eq!(
            end_pp.process_utterance("hello world,").formatted,
            "Hello world,"
        );
        assert_eq!(end_pp.process_utterance("hello (").formatted, "Hello (");
        assert_eq!(end_pp.process_utterance("hello #").formatted, "Hello #");
        assert_eq!(end_pp.process_utterance("hello @").formatted, "Hello @");

        // M9: Loanword "هوم" and short "اوم" stay intact; elongated fillers still strip
        assert_eq!(
            filler_pp.process_utterance("دکمه هوم را بزنید").formatted,
            "دکمه هوم را بزنید"
        );
        assert_eq!(
            filler_pp
                .process_utterance("هومم هوممم اومم اوممم سلام")
                .formatted,
            "سلام"
        );

        // M10 & N6: Code-like tokens at sentence start are not uppercased; standalone "•" starts sentence
        assert_eq!(
            pp.process_utterance("v1.1.0 is live").formatted,
            "v1.1.0 is live"
        );
        assert_eq!(
            pp.process_utterance("foo_bar works").formatted,
            "foo_bar works"
        );
        assert_eq!(
            pp.process_utterance("src/main.rs compiled").formatted,
            "src/main.rs compiled"
        );
        assert_eq!(
            pp.process_utterance("example.com loaded").formatted,
            "example.com loaded"
        );
        assert_eq!(
            pp.process_utterance("• hello world").formatted,
            "• Hello world"
        );

        // M11: Digit-bearing custom replacements follow EffectivePolicy digit policy
        let fa_digit_pp = PersianPostProcessor::new(PostProcConfig {
            digit_policy: DigitPolicy::PersianDigits,
            custom_replacements: vec![CustomReplacement {
                from: "نسخه 2".into(),
                to: "نسخه جدید".into(),
            }],
            ..PostProcConfig::default()
        });
        assert_eq!(
            fa_digit_pp.process_utterance("نسخه 2 آماده است").formatted,
            "نسخه جدید آماده‌است"
        );
        let code_digit_pp = PersianPostProcessor::new(PostProcConfig {
            writing_style: WritingStyle::Code,
            digit_policy: DigitPolicy::PersianDigits,
            custom_replacements: vec![CustomReplacement {
                from: "فاز ۲".into(),
                to: "phase_two".into(),
            }],
            ..PostProcConfig::default()
        });
        assert_eq!(
            code_digit_pp.process_utterance("فاز ۲").formatted,
            "phase_two"
        );
    }
}
