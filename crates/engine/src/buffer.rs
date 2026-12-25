//! Rolling replay buffer.
//!
//! Encoded packets (not raw frames) are appended to short segment files on disk (or in
//! memory if configured). Each segment begins at a video keyframe. Old segments are
//! deleted as soon as they fall outside the configured replay window, so disk usage is
//! bounded to roughly `bitrate * (window + segment length)`.
//!
//! Saving a replay never stops recording: the writer only flushes and hands out cheap
//! references to the current segments; the clip is muxed on a low-priority background
//! thread while the buffer keeps rolling. Segments in use by a save are kept alive by
//! reference counting and deleted once the save has finished with them.

use crate::packet::{Packet, HEADER_LEN};
use anyhow::{anyhow, Result};
use std::collections::VecDeque;
use std::fs::{File, OpenOptions};
use std::io::{BufWriter, Read, Seek, SeekFrom, Write};
use std::os::windows::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
const SEGMENT_TARGET_US: i64 = 4_000_000;

enum Store {
    Disk(PathBuf),
    Memory(Vec<u8>),
}

/// A closed, immutable segment.
pub struct Segment {
    store: Store,
    pub start_us: i64,
    pub end_us: i64,
    pub len: u64,
    /// (time_us, byte offset) of every video keyframe in the segment.
    pub keyframes: Vec<(i64, u64)>,
}

impl Drop for Segment {
    fn drop(&mut self) {
        if let Store::Disk(p) = &self.store {
            let _ = std::fs::remove_file(p);
        }
    }
}

struct OpenSegment {
    path: Option<PathBuf>,
    file: Option<BufWriter<File>>,
    mem: Vec<u8>,
    start_us: i64,
    end_us: i64,
    len: u64,
    keyframes: Vec<(i64, u64)>,
}

pub struct ReplayBuffer {
    dir: Option<PathBuf>,
    window_us: i64,
    segments: VecDeque<Arc<Segment>>,
    open: Option<OpenSegment>,
    next_id: u64,
    session_tag: String,
    waiting_for_key: bool,
}

/// A consistent view of the buffer used by a save operation.
pub struct Snapshot {
    parts: Vec<SnapPart>,
    pub end_us: i64,
}

enum SnapPart {
    Closed(Arc<Segment>),
    /// The segment that was still being written: a byte range of its file, or a copy of
    /// its in-memory data.
    /// The file handle is opened at snapshot time so the data stays readable even if the
    /// writer rotates and deletes the segment before the save reaches it.
    Open { file: Option<File>, mem: Option<Vec<u8>>, start_us: i64, len: u64, keyframes: Vec<(i64, u64)> },
}

impl SnapPart {
    fn keyframes(&self) -> &[(i64, u64)] {
        match self {
            SnapPart::Closed(s) => &s.keyframes,
            SnapPart::Open { keyframes, .. } => keyframes,
        }
    }
    fn start_us(&self) -> i64 {
        match self {
            SnapPart::Closed(s) => s.start_us,
            SnapPart::Open { start_us, .. } => *start_us,
        }
    }
}

impl ReplayBuffer {
    /// `dir = None` keeps the buffer in RAM.
    pub fn new(dir: Option<&Path>, window_secs: u32) -> Result<Self> {
        let dir = match dir {
            Some(d) => {
                std::fs::create_dir_all(d)?;
                Some(d.to_path_buf())
            }
            None => None,
        };
        let tag = format!("{:x}", std::process::id() as u64 ^ (crate::clock::now() as u64 & 0xffff_ffff));
        Ok(Self {
            dir,
            window_us: window_secs.max(5) as i64 * 1_000_000,
            segments: VecDeque::new(),
            open: None,
            next_id: 0,
            session_tag: tag,
            waiting_for_key: true,
        })
    }

    /// Removes stale segment files left by a previous crash.
    pub fn clean_dir(dir: &Path) {
        if let Ok(rd) = std::fs::read_dir(dir) {
            for e in rd.flatten() {
                let n = e.file_name().to_string_lossy().to_string();
                if n.starts_with("seg-") && n.ends_with(".clb") {
                    let _ = std::fs::remove_file(e.path());
                }
            }
        }
    }

    pub fn set_window(&mut self, secs: u32) {
        self.window_us = secs.max(5) as i64 * 1_000_000;
        self.trim();
    }

    pub fn window_secs(&self) -> u32 {
        (self.window_us / 1_000_000) as u32
    }

    fn new_segment(&mut self, start_us: i64) -> Result<OpenSegment> {
        self.next_id += 1;
        let (path, file) = match &self.dir {
            Some(d) => {
                let p = d.join(format!("seg-{}-{:06}.clb", self.session_tag, self.next_id));
                let f = OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .attributes(FILE_ATTRIBUTE_TEMPORARY)
                    .open(&p)?;
                (Some(p), Some(BufWriter::with_capacity(256 * 1024, f)))
            }
            None => (None, None),
        };
        Ok(OpenSegment { path, file, mem: Vec::new(), start_us, end_us: start_us, len: 0, keyframes: Vec::new() })
    }

    fn close_open(&mut self) -> Result<()> {
        if let Some(mut o) = self.open.take() {
            let store = if let Some(mut f) = o.file.take() {
                f.flush()?;
                Store::Disk(o.path.take().unwrap())
            } else {
                Store::Memory(std::mem::take(&mut o.mem))
            };
            self.segments.push_back(Arc::new(Segment { store, start_us: o.start_us, end_us: o.end_us, len: o.len, keyframes: o.keyframes }));
        }
        Ok(())
    }

    fn trim(&mut self) {
        let newest = self.open.as_ref().map(|o| o.end_us).or_else(|| self.segments.back().map(|s| s.end_us)).unwrap_or(0);
        // Keep the oldest segment until the next one alone covers the full window.
        while self.segments.len() > 1 {
            let next_start = self.segments[1].start_us;
            if newest - next_start >= self.window_us {
                self.segments.pop_front();
            } else {
                break;
            }
        }
        if self.segments.len() == 1 {
            if let Some(o) = &self.open {
                if newest - o.start_us >= self.window_us {
                    self.segments.pop_front();
                }
            }
        }
    }

    pub fn push(&mut self, p: &Packet) -> Result<()> {
        let is_video_key = p.stream == 0 && p.key;
        if self.waiting_for_key {
            if !is_video_key {
                return Ok(());
            }
            self.waiting_for_key = false;
        }
        if is_video_key {
            let rotate = match &self.open {
                None => true,
                Some(o) => p.time_us - o.start_us >= SEGMENT_TARGET_US,
            };
            if rotate {
                self.close_open()?;
                self.open = Some(self.new_segment(p.time_us)?);
            }
            if let Some(o) = self.open.as_mut() {
                o.end_us = o.end_us.max(p.time_us);
            }
            self.trim();
        }
        let Some(o) = self.open.as_mut() else { return Ok(()) };
        let mut h = [0u8; HEADER_LEN];
        p.write_header(&mut h);
        if is_video_key {
            o.keyframes.push((p.time_us, o.len));
        }
        match o.file.as_mut() {
            Some(f) => {
                f.write_all(&h)?;
                f.write_all(&p.data)?;
            }
            None => {
                o.mem.extend_from_slice(&h);
                o.mem.extend_from_slice(&p.data);
            }
        }
        o.len += (HEADER_LEN + p.data.len()) as u64;
        if p.stream == 0 {
            o.end_us = o.end_us.max(p.time_us);
        }
        Ok(())
    }

    /// Total bytes currently held.
    pub fn bytes(&self) -> u64 {
        self.segments.iter().map(|s| s.len).sum::<u64>() + self.open.as_ref().map(|o| o.len).unwrap_or(0)
    }

    /// Seconds of video currently buffered.
    pub fn buffered_secs(&self) -> f64 {
        let start = self.segments.front().map(|s| s.start_us).or_else(|| self.open.as_ref().map(|o| o.start_us));
        let end = self.open.as_ref().map(|o| o.end_us).or_else(|| self.segments.back().map(|s| s.end_us));
        match (start, end) {
            (Some(s), Some(e)) => ((e - s) as f64 / 1e6).max(0.0),
            _ => 0.0,
        }
    }

    pub fn snapshot(&mut self) -> Result<Snapshot> {
        let mut parts: Vec<SnapPart> = self.segments.iter().cloned().map(SnapPart::Closed).collect();
        let mut end_us = self.segments.back().map(|s| s.end_us).unwrap_or(0);
        if let Some(o) = self.open.as_mut() {
            if let Some(f) = o.file.as_mut() {
                f.flush()?;
            }
            let file = match &o.path {
                Some(p) if o.file.is_some() => Some(File::open(p)?),
                _ => None,
            };
            parts.push(SnapPart::Open {
                file,
                mem: if o.file.is_none() { Some(o.mem.clone()) } else { None },
                start_us: o.start_us,
                len: o.len,
                keyframes: o.keyframes.clone(),
            });
            end_us = o.end_us;
        }
        Ok(Snapshot { parts, end_us })
    }

    pub fn clear(&mut self) {
        if let Some(mut o) = self.open.take() {
            o.file.take();
            if let Some(p) = o.path {
                let _ = std::fs::remove_file(p);
            }
        }
        self.segments.clear();
        self.waiting_for_key = true;
    }
}

impl Drop for ReplayBuffer {
    fn drop(&mut self) {
        self.clear();
    }
}

impl Snapshot {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    pub fn start_us(&self) -> Option<i64> {
        self.parts.first().map(|p| p.start_us())
    }

    /// Finds the latest keyframe at or before `target_us` (or the earliest keyframe if the
    /// buffer does not reach back that far). Returns (part index, offset, keyframe time).
    pub fn find_start(&self, target_us: i64) -> Option<(usize, u64, i64)> {
        let mut best: Option<(usize, u64, i64)> = None;
        for (i, part) in self.parts.iter().enumerate() {
            for &(t, off) in part.keyframes() {
                if t <= target_us {
                    best = Some((i, off, t));
                } else if best.is_none() {
                    return Some((i, off, t));
                } else {
                    return best;
                }
            }
        }
        best
    }

    /// Iterates packets starting at (part, offset) until the end of the snapshot.
    pub fn read_from(&self, part: usize, offset: u64, mut f: impl FnMut(Packet) -> Result<()>) -> Result<()> {
        for (i, p) in self.parts.iter().enumerate().skip(part) {
            let start = if i == part { offset } else { 0 };
            match p {
                SnapPart::Closed(seg) => match &seg.store {
                    Store::Disk(path) => read_file(File::open(path)?, start, seg.len, &mut f)?,
                    Store::Memory(m) => read_mem(&m[..seg.len as usize], start, &mut f)?,
                },
                SnapPart::Open { file, mem, len, .. } => {
                    if let Some(m) = mem {
                        read_mem(&m[..(*len as usize).min(m.len())], start, &mut f)?;
                    } else if let Some(file) = file {
                        read_file(file.try_clone()?, start, *len, &mut f)?;
                    }
                }
            }
        }
        Ok(())
    }
}

fn read_mem(data: &[u8], mut pos: u64, f: &mut impl FnMut(Packet) -> Result<()>) -> Result<()> {
    while (pos as usize) + HEADER_LEN <= data.len() {
        let h = &data[pos as usize..pos as usize + HEADER_LEN];
        let (mut p, len) = Packet::read_header(h).ok_or_else(|| anyhow!("corrupt replay buffer"))?;
        let s = pos as usize + HEADER_LEN;
        if s + len > data.len() {
            break;
        }
        p.data = data[s..s + len].to_vec();
        f(p)?;
        pos = (s + len) as u64;
    }
    Ok(())
}

fn read_file(file: File, start: u64, len: u64, f: &mut impl FnMut(Packet) -> Result<()>) -> Result<()> {
    let mut file = std::io::BufReader::with_capacity(512 * 1024, file);
    file.seek(SeekFrom::Start(start))?;
    let mut pos = start;
    let mut h = [0u8; HEADER_LEN];
    while pos + HEADER_LEN as u64 <= len {
        file.read_exact(&mut h)?;
        let (mut p, n) = Packet::read_header(&h).ok_or_else(|| anyhow!("corrupt replay segment"))?;
        if pos + (HEADER_LEN + n) as u64 > len {
            break;
        }
        let mut data = vec![0u8; n];
        file.read_exact(&mut data)?;
        p.data = data;
        f(p)?;
        pos += (HEADER_LEN + n) as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pkt(stream: u8, key: bool, time_us: i64) -> Packet {
        Packet { stream, key, part: 0, pts: time_us / 1000, dts: time_us / 1000, duration: 1, time_us, data: vec![stream; 100] }
    }

    fn fill(buf: &mut ReplayBuffer, from_secs: i64, secs: i64) {
        // 60 fps video with a keyframe every second, audio every ~21ms
        for f in from_secs * 60..(from_secs + secs) * 60 {
            let t = f * 1_000_000 / 60;
            buf.push(&pkt(0, f % 60 == 0, t)).unwrap();
            buf.push(&pkt(1, true, t - 100_000)).unwrap();
        }
    }

    #[test]
    fn window_is_bounded_and_start_is_keyframe() {
        for dir in [None, Some(std::env::temp_dir().join("clutch-test-buffer"))] {
            let mut b = ReplayBuffer::new(dir.as_deref(), 10).unwrap();
            fill(&mut b, 0, 60);
            let secs = b.buffered_secs();
            assert!(secs >= 10.0 && secs <= 10.0 + 4.5, "buffered {secs}");
            let snap = b.snapshot().unwrap();
            let end = snap.end_us;
            let (part, off, t) = snap.find_start(end - 5_000_000).unwrap();
            assert!(t <= end - 5_000_000 && t > end - 6_100_000, "start {t} end {end}");
            let mut first = None;
            let mut count = 0;
            snap.read_from(part, off, |p| {
                if first.is_none() {
                    first = Some(p.clone());
                }
                count += 1;
                Ok(())
            })
            .unwrap();
            let f = first.unwrap();
            assert!(f.stream == 0 && f.key);
            assert!(count > 5 * 60);
            drop(snap);
            drop(b);
            if let Some(d) = dir {
                let left = std::fs::read_dir(&d).unwrap().count();
                assert_eq!(left, 0, "segment files must be deleted");
            }
        }
    }

    #[test]
    fn snapshot_survives_rotation() {
        let dir = std::env::temp_dir().join("clutch-test-buffer2");
        let mut b = ReplayBuffer::new(Some(&dir), 5).unwrap();
        fill(&mut b, 0, 10);
        let snap = b.snapshot().unwrap();
        // Keep writing so the snapshot's segments rotate out of the window.
        fill(&mut b, 10, 30);
        let mut count = 0;
        let (part, off, _) = snap.find_start(0).unwrap();
        snap.read_from(part, off, |_| {
            count += 1;
            Ok(())
        })
        .unwrap();
        assert!(count > 0);
    }
}
