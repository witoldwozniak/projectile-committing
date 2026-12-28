//! Recordings in WAV, the format that Hex and llama.cpp read.

/// One channel with 16 bits.
pub fn wav(sound: &[f32], rate: usize) -> Vec<u8> {
    let bytes = sound.len() as u32 * 2;
    let mut out = Vec::with_capacity(44 + sound.len() * 2);
    out.extend(b"RIFF");
    out.extend((36 + bytes).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16_u32.to_le_bytes());
    out.extend(1_u16.to_le_bytes());
    out.extend(1_u16.to_le_bytes());
    out.extend((rate as u32).to_le_bytes());
    out.extend((rate as u32 * 2).to_le_bytes());
    out.extend(2_u16.to_le_bytes());
    out.extend(16_u16.to_le_bytes());
    out.extend(b"data");
    out.extend(bytes.to_le_bytes());
    out.extend(sound.iter().flat_map(|sample| ((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    out
}

/// The samples and the rate of a recording that [`wav`] could have made.
pub fn read(wav: &[u8]) -> Result<(Vec<f32>, usize), String> {
    let number =
        |at: usize| wav.get(at..at + 4).map(|four| u32::from_le_bytes(four.try_into().expect("they are four")));
    if wav.get(..4) != Some(b"RIFF") || wav.get(20..24) != Some(&[1, 0, 1, 0]) || wav.get(34..36) != Some(&[16, 0]) {
        return Err("This isn't a recording with one channel and 16 bits".into());
    }
    let rate = number(24).ok_or("The recording is too short")? as usize;
    let mut at = 12;
    while let (Some(name), Some(length)) = (wav.get(at..at + 4), number(at + 4)) {
        if name == b"data" {
            let data = &wav[at + 8..wav.len().min(at + 8 + length as usize)];
            let sound = data.chunks_exact(2).map(|two| f32::from(i16::from_le_bytes([two[0], two[1]])) / 32768.0);
            return Ok((sound.collect(), rate));
        }
        at += 8 + length as usize;
    }
    Err("The recording has no sound".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_comes_back() {
        let sound = [0.0, 0.5, -0.5, 1.0, -1.0];
        let (back, rate) = read(&wav(&sound, 16_000)).unwrap();
        assert_eq!(rate, 16_000);
        assert!(back.len() == 5 && back.iter().zip(sound).all(|(a, b)| (a - b).abs() < 0.001), "{back:?}");
        assert!(read(b"RIFF").is_err());
    }
}
