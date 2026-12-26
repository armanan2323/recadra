//! Hands finished pictures to recordings and streams.

use std::sync::Arc;

use recadra_core::{FrameRate, Result, Size, Timestamp};
use recadra_encoding::Session;
use recadra_ffmpeg::{ColorInfo, ColorRange, ColorSpace, PixelFormat, VideoFrame};
use recadra_scenes::ScaleFilter;
use recadra_video::{Gpu, Nv12Readback, Picture, Renderer, YuvFormat, YuvSpace};

/// Longer gaps are not filled with copies of the last picture. Players then show it
/// until the next one.
const MAX_FILL: u64 = 240;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct OutputId(pub u64);

/// How an output wants its pictures.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PictureFormat {
    pub size: Size,
    pub yuv: YuvFormat,
    pub filter: ScaleFilter,
}

impl PictureFormat {
    pub fn color(&self) -> ColorInfo {
        ColorInfo {
            space: match self.yuv.space {
                YuvSpace::Bt601 => ColorSpace::Bt601,
                YuvSpace::Bt709 => ColorSpace::Bt709,
            },
            range: if self.yuv.full_range {
                ColorRange::Full
            } else {
                ColorRange::Limited
            },
        }
    }
}

/// Converts the canvas once for all outputs with the same format.
struct Converter {
    format: PictureFormat,
    readback: Nv12Readback<u64>,
    /// Buffers that are used in turn. Encoders may keep some for a while.
    pool: Vec<VideoFrame>,
    last: Option<(VideoFrame, u64)>,
    sessions: Vec<(OutputId, Arc<Session>)>,
}

impl Converter {
    fn new(gpu: &Gpu, format: PictureFormat) -> Result<Self> {
        Ok(Self {
            format,
            readback: Nv12Readback::new(gpu, format.size, format.yuv, format.filter)?,
            pool: Vec::new(),
            last: None,
            sessions: Vec::new(),
        })
    }

    fn free_frame(&mut self) -> Result<VideoFrame> {
        match self.pool.iter().position(VideoFrame::is_writable) {
            Some(i) => Ok(self.pool.swap_remove(i)),
            None => VideoFrame::new(PixelFormat::Nv12, self.format.size),
        }
    }

    /// Passes on pictures that the graphics card has finished, except for the newest
    /// `keep`.
    fn deliver(&mut self, gpu: &Gpu, keep: usize) -> Result<()> {
        while self.readback.pending() > keep {
            let mut frame = self.free_frame()?;
            let (y_stride, uv_stride) = (frame.stride(0), frame.stride(1));
            let tick = self.readback.take(gpu, keep, |tick, y, uv| {
                if let Some(target) = frame.plane_mut(0) {
                    y.copy_to(target, y_stride);
                }
                if let Some(target) = frame.plane_mut(1) {
                    uv.copy_to(target, uv_stride);
                }
                tick
            })?;
            let Some(tick) = tick else { break };
            frame.set_color(self.format.color());
            self.fill_until(tick)?;
            self.push(&frame, tick)?;
            self.pool.push(frame.share()?);
            self.last = Some((frame, tick));
        }
        Ok(())
    }

    /// Repeats the last picture for ticks that were left out, so that files have a
    /// constant frame rate.
    fn fill_until(&mut self, tick: u64) -> Result<()> {
        if let Some((frame, last)) = &self.last {
            let gap = tick.saturating_sub(last + 1);
            if (1..=MAX_FILL).contains(&gap) {
                for missing in last + 1..tick {
                    self.push(frame, missing)?;
                }
            }
        }
        Ok(())
    }

    fn push(&self, frame: &VideoFrame, tick: u64) -> Result<()> {
        for (_, session) in &self.sessions {
            session.push(frame.share()?, tick);
        }
        Ok(())
    }
}

#[derive(Default)]
pub struct Outputs {
    converters: Vec<Converter>,
}

impl Outputs {
    /// Starts an output with the picture of `tick`.
    pub fn attach(
        &mut self,
        gpu: &Gpu,
        id: OutputId,
        session: Arc<Session>,
        format: PictureFormat,
        clock: (Timestamp, FrameRate),
        tick: u64,
    ) -> Result<()> {
        let known = self.converters.iter().position(|c| c.format == format);
        let index = match known {
            Some(i) => i,
            None => {
                self.converters.push(Converter::new(gpu, format)?);
                self.converters.len() - 1
            }
        };
        session.begin(clock.0, clock.1, tick);
        self.converters[index].sessions.push((id, session));
        Ok(())
    }

    /// Ends an output. The picture before `tick` is its last one.
    pub fn detach(&mut self, gpu: &Gpu, id: OutputId, tick: u64) -> Result<()> {
        let mut result = Ok(());
        for converter in &mut self.converters {
            let Some(at) = converter.sessions.iter().position(|(i, _)| *i == id) else {
                continue;
            };
            // Fetching the last pictures takes a moment, in which no more sound may be
            // recorded.
            converter.sessions[at].1.pause(tick);
            // The session must end even when the last pictures are lost.
            result = converter
                .deliver(gpu, 0)
                .and_then(|()| converter.fill_until(tick));
            if let Some((_, last)) = &mut converter.last {
                *last = (*last).max(tick.saturating_sub(1));
            }
            let (_, session) = converter.sessions.swap_remove(at);
            session.stop(tick);
        }
        self.converters.retain(|c| !c.sessions.is_empty());
        result
    }

    pub fn session(&self, id: OutputId) -> Option<&Arc<Session>> {
        self.converters
            .iter()
            .flat_map(|c| &c.sessions)
            .find(|(i, _)| *i == id)
            .map(|(_, s)| s)
    }

    pub fn is_empty(&self) -> bool {
        self.converters.is_empty()
    }

    /// Converts the canvas for all outputs.
    pub fn submit(
        &mut self,
        gpu: &Gpu,
        renderer: &Renderer,
        canvas: &Picture,
        tick: u64,
    ) -> Result<()> {
        for converter in &mut self.converters {
            converter.deliver(gpu, 1)?;
            converter.readback.submit(gpu, renderer, canvas, tick)?;
        }
        Ok(())
    }

    /// Forgets outputs that ended because of an error.
    pub fn remove_ended(&mut self) {
        for converter in &mut self.converters {
            converter.sessions.retain(|(_, s)| s.outcome().is_none());
        }
        self.converters.retain(|c| !c.sessions.is_empty());
    }

    /// Continues on another graphics device. The time in between is filled with the last
    /// picture.
    pub fn move_to(&mut self, gpu: &Gpu) -> Result<()> {
        for converter in &mut self.converters {
            let f = converter.format;
            converter.readback = Nv12Readback::new(gpu, f.size, f.yuv, f.filter)?;
        }
        Ok(())
    }
}
