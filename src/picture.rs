//! The generated test picture, and reading and comparing rendered pictures.

use crate::Result;
use std::path::Path;

pub const WIDTH: usize = 320;
pub const HEIGHT: usize = 180;

/// RGB, rows from the bottom up, 0 to 1 for black to white.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub width: usize,
    pub height: usize,
    pub rgb: Vec<f32>,
}

/// One frame of the test footage as an 8-bit PPM: a gradient, color bars, a
/// fine checkerboard and a disc that moves 8 pixels per frame, with a little
/// noise as in any camera picture. The same frame number always gives the same
/// bytes. `variant` 1 is a second shot, for transitions.
pub fn footage(frame: u32, variant: u32) -> Vec<u8> {
    let mut out = format!("P6\n{WIDTH} {HEIGHT}\n255\n").into_bytes();
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let (mut r, mut g, mut b) = (
                30 + x * 170 / WIDTH,
                30 + y * 170 / HEIGHT,
                if variant == 0 { 110 } else { 40 },
            );
            if variant == 1 {
                (r, g) = (g, 220 - r);
            }
            if y >= HEIGHT * 3 / 4 {
                let bar = x * 6 / WIDTH + 1;
                (r, g, b) = (
                    if bar & 1 != 0 { 210 } else { 35 },
                    if bar & 2 != 0 { 210 } else { 35 },
                    if bar & 4 != 0 { 210 } else { 35 },
                );
            } else if x < 64 && y < 48 {
                let v = if (x / 2 + y / 2) % 2 == 0 { 200 } else { 50 };
                (r, g, b) = (v, v, v);
            }
            let cx = 90 + 8 * frame as i64;
            let (dx, dy) = (x as i64 - cx, y as i64 - 80);
            if dx * dx + dy * dy < 28 * 28 {
                (r, g, b) = (225, 180, 60);
            }
            for (c, v) in [r, g, b].into_iter().enumerate() {
                let seed = ((y * WIDTH + x) * 3 + c) as u64 | (frame as u64) << 32;
                let noise = scramble(seed ^ (variant as u64) << 48) % 13;
                out.push((v as u64 + noise - 6) as u8);
            }
        }
    }
    out
}

/// SplitMix64's finalizer: a repeatable stand-in for random numbers.
fn scramble(seed: u64) -> u64 {
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

impl Picture {
    /// Reads a picture a sandboxed process wrote. Links are refused, so a
    /// plug-in cannot make the bench read some other file.
    pub fn read(path: &Path) -> Result<Picture> {
        let info = std::fs::symlink_metadata(path)?;
        if !info.is_file() || info.len() > 64 << 20 {
            return Err(format!("{} is not a picture file", path.display()).into());
        }
        Picture::parse(&std::fs::read(path)?)
    }

    /// Parses a binary PPM (P6, 8-bit) or a little-endian color PFM.
    pub fn parse(bytes: &[u8]) -> Result<Picture> {
        let mut pos = 0;
        let mut token = || -> Result<&str> {
            let start = pos
                + bytes[pos..]
                    .iter()
                    .position(|b| !b.is_ascii_whitespace())
                    .ok_or("picture header is cut short")?;
            let len = bytes[start..]
                .iter()
                .position(u8::is_ascii_whitespace)
                .ok_or("picture header is cut short")?;
            pos = start + len + 1;
            Ok(std::str::from_utf8(&bytes[start..start + len])?)
        };
        let magic = token()?;
        let (width, height): (usize, usize) = (token()?.parse()?, token()?.parse()?);
        let scale: f32 = token()?.parse()?;
        let samples = width
            .checked_mul(height)
            .and_then(|n| n.checked_mul(3))
            .filter(|&n| n > 0 && n < 1 << 28)
            .ok_or("picture has a bad size")?;
        let data = &bytes[pos..];
        let rgb: Vec<f32> = match magic {
            "P6" if scale == 255.0 && data.len() == samples => data
                .chunks_exact(width * 3)
                .rev() // PPM is stored from the top down
                .flatten()
                .map(|&v| f32::from(v) / 255.0)
                .collect(),
            "PF" if scale < 0.0 && data.len() == samples * 4 => data
                .chunks_exact(4)
                .map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]))
                .collect(),
            _ => return Err("picture is cut short or in an unknown format".into()),
        };
        Ok(Picture { width, height, rgb })
    }

    pub fn non_finite(&self) -> usize {
        self.rgb.iter().filter(|v| !v.is_finite()).count()
    }

    pub fn is_black(&self) -> bool {
        self.rgb.iter().all(|&v| v == 0.0)
    }

    /// The largest difference between two pictures, or None if their sizes
    /// differ. A value that is not a number on one side only counts as infinite.
    pub fn difference(&self, other: &Picture) -> Option<f32> {
        if (self.width, self.height) != (other.width, other.height) {
            return None;
        }
        let one = |(a, b): (&f32, &f32)| {
            if a.to_bits() == b.to_bits() || (a.is_nan() && b.is_nan()) {
                0.0
            } else if (a - b).is_nan() {
                f32::INFINITY
            } else {
                (a - b).abs()
            }
        };
        Some(self.rgb.iter().zip(&other.rgb).map(one).fold(0.0, f32::max))
    }

    /// Whether a viewer could see any difference: more than half an 8-bit step.
    pub fn differs_from(&self, other: &Picture) -> bool {
        self.difference(other).is_none_or(|d| d > 0.5 / 255.0)
    }

    /// The picture as an 8-bit file would hold it.
    pub fn to_8bit(&self) -> Picture {
        let rgb = self
            .rgb
            .iter()
            .map(|v| (v.clamp(0.0, 1.0) * 255.0).round() / 255.0);
        Picture {
            rgb: rgb.collect(),
            ..*self
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ppm_and_pfm_agree_on_which_way_is_up() {
        // Red above blue, in both formats.
        let ppm = Picture::parse(b"P6\n1 2\n255\n\xff\x00\x00\x00\x00\xff").unwrap();
        let mut pfm = b"PF\n1 2\n-1.0\n".to_vec();
        for v in [0f32, 0., 1., 1., 0., 0.] {
            pfm.extend(v.to_le_bytes());
        }
        assert_eq!(ppm, Picture::parse(&pfm).unwrap());
    }

    #[test]
    fn hostile_pictures_are_errors() {
        for bytes in [
            &b""[..],
            b"P6",
            b"P6\n4 4\n255\nabc",
            b"PF\n99999999999 99999999999\n-1.0\n",
            b"PF\n4294967296 4294967296\n-1.0\n",
        ] {
            assert!(Picture::parse(bytes).is_err());
        }
    }

    #[test]
    fn footage_moves_and_stays_away_from_wraparound() {
        let a = Picture::parse(&footage(0, 0)).unwrap();
        let b = Picture::parse(&footage(1, 0)).unwrap();
        assert!(a.differs_from(&b));
        assert!(a.rgb.iter().all(|&v| v > 0.0 && v < 1.0));
    }
}
