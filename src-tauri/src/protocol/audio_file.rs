//! What the player needs to know about a song file before it's sent: its tags and its real
//! length. The player stores whatever length it's given and shows it, so it's measured from the
//! audio itself: MP3 frames are counted (or read from a VBR header), and WAV and WMA lengths come
//! from their headers.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// File types the Dell DJ plays
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Codec {
    Mp3,
    Wma,
    Wav,
}

impl Codec {
    pub fn from_path(path: &Path) -> Option<Codec> {
        let ext = path.extension()?.to_str()?.to_ascii_lowercase();
        match ext.as_str() {
            "mp3" => Some(Codec::Mp3),
            "wma" => Some(Codec::Wma),
            "wav" => Some(Codec::Wav),
            _ => None,
        }
    }

    /// The codec name the player stores
    pub fn device_name(self) -> &'static str {
        match self {
            Codec::Mp3 => "MP3",
            Codec::Wma => "WMA",
            Codec::Wav => "WAV",
        }
    }
}

/// Audio files the player can't play, which a folder may well contain: these are counted so the
/// summary can say they were left out
pub fn is_other_audio(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else { return false };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "flac" | "m4a" | "m4p" | "aac" | "ogg" | "oga" | "opus" | "aif" | "aiff" | "ape" | "wv" | "mpc" | "alac" | "mp2" | "mp4"
    )
}

/// Tags read from a file; anything it doesn't have is None (or 0)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Tags {
    pub title: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub genre: Option<String>,
    pub year: u16,
    pub track_nr: u16,
}

/// Keep text that has something in it, trimmed
fn some_text(text: impl AsRef<str>) -> Option<String> {
    let t = text.as_ref().trim().trim_end_matches('\0').trim();
    (!t.is_empty()).then(|| t.to_string())
}

/// The file's tags. Reads only the start of the file (and the end, for an ID3v1 tag).
pub fn read_tags(path: &Path, codec: Codec) -> Tags {
    match codec {
        Codec::Mp3 => mp3_tags(path),
        Codec::Wma => read_head(path, 1024 * 1024).map(|d| asf_info(&d).1).unwrap_or_default(),
        Codec::Wav => wav_info(path).map(|(_, tags)| tags).unwrap_or_default(),
    }
}

/// The song's length in seconds, rounded, or None if the file isn't the audio its name says
pub fn read_length(path: &Path, codec: Codec) -> Result<u32, String> {
    let secs = match codec {
        Codec::Mp3 => {
            let data = std::fs::read(path).map_err(|e| format!("couldn't read it: {}", e))?;
            mp3_duration(&data).ok_or("it doesn't look like an MP3 file")?
        }
        Codec::Wma => {
            let head = read_head(path, 1024 * 1024).map_err(|e| format!("couldn't read it: {}", e))?;
            asf_info(&head).0.ok_or("it doesn't look like a WMA file")?
        }
        Codec::Wav => wav_info(path).map_err(|e| format!("couldn't read it: {}", e))?.0.ok_or("it doesn't look like a WAV file")?,
    };
    Ok(secs.round() as u32)
}

fn read_head(path: &Path, max: u64) -> std::io::Result<Vec<u8>> {
    let mut data = Vec::new();
    std::fs::File::open(path)?.take(max).read_to_end(&mut data)?;
    Ok(data)
}

// ---------- MP3 ----------

fn mp3_tags(path: &Path) -> Tags {
    use id3::TagLike;
    // ID3v2, with any ID3v1 tag at the end filling in what it lacks
    let Ok(tag) = id3::v1v2::read_from_path(path) else { return Tags::default() };
    let year = tag
        .year()
        .or_else(|| tag.date_recorded().map(|d| d.year))
        .or_else(|| tag.date_released().map(|d| d.year))
        .and_then(|y| u16::try_from(y).ok())
        .unwrap_or(0);
    Tags {
        title: tag.title().and_then(some_text),
        artist: tag.artist().or_else(|| tag.album_artist()).and_then(some_text),
        album: tag.album().and_then(some_text),
        genre: tag.genre_parsed().and_then(some_text),
        year,
        track_nr: tag.track().and_then(|n| u16::try_from(n).ok()).unwrap_or(0),
    }
}

/// One MPEG audio frame header
#[derive(Debug, Clone, Copy)]
struct FrameHeader {
    /// MPEG version: 1, 2, or 25 for 2.5
    version: u8,
    layer: u8,
    sample_rate: u32,
    mono: bool,
    /// Bytes in the whole frame, header included
    len: usize,
    samples: u32,
}

fn parse_frame_header(h: &[u8]) -> Option<FrameHeader> {
    if h.len() < 4 || h[0] != 0xFF || h[1] & 0xE0 != 0xE0 {
        return None;
    }
    let version = match (h[1] >> 3) & 3 {
        0 => 25,
        2 => 2,
        3 => 1,
        _ => return None,
    };
    let layer = match (h[1] >> 1) & 3 {
        1 => 3,
        2 => 2,
        3 => 1,
        _ => return None,
    };
    let bitrate_index = (h[2] >> 4) as usize;
    let rate_index = ((h[2] >> 2) & 3) as usize;
    // 0 is "free format", which can't be measured from the header; 15 is invalid
    if bitrate_index == 0 || bitrate_index == 15 || rate_index == 3 {
        return None;
    }
    const V1_L1: [u32; 14] = [32, 64, 96, 128, 160, 192, 224, 256, 288, 320, 352, 384, 416, 448];
    const V1_L2: [u32; 14] = [32, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320, 384];
    const V1_L3: [u32; 14] = [32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320];
    const V2_L1: [u32; 14] = [32, 48, 56, 64, 80, 96, 112, 128, 144, 160, 176, 192, 224, 256];
    const V2_L23: [u32; 14] = [8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    let table = match (version, layer) {
        (1, 1) => &V1_L1,
        (1, 2) => &V1_L2,
        (1, _) => &V1_L3,
        (_, 1) => &V2_L1,
        _ => &V2_L23,
    };
    let bitrate = table[bitrate_index - 1] * 1000;
    let sample_rate = match version {
        1 => [44100, 48000, 32000][rate_index],
        2 => [22050, 24000, 16000][rate_index],
        _ => [11025, 12000, 8000][rate_index],
    };
    let padding = ((h[2] >> 1) & 1) as usize;
    let (len, samples) = match layer {
        1 => ((12 * bitrate / sample_rate) as usize * 4 + padding * 4, 384),
        2 => ((144 * bitrate / sample_rate) as usize + padding, 1152),
        _ if version == 1 => ((144 * bitrate / sample_rate) as usize + padding, 1152),
        _ => ((72 * bitrate / sample_rate) as usize + padding, 576),
    };
    Some(FrameHeader { version, layer, sample_rate, mono: h[3] >> 6 == 3, len, samples })
}

/// Bytes taken by an ID3v2 tag at the start, if there is one
fn id3v2_len(data: &[u8]) -> usize {
    if data.len() < 10 || &data[..3] != b"ID3" {
        return 0;
    }
    let size = data[6..10].iter().fold(0usize, |n, b| (n << 7) | (*b as usize & 0x7F));
    let footer = if data[5] & 0x10 != 0 { 10 } else { 0 };
    10 + size + footer
}

/// A frame at `pos` whose following frame also checks out, so stray 0xFF bytes in a tag or in
/// album art aren't taken for audio
fn confirmed_frame(data: &[u8], pos: usize) -> Option<FrameHeader> {
    let frame = parse_frame_header(data.get(pos..pos + 4)?)?;
    let next = pos + frame.len;
    if next + 4 > data.len() {
        // The last frame in the file: nothing to confirm it with
        return (next <= data.len()).then_some(frame);
    }
    let following = parse_frame_header(&data[next..next + 4])?;
    (following.version == frame.version && following.layer == frame.layer && following.sample_rate == frame.sample_rate)
        .then_some(frame)
}

/// Seconds of audio in an MP3 file
pub fn mp3_duration(data: &[u8]) -> Option<f64> {
    let mut end = data.len();
    if end >= 128 && &data[end - 128..end - 125] == b"TAG" {
        end -= 128;
    }
    let data = &data[..end];

    // Some files have more than one ID3v2 tag, or padding after one
    let mut pos = 0;
    loop {
        let skip = id3v2_len(&data[pos.min(data.len())..]);
        if skip == 0 {
            break;
        }
        pos += skip;
    }
    let first_pos = (pos..data.len().saturating_sub(4)).find(|&p| confirmed_frame(data, p).is_some())?;
    let first = parse_frame_header(&data[first_pos..])?;

    // A VBR file's first frame usually says how many frames follow: Xing/Info (LAME and most
    // encoders) after the side information, or VBRI (Fraunhofer) 32 bytes in
    let side_info = match (first.version, first.mono) {
        (1, true) => 17,
        (1, false) => 32,
        (_, true) => 9,
        (_, false) => 17,
    };
    let be32 = |at: usize| data.get(at..at + 4).map(|b| u32::from_be_bytes(b.try_into().unwrap()));
    let xing = first_pos + 4 + side_info;
    if matches!(data.get(xing..xing + 4), Some(b"Xing") | Some(b"Info")) {
        let flags = be32(xing + 4)?;
        if flags & 1 != 0 {
            let frames = be32(xing + 8)?;
            if frames > 0 {
                return Some(frames as f64 * first.samples as f64 / first.sample_rate as f64);
            }
        }
    }
    let vbri = first_pos + 4 + 32;
    if data.get(vbri..vbri + 4) == Some(b"VBRI") {
        let frames = be32(vbri + 14)?;
        if frames > 0 {
            return Some(frames as f64 * first.samples as f64 / first.sample_rate as f64);
        }
    }

    // Otherwise count the frames, stepping over any junk between them
    let mut secs = 0.0;
    let mut pos = first_pos;
    let mut frames = 0u32;
    while pos + 4 <= data.len() {
        match parse_frame_header(&data[pos..]) {
            Some(frame) if frame.version == first.version && frame.layer == first.layer && pos + frame.len <= data.len() => {
                secs += frame.samples as f64 / frame.sample_rate as f64;
                frames += 1;
                pos += frame.len;
            }
            _ => match (pos + 1..data.len().saturating_sub(4)).find(|&p| confirmed_frame(data, p).is_some()) {
                Some(next) => pos = next,
                None => break,
            },
        }
    }
    (frames > 0).then_some(secs)
}

// ---------- WAV ----------

/// Length in seconds and LIST/INFO tags of a WAV file, reading only its chunk headers
fn wav_info(path: &Path) -> std::io::Result<(Option<f64>, Tags)> {
    let mut file = std::fs::File::open(path)?;
    let file_len = file.metadata()?.len();
    let mut riff = [0u8; 12];
    if file.read_exact(&mut riff).is_err() || &riff[..4] != b"RIFF" || &riff[8..] != b"WAVE" {
        return Ok((None, Tags::default()));
    }
    let mut byte_rate = 0u32;
    let mut data_len = None;
    let mut tags = Tags::default();
    let mut pos = 12u64;
    while pos + 8 <= file_len {
        file.seek(SeekFrom::Start(pos))?;
        let mut header = [0u8; 8];
        file.read_exact(&mut header)?;
        let id = &header[..4];
        let len = u32::from_le_bytes(header[4..].try_into().unwrap()) as u64;
        match id {
            b"fmt " if len >= 16 => {
                let mut fmt = [0u8; 16];
                file.read_exact(&mut fmt)?;
                byte_rate = u32::from_le_bytes(fmt[8..12].try_into().unwrap());
            }
            // An unfinished recording may say 0 or more than the file holds
            b"data" => data_len = Some(len.min(file_len - pos - 8)),
            b"LIST" if len <= 1024 * 1024 => {
                let mut list = vec![0u8; len as usize];
                file.read_exact(&mut list)?;
                if list.starts_with(b"INFO") {
                    tags = riff_info_tags(&list[4..]);
                }
            }
            _ => {}
        }
        // Chunks are padded to an even length
        pos += 8 + len + (len & 1);
    }
    let secs = match (data_len, byte_rate) {
        (Some(len), rate) if rate > 0 => Some(len as f64 / rate as f64),
        _ => None,
    };
    Ok((secs, tags))
}

fn riff_info_tags(mut data: &[u8]) -> Tags {
    let mut tags = Tags::default();
    while data.len() >= 8 {
        let id = &data[..4];
        let len = u32::from_le_bytes(data[4..8].try_into().unwrap()) as usize;
        let Some(value) = data.get(8..8 + len) else { break };
        let text = some_text(String::from_utf8_lossy(value));
        match id {
            b"INAM" => tags.title = text,
            b"IART" => tags.artist = text,
            b"IPRD" => tags.album = text,
            b"IGNR" => tags.genre = text,
            b"ICRD" => tags.year = text.and_then(|t| t.get(..4)?.parse().ok()).unwrap_or(0),
            b"ITRK" | b"IPRT" => tags.track_nr = text.and_then(|t| leading_number(&t)).unwrap_or(0),
            _ => {}
        }
        data = data.get(8 + len + (len & 1)..).unwrap_or(&[]);
    }
    tags
}

/// "3" or "3/12" -> 3
fn leading_number(text: &str) -> Option<u16> {
    text.trim().split('/').next()?.trim().parse().ok()
}

// ---------- WMA (ASF) ----------

const ASF_HEADER: [u8; 16] = [0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C];
/// 8CABDCA1-A947-11CF-8EE4-00C00C205365
const ASF_FILE_PROPERTIES: [u8; 16] = [0xA1, 0xDC, 0xAB, 0x8C, 0x47, 0xA9, 0xCF, 0x11, 0x8E, 0xE4, 0x00, 0xC0, 0x0C, 0x20, 0x53, 0x65];
/// 75B22633-668E-11CF-A6D9-00AA0062CE6C
const ASF_CONTENT_DESCRIPTION: [u8; 16] = [0x33, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C];
/// D2D0A440-E307-11D2-97F0-00A0C95EA850
const ASF_EXTENDED_CONTENT: [u8; 16] = [0x40, 0xA4, 0xD0, 0xD2, 0x07, 0xE3, 0xD2, 0x11, 0x97, 0xF0, 0x00, 0xA0, 0xC9, 0x5E, 0xA8, 0x50];

fn utf16le(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes.as_chunks::<2>().0.iter().map(|c| u16::from_le_bytes(*c)).collect();
    String::from_utf16_lossy(&units).trim_end_matches('\0').to_string()
}

/// Length in seconds and tags from an ASF (WMA) file's header object
fn asf_info(data: &[u8]) -> (Option<f64>, Tags) {
    let mut tags = Tags::default();
    let mut secs = None;
    if data.len() < 30 || data[..16] != ASF_HEADER {
        return (None, tags);
    }
    let le16 = |b: &[u8], at: usize| b.get(at..at + 2).map(|x| u16::from_le_bytes([x[0], x[1]]) as usize);
    let le64 = |b: &[u8], at: usize| b.get(at..at + 8).map(|x| u64::from_le_bytes(x.try_into().unwrap()));
    let header_len = le64(data, 16).unwrap_or(0).min(data.len() as u64) as usize;
    let mut pos = 30;
    let mut track_zero_based = None;
    while pos + 24 <= header_len {
        let guid = &data[pos..pos + 16];
        let len = le64(data, pos + 16).unwrap_or(0) as usize;
        if len < 24 || pos + len > header_len {
            break;
        }
        let obj = &data[pos..pos + len];
        if guid == ASF_FILE_PROPERTIES {
            // Play duration in 100 ns units, which includes the preroll (in ms)
            if let (Some(play), Some(preroll)) = (le64(obj, 64), le64(obj, 80)) {
                let s = play as f64 / 10_000_000.0 - preroll as f64 / 1000.0;
                if s > 0.0 {
                    secs = Some(s);
                }
            }
        } else if guid == ASF_CONTENT_DESCRIPTION {
            let lens: Vec<usize> = (0..5).filter_map(|i| le16(obj, 24 + i * 2)).collect();
            if lens.len() == 5 {
                let mut at = 34;
                let mut field = |n: usize| {
                    let text = obj.get(at..at + n).map(utf16le);
                    at += n;
                    text.and_then(some_text)
                };
                tags.title = field(lens[0]);
                tags.artist = field(lens[1]);
            }
        } else if guid == ASF_EXTENDED_CONTENT {
            let count = le16(obj, 24).unwrap_or(0);
            let mut at = 26;
            for _ in 0..count {
                let Some(name_len) = le16(obj, at) else { break };
                let Some(name) = obj.get(at + 2..at + 2 + name_len).map(utf16le) else { break };
                at += 2 + name_len;
                let (Some(kind), Some(value_len)) = (le16(obj, at), le16(obj, at + 2)) else { break };
                let Some(value) = obj.get(at + 4..at + 4 + value_len) else { break };
                at += 4 + value_len;
                // 0: text; 3: DWORD; 5: WORD
                let text = match kind {
                    0 => some_text(utf16le(value)),
                    3 if value.len() >= 4 => Some(u32::from_le_bytes(value[..4].try_into().unwrap()).to_string()),
                    5 if value.len() >= 2 => Some(u16::from_le_bytes([value[0], value[1]]).to_string()),
                    _ => None,
                };
                let Some(text) = text else { continue };
                match name.as_str() {
                    "WM/AlbumTitle" => tags.album = Some(text),
                    "WM/Genre" => tags.genre = Some(text),
                    "WM/AlbumArtist" if tags.artist.is_none() => tags.artist = Some(text),
                    // ffmpeg writes "date"
                    "WM/Year" | "date" => tags.year = text.get(..4).and_then(|y| y.parse().ok()).unwrap_or(0),
                    "WM/TrackNumber" => tags.track_nr = leading_number(&text).unwrap_or(0),
                    // Older files: 0-based
                    "WM/Track" => track_zero_based = leading_number(&text),
                    _ => {}
                }
            }
        }
        pos += len;
    }
    if tags.track_nr == 0 {
        if let Some(n) = track_zero_based {
            tags.track_nr = n.saturating_add(1);
        }
    }
    (secs, tags)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An MPEG-1 Layer III frame header: 128 kbps, 44.1 kHz, stereo
    const HEADER_128K: [u8; 4] = [0xFF, 0xFB, 0x90, 0x00];
    /// 144 * 128000 / 44100
    const FRAME_LEN: usize = 417;

    fn frames(n: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for _ in 0..n {
            out.extend_from_slice(&HEADER_128K);
            out.resize(out.len() + FRAME_LEN - 4, 0);
        }
        out
    }

    #[test]
    fn reads_frame_headers() {
        let h = parse_frame_header(&HEADER_128K).unwrap();
        assert_eq!((h.version, h.layer, h.sample_rate, h.len, h.samples), (1, 3, 44100, FRAME_LEN, 1152));
        // MPEG-2 Layer III, 64 kbps, 22.05 kHz, padded
        let h = parse_frame_header(&[0xFF, 0xF3, 0x82, 0xC0]).unwrap();
        assert_eq!((h.version, h.layer, h.sample_rate, h.len, h.samples, h.mono), (2, 3, 22050, 209, 576, true));
        assert!(parse_frame_header(&[0xFF, 0xFB, 0xF0, 0x00]).is_none(), "bad bitrate");
        assert!(parse_frame_header(&[0xFF, 0xFB, 0x0C, 0x00]).is_none(), "free format / bad rate");
    }

    #[test]
    fn counts_frames_of_a_constant_bitrate_file() {
        // 1000 frames of 1152 samples at 44.1 kHz
        let secs = mp3_duration(&frames(1000)).unwrap();
        assert!((secs - 1000.0 * 1152.0 / 44100.0).abs() < 1e-6, "{}", secs);
    }

    #[test]
    fn skips_id3_tags_and_junk() {
        let mut data = b"ID3\x03\x00\x00\x00\x00\x01\x00".to_vec(); // 128 bytes of tag
        data.extend(std::iter::repeat_n(0xFFu8, 128)); // tag bytes that look like sync
        data.extend(frames(50));
        data.extend_from_slice(b"junk");
        data.extend(frames(50));
        let mut v1 = b"TAG".to_vec();
        v1.resize(128, b' ');
        data.extend(v1);
        let secs = mp3_duration(&data).unwrap();
        assert!((secs - 100.0 * 1152.0 / 44100.0).abs() < 1e-6, "{}", secs);
    }

    #[test]
    fn uses_the_xing_frame_count() {
        let mut data = frames(3);
        // Stereo MPEG-1: 32 bytes of side information after the header
        let xing = 4 + 32;
        data[xing..xing + 4].copy_from_slice(b"Xing");
        data[xing + 4..xing + 8].copy_from_slice(&1u32.to_be_bytes());
        data[xing + 8..xing + 12].copy_from_slice(&10_000u32.to_be_bytes());
        let secs = mp3_duration(&data).unwrap();
        assert!((secs - 10_000.0 * 1152.0 / 44100.0).abs() < 1e-6, "{}", secs);
    }

    #[test]
    fn rejects_non_mp3_data() {
        assert!(mp3_duration(b"not an mp3 file at all").is_none());
        assert!(mp3_duration(&[]).is_none());
    }

    fn chunk(id: &[u8; 4], body: &[u8]) -> Vec<u8> {
        let mut out = id.to_vec();
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(body);
        if body.len() % 2 == 1 {
            out.push(0);
        }
        out
    }

    #[test]
    fn reads_wav_length_and_info_tags() {
        let wav = crate::protocol::wma::wav_bytes(2, 44100, 16, &vec![0u8; 44100 * 4 * 3]);
        let mut info = b"INFO".to_vec();
        info.extend(chunk(b"INAM", b"Song\0"));
        info.extend(chunk(b"IART", b"Band\0"));
        info.extend(chunk(b"ITRK", b"7/10\0"));
        let mut data = wav.clone();
        data.extend(chunk(b"LIST", &info));
        let riff_len = (data.len() - 8) as u32;
        data[4..8].copy_from_slice(&riff_len.to_le_bytes());

        let path = std::env::temp_dir().join(format!("dj-audio-file-test-{}.wav", std::process::id()));
        std::fs::write(&path, &data).unwrap();
        let (secs, tags) = wav_info(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        assert!((secs.unwrap() - 3.0).abs() < 1e-9);
        assert_eq!(tags.title.as_deref(), Some("Song"));
        assert_eq!(tags.artist.as_deref(), Some("Band"));
        assert_eq!(tags.track_nr, 7);
    }

    fn utf16z(text: &str) -> Vec<u8> {
        text.encode_utf16().chain([0]).flat_map(|u| u.to_le_bytes()).collect()
    }

    fn asf_object(guid: &[u8; 16], body: &[u8]) -> Vec<u8> {
        let mut out = guid.to_vec();
        out.extend_from_slice(&((24 + body.len()) as u64).to_le_bytes());
        out.extend_from_slice(body);
        out
    }

    #[test]
    fn reads_asf_length_and_tags() {
        // File Properties: 16 file ID, 8 size, 8 date, 8 packets, then play duration, send duration, preroll
        let mut props = vec![0u8; 40];
        props.extend_from_slice(&(2_150_000_000u64).to_le_bytes()); // 215 s
        props.extend_from_slice(&0u64.to_le_bytes());
        props.extend_from_slice(&3000u64.to_le_bytes()); // 3 s preroll
        props.extend_from_slice(&[0u8; 20]);

        let (title, author) = (utf16z("Title"), utf16z("Artist"));
        let mut desc = Vec::new();
        for len in [title.len(), author.len(), 0, 0, 0] {
            desc.extend_from_slice(&(len as u16).to_le_bytes());
        }
        desc.extend(&title);
        desc.extend(&author);

        let mut ext = 3u16.to_le_bytes().to_vec();
        let mut add = |name: &str, kind: u16, value: Vec<u8>| {
            let name = utf16z(name);
            ext.extend_from_slice(&(name.len() as u16).to_le_bytes());
            ext.extend(name);
            ext.extend_from_slice(&kind.to_le_bytes());
            ext.extend_from_slice(&(value.len() as u16).to_le_bytes());
            ext.extend(value);
        };
        add("WM/AlbumTitle", 0, utf16z("Album"));
        add("WM/TrackNumber", 3, 4u32.to_le_bytes().to_vec());
        add("WM/Year", 0, utf16z("2004"));

        let children = [
            asf_object(&ASF_FILE_PROPERTIES, &props),
            asf_object(&ASF_CONTENT_DESCRIPTION, &desc),
            asf_object(&ASF_EXTENDED_CONTENT, &ext),
        ]
        .concat();
        let mut header = ASF_HEADER.to_vec();
        header.extend_from_slice(&((30 + children.len()) as u64).to_le_bytes());
        header.extend_from_slice(&3u32.to_le_bytes());
        header.extend_from_slice(&[1, 2]);
        header.extend(children);

        let (secs, tags) = asf_info(&header);
        assert!((secs.unwrap() - 212.0).abs() < 1e-9);
        assert_eq!(
            tags,
            Tags {
                title: Some("Title".into()),
                artist: Some("Artist".into()),
                album: Some("Album".into()),
                genre: None,
                year: 2004,
                track_nr: 4,
            }
        );
    }

    #[test]
    fn knows_which_files_the_player_plays() {
        assert_eq!(Codec::from_path(Path::new("a/B.MP3")), Some(Codec::Mp3));
        assert_eq!(Codec::from_path(Path::new("song.wma")), Some(Codec::Wma));
        assert_eq!(Codec::from_path(Path::new("song.flac")), None);
        assert!(is_other_audio(Path::new("song.FLAC")));
        assert!(!is_other_audio(Path::new("cover.jpg")));
    }
}
