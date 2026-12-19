//! Convert songs the Dell DJ can't play to MP3 while adding them: decoded with symphonia (FLAC,
//! AAC and ALAC in M4A, OGG Vorbis, AIFF, MP2) and encoded with LAME at a constant bitrate.

use crate::protocol::audio_file::Tags;
use mp3lame_encoder::{Bitrate, Builder, FlushNoGap, InterleavedPcm, MonoPcm, Quality};
use std::io::Write;
use std::num::NonZeroU32;
use std::path::Path;
use symphonia::core::codecs::audio::{AudioCodecParameters, AudioDecoderOptions};
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::{MetadataOptions, StandardTag};

/// MP3 bitrates offered, in kbps
pub const BITRATES: [u16; 4] = [128, 192, 256, 320];
pub const DEFAULT_BITRATE: u16 = 192;

/// Whether the file is one this module converts, judged by its extension
pub fn is_convertible(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else { return false };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "flac" | "m4a" | "m4b" | "aac" | "ogg" | "oga" | "aif" | "aiff" | "aifc" | "mp2"
    )
}

/// A bitrate from the page, or the default if it isn't one of [`BITRATES`]
pub fn checked_bitrate(kbps: Option<u16>) -> u16 {
    kbps.filter(|k| BITRATES.contains(k)).unwrap_or(DEFAULT_BITRATE)
}

/// About how big the MP3 of a song this long will be
pub fn estimated_mp3_size(length_secs: f64, kbps: u16) -> u64 {
    (length_secs.max(0.0) * f64::from(kbps) * 1000.0 / 8.0) as u64
}

/// What reading a song's header tells: its tags and length (None if the file doesn't say)
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SourceInfo {
    pub tags: Tags,
    pub length_secs: Option<f64>,
}

fn open(path: &Path) -> Result<Box<dyn FormatReader>, String> {
    let file = std::fs::File::open(path).map_err(|e| format!("couldn't read it: {}", e))?;
    let mss = MediaSourceStream::new(Box::new(file), MediaSourceStreamOptions::default());
    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }
    symphonia::default::get_probe()
        .probe(&hint, mss, FormatOptions::default(), MetadataOptions::default())
        .map_err(|e| format!("it couldn't be read as audio ({})", e))
}

/// The first audio track: its ID, codec parameters and length in seconds
fn audio_track(format: &dyn FormatReader) -> Result<(u32, AudioCodecParameters, Option<f64>), String> {
    let track = format.default_track(TrackType::Audio).ok_or("it has no audio")?;
    let params = track.codec_params.as_ref().and_then(|p| p.audio()).ok_or("it has no audio")?.clone();
    let length = match (track.num_frames, track.time_base, params.sample_rate) {
        (Some(n), Some(tb), _) => Some(n as f64 * f64::from(tb.numer.get()) / f64::from(tb.denom.get())),
        (Some(n), None, Some(rate)) if rate > 0 => Some(n as f64 / f64::from(rate)),
        _ => None,
    };
    Ok((track.id, params, length))
}

/// Tags and length from the file's header, without decoding it
pub fn probe(path: &Path) -> Result<SourceInfo, String> {
    let mut format = open(path)?;
    let (_, _, length_secs) = audio_track(format.as_ref())?;
    let mut tags = Tags::default();
    let mut metadata = format.metadata();
    // Later revisions (e.g. tags at the end of the file) fill in or replace earlier ones
    loop {
        if let Some(rev) = metadata.current() {
            let all = rev.media.tags.iter().chain(rev.per_track.iter().flat_map(|t| t.metadata.tags.iter()));
            for tag in all {
                apply_tag(&mut tags, tag.std.as_ref());
            }
        }
        if metadata.pop().is_none() {
            break;
        }
    }
    Ok(SourceInfo { tags, length_secs })
}

fn apply_tag(tags: &mut Tags, tag: Option<&StandardTag>) {
    let text = |s: &str| Some(s.trim().trim_end_matches('\0').trim().to_string()).filter(|s| !s.is_empty());
    let year = |s: &str| s.trim().get(..4).and_then(|y| y.parse::<u16>().ok());
    match tag {
        Some(StandardTag::TrackTitle(s)) => tags.title = text(s).or(tags.title.take()),
        Some(StandardTag::Artist(s)) => tags.artist = text(s).or(tags.artist.take()),
        Some(StandardTag::AlbumArtist(s)) if tags.artist.is_none() => tags.artist = text(s),
        Some(StandardTag::Album(s)) => tags.album = text(s).or(tags.album.take()),
        Some(StandardTag::Genre(s)) => tags.genre = text(s).or(tags.genre.take()),
        Some(StandardTag::TrackNumber(n)) => tags.track_nr = u16::try_from(*n).unwrap_or(0),
        Some(StandardTag::ReleaseYear(y) | StandardTag::RecordingYear(y)) if tags.year == 0 => tags.year = *y,
        Some(StandardTag::ReleaseDate(s) | StandardTag::RecordingDate(s)) if tags.year == 0 => {
            tags.year = year(s).unwrap_or(0)
        }
        _ => {}
    }
}

fn lame_bitrate(kbps: u16) -> Bitrate {
    match kbps {
        128 => Bitrate::Kbps128,
        256 => Bitrate::Kbps256,
        320 => Bitrate::Kbps320,
        _ => Bitrate::Kbps192,
    }
}

/// Fold more than two channels (e.g. 5.1) down to stereo by mixing them all into both sides,
/// so no channel (such as a centre channel with the vocals) is lost
fn to_stereo(interleaved: &[f32], channels: usize) -> Vec<f32> {
    let gain = 1.0 / channels as f32;
    interleaved
        .chunks_exact(channels)
        .flat_map(|frame| {
            let mixed = frame.iter().sum::<f32>() * gain;
            [mixed, mixed]
        })
        .collect()
}

/// Convert the song at `src` to an MP3 at `dest` at `kbps`, calling `progress` with the percent
/// done. The MP3 has no tags: the player is told a song's details separately.
pub fn to_mp3(src: &Path, dest: &Path, kbps: u16, mut progress: impl FnMut(u8)) -> Result<(), String> {
    let mut format = open(src)?;
    let (track_id, params, length) = audio_track(format.as_ref())?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&params, &AudioDecoderOptions::default())
        .map_err(|e| format!("its audio can't be converted ({})", e))?;

    let mut out = std::io::BufWriter::new(
        std::fs::File::create(dest).map_err(|e| format!("couldn't create a temporary file: {}", e))?,
    );
    let mut encoder = None;
    let mut mp3 = Vec::new();
    let mut pcm: Vec<f32> = Vec::new();
    let mut decoded_secs = 0.0;
    let mut last_pct = 255u8;
    let encode_err = |e: mp3lame_encoder::EncodeError| format!("the MP3 encoder failed ({})", e);

    while let Some(packet) = format.next_packet().map_err(|e| format!("it couldn't be read to the end ({})", e))? {
        if packet.track_id != track_id {
            continue;
        }
        let buf = match decoder.decode(&packet) {
            Ok(buf) => buf,
            // A damaged frame: skip it, as players do
            Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
            Err(e) => return Err(format!("its audio can't be converted ({})", e)),
        };
        if buf.frames() == 0 {
            continue;
        }
        let rate = buf.spec().rate();
        let channels = buf.spec().channels().count();
        if encoder.is_none() {
            // The first decoded audio says what the song really is
            let mut builder = Builder::new().ok_or("the MP3 encoder couldn't start")?;
            let build_err = |e: mp3lame_encoder::BuildError| format!("the MP3 encoder couldn't start ({})", e);
            builder.set_num_channels(if channels == 1 { 1 } else { 2 }).map_err(build_err)?;
            builder.set_sample_rate(rate).map_err(build_err)?;
            // MP3 at these bitrates is 32, 44.1 or 48 kHz; others (e.g. 96 kHz) are resampled
            let out_rate = if matches!(rate, 32_000 | 44_100 | 48_000) { None } else { NonZeroU32::new(44_100) };
            builder.set_output_sample_rate(out_rate).map_err(build_err)?;
            builder.set_brate(lame_bitrate(kbps)).map_err(build_err)?;
            builder.set_quality(Quality::VeryNice).map_err(build_err)?;
            // An Info frame would need writing back over the start of the file once done
            builder.set_to_write_vbr_tag(false).map_err(build_err)?;
            encoder = Some(builder.build().map_err(build_err)?);
        }
        let enc = encoder.as_mut().unwrap();

        buf.copy_to_vec_interleaved::<f32>(&mut pcm);
        mp3.clear();
        mp3.reserve(buf.frames() * 5 / 4 + 7200);
        match channels {
            1 => enc.encode_to_vec(MonoPcm(&pcm), &mut mp3),
            2 => enc.encode_to_vec(InterleavedPcm(&pcm), &mut mp3),
            n => enc.encode_to_vec(InterleavedPcm(&to_stereo(&pcm, n)), &mut mp3),
        }
        .map_err(encode_err)?;
        out.write_all(&mp3).map_err(|e| format!("couldn't write the MP3: {}", e))?;

        decoded_secs += buf.frames() as f64 / f64::from(rate.max(1));
        if let Some(total) = length.filter(|t| *t > 0.0) {
            let pct = ((decoded_secs / total) * 100.0).clamp(0.0, 100.0) as u8;
            if pct != last_pct {
                last_pct = pct;
                progress(pct);
            }
        }
    }

    let mut enc = encoder.ok_or("it has no audio to convert")?;
    mp3.clear();
    mp3.reserve(7200);
    enc.flush_to_vec::<FlushNoGap>(&mut mp3).map_err(encode_err)?;
    out.write_all(&mp3).map_err(|e| format!("couldn't write the MP3: {}", e))?;
    out.flush().map_err(|e| format!("couldn't write the MP3: {}", e))?;
    progress(100);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_what_it_converts() {
        for name in ["a.flac", "b.M4A", "c.ogg", "d.aiff", "e.mp2", "f.aac"] {
            assert!(is_convertible(Path::new(name)), "{}", name);
        }
        for name in ["a.mp3", "b.wma", "c.opus", "d.ape", "e.m4p", "f"] {
            assert!(!is_convertible(Path::new(name)), "{}", name);
        }
    }

    #[test]
    fn bitrates_and_sizes() {
        assert_eq!(checked_bitrate(Some(320)), 320);
        assert_eq!(checked_bitrate(Some(200)), DEFAULT_BITRATE);
        assert_eq!(checked_bitrate(None), DEFAULT_BITRATE);
        // 60 s at 192 kbps: 1.44 MB
        assert_eq!(estimated_mp3_size(60.0, 192), 1_440_000);
    }

    #[test]
    fn folds_surround_to_stereo() {
        // Two frames of 3 channels
        let mixed = to_stereo(&[0.3, 0.3, 0.3, 0.0, 0.6, 0.0], 3);
        let expected = [0.3, 0.3, 0.2, 0.2];
        assert_eq!(mixed.len(), expected.len());
        assert!(mixed.iter().zip(expected).all(|(a, b)| (a - b).abs() < 1e-6), "{:?}", mixed);
    }
}
