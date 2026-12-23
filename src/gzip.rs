//! Gzip for whole responses and for live streams, where each frame is flushed on its own.

use std::io::{self, Write};

use flate2::Compression;
use flate2::write::GzEncoder;
use tiny_http::Request;

/// Below this, the gzip header and an extra response header cost about what they save.
const MIN_BYTES: usize = 512;

fn names_gzip(accept: &str) -> bool {
    accept.split(',').any(|item| {
        let mut parts = item.split(';').map(str::trim);
        let named = parts.next().is_some_and(|coding| coding.eq_ignore_ascii_case("gzip"));
        let refused = parts.any(|p| p.strip_prefix("q=").and_then(|q| q.parse::<f32>().ok()) == Some(0.0));
        named && !refused
    })
}

pub fn accepted(req: &Request) -> bool {
    req.headers()
        .iter()
        .any(|h| h.field.equiv("Accept-Encoding") && names_gzip(h.value.as_str()))
}

/// The gzipped bytes, or nothing when compressing is not worth it.
pub fn whole(bytes: &[u8]) -> Option<Vec<u8>> {
    if bytes.len() < MIN_BYTES {
        return None;
    }
    let mut encoder = GzEncoder::new(Vec::with_capacity(bytes.len() / 3), Compression::default());
    encoder.write_all(bytes).ok()?;
    encoder.finish().ok().filter(|packed| packed.len() < bytes.len())
}

/// One gzip stream across many frames. Successive screens are nearly the same, so a frame
/// costs little more than what changed since the last one.
pub struct Stream(GzEncoder<Vec<u8>>);

impl Stream {
    pub fn new() -> Self {
        Self(GzEncoder::new(Vec::new(), Compression::default()))
    }

    /// Everything the browser needs to show `frame` now, without waiting for the next one.
    pub fn frame(&mut self, frame: &[u8]) -> io::Result<Vec<u8>> {
        self.0.write_all(frame)?;
        self.0.flush()?;
        Ok(std::mem::take(self.0.get_mut()))
    }

    pub fn finish(&mut self) -> io::Result<Vec<u8>> {
        self.0.try_finish()?;
        Ok(std::mem::take(self.0.get_mut()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn negotiates_gzip() {
        assert!(names_gzip("gzip, deflate, br, zstd"));
        assert!(names_gzip("br;q=1.0, GZIP;q=0.5"));
        assert!(!names_gzip("br, deflate"));
        assert!(!names_gzip("gzip;q=0, br"));
        assert!(!names_gzip(""));
    }

    #[test]
    fn whole_body_round_trips_and_skips_small_ones() {
        let body = "status working ".repeat(200);
        let packed = whole(body.as_bytes()).unwrap();
        let mut back = String::new();
        flate2::read::GzDecoder::new(&packed[..])
            .read_to_string(&mut back)
            .unwrap();
        assert_eq!(back, body);
        assert!(whole(b"{\"ok\":true}").is_none());
    }

    #[test]
    fn each_frame_is_readable_at_once_and_repeats_are_small() {
        let screen: String = (0..400).map(|i| format!("{} ", i * 7919 % 1000)).collect();
        let mut stream = Stream::new();
        let mut decoder = flate2::write::GzDecoder::new(Vec::new());
        let first = stream.frame(screen.as_bytes()).unwrap();
        decoder.write_all(&first).unwrap();
        decoder.flush().unwrap();
        assert_eq!(decoder.get_ref(), screen.as_bytes());
        let again = stream.frame(screen.as_bytes()).unwrap();
        assert!(again.len() * 10 < first.len(), "{} vs {}", again.len(), first.len());
        decoder.write_all(&again).unwrap();
        decoder.write_all(&stream.finish().unwrap()).unwrap();
        assert_eq!(decoder.finish().unwrap().len(), screen.len() * 2);
    }
}
