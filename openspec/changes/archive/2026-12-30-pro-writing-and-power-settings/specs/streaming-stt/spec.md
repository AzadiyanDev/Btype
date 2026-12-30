## ADDED Requirements

### Requirement: Complete Persian & English Editorial Typography & Writing Profiles
`PersianPostProcessor` SHALL support `WritingStyle` presets (`standard`, `formal`, `casual`, `code`) and idempotent `O(n)` toggles for Persian compounds, context-aware `،؛؟` punctuation, English capitalization, contractions, technical vocabulary casing, smart end-punctuation, filler/stutter cleanup, and 20+ bilingual voice commands.

#### Scenario: Mixed Persian and English Sentence Applies Full Bilingual Rules Idempotently
- **GIVEN** `PostProcConfig` with default `Standard` typography rules enabled
- **WHEN** `PersianPostProcessor::process_utterance` processes `"به طور کلی من می خواهم روی github با typescript یک نرم افزار بی نظیر بنویسم , dont you think ?"`
- **THEN** the output SHALL produce `"به‌طور کلی من می‌خواهم روی GitHub با TypeScript یک نرم‌افزار بی‌نظیر بنویسم، don't you think?"` (preserving Persian `،` in Persian context and English `don't` + `?` in English context)
- **AND** re-running `process_utterance` on its own output SHALL yield byte-identical text.

#### Scenario: Filler Cleanup Collapses Stutters While Preserving Persian Reduplications
- **GIVEN** `remove_filler_words = true`
- **WHEN** `process_utterance` processes `"اممم من من کم کم و رفته رفته کد را تمام کردم"`
- **THEN** it SHALL remove `"اممم"` and collapse `"من من"` to `"من"` while preserving `"کم کم"` and `"رفته رفته"`.

#### Scenario: Expanded Bilingual Voice Commands Format Lists and Quotes
- **GIVEN** `voice_commands_enabled = true`
- **WHEN** `process_utterance` processes `"گیومه باز سلام گیومه بسته خط جدید مورد جدید تست اول"`
- **THEN** it SHALL emit `"«سلام»\n• تست اول"` with clean guillemet and bullet spacing.

### Requirement: User-Selectable Decoding Accuracy & Speed Profile
`TinyAsrEngine` sessions SHALL honor user-selected `DecodeProfile` (`fastest` = beam 1, `balanced` = beam 2, `highest_accuracy` = beam 4) passed through `SessionConfig::beam_width`.

#### Scenario: Switching Decoding Profile Configures Session Beam Width
- **GIVEN** the user selects `balanced` (`beam = 2`) or `highest_accuracy` (`beam = 4`) in General settings
- **WHEN** a new dictation session starts
- **THEN** `SessionConfig::beam_width` SHALL pass the corresponding beam width to `TinyAsrEngine::create_session`.
