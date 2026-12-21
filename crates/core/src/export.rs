use crate::config::HistoryEntry;

/// Export one or more history entries as plain text.
pub fn format_entries_txt(entries: &[HistoryEntry]) -> String {
    entries
        .iter()
        .map(|e| e.output.trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n---\n\n")
}

/// Export one or more history entries as structured Markdown.
pub fn format_entries_markdown(entries: &[HistoryEntry]) -> String {
    let mut out = String::new();
    for (idx, e) in entries.iter().enumerate() {
        if idx > 0 {
            out.push_str("\n\n---\n\n");
        }
        let style = e
            .custom_style_name
            .as_deref()
            .filter(|s| !s.trim().is_empty())
            .unwrap_or_else(|| e.mode.label());
        let app = e.app_name.as_deref().unwrap_or("Dictation");
        out.push_str(&format!(
            "### {} · {}\n\n{}\n",
            style,
            app,
            e.output.trim()
        ));
    }
    out
}

fn split_subtitle_cues(text: &str) -> Vec<String> {
    let mut cues = Vec::new();
    let mut cur = String::new();
    let mut word_count = 0usize;

    for token in text.split_whitespace() {
        if !cur.is_empty() {
            cur.push(' ');
        }
        cur.push_str(token);
        word_count += 1;

        let ends_sentence = token.ends_with('.')
            || token.ends_with('!')
            || token.ends_with('?')
            || token.ends_with('。')
            || token.ends_with('！')
            || token.ends_with('？');

        if (ends_sentence && word_count >= 3) || word_count >= 12 {
            cues.push(cur.trim().to_string());
            cur.clear();
            word_count = 0;
        }
    }
    if !cur.trim().is_empty() {
        cues.push(cur.trim().to_string());
    }
    if cues.is_empty() && !text.trim().is_empty() {
        cues.push(text.trim().to_string());
    }
    cues
}

fn format_timestamp(secs: f64, decimal_sep: char) -> String {
    let total_ms = (secs.max(0.0) * 1000.0).round() as u64;
    let ms = total_ms % 1000;
    let total_s = total_ms / 1000;
    let s = total_s % 60;
    let m = (total_s / 60) % 60;
    let h = total_s / 3600;
    format!("{h:02}:{m:02}:{s:02}{decimal_sep}{ms:03}")
}

fn format_subtitles(entry: &HistoryEntry, is_vtt: bool) -> String {
    let cues = split_subtitle_cues(&entry.output);
    let total_dur = entry.duration_secs.max(1.0);
    let total_chars: usize = cues.iter().map(|c| c.chars().count().max(1)).sum();
    let sep = if is_vtt { '.' } else { ',' };

    let mut out = if is_vtt {
        String::from("WEBVTT\n\n")
    } else {
        String::new()
    };

    let mut cursor = 0.0f64;
    for (i, cue) in cues.iter().enumerate() {
        let weight = cue.chars().count().max(1) as f64 / total_chars.max(1) as f64;
        let end = if i + 1 == cues.len() {
            total_dur
        } else {
            (cursor + total_dur * weight).min(total_dur)
        };
        if !is_vtt {
            out.push_str(&format!("{}\n", i + 1));
        }
        out.push_str(&format!(
            "{} --> {}\n{}\n\n",
            format_timestamp(cursor, sep),
            format_timestamp(end.max(cursor + 0.2), sep),
            cue
        ));
        cursor = end;
    }

    out
}

/// Format a history entry as SubRip (`.srt`) subtitles.
pub fn format_entry_srt(entry: &HistoryEntry) -> String {
    format_subtitles(entry, false)
}

/// Format a history entry as WebVTT (`.vtt`) subtitles.
pub fn format_entry_vtt(entry: &HistoryEntry) -> String {
    format_subtitles(entry, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{SttProviderKind, StyleMode};

    fn sample_entry() -> HistoryEntry {
        HistoryEntry {
            id: "1".to_string(),
            timestamp_ms: 1_700_000_000_000,
            raw: "hello world this is a test".to_string(),
            output: "Hello world. This is a second sentence for testing subtitles.".to_string(),
            words: 10,
            raw_words: 6,
            duration_secs: 6.0,
            mode: StyleMode::Clean,
            custom_style_name: None,
            app_name: Some("notepad.exe".to_string()),
            stt_provider: SttProviderKind::Groq,
            pinned: false,
            audio_file: None,
            archived: false,
        }
    }

    #[test]
    fn formats_txt_markdown_srt_and_vtt() {
        let e = sample_entry();
        let txt = format_entries_txt(std::slice::from_ref(&e));
        assert!(txt.contains("Hello world."));

        let md = format_entries_markdown(std::slice::from_ref(&e));
        assert!(md.contains("### Clean · notepad.exe"));

        let srt = format_entry_srt(&e);
        assert!(srt.starts_with("1\n00:00:00,000 --> "));
        assert!(srt.contains("00:00:06,000"));

        let vtt = format_entry_vtt(&e);
        assert!(vtt.starts_with("WEBVTT\n\n00:00:00.000 --> "));
        assert!(vtt.contains("00:00:06.000"));
    }
}
