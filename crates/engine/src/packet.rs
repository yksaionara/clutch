//! Encoded packets and stream descriptions shared by the replay buffer and muxers.

use crate::av::CodecPar;
use std::sync::Arc;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamKind {
    Video,
    Audio,
}

/// Describes one output stream. Stream 0 is always video when present, stream 1 the mixed
/// audio track, streams 2.. the separate per-source stems.
#[derive(Clone)]
pub struct StreamDesc {
    pub kind: StreamKind,
    pub par: CodecPar,
    pub time_base: (i32, i32),
    pub title: String,
    pub default: bool,
}

pub type Streams = Arc<Vec<StreamDesc>>;

#[derive(Clone, Debug)]
pub struct Packet {
    pub stream: u8,
    pub key: bool,
    /// Which video encoder of the recording made this packet (see `recorder::EncoderPart`).
    pub part: u8,
    pub pts: i64,
    pub dts: i64,
    pub duration: i64,
    /// Presentation time in microseconds since the recorder's clock origin.
    pub time_us: i64,
    pub data: Vec<u8>,
}

pub const HEADER_LEN: usize = 40;

impl Packet {
    pub fn write_header(&self, out: &mut [u8; HEADER_LEN]) {
        out[0] = self.stream;
        out[1] = self.key as u8;
        out[2] = 0xC1;
        out[3] = self.part;
        out[4..8].copy_from_slice(&(self.data.len() as u32).to_le_bytes());
        out[8..16].copy_from_slice(&self.pts.to_le_bytes());
        out[16..24].copy_from_slice(&self.dts.to_le_bytes());
        out[24..32].copy_from_slice(&self.duration.to_le_bytes());
        out[32..40].copy_from_slice(&self.time_us.to_le_bytes());
    }

    /// Parses a header; returns (packet without data, data length).
    pub fn read_header(h: &[u8]) -> Option<(Packet, usize)> {
        if h.len() < HEADER_LEN || h[2] != 0xC1 {
            return None;
        }
        let len = u32::from_le_bytes(h[4..8].try_into().ok()?) as usize;
        Some((
            Packet {
                stream: h[0],
                key: h[1] != 0,
                part: h[3],
                pts: i64::from_le_bytes(h[8..16].try_into().ok()?),
                dts: i64::from_le_bytes(h[16..24].try_into().ok()?),
                duration: i64::from_le_bytes(h[24..32].try_into().ok()?),
                time_us: i64::from_le_bytes(h[32..40].try_into().ok()?),
                data: Vec::new(),
            },
            len,
        ))
    }
}
