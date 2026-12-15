use crate::config::{AppConfig, AppStyleRule, DictEntry, LlmProviderKind, Snippet, StyleMode};
use regex::{Regex, RegexBuilder};
use std::sync::OnceLock;

/// Active foreground window metadata used for per-app auto-styles and Whisper context hints.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveAppContext {
    pub process_name: String,
    pub window_title: String,
}

/// Resolve the effective style mode, matched rule name, and optional custom style ID.
pub fn resolve_effective_mode_full(
    config: &AppConfig,
    rules: &[AppStyleRule],
    active_app: Option<&ActiveAppContext>,
) -> (StyleMode, Option<String>, Option<String>) {
    if !config.auto_app_styles {
        return (
            config.mode,
            None,
            if config.mode == StyleMode::Custom {
                config.active_custom_style_id.clone()
            } else {
                None
            },
        );
    }
    let Some(app) = active_app else {
        return (
            config.mode,
            None,
            if config.mode == StyleMode::Custom {
                config.active_custom_style_id.clone()
            } else {
                None
            },
        );
    };

    let proc_lower = app.process_name.to_lowercase();
    let title_lower = app.window_title.to_lowercase();

    for rule in rules.iter().filter(|r| r.enabled) {
        let pattern = rule.match_pattern.trim();
        if pattern.is_empty() {
            continue;
        }
        let matched = pattern
            .split('|')
            .map(str::trim)
            .filter(|tok| !tok.is_empty())
            .any(|tok| {
                let needle = tok.to_lowercase();
                proc_lower.contains(&needle) || title_lower.contains(&needle)
            });
        if matched {
            return (
                rule.mode,
                Some(rule.name.clone()),
                if rule.mode == StyleMode::Custom {
                    rule.custom_style_id.clone()
                } else {
                    None
                },
            );
        }
    }

    (
        config.mode,
        None,
        if config.mode == StyleMode::Custom {
            config.active_custom_style_id.clone()
        } else {
            None
        },
    )
}

/// Resolve the effective style mode and optionally the name of the matched per-app rule.
pub fn resolve_effective_mode(
    config: &AppConfig,
    rules: &[AppStyleRule],
    active_app: Option<&ActiveAppContext>,
) -> (StyleMode, Option<String>) {
    let (mode, rule, _) = resolve_effective_mode_full(config, rules, active_app);
    (mode, rule)
}

/// Detect whole-utterance voice commands that undo the last paste ("scratch that", "undo that", etc.).
pub fn is_undo_voice_command(raw: &str) -> bool {
    let cleaned = raw
        .trim()
        .trim_matches(|c: char| c.is_ascii_punctuation() || c.is_whitespace())
        .to_ascii_lowercase();
    matches!(
        cleaned.as_str(),
        "scratch that" | "undo that" | "undo last dictation" | "undo last paste"
    )
}

/// Return human-readable display name for common ISO language codes.
pub fn language_display_name(code: &str) -> &str {
    let trimmed = code.trim();
    if trimmed.eq_ignore_ascii_case("en") {
        "English"
    } else if trimmed.eq_ignore_ascii_case("es") {
        "Spanish"
    } else if trimmed.eq_ignore_ascii_case("fr") {
        "French"
    } else if trimmed.eq_ignore_ascii_case("de") {
        "German"
    } else if trimmed.eq_ignore_ascii_case("pt") {
        "Portuguese"
    } else if trimmed.eq_ignore_ascii_case("ko") {
        "Korean"
    } else if trimmed.eq_ignore_ascii_case("ja") {
        "Japanese"
    } else if trimmed.eq_ignore_ascii_case("zh") {
        "Chinese"
    } else if trimmed.eq_ignore_ascii_case("hi") {
        "Hindi"
    } else {
        trimmed
    }
}

/// Sanitize optional clipboard context before sending it to an LLM, filtering secret-like values.
pub fn sanitize_clipboard_context(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    const SECRET_MARKERS: &[&str] = &[
        "sk-",
        "gsk_",
        "AIza",
        "ghp_",
        "github_pat_",
        "xoxb-",
        "eyJ",
        "Bearer ",
        "-----BEGIN ",
    ];
    if SECRET_MARKERS.iter().any(|m| trimmed.contains(m)) {
        return None;
    }
    Some(trimmed.chars().take(400).collect())
}

/// Detect Command Mode wake phrase (e.g. "Hey Flow, make this more formal") and extract instruction.
pub fn detect_command_mode(raw: &str, wake_name: &str) -> Option<String> {
    let clean_wake: String = wake_name
        .chars()
        .filter(|c| c.is_alphanumeric() || *c == '_' || *c == '-')
        .collect();
    if clean_wake.is_empty() {
        return None;
    }
    let pattern = format!(
        r"(?i)^\s*(?:hey|ok|okay)[,]?\s+{}[,.!]?\s*(.+)$",
        regex::escape(&clean_wake)
    );
    let re = Regex::new(&pattern).ok()?;
    let caps = re.captures(raw.trim())?;
    let instruction = caps.get(1)?.as_str().trim();
    if instruction.is_empty() {
        None
    } else {
        Some(instruction.to_string())
    }
}

/// Extract spoken voice commands ("new line", "new paragraph", trailing "press enter").
pub fn extract_voice_commands(raw: &str) -> (String, bool) {
    static PRESS_ENTER: OnceLock<Regex> = OnceLock::new();
    static NEW_PARA: OnceLock<Regex> = OnceLock::new();
    static NEW_LINE: OnceLock<Regex> = OnceLock::new();

    let press_enter_re = PRESS_ENTER.get_or_init(|| {
        RegexBuilder::new(r"[\s,.]*\b(?:press|hit)\s+enter\b[\s.!]*$")
            .case_insensitive(true)
            .build()
            .unwrap()
    });
    let new_para_re = NEW_PARA.get_or_init(|| {
        RegexBuilder::new(r"[\s,.]*\bnew\s+paragraph\b[\s,.]*")
            .case_insensitive(true)
            .build()
            .unwrap()
    });
    let new_line_re = NEW_LINE.get_or_init(|| {
        RegexBuilder::new(r"[\s,.]*\b(?:new\s+line|next\s+line)\b[\s,.]*")
            .case_insensitive(true)
            .build()
            .unwrap()
    });

    let press_enter = press_enter_re.is_match(raw);
    let s = press_enter_re.replace(raw, "");
    let s = new_para_re.replace_all(&s, " [[NP]] ");
    let s = new_line_re.replace_all(&s, " [[NL]] ");
    (s.trim().to_string(), press_enter)
}

/// Replace dictionary terms using case-insensitive word-boundary matching.
pub fn apply_dictionary(text: &str, dict: &[DictEntry]) -> String {
    let mut out = text.to_string();
    for entry in dict {
        let from = entry.from.trim();
        if from.is_empty() {
            continue;
        }
        let pat = format!(r"\b{}\b", regex::escape(from));
        if let Ok(re) = RegexBuilder::new(&pat).case_insensitive(true).build() {
            out = re.replace_all(&out, entry.to.as_str()).into_owned();
        }
    }
    out
}

/// Expand spoken snippet triggers into their full text.
pub fn apply_snippets(text: &str, snippets: &[Snippet]) -> String {
    let mut out = text.to_string();
    for snip in snippets {
        let trig = snip.trigger.trim();
        if trig.is_empty() {
            continue;
        }
        let pat = format!(r"\b{}\b[.!]?", regex::escape(trig));
        if let Ok(re) = RegexBuilder::new(&pat).case_insensitive(true).build() {
            out = re.replace_all(&out, snip.text.as_str()).into_owned();
        }
    }
    out
}

/// Rule-based cleanup for Raw fallback or short utterances (no LLM call required).
pub fn basic_cleanup(text: &str) -> String {
    static FILLERS: OnceLock<Regex> = OnceLock::new();
    static SPACE_PUNCT: OnceLock<Regex> = OnceLock::new();
    static MULTI_SPACE: OnceLock<Regex> = OnceLock::new();

    let fillers = FILLERS.get_or_init(|| {
        RegexBuilder::new(r"\b(?:um+|uh+|erm|uhm|you know|i mean|sort of|kind of)\b[,.]?\s*")
            .case_insensitive(true)
            .build()
            .unwrap()
    });
    let space_punct = SPACE_PUNCT.get_or_init(|| Regex::new(r"\s+([,.!?])").unwrap());
    let multi_space = MULTI_SPACE.get_or_init(|| Regex::new(r"\s{2,}").unwrap());

    let s = fillers.replace_all(text, "");
    let s = space_punct.replace_all(&s, "$1");
    let s = multi_space.replace_all(&s, " ");
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut chars = trimmed.chars();
    let first = chars.next().unwrap();
    let mut out = String::with_capacity(trimmed.len() + 1);
    for ch in first.to_uppercase() {
        out.push(ch);
    }
    out.push_str(chars.as_str());

    if !matches!(out.chars().last(), Some('.' | '!' | '?')) {
        out.push('.');
    }
    out
}

/// Decide whether an utterance benefits from an LLM cleanup pass.
pub fn needs_ai_cleanup(text: &str, mode: StyleMode, llm_provider: LlmProviderKind) -> bool {
    if llm_provider == LlmProviderKind::None || mode == StyleMode::Raw {
        return false;
    }
    if mode != StyleMode::Clean {
        return true;
    }
    static BACKTRACK_OR_LIST: OnceLock<Regex> = OnceLock::new();
    let special = BACKTRACK_OR_LIST.get_or_init(|| {
        RegexBuilder::new(
            r"\b(?:actually|i mean|no wait|scratch that|rather)\b|\b(?:one|first)\b.*\b(?:two|second)\b",
        )
        .case_insensitive(true)
        .build()
        .unwrap()
    });
    let word_count = text.split_whitespace().count();
    word_count >= 7 || special.is_match(text)
}

const SMART_CLEANUP_RULES: &str = r#"Also: if the speaker corrects themselves ("actually", "I mean", "no wait", "scratch that"), keep only the corrected version. If they list things with number or sequence words ("one ... two ...", "first ... second ..."), format them as a numbered list with one item per line. Keep the tokens [[NL]] and [[NP]] exactly as written."#;

/// Decide whether an utterance benefits from an LLM cleanup pass, including translation.
pub fn needs_ai_cleanup_with_translate(
    text: &str,
    mode: StyleMode,
    llm_provider: LlmProviderKind,
    translate_to: &str,
) -> bool {
    if llm_provider != LlmProviderKind::None
        && !translate_to.trim().is_empty()
        && mode != StyleMode::Raw
    {
        return true;
    }
    needs_ai_cleanup(text, mode, llm_provider)
}

/// Optional contextual hints passed into cleanup prompt construction.
#[derive(Debug, Clone, Default)]
pub struct CleanupContext<'a> {
    pub custom_instructions_override: Option<&'a str>,
    pub translate_to: Option<&'a str>,
    pub active_app: Option<&'a ActiveAppContext>,
    pub clipboard_snippet: Option<&'a str>,
}

/// Build prompt for LLM style cleanup.
pub fn build_cleanup_prompt(
    text: &str,
    mode: StyleMode,
    custom_instructions: &str,
    dict: &[DictEntry],
) -> String {
    build_cleanup_prompt_with_context(
        text,
        mode,
        custom_instructions,
        dict,
        &CleanupContext::default(),
    )
}

/// Build prompt for LLM style cleanup with optional translation, active app, and clipboard context.
pub fn build_cleanup_prompt_with_context(
    text: &str,
    mode: StyleMode,
    custom_instructions: &str,
    dict: &[DictEntry],
    ctx: &CleanupContext<'_>,
) -> String {
    let instruction = if mode == StyleMode::Custom {
        ctx.custom_instructions_override
            .filter(|s| !s.trim().is_empty())
            .unwrap_or(custom_instructions)
    } else {
        mode.system_prompt()
    };
    let terms: Vec<&str> = dict
        .iter()
        .map(|d| d.to.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let terms_str = if terms.is_empty() {
        "(none)".to_string()
    } else {
        terms.join(", ")
    };

    let mut extras = Vec::new();
    if let Some(target_lang) = ctx.translate_to.map(str::trim).filter(|s| !s.is_empty()) {
        let lang_label = language_display_name(target_lang);
        extras.push(format!(
            "Translate the final output naturally into {lang_label} while applying the requested style."
        ));
    }
    if let Some(app) = ctx.active_app {
        if !app.process_name.is_empty() || !app.window_title.is_empty() {
            extras.push(format!(
                "Active app context (for terminology/disambiguation only): {} — {}",
                app.process_name,
                app.window_title.chars().take(120).collect::<String>()
            ));
        }
    }
    if let Some(clip) = ctx.clipboard_snippet.and_then(sanitize_clipboard_context) {
        extras.push(format!(
            "Clipboard reference context (do not copy verbatim unless referenced):\n\"\"\"{clip}\"\"\""
        ));
    }

    let extra_block = if extras.is_empty() {
        String::new()
    } else {
        format!("\n{}", extras.join("\n"))
    };

    format!(
        "{instruction}\nSpell these terms exactly: {terms_str}.\nKeep any URLs or snippet text exactly as written. {SMART_CLEANUP_RULES}{extra_block}\nReturn ONLY the final text with no preamble, quotes, or explanation.\nDictated text:\n\"\"\"{text}\"\"\""
    )
}

/// Split a long transcript cleanly on sentence/whitespace boundaries into chunks of at most `max_chars`.
pub fn split_transcript_chunks(text: &str, max_chars: usize) -> Vec<String> {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let limit = max_chars.max(200);
    if trimmed.chars().count() <= limit {
        return vec![trimmed.to_string()];
    }

    let mut chunks = Vec::new();
    let mut start = 0usize;
    while start < trimmed.len() {
        let rest = trimmed[start..].trim_start();
        let skipped = trimmed[start..].len() - rest.len();
        start += skipped;
        if start >= trimmed.len() {
            break;
        }
        if rest.chars().count() <= limit {
            chunks.push(rest.to_string());
            break;
        }

        // Byte index corresponding to `limit` characters.
        let hard_end = rest
            .char_indices()
            .nth(limit)
            .map(|(idx, _)| idx)
            .unwrap_or(rest.len());
        let window = &rest[..hard_end];

        // Prefer sentence break in the second half of the window, then whitespace.
        let min_split = hard_end / 2;
        let split_at = window
            .rmatch_indices(|c| matches!(c, '.' | '!' | '?' | '\n'))
            .map(|(idx, pat)| idx + pat.len())
            .find(|&pos| pos >= min_split)
            .or_else(|| {
                window
                    .rfind(char::is_whitespace)
                    .filter(|&pos| pos >= min_split)
            })
            .unwrap_or(hard_end);

        let slice = rest[..split_at].trim();
        if !slice.is_empty() {
            chunks.push(slice.to_string());
        }
        start += split_at;
    }
    chunks
}

/// Build prompt to extract key factual notes from one chunk of a long meeting transcript.
pub fn build_meeting_chunk_prompt(
    chunk: &str,
    part_idx: usize,
    total_parts: usize,
    dict: &[DictEntry],
) -> String {
    let terms: Vec<&str> = dict
        .iter()
        .map(|d| d.to.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let terms_str = if terms.is_empty() {
        "(none)".to_string()
    } else {
        terms.join(", ")
    };

    format!(
        "Extract concise bullet-point notes (topics discussed, decisions, action items, names, and numbers) from part {part_idx} of {total_parts} of a meeting transcript.\nKeep every fact accurate and spell these terms if relevant: {terms_str}.\nReturn ONLY bullet points with no preamble.\nTranscript part:\n\"\"\"{chunk}\"\"\""
    )
}

/// Build prompt for structured meeting notes from a mixed mic + system audio transcript.
pub fn build_meeting_notes_prompt(
    transcript: &str,
    dict: &[DictEntry],
    translate_to: Option<&str>,
) -> String {
    let terms: Vec<&str> = dict
        .iter()
        .map(|d| d.to.trim())
        .filter(|s| !s.is_empty())
        .collect();
    let terms_str = if terms.is_empty() {
        "(none)".to_string()
    } else {
        terms.join(", ")
    };
    let lang_line = translate_to
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|code| {
            format!(
                "\nWrite the entire notes document in {}.",
                language_display_name(code)
            )
        })
        .unwrap_or_default();

    format!(
        "Turn this recorded meeting transcript into clear, accurate Markdown meeting notes using these exact sections:\n## Summary\n## Key Decisions\n## Action Items\n## Detailed Notes\n\nKeep every fact, number, owner, and technical term accurate. Spell these terms exactly: {terms_str}.{lang_line}\nReturn ONLY the Markdown notes with no preamble.\nTranscript:\n\"\"\"{transcript}\"\"\""
    )
}

/// Build prompt for Command Mode ("Hey Flow, ...").
pub fn build_command_prompt(instruction: &str, selection: Option<&str>) -> String {
    match selection {
        Some(sel) if !sel.trim().is_empty() => format!(
            "You are a writing assistant inside a dictation app. Apply this spoken instruction to the selected text and return ONLY the rewritten text, nothing else.\nInstruction: {instruction}\nSelected text:\n\"\"\"{sel}\"\"\""
        ),
        _ => format!(
            "You are a writing assistant inside a dictation app. Do what this spoken instruction asks and return ONLY the text to insert at the cursor, nothing else (no preamble, no quotes).\nInstruction: {instruction}"
        ),
    }
}

/// Convert `[[NL]]` / `[[NP]]` tokens back into real newlines and capitalize line starts.
pub fn restore_newline_tokens(text: &str) -> String {
    static NP_RE: OnceLock<Regex> = OnceLock::new();
    static NL_RE: OnceLock<Regex> = OnceLock::new();

    let np_re = NP_RE.get_or_init(|| Regex::new(r"\s*\[\[NP\]\]\s*").unwrap());
    let nl_re = NL_RE.get_or_init(|| Regex::new(r"\s*\[\[NL\]\]\s*").unwrap());

    let s = np_re.replace_all(text, "\n\n");
    let s = nl_re.replace_all(&s, "\n");
    let trimmed = s.trim();

    let mut out = String::with_capacity(trimmed.len());
    let mut after_nl = false;
    for ch in trimmed.chars() {
        if after_nl && ch.is_ascii_lowercase() {
            out.push(ch.to_ascii_uppercase());
            after_nl = false;
        } else {
            after_nl = ch == '\n';
            out.push(ch);
        }
    }
    out
}

/// Split trailing `[[NL]]` / `[[NP]]` tokens so trailing line breaks survive LLM formatting.
pub fn split_trailing_newline_tokens(text: &str) -> (String, &'static str) {
    static TRAIL_RE: OnceLock<Regex> = OnceLock::new();
    let trail_re = TRAIL_RE.get_or_init(|| Regex::new(r"(\[\[N[PL]\]\]\s*)+$").unwrap());
    if let Some(m) = trail_re.find(text) {
        let trail = if m.as_str().contains("NP") {
            "\n\n"
        } else {
            "\n"
        };
        let body = text[..m.start()].trim_end().to_string();
        (body, trail)
    } else {
        (text.to_string(), "")
    }
}

/// Build a concise Whisper `prompt` hint from the user's dictionary and active app.
pub fn build_whisper_hint(dict: &[DictEntry], active_app: Option<&ActiveAppContext>) -> String {
    let mut parts: Vec<String> = dict
        .iter()
        .map(|d| d.to.trim())
        .filter(|s| !s.is_empty())
        .map(|s| {
            s.chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | ',' | '.' | '-' | '_'))
                .collect::<String>()
        })
        .filter(|s| !s.is_empty())
        .collect();

    if let Some(app) = active_app {
        if !app.process_name.is_empty() {
            let clean_proc: String = app
                .process_name
                .trim_end_matches(".exe")
                .chars()
                .filter(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_'))
                .collect();
            if !clean_proc.is_empty() {
                parts.push(clean_proc);
            }
        }
    }

    let joined = parts.join(", ");
    joined.chars().take(400).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::default_app_rules;

    #[test]
    fn voice_commands_and_tokens_round_trip() {
        let (body, enter) =
            extract_voice_commands("Sounds good new line thanks new paragraph bye press enter");
        assert!(enter);
        assert_eq!(body, "Sounds good [[NL]] thanks [[NP]] bye");
        assert_eq!(
            restore_newline_tokens(&body),
            "Sounds good\nThanks\n\nBye"
        );
    }

    #[test]
    fn dictionary_and_snippets_expand_safely() {
        let dict = vec![DictEntry {
            from: "n eight n".to_string(),
            to: "n8n".to_string(),
        }];
        let snips = vec![Snippet {
            trigger: "my booking link".to_string(),
            text: "https://cal.com/vikash".to_string(),
        }];

        let text = apply_dictionary("I use n eight n daily", &dict);
        assert_eq!(text, "I use n8n daily");

        let expanded = apply_snippets("Here is my booking link.", &snips);
        assert_eq!(expanded, "Here is https://cal.com/vikash");
    }

    #[test]
    fn detects_command_mode_wake_phrase() {
        assert_eq!(
            detect_command_mode("Hey Flow, make this shorter.", "Flow"),
            Some("make this shorter.".to_string())
        );
        assert_eq!(
            detect_command_mode("Okay Flow rewrite as bullets", "Flow"),
            Some("rewrite as bullets".to_string())
        );
        assert_eq!(detect_command_mode("Normal sentence here", "Flow"), None);
    }

    #[test]
    fn resolves_per_app_auto_styles() {
        let cfg = AppConfig::default();
        let rules = default_app_rules();

        let slack = ActiveAppContext {
            process_name: "slack.exe".to_string(),
            window_title: "general - Slack".to_string(),
        };
        let (mode, rule) = resolve_effective_mode(&cfg, &rules, Some(&slack));
        assert_eq!(mode, StyleMode::Chat);
        assert_eq!(rule.as_deref(), Some("Messaging Apps"));

        let vscode = ActiveAppContext {
            process_name: "Code.exe".to_string(),
            window_title: "main.rs - Visual Studio Code".to_string(),
        };
        let (mode2, _) = resolve_effective_mode(&cfg, &rules, Some(&vscode));
        assert_eq!(mode2, StyleMode::Prompt);
    }

    #[test]
    fn basic_cleanup_strips_fillers_and_punctuates() {
        assert_eq!(
            basic_cleanup("um so like send it tomorrow"),
            "So like send it tomorrow."
        );
        assert_eq!(basic_cleanup("uh hello , world"), "Hello, world.");
    }

    #[test]
    fn needs_ai_cleanup_skips_short_clean_phrases() {
        assert!(!needs_ai_cleanup(
            "send this now",
            StyleMode::Clean,
            LlmProviderKind::Groq
        ));
        assert!(needs_ai_cleanup(
            "coffee at two actually three",
            StyleMode::Clean,
            LlmProviderKind::Groq
        ));
        assert!(needs_ai_cleanup(
            "hi team",
            StyleMode::Email,
            LlmProviderKind::Groq
        ));
        assert!(!needs_ai_cleanup(
            "hi team",
            StyleMode::Email,
            LlmProviderKind::None
        ));
    }

    #[test]
    fn detects_undo_voice_commands_and_sanitizes_clipboard() {
        assert!(is_undo_voice_command("Scratch that."));
        assert!(is_undo_voice_command("  undo last paste! "));
        assert!(!is_undo_voice_command("please scratch that idea from the list"));

        assert_eq!(
            sanitize_clipboard_context("  fn main() {} "),
            Some("fn main() {}".to_string())
        );
        assert_eq!(sanitize_clipboard_context("sk-1234567890"), None);
        assert_eq!(sanitize_clipboard_context("gsk_secret"), None);
        assert_eq!(sanitize_clipboard_context("Bearer abcdef"), None);
    }

    #[test]
    fn builds_context_translation_and_meeting_prompts() {
        assert!(needs_ai_cleanup_with_translate(
            "hola",
            StyleMode::Clean,
            LlmProviderKind::Groq,
            "en"
        ));
        let app = ActiveAppContext {
            process_name: "code.exe".to_string(),
            window_title: "lib.rs - oto".to_string(),
        };
        let prompt = build_cleanup_prompt_with_context(
            "bonjour",
            StyleMode::Custom,
            "Be concise.",
            &[],
            &CleanupContext {
                custom_instructions_override: Some("Use bullet points."),
                translate_to: Some("en"),
                active_app: Some(&app),
                clipboard_snippet: Some("Tauri v2 command"),
            },
        );
        assert!(prompt.contains("Use bullet points."));
        assert!(prompt.contains("Translate the final output naturally into English"));
        assert!(prompt.contains("code.exe"));
        assert!(prompt.contains("Tauri v2 command"));

        let meeting = build_meeting_notes_prompt("We agreed to ship Friday.", &[], Some("ja"));
        assert!(meeting.contains("## Action Items"));
        assert!(meeting.contains("Japanese"));

        let long_text = vec!["We discussed rollout steps and timelines."; 30].join(" ");
        let chunks = split_transcript_chunks(&long_text, 250);
        assert!(chunks.len() > 1);
        assert!(chunks.iter().all(|c| c.chars().count() <= 250));
        let chunk_prompt = build_meeting_chunk_prompt(&chunks[0], 1, chunks.len(), &[]);
        assert!(chunk_prompt.contains("part 1 of"));
    }
}
