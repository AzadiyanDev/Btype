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
pub use postproc::{fold_for_search, is_holdback_prefix, PersianPostProcessor, PostProcResult};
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
        let words = |text: &str| {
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
}
