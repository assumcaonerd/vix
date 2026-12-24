use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

pub fn is_youtube_url(url: &str) -> bool {
    let l = url.to_ascii_lowercase();
    l.contains("youtube.com") || l.contains("youtu.be/")
}

fn is_channel_url(url: &str) -> bool {
    let l = url.to_ascii_lowercase();
    l.contains("/@") || l.contains("/channel/") || l.contains("/c/") || l.contains("/user/")
}

fn temp_dir(tag: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dir = std::env::temp_dir().join(format!("vix_{tag}_{nanos}"));
    let _ = fs::create_dir_all(&dir);
    dir
}

fn has_tool(bin: &str, flag: &str) -> bool {
    Command::new(bin)
        .arg(flag)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn strip_vtt_tags(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut in_angle = false;
    let mut in_bracket = false;
    for ch in line.chars() {
        match ch {
            '<' => in_angle = true,
            '>' => in_angle = false,
            '[' => in_bracket = true,
            ']' => in_bracket = false,
            _ if !in_angle && !in_bracket => out.push(ch),
            _ => {}
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn parse_vtt_seconds(ts: &str) -> Option<u64> {
    let main = ts.split('.').next()?.trim();
    let parts: Vec<u64> = main.split(':').filter_map(|p| p.parse().ok()).collect();
    match parts.len() {
        3 => Some(parts[0] * 3600 + parts[1] * 60 + parts[2]),
        2 => Some(parts[0] * 60 + parts[1]),
        _ => None,
    }
}

fn format_mmss(secs: u64) -> String {
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h:02}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

pub fn build_speech_blocks(vtt: &str, bucket_secs: u64) -> Vec<(u64, String)> {
    let mut blocks: Vec<(u64, String)> = Vec::new();
    let mut current_secs: u64 = 0;
    let mut last_line = String::new();

    for raw in vtt.lines() {
        let line = raw.trim();
        if line.is_empty()
            || line.starts_with("WEBVTT")
            || line.starts_with("Kind:")
            || line.starts_with("Language:")
            || line.starts_with("NOTE")
            || line.chars().all(|c| c.is_ascii_digit())
        {
            continue;
        }
        if line.contains("-->") {
            if let Some(start) = line.split("-->").next() {
                if let Some(sec) = parse_vtt_seconds(start) {
                    current_secs = sec;
                }
            }
            continue;
        }
        let cleaned = strip_vtt_tags(line);
        if cleaned.is_empty() || cleaned == last_line {
            continue;
        }
        last_line = cleaned.clone();
        let bucket = (current_secs / bucket_secs.max(1)) * bucket_secs.max(1);
        if let Some((last_b, text)) = blocks.last_mut() {
            if *last_b == bucket {
                if !text.ends_with(&cleaned) {
                    text.push(' ');
                    text.push_str(&cleaned);
                }
                continue;
            }
        }
        blocks.push((bucket, cleaned));
    }
    blocks
}

fn find_first_with_ext(dir: &Path, ext: &str) -> Option<PathBuf> {
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.extension().and_then(|e| e.to_str()) == Some(ext) {
            return Some(p);
        }
    }
    None
}

fn extract_visual_ocr(url: &str, dir: &Path) -> Vec<(u64, String)> {
    if !has_tool("ffmpeg", "-version") || !has_tool("tesseract", "--version") {
        return Vec::new();
    }
    let stream = Command::new("yt-dlp")
        .args(["-f", "worst[height>=360]/worst", "--get-url"])
        .arg(url)
        .output();
    let stream_url = match stream {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .next()
            .unwrap_or("")
            .trim()
            .to_string(),
        _ => return Vec::new(),
    };
    if stream_url.is_empty() {
        return Vec::new();
    }
    let pattern = dir.join("scene_%02d.png");
    let ff_ok = Command::new("ffmpeg")
        .args([
            "-loglevel",
            "error",
            "-i",
            &stream_url,
            "-vf",
            "select='gt(scene,0.35)',scale=640:-1",
            "-vsync",
            "vfr",
            "-frames:v",
            "12",
        ])
        .arg(&pattern)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !ff_ok {
        return Vec::new();
    }
    let mut frames: Vec<PathBuf> = fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("png"))
        .collect();
    frames.sort();

    let mut out = Vec::new();
    for (idx, frame) in frames.into_iter().enumerate() {
        if let Ok(o) = Command::new("tesseract")
            .arg(&frame)
            .args(["stdout", "--psm", "6"])
            .output()
        {
            if o.status.success() {
                let txt = String::from_utf8_lossy(&o.stdout)
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ");
                if txt.chars().count() >= 6 {
                    out.push(((idx as u64) * 60, txt));
                }
            }
        }
    }
    out
}

pub fn fetch_youtube_transcript(url: &str) -> Option<String> {
    if !is_youtube_url(url) {
        return None;
    }
    let dir = temp_dir("yt");
    let template = dir.join("item.%(ext)s");
    let mut args: Vec<String> = vec![
        "--skip-download".into(),
        "--write-subs".into(),
        "--write-auto-subs".into(),
        "--sub-langs".into(),
        "pt-orig,pt,en".into(),
        "--ignore-errors".into(),
        "--sub-format".into(),
        "vtt".into(),
    ];
    if is_channel_url(url) {
        args.push("--playlist-end".into());
        args.push("1".into());
    } else {
        args.push("--no-playlist".into());
    }
    args.push("-o".into());
    args.push(template.to_string_lossy().into_owned());
    args.push(url.to_string());

    let _ = Command::new("yt-dlp").args(&args).status();

    let mut speech_blocks: Vec<(u64, String)> = Vec::new();
    if let Some(vtt_path) = find_first_with_ext(&dir, "vtt") {
        if let Ok(raw_vtt) = fs::read_to_string(&vtt_path) {
            speech_blocks = build_speech_blocks(&raw_vtt, 60);
        }
    } else if has_tool("whisper", "--help") {
        let audio_tpl = dir.join("audio.%(ext)s");
        let audio_ok = Command::new("yt-dlp")
            .args(["-f", "bestaudio", "-x", "--audio-format", "mp3", "-o"])
            .arg(&audio_tpl)
            .arg(url)
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if audio_ok {
            if let Some(mp3) = find_first_with_ext(&dir, "mp3") {
                let _ = Command::new("whisper")
                    .arg(&mp3)
                    .args(["--output_format", "txt", "--output_dir"])
                    .arg(&dir)
                    .status();
                if let Some(txt_path) = find_first_with_ext(&dir, "txt") {
                    if let Ok(txt) = fs::read_to_string(&txt_path) {
                        let clean = txt.split_whitespace().collect::<Vec<_>>().join(" ");
                        if !clean.is_empty() {
                            speech_blocks.push((0, clean));
                        }
                    }
                }
            }
        }
    }

    let visual_notes = extract_visual_ocr(url, &dir);
    let _ = fs::remove_dir_all(&dir);

    if speech_blocks.is_empty() && visual_notes.is_empty() {
        return None;
    }

    let mut lines = Vec::new();
    for (sec, text) in speech_blocks {
        lines.push(format!("[{}] {}", format_mmss(sec), text));
    }
    for (sec, ocr) in visual_notes {
        lines.push(format!("[TELA {}] {}", format_mmss(sec), ocr));
    }
    Some(lines.join("\n"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleans_youtube_auto_vtt_and_deduplicates_rolling_lines() {
        let short_url = format!("{}/{}", "https://youtu.be", "dQw4w9WgXcQ");
        assert!(is_youtube_url(&short_url));
        assert!(is_channel_url("https://youtube.com"));

        let sample = "WEBVTT\n\n00:00:05.000 --> 00:00:08.000\n[música] Olá <c>irmãos</c>\n\n00:00:08.000 --> 00:00:12.000\nOlá irmãos\nSejam bem-vindos\n";
        let blocks = build_speech_blocks(sample, 60);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].1, "Olá irmãos Sejam bem-vindos");
    }
}