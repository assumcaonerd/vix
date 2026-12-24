use std::path::{Path, PathBuf};
use std::process::Command;

pub fn is_youtube_url(url: &str) -> bool {
    let l = url.trim().to_ascii_lowercase();
    l.contains("youtube.com") || l.contains("youtu.be/")
}

pub fn clean_vtt(raw: &str) -> String {
    let mut out: Vec<String> = Vec::new();
    let mut last = String::new();

    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty()
            || t == "WEBVTT"
            || t.starts_with("Kind:")
            || t.starts_with("Language:")
            || t.starts_with("NOTE")
            || t.contains("-->")
            || t.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        let mut stripped = String::with_capacity(t.len());
        let mut in_tag = false;
        for ch in t.chars() {
            match ch {
                '<' => in_tag = true,
                '>' => in_tag = false,
                _ if !in_tag => stripped.push(ch),
                _ => {}
            }
        }
        let norm = stripped.split_whitespace().collect::<Vec<_>>().join(" ");
        if norm.is_empty() || norm == last {
            continue;
        }
        if !last.is_empty() && norm.starts_with(&last) {
            out.pop();
        }
        last = norm.clone();
        out.push(norm);
    }

    out.join(" ")
}

fn find_with_ext(dir: &Path, ext: &str) -> Option<PathBuf> {
    let entries = std::fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension()
            .and_then(|e| e.to_str())
            .map(|e| e.eq_ignore_ascii_case(ext))
            .unwrap_or(false)
        {
            return Some(p);
        }
    }
    None
}

pub fn fetch_youtube_transcript(url: &str) -> Option<String> {
    if !is_youtube_url(url) {
        return None;
    }
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let tmp = std::env::temp_dir().join(format!("vix-yt-{}-{stamp}", std::process::id()));
    let _ = std::fs::create_dir_all(&tmp);
    let out_tmpl = tmp.join("cap").to_string_lossy().to_string();

    let sub_ok = Command::new("yt-dlp")
        .args([
            "--skip-download",
            "--no-playlist",
            "--write-subs",
            "--write-auto-subs",
            "--sub-langs",
            "pt-orig,pt", "--ignore-errors",
            "--sub-format",
            "vtt",
            "-o",
            &out_tmpl,
            url,
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    let _ = sub_ok; if true {
        if let Some(vtt_path) = find_with_ext(&tmp, "vtt") {
            if let Ok(raw) = std::fs::read_to_string(&vtt_path) {
                let text = clean_vtt(&raw);
                let _ = std::fs::remove_dir_all(&tmp);
                if !text.trim().is_empty() {
                    return Some(text);
                }
            }
        }
    }

    let audio_tmpl = tmp.join("audio.%(ext)s").to_string_lossy().to_string();
    let has_whisper = Command::new("whisper").arg("--help").output().map(|o| o.status.success()).unwrap_or(false); let audio_ok = has_whisper && Command::new("yt-dlp")
        .args([
            "--no-playlist",
            "-f",
            "bestaudio",
            "-x",
            "--audio-format",
            "mp3",
            "-o",
            &audio_tmpl,
            url,
        ])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false);

    if audio_ok {
        if let Some(audio_path) = find_with_ext(&tmp, "mp3") {
            let whisper_ok = Command::new("whisper")
                .args([
                    audio_path.to_string_lossy().as_ref(),
                    "--output_format",
                    "txt",
                    "--output_dir",
                    tmp.to_string_lossy().as_ref(),
                ])
                .output()
                .map(|o| o.status.success())
                .unwrap_or(false);
            if whisper_ok {
                if let Some(txt_path) = find_with_ext(&tmp, "txt") {
                    if let Ok(raw) = std::fs::read_to_string(&txt_path) {
                        let cleaned = raw.split_whitespace().collect::<Vec<_>>().join(" ");
                        let _ = std::fs::remove_dir_all(&tmp);
                        if !cleaned.is_empty() {
                            return Some(cleaned);
                        }
                    }
                }
            }
        }
    }

    let _ = std::fs::remove_dir_all(&tmp);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_youtube_auto_vtt_and_deduplicates_rolling_lines() {
        let sample = "WEBVTT\nKind: captions\nLanguage: pt\n\n00:00:01.000 --> 00:00:02.000\nOla <00:00:01.500><c>pessoal</c>\n\n00:00:02.000 --> 00:00:03.500\nOla pessoal tudo bem\n";
        assert_eq!(clean_vtt(sample), "Ola pessoal tudo bem");
        let short_url = format!("{}/{}", "https://youtu.be", "dQw4w9WgXcQ"); assert!(is_youtube_url(&short_url));
        assert!(!is_youtube_url("https://example.com"));
    }
}