//! Hands finished pictures to recordings and streams.

use std::sync::Arc;

use recadra_core::{FrameRate, Result, Size, Timestamp};
use recadra_encoding::Session;
use recadra_ffmpeg::{ColorInfo, ColorRange, ColorSpace, PixelFormat, VideoFrame};
use recadra_scenes::ScaleFilter;
use recadra_video::{Gpu, Nv12Readback, Picture, Renderer, YuvFormat, YuvSpace};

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
    sessions: Vec<(OutputId, Arc<Session>)>,
}

impl Converter {
    fn new(gpu: &Gpu, format: PictureFormat) -> Result<Self> {
        Ok(Self {
            format,
            readback: Nv12Readback::new(gpu, format.size, format.yuv, format.filter)?,
            pool: Vec::new(),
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
            for (_, session) in &self.sessions {
                session.push(frame.share()?, tick);
            }
            self.pool.push(frame);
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
            result = converter.deliver(gpu, 0);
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use recadra_encoding::{
        DiskLimits, FileSink, FileSinkConfig, OutputFormat, Purpose, SessionConfig, VideoConfig,
        find_encoder, video_params,
    };
    use recadra_ffmpeg::{
        Decoded, Interrupt, MediaDecoder, MediaDecoderOptions, SearchPaths, load,
    };
    use recadra_project::{Container, VideoEncoderSettings};
    use recadra_video::{Texture, TextureFormat};

    use super::*;

    const SIZE: Size = Size::new(640, 360);
    const FPS: FrameRate = FrameRate::whole(50);

    /// When the computer leaves out many pictures, the copies for them would fill the queue
    /// of the encoder. The next new picture then has no place and is lost.
    #[test]
    fn copies_do_not_take_the_place_of_new_pictures() {
        load(&SearchPaths::default()).unwrap();
        let folder = tempfile::tempdir().unwrap();
        let path = folder.path().join("clip.mkv");
        let format = PictureFormat {
            size: SIZE,
            yuv: YuvFormat {
                space: YuvSpace::Bt709,
                full_range: false,
            },
            filter: ScaleFilter::default(),
        };
        let params = video_params(
            find_encoder("libopenh264").unwrap(),
            &VideoEncoderSettings::default(),
            OutputFormat {
                size: SIZE,
                fps: FPS,
                color: format.color(),
            },
            Purpose::Recording,
            false,
        );
        let limits = DiskLimits {
            warn_mb: 1,
            stop_mb: 0,
        };
        let sink = FileSink::new(FileSinkConfig {
            path: path.clone(),
            container: Container::Mkv,
            limits,
        });
        let config = SessionConfig {
            name: "test",
            video: VideoConfig {
                candidates: vec![params],
            },
            audio: None,
        };
        let session = Arc::new(Session::open(config, Box::new(sink), |_| {}).unwrap());

        let gpu = Gpu::open_software().unwrap();
        let renderer = Renderer::new(&gpu).unwrap();
        let canvas = Texture::target(&gpu, SIZE, TextureFormat::Bgra).unwrap();
        let mut outputs = Outputs::default();
        let (id, clock) = (OutputId(1), (Timestamp(0), FPS));
        outputs
            .attach(&gpu, id, session.clone(), format, clock, 0)
            .unwrap();
        // Only every fortieth picture is ready in time. Each is brighter than the last one.
        for n in 0..10u64 {
            let gray = n as f32 / 10.0;
            renderer
                .compose(&gpu, &canvas, [gray, gray, gray, 1.0], &[])
                .unwrap();
            outputs
                .submit(&gpu, &renderer, &canvas.picture(true), n * 40)
                .unwrap();
        }
        outputs.detach(&gpu, id, 400).unwrap();
        session.wait(Duration::from_secs(30)).unwrap();
        let status = session.status(400);
        assert_eq!((status.frames, status.dropped), (400, 0));

        let options = MediaDecoderOptions {
            audio_rate: 48_000,
            audio_channels: 2,
        };
        let mut decoder = MediaDecoder::open(&path, options, Interrupt::new()).unwrap();
        let (mut brightness, mut changes) = (0, Vec::new());
        loop {
            match decoder.next().unwrap() {
                Decoded::Video { frame, pts_ns } => {
                    let luma = frame.plane(0).unwrap()[100];
                    if luma > brightness + 10 {
                        changes.push(pts_ns / 1_000_000);
                        brightness = luma;
                    }
                }
                Decoded::Audio { .. } => {}
                Decoded::End => break,
            }
        }
        let expected: Vec<i64> = (0..10).map(|n| n * 800).collect();
        assert_eq!(changes, expected, "every new picture is shown at its time");
    }
}
