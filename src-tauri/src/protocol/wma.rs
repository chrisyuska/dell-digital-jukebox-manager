//! WMA support. The page's audio engine (WebView2) can't decode WMA, so WMA songs are
//! converted to WAV with Windows' own decoder (Media Foundation) before they play.

use std::path::Path;

/// Only Windows has a WMA decoder the app can use
pub const CAN_DECODE: bool = cfg!(windows);
pub const CANT_DECODE_HERE: &str = "WMA songs can only be played on the computer in the Windows version of the app.";

/// First object of every ASF (WMA/WMV) file: 75B22630-668E-11CF-A6D9-00AA0062CE6C
const ASF_HEADER_OBJECT: [u8; 16] = [
    0x30, 0x26, 0xB2, 0x75, 0x8E, 0x66, 0xCF, 0x11, 0xA6, 0xD9, 0x00, 0xAA, 0x00, 0x62, 0xCE, 0x6C,
];
/// Content Encryption Object (WMDRM v1): 2211B3FB-BD23-11D2-B4B7-00A0C955FC6E
const ASF_CONTENT_ENCRYPTION: [u8; 16] = [
    0xFB, 0xB3, 0x11, 0x22, 0x23, 0xBD, 0xD2, 0x11, 0xB4, 0xB7, 0x00, 0xA0, 0xC9, 0x55, 0xFC, 0x6E,
];
/// Extended Content Encryption Object (WMDRM 7 and later): 298AE614-2622-4C17-B935-DAE07EE9289C
const ASF_EXTENDED_CONTENT_ENCRYPTION: [u8; 16] = [
    0x14, 0xE6, 0x8A, 0x29, 0x22, 0x26, 0x17, 0x4C, 0xB9, 0x35, 0xDA, 0xE0, 0x7E, 0xE9, 0x28, 0x9C,
];

/// Whether a WMA file is copy-protected (DRM), judged by its ASF header.
/// Songs bought from the stores of the time were; their license servers are long gone,
/// so nothing outside the player can decode them now.
pub fn is_drm_protected(data: &[u8]) -> bool {
    if data.len() < 30 || data[..16] != ASF_HEADER_OBJECT {
        return false;
    }
    let header_len = u64::from_le_bytes(data[16..24].try_into().unwrap());
    let header = &data[..(header_len.min(data.len() as u64) as usize)];
    header
        .windows(16)
        .any(|w| w == ASF_CONTENT_ENCRYPTION || w == ASF_EXTENDED_CONTENT_ENCRYPTION)
}

/// Whether the file at `path` is a copy-protected WMA (reads only the start of the file)
pub fn file_is_drm_protected(path: &Path) -> bool {
    use std::io::Read;
    let mut start = Vec::with_capacity(256 * 1024);
    std::fs::File::open(path)
        .and_then(|f| f.take(256 * 1024).read_to_end(&mut start))
        .map(|_| is_drm_protected(&start))
        .unwrap_or(false)
}

/// A WAV file holding the given PCM samples
pub fn wav_bytes(channels: u16, sample_rate: u32, bits_per_sample: u16, pcm: &[u8]) -> Vec<u8> {
    let block_align = channels * bits_per_sample.div_ceil(8);
    let byte_rate = sample_rate * block_align as u32;
    let data_len = pcm.len() as u32;
    let mut out = Vec::with_capacity(44 + pcm.len());
    out.extend_from_slice(b"RIFF");
    out.extend_from_slice(&(36 + data_len).to_le_bytes());
    out.extend_from_slice(b"WAVEfmt ");
    out.extend_from_slice(&16u32.to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // PCM
    out.extend_from_slice(&channels.to_le_bytes());
    out.extend_from_slice(&sample_rate.to_le_bytes());
    out.extend_from_slice(&byte_rate.to_le_bytes());
    out.extend_from_slice(&block_align.to_le_bytes());
    out.extend_from_slice(&bits_per_sample.to_le_bytes());
    out.extend_from_slice(b"data");
    out.extend_from_slice(&data_len.to_le_bytes());
    out.extend_from_slice(pcm);
    out
}

#[cfg(not(windows))]
pub fn decode_to_wav(_path: &Path) -> Result<Vec<u8>, String> {
    Err(CANT_DECODE_HERE.to_string())
}

/// Decode a WMA file to WAV with Media Foundation
#[cfg(windows)]
pub fn decode_to_wav(path: &Path) -> Result<Vec<u8>, String> {
    use windows::core::HSTRING;
    use windows::Win32::Media::MediaFoundation::*;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe { CoUninitialize() };
            }
        }
    }
    struct MfGuard;
    impl Drop for MfGuard {
        fn drop(&mut self) {
            unsafe {
                let _ = MFShutdown();
            }
        }
    }

    let fail = |what: &str, e: windows::core::Error| format!("Windows couldn't decode this WMA file ({}: {})", what, e.message());

    unsafe {
        // S_OK and S_FALSE both need a matching CoUninitialize; a thread already set up
        // for another COM mode returns an error and is used as it is
        let _com = ComGuard(CoInitializeEx(None, COINIT_MULTITHREADED).is_ok());
        MFStartup(MF_VERSION, MFSTARTUP_NOSOCKET).map_err(|e| {
            format!(
                "Windows' media components aren't available ({}). On \"N\" editions of Windows, install the Media Feature Pack.",
                e.message()
            )
        })?;
        let _mf = MfGuard;

        let reader = MFCreateSourceReaderFromURL(&HSTRING::from(path), None).map_err(|e| fail("open", e))?;
        let audio = MF_SOURCE_READER_FIRST_AUDIO_STREAM.0 as u32;
        let _ = reader.SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS.0 as u32, false);
        reader.SetStreamSelection(audio, true).map_err(|e| fail("select audio", e))?;

        // Ask for 16-bit PCM; if the decoder can't give that, take its own PCM bit depth
        let wanted = MFCreateMediaType().map_err(|e| fail("media type", e))?;
        wanted.SetGUID(&MF_MT_MAJOR_TYPE, &MFMediaType_Audio).map_err(|e| fail("media type", e))?;
        wanted.SetGUID(&MF_MT_SUBTYPE, &MFAudioFormat_PCM).map_err(|e| fail("media type", e))?;
        wanted.SetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE, 16).map_err(|e| fail("media type", e))?;
        if reader.SetCurrentMediaType(audio, None, &wanted).is_err() {
            wanted.DeleteItem(&MF_MT_AUDIO_BITS_PER_SAMPLE).map_err(|e| fail("media type", e))?;
            reader.SetCurrentMediaType(audio, None, &wanted).map_err(|e| fail("convert to PCM", e))?;
        }

        let actual = reader.GetCurrentMediaType(audio).map_err(|e| fail("output format", e))?;
        let channels = actual.GetUINT32(&MF_MT_AUDIO_NUM_CHANNELS).map_err(|e| fail("channels", e))?;
        let rate = actual.GetUINT32(&MF_MT_AUDIO_SAMPLES_PER_SECOND).map_err(|e| fail("sample rate", e))?;
        let bits = actual.GetUINT32(&MF_MT_AUDIO_BITS_PER_SAMPLE).map_err(|e| fail("bit depth", e))?;

        let mut pcm: Vec<u8> = Vec::new();
        loop {
            let mut flags = 0u32;
            let mut sample: Option<IMFSample> = None;
            reader
                .ReadSample(audio, 0, None, Some(&mut flags), None, Some(&mut sample))
                .map_err(|e| fail("read", e))?;
            if flags & (MF_SOURCE_READERF_ERROR.0 as u32) != 0 {
                return Err("Windows couldn't decode this WMA file (read error).".to_string());
            }
            if let Some(sample) = sample {
                let buffer = sample.ConvertToContiguousBuffer().map_err(|e| fail("read", e))?;
                let mut data: *mut u8 = std::ptr::null_mut();
                let mut len = 0u32;
                buffer.Lock(&mut data, None, Some(&mut len)).map_err(|e| fail("read", e))?;
                if !data.is_null() && len > 0 {
                    pcm.extend_from_slice(std::slice::from_raw_parts(data, len as usize));
                }
                let _ = buffer.Unlock();
            }
            if flags & (MF_SOURCE_READERF_ENDOFSTREAM.0 as u32) != 0 {
                break;
            }
        }
        if pcm.is_empty() {
            return Err("Windows couldn't decode this WMA file (no audio in it).".to_string());
        }
        Ok(wav_bytes(channels as u16, rate, bits as u16, &pcm))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn asf_with(objects: &[&[u8]]) -> Vec<u8> {
        let body: Vec<u8> = objects.concat();
        let mut data = ASF_HEADER_OBJECT.to_vec();
        data.extend_from_slice(&((30 + body.len()) as u64).to_le_bytes());
        data.extend_from_slice(&[0u8; 6]);
        data.extend_from_slice(&body);
        data.extend_from_slice(&[0xAB; 64]); // audio data after the header
        data
    }

    #[test]
    fn drm_is_detected_from_the_asf_header() {
        assert!(!is_drm_protected(&asf_with(&[&[0u8; 40]])));
        assert!(is_drm_protected(&asf_with(&[&[0u8; 8], &ASF_CONTENT_ENCRYPTION, &[0u8; 8]])));
        assert!(is_drm_protected(&asf_with(&[&ASF_EXTENDED_CONTENT_ENCRYPTION, &[0u8; 8]])));
        // Not an ASF file at all
        assert!(!is_drm_protected(b"ID3\x03\x00 not a wma file at all, just padding"));
        // The marker only counts inside the header, not in the audio after it
        let mut data = asf_with(&[&[0u8; 40]]);
        data.extend_from_slice(&ASF_EXTENDED_CONTENT_ENCRYPTION);
        assert!(!is_drm_protected(&data));
    }

    #[test]
    fn wav_header_describes_the_samples() {
        let wav = wav_bytes(2, 44_100, 16, &[1, 2, 3, 4]);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(u32::from_le_bytes(wav[4..8].try_into().unwrap()), 40);
        assert_eq!(&wav[8..16], b"WAVEfmt ");
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 44_100);
        assert_eq!(u32::from_le_bytes(wav[28..32].try_into().unwrap()), 176_400);
        assert_eq!(u16::from_le_bytes(wav[32..34].try_into().unwrap()), 4);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(u32::from_le_bytes(wav[40..44].try_into().unwrap()), 4);
        assert_eq!(&wav[44..], &[1, 2, 3, 4]);
    }
}
