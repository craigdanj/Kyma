//! A small AIFF / uncompressed AIFF-C reader (the Iowa samples are AIFF).

use ichos::io::AudioData;

fn be_u16(b: &[u8]) -> u16 {
    u16::from_be_bytes([b[0], b[1]])
}

fn be_u32(b: &[u8]) -> u32 {
    u32::from_be_bytes([b[0], b[1], b[2], b[3]])
}

/// 80-bit IEEE extended float, as AIFF stores the sample rate.
fn extended(b: &[u8]) -> f64 {
    let exp = (be_u16(&b[0..2]) & 0x7FFF) as i32;
    let sign = if b[0] & 0x80 != 0 { -1.0 } else { 1.0 };
    let mantissa = u64::from_be_bytes([b[2], b[3], b[4], b[5], b[6], b[7], b[8], b[9]]);
    if exp == 0 && mantissa == 0 {
        return 0.0;
    }
    sign * mantissa as f64 * 2f64.powi(exp - 16383 - 63)
}

pub fn read(bytes: &[u8]) -> Result<AudioData, String> {
    if bytes.len() < 12 || &bytes[0..4] != b"FORM" {
        return Err("not an AIFF file".into());
    }
    let aifc = match &bytes[8..12] {
        b"AIFF" => false,
        b"AIFC" => true,
        _ => return Err("not an AIFF file".into()),
    };
    let mut comm: Option<(usize, usize, usize, f64)> = None;
    let mut ssnd: Option<&[u8]> = None;
    let mut at = 12;
    while at + 8 <= bytes.len() {
        let id = &bytes[at..at + 4];
        let size = be_u32(&bytes[at + 4..at + 8]) as usize;
        let body = &bytes[at + 8..(at + 8 + size).min(bytes.len())];
        match id {
            b"COMM" if body.len() >= 18 => {
                if aifc && body.len() >= 22 && &body[18..22] != b"NONE" && &body[18..22] != b"twos"
                {
                    return Err("compressed AIFF-C isn't supported".into());
                }
                comm = Some((
                    be_u16(&body[0..2]) as usize,
                    be_u32(&body[2..6]) as usize,
                    be_u16(&body[6..8]) as usize,
                    extended(&body[8..18]),
                ));
            }
            b"SSND" if body.len() >= 8 => {
                let offset = be_u32(&body[0..4]) as usize;
                ssnd = Some(&body[(8 + offset).min(body.len())..]);
            }
            _ => {}
        }
        at += 8 + size + (size & 1);
    }
    let (channels, frames, bits, rate) = comm.ok_or("AIFF without COMM chunk")?;
    let data = ssnd.ok_or("AIFF without SSND chunk")?;
    if channels == 0 || !(8..=32).contains(&bits) {
        return Err(format!(
            "unsupported AIFF: {channels} channels, {bits} bits"
        ));
    }
    let width = bits.div_ceil(8);
    let frames = frames.min(data.len() / (width * channels));
    let scale = 1.0 / (1u64 << (width * 8 - 1)) as f32;
    let mut out = vec![Vec::with_capacity(frames); channels];
    for f in 0..frames {
        for (c, ch) in out.iter_mut().enumerate() {
            let p = (f * channels + c) * width;
            let s = &data[p..p + width];
            // big-endian two's complement, sign-extended from the top byte
            let mut v: i32 = (s[0] as i8) as i32;
            for &b in &s[1..] {
                v = (v << 8) | b as i32;
            }
            ch.push(v as f32 * scale);
        }
    }
    Ok(AudioData {
        sample_rate: rate.round() as u32,
        channels: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_16_bit_stereo() {
        let mut f = b"FORM\0\0\0\0AIFF".to_vec();
        f.extend_from_slice(b"COMM\0\0\0\x12");
        f.extend_from_slice(&[0, 2, 0, 0, 0, 2, 0, 16]);
        // 44100 as 80-bit extended
        f.extend_from_slice(&[0x40, 0x0E, 0xAC, 0x44, 0, 0, 0, 0, 0, 0]);
        f.extend_from_slice(b"SSND\0\0\0\x10\0\0\0\0\0\0\0\0");
        f.extend_from_slice(&[0x40, 0x00, 0xC0, 0x00, 0x00, 0x01, 0xFF, 0xFF]);
        let a = read(&f).unwrap();
        assert_eq!(a.sample_rate, 44_100);
        assert_eq!(a.channels[0], vec![0.5, 1.0 / 32768.0]);
        assert_eq!(a.channels[1], vec![-0.5, -1.0 / 32768.0]);
    }
}
