use crate::config::{AppConfig, AppStyleRule, DictEntry, LlmProviderKind, Snippet, StyleMode};
use regex::{Regex, RegexBuilder};
use std::sync::OnceLock;

/// Active foreground window metadata used for per-app auto-styles and Whisper context hints.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ActiveAppContext {
    pub process_name: String,
    pub window_title: String,
}

/// Resolve the effective style mode and optionally the name of the matched per-app rule.
pub fn resolve_effective_mode(
    config: &AppConfig,
    rules: &[AppStyleRule],
    active_app: Option<&ActiveAppContext>,
) -> (StyleMode, Option<String>) {
    if !config.auto_app_styles {
        return (config.mode, None);
    }
    let Some(app) = active_app else {
        return (config.mode, None);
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
            return (rule.mode, Some(rule.name.clone()));
        }
    }

    (config.mode, None)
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

/// Build prompt for LLM style cleanup.
pub fn build_cleanup_prompt(
    text: &str,
    mode: StyleMode,
    custom_instructions: &str,
    dict: &[DictEntry],
) -> String {
    let instruction = if mode == StyleMode::Custom {
        custom_instructions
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

    format!(
        "{instruction}\nSpell these terms exactly: {terms_str}.\nKeep any URLs or snippet text exactly as written. {SMART_CLEANUP_RULES}\nReturn ONLY the final text with no preamble, quotes, or explanation.\nDictated text:\n\"\"\"{text}\"\"\""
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
}
