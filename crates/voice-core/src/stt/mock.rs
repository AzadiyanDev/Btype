use crate::error::SttError;
use crate::stt::{SttEngine, SttSession};
use crate::types::{EngineCapabilities, RawSttEvent, SessionConfig, SttWord};

/// Scripted recognition step emitted when cumulative ingested samples pass `at_samples`.
#[derive(Debug, Clone)]
pub struct MockStep {
    pub at_samples: usize,
    pub event: RawSttEvent,
}

/// Deterministic streaming STT engine for Phase 1 UI/pipeline testing & headless CI.
/// Requires zero model files or microphone hardware.
#[derive(Debug, Clone)]
pub struct MockSttEngine {
    script: Vec<MockStep>,
}

impl Default for MockSttEngine {
    fn default() -> Self {
        Self::new_persian_bilingual()
    }
}

impl MockSttEngine {
    /// Creates a mock engine with an explicit deterministic event timeline.
    pub fn with_script(script: Vec<MockStep>) -> Self {
        Self { script }
    }

    /// Default Phase 1 test script emitting realistic Persian + inline English streaming drafts
    /// (`Partial { open, tail }`), `EndOfUtterance`, and `Commit` events.
    pub fn new_persian_bilingual() -> Self {
        Self::with_script(vec![
            MockStep {
                at_samples: 3_200, // 200 ms
                event: RawSttEvent::LanguageDetected("fa".to_string()),
            },
            MockStep {
                at_samples: 4_000, // 250 ms (< 300 ms perceived draft budget)
                event: RawSttEvent::Partial {
                    open: vec![SttWord::simple("سلام", 0, 200)],
                    tail: vec![SttWord::simple("من", 200, 320)],
                },
            },
            MockStep {
                at_samples: 9_600, // 600 ms
                event: RawSttEvent::Partial {
                    open: vec![
                        SttWord::simple("سلام", 0, 200),
                        SttWord::simple("من", 200, 320),
                        SttWord::simple("می", 320, 450),
                    ],
                    tail: vec![SttWord::simple("خواهم", 450, 650)],
                },
            },
            MockStep {
                at_samples: 16_000, // 1000 ms
                event: RawSttEvent::Partial {
                    open: vec![
                        SttWord::simple("سلام", 0, 200),
                        SttWord::simple("من", 200, 320),
                        SttWord::simple("می", 320, 450),
                        SttWord::simple("خواهم", 450, 650),
                        SttWord::simple("تست", 650, 820),
                    ],
                    tail: vec![SttWord::simple("WebGL2", 820, 1000)],
                },
            },
            MockStep {
                at_samples: 24_000, // 1500 ms
                event: RawSttEvent::Partial {
                    open: vec![
                        SttWord::simple("سلام", 0, 200),
                        SttWord::simple("من", 200, 320),
                        SttWord::simple("می", 320, 450),
                        SttWord::simple("خواهم", 450, 650),
                        SttWord::simple("تست", 650, 820),
                        SttWord::simple("WebGL2", 820, 1000),
                        SttWord::simple("انجام", 1000, 1250),
                    ],
                    tail: vec![SttWord::simple("بدهم", 1250, 1480)],
                },
            },
            MockStep {
                at_samples: 32_000, // 2000 ms
                event: RawSttEvent::EndOfUtterance {
                    at_ms: 2000,
                    probability: 0.94,
                },
            },
            MockStep {
                at_samples: 35_200, // 2200 ms
                event: RawSttEvent::Commit(vec![
                    SttWord::simple("سلام", 0, 200),
                    SttWord::simple("من", 200, 320),
                    SttWord::simple("می", 320, 450),
                    SttWord::simple("خواهم", 450, 650),
                    SttWord::simple("تست", 650, 820),
                    SttWord::simple("WebGL2", 820, 1000),
                    SttWord::simple("انجام", 1000, 1250),
                    SttWord::simple("بدهم", 1250, 1480),
                ]),
            },
        ])
    }

    /// English scripted mock timeline for LTR tests.
    pub fn new_english() -> Self {
        Self::with_script(vec![
            MockStep {
                at_samples: 3_200,
                event: RawSttEvent::LanguageDetected("en".to_string()),
            },
            MockStep {
                at_samples: 4_000,
                event: RawSttEvent::Partial {
                    open: vec![SttWord::simple("Hello", 0, 220)],
                    tail: vec![SttWord::simple("world", 220, 400)],
                },
            },
            MockStep {
                at_samples: 12_000,
                event: RawSttEvent::Partial {
                    open: vec![
                        SttWord::simple("Hello", 0, 220),
                        SttWord::simple("world", 220, 400),
                        SttWord::simple("live", 400, 600),
                    ],
                    tail: vec![SttWord::simple("dictation", 600, 850)],
                },
            },
            MockStep {
                at_samples: 20_000,
                event: RawSttEvent::Commit(vec![
                    SttWord::simple("Hello", 0, 220),
                    SttWord::simple("world", 220, 400),
                    SttWord::simple("live", 400, 600),
                    SttWord::simple("dictation", 600, 850),
                    SttWord::simple("period", 850, 1000),
                ]),
            },
        ])
    }
}

impl SttEngine for MockSttEngine {
    fn id(&self) -> &'static str {
        "mock-streaming"
    }

    fn capabilities(&self) -> EngineCapabilities {
        EngineCapabilities {
            native_streaming: true,
            built_in_vad: false,
            emits_eou: true,
            emits_replace: false,
            required_sample_rate_hz: 16_000,
            supported_languages: vec!["fa".to_string(), "en".to_string()],
        }
    }

    fn create_session<'a>(
        &'a self,
        config: &SessionConfig,
    ) -> Result<Box<dyn SttSession + 'a>, SttError> {
        let script = if config
            .languages
            .first()
            .is_some_and(|l| l.eq_ignore_ascii_case("en"))
            && self.script.len() == MockSttEngine::new_persian_bilingual().script.len()
        {
            MockSttEngine::new_english().script
        } else {
            self.script.clone()
        };

        Ok(Box::new(MockSttSession {
            script,
            cursor: 0,
            ingested_samples: 0,
            last_open: Vec::new(),
        }))
    }
}

struct MockSttSession {
    script: Vec<MockStep>,
    cursor: usize,
    ingested_samples: usize,
    last_open: Vec<SttWord>,
}

impl SttSession for MockSttSession {
    fn push_audio(&mut self, samples_16khz: &[f32]) -> Result<Vec<RawSttEvent>, SttError> {
        self.ingested_samples += samples_16khz.len();
        let mut emitted = Vec::new();
        while self.cursor < self.script.len()
            && self.ingested_samples >= self.script[self.cursor].at_samples
        {
            let ev = self.script[self.cursor].event.clone();
            if let RawSttEvent::Partial { open, tail } = &ev {
                self.last_open = open.iter().chain(tail.iter()).cloned().collect();
            } else if matches!(ev, RawSttEvent::Commit(_)) {
                self.last_open.clear();
            }
            emitted.push(ev);
            self.cursor += 1;
        }
        Ok(emitted)
    }

    fn finish(&mut self) -> Result<Vec<RawSttEvent>, SttError> {
        if !self.last_open.is_empty() {
            let words = std::mem::take(&mut self.last_open);
            return Ok(vec![RawSttEvent::Commit(words)]);
        }
        Ok(Vec::new())
    }
}
