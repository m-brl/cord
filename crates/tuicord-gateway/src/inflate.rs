//! Transport decompression (`compress=zlib-stream`).
//!
//! The whole connection is one zlib stream; each message ends with a sync flush
//! (`00 00 ff ff`). A frame may hold part of a message, so input is buffered until
//! the suffix is seen.

use flate2::{Decompress, FlushDecompress, Status};

use crate::GatewayError;

const ZLIB_SUFFIX: [u8; 4] = [0x00, 0x00, 0xff, 0xff];

/// Turns binary frames into complete JSON messages.
pub trait Decompressor: Send {
    /// Feeds a frame. Returns a message once one is complete.
    fn push(&mut self, frame: &[u8]) -> Result<Option<String>, GatewayError>;
}

/// zlib-stream decompressor with a context shared across the connection.
#[derive(Debug)]
pub struct ZlibStream {
    inflater: Decompress,
    buffer: Vec<u8>,
}

impl Default for ZlibStream {
    fn default() -> Self {
        Self {
            inflater: Decompress::new(true),
            buffer: Vec::new(),
        }
    }
}

impl ZlibStream {
    pub fn new() -> Self {
        Self::default()
    }
}

impl Decompressor for ZlibStream {
    fn push(&mut self, frame: &[u8]) -> Result<Option<String>, GatewayError> {
        self.buffer.extend_from_slice(frame);
        if !self.buffer.ends_with(&ZLIB_SUFFIX) {
            return Ok(None);
        }

        let input = std::mem::take(&mut self.buffer);
        let mut output = Vec::with_capacity(input.len() * 4 + 1024);
        let mut offset = 0;
        loop {
            let (in_before, out_before) = (self.inflater.total_in(), self.inflater.total_out());
            let status = self
                .inflater
                .decompress_vec(&input[offset..], &mut output, FlushDecompress::Sync)
                .map_err(|e| GatewayError::Inflate(e.to_string()))?;
            let consumed = (self.inflater.total_in() - in_before) as usize;
            let produced = self.inflater.total_out() - out_before;
            offset += consumed;

            let output_full = output.len() == output.capacity();
            if status == Status::StreamEnd || (offset == input.len() && !output_full) {
                break;
            }
            if output_full {
                output.reserve(output.capacity());
            } else if consumed == 0 && produced == 0 {
                return Err(GatewayError::Inflate(
                    "decompressor made no progress".into(),
                ));
            }
        }

        String::from_utf8(output)
            .map(Some)
            .map_err(|e| GatewayError::Inflate(e.to_string()))
    }
}

/// Passthrough for connections without transport compression.
#[derive(Debug, Default)]
pub struct NoCompression;

impl Decompressor for NoCompression {
    fn push(&mut self, frame: &[u8]) -> Result<Option<String>, GatewayError> {
        String::from_utf8(frame.to_vec())
            .map(Some)
            .map_err(|e| GatewayError::Inflate(e.to_string()))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use flate2::{Compress, Compression, FlushCompress};

    use super::*;

    /// Server-side encoder, as Discord does it: one stream, sync flush per message.
    pub(crate) struct ZlibStreamEncoder(Compress);

    impl ZlibStreamEncoder {
        pub(crate) fn new() -> Self {
            Self(Compress::new(Compression::default(), true))
        }

        pub(crate) fn encode(&mut self, message: &str) -> Vec<u8> {
            let mut out = Vec::with_capacity(message.len() + 64);
            let mut input = message.as_bytes();
            loop {
                let before = self.0.total_in();
                self.0
                    .compress_vec(input, &mut out, FlushCompress::Sync)
                    .unwrap();
                input = &input[(self.0.total_in() - before) as usize..];
                if input.is_empty() && out.ends_with(&ZLIB_SUFFIX) {
                    return out;
                }
                out.reserve(out.capacity().max(64));
            }
        }
    }

    #[test]
    fn decodes_consecutive_messages_with_shared_context() {
        let mut enc = ZlibStreamEncoder::new();
        let mut dec = ZlibStream::new();
        for msg in [r#"{"op":10}"#, r#"{"op":11}"#, r#"{"op":0,"t":"X"}"#] {
            assert_eq!(dec.push(&enc.encode(msg)).unwrap().as_deref(), Some(msg));
        }
    }

    #[test]
    fn buffers_split_frames() {
        let mut enc = ZlibStreamEncoder::new();
        let mut dec = ZlibStream::new();
        let bytes = enc.encode(r#"{"op":10,"d":{"heartbeat_interval":41250}}"#);
        let (a, b) = bytes.split_at(bytes.len() / 2);
        assert_eq!(dec.push(a).unwrap(), None);
        assert!(dec.push(b).unwrap().unwrap().contains("41250"));
    }

    #[test]
    fn handles_large_messages() {
        let mut enc = ZlibStreamEncoder::new();
        let mut dec = ZlibStream::new();
        let big = format!(r#"{{"d":"{}"}}"#, "abcdefgh".repeat(100_000));
        assert_eq!(dec.push(&enc.encode(&big)).unwrap().unwrap(), big);
    }
}
