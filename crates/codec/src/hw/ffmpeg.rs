use super::*;
use crate::{DecodedFrame, EncodedFrame, color};
use remote_assist_capture::CapturedFrame;
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug)]
pub(super) enum Device {
    Vaapi(u16),
    Nvidia,
    Apple,
    Reference,
}

fn run(mut cmd: Command, bytes: &[u8], limit: usize) -> Option<Vec<u8>> {
    let mut child = cmd
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let mut input = child.stdin.take()?;
    let output = child.stdout.take()?;
    std::thread::scope(|scope| {
        let writer = scope.spawn(move || input.write_all(bytes));
        let reader = scope.spawn(move || {
            let mut out = vec![];
            output.take(limit as u64 + 1).read_to_end(&mut out).ok()?;
            (!out.is_empty() && out.len() <= limit).then_some(out)
        });
        let start = Instant::now();
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    if !status.success() {
                        return None;
                    }
                    break;
                }
                Ok(None) if start.elapsed() < Duration::from_secs(4) => {
                    std::thread::sleep(Duration::from_millis(1))
                }
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return None;
                }
            }
        }
        writer.join().ok()?.ok()?;
        reader.join().ok()?
    })
}

pub(super) struct Codec {
    profile: Profile,
    device: Device,
    cfg: EncoderConfig,
    seq: u64,
}
impl Codec {
    pub(super) fn new(profile: Profile, device: Device, cfg: EncoderConfig) -> Self {
        Self {
            profile,
            device,
            cfg,
            seq: 0,
        }
    }
    fn format(&self) -> (&'static str, &'static str) {
        (
            if self.profile.0 == CodecKind::Hevc {
                "hevc"
            } else {
                "h264"
            },
            if self.profile.1 == PixelFormat::Yuv444 {
                "yuv444p"
            } else {
                "nv12"
            },
        )
    }
    fn command(&self) -> Command {
        let mut c = Command::new("ffmpeg");
        c.args(["-v", "error", "-nostdin", "-xerror", "-threads", "1"]);
        if let Device::Vaapi(id) = self.device {
            c.arg("-vaapi_device")
                .arg(std::env::var("RA_DRI").unwrap_or_else(|_| format!("/dev/dri/renderD{id}")));
        }
        c
    }
    fn compress(&self, raw: &[u8]) -> Option<Vec<u8>> {
        let (codec, pix) = self.format();
        let mut c = self.command();
        c.args([
            "-f",
            "rawvideo",
            "-pix_fmt",
            pix,
            "-s",
            &format!("{}x{}", self.cfg.width, self.cfg.height),
            "-r",
            &self.cfg.target_fps.to_string(),
            "-i",
            "pipe:0",
            "-frames:v",
            "1",
            "-bf",
            "0",
            "-g",
            "1",
            "-colorspace",
            "bt709",
            "-color_range",
            "tv",
            "-b:v",
            &self.cfg.bitrate_bps.to_string(),
        ]);
        match self.device {
            Device::Vaapi(_) => c.args(["-vf", "hwupload", "-c:v", &format!("{codec}_vaapi")]),
            Device::Apple => c.args([
                "-c:v",
                &format!("{codec}_videotoolbox"),
                "-allow_sw",
                "0",
                "-realtime",
                "1",
            ]),
            Device::Nvidia => c.args([
                "-c:v",
                &format!("{codec}_nvenc"),
                "-tune",
                "ull",
                "-zerolatency",
                "1",
            ]),
            Device::Reference => c.args([
                "-c:v",
                if codec == "hevc" {
                    "libx265"
                } else {
                    "libx264"
                },
                "-preset",
                "ultrafast",
                "-threads",
                "1",
            ]),
        };
        c.args(["-f", codec, "pipe:1"]);
        run(c, raw, remote_assist_protocol::MAX_VIDEO_FRAME_BYTES)
    }
    fn expand(&self, data: &[u8], size: usize) -> Option<Vec<u8>> {
        let (codec, pix) = self.format();
        let mut c = self.command();
        let accel = match self.device {
            Device::Vaapi(_) => "vaapi",
            Device::Nvidia => "cuda",
            Device::Apple => "videotoolbox",
            Device::Reference => "",
        };
        if !accel.is_empty() {
            c.args([
                "-hwaccel",
                accel,
                "-hwaccel_output_format",
                if accel == "videotoolbox" {
                    "videotoolbox_vld"
                } else {
                    accel
                },
            ]);
        }
        c.args(["-f", codec, "-i", "pipe:0", "-frames:v", "1"]);
        if !accel.is_empty() {
            c.args(["-vf", &format!("hwdownload,format={pix}")]);
        }
        c.args(["-threads", "1", "-pix_fmt", pix, "-f", "rawvideo", "pipe:1"]);
        run(c, data, size).filter(|v| v.len() == size)
    }
}

impl VideoEncoder for Codec {
    fn codec_kind(&self) -> CodecKind {
        self.profile.0
    }
    fn pixel_format(&self) -> PixelFormat {
        self.profile.1
    }
    fn request_keyframe(&mut self) {}
    fn set_bitrate_bps(&mut self, bps: u32) -> Result<(), CodecError> {
        self.cfg.bitrate_bps = bps;
        Ok(())
    }
    fn encode(&mut self, f: &CapturedFrame) -> Result<Option<EncodedFrame>, CodecError> {
        let (w, h) = (f.width as usize, f.height as usize);
        if f.pixel_format != PixelFormat::Bgra
            || f.data.len() != w * h * 4
            || (f.width, f.height) != (self.cfg.width, self.cfg.height)
        {
            return Err(CodecError::Encode("unexpected capture format".into()));
        }
        let raw = if self.profile.1 == PixelFormat::Yuv444 {
            let (y, u, v) = color::bgra_to_yuv444_bt709(&f.data, w, h);
            [y, u, v].concat()
        } else {
            let (mut y, mut u, mut v) = Default::default();
            color::bgra_to_i420_bt709(&f.data, w, h, &mut y, &mut u, &mut v);
            y.extend(u.into_iter().zip(v).flat_map(|(u, v)| [u, v]));
            y
        };
        let data = self
            .compress(&raw)
            .ok_or_else(|| CodecError::Encode(format!("{:?} encoder failed", self.device)))?;
        let seq = self.seq;
        self.seq += 1;
        Ok(Some(EncodedFrame {
            seq,
            timestamp_us: f.timestamp_us,
            width: f.width,
            height: f.height,
            codec: self.profile.0,
            pixel_format: self.profile.1,
            is_keyframe: true,
            data,
        }))
    }
}

impl VideoDecoder for Codec {
    fn codec_kind(&self) -> CodecKind {
        self.profile.0
    }
    fn decode(&mut self, f: &EncodedFrame) -> Result<Option<DecodedFrame>, CodecError> {
        let n = f.width as usize * f.height as usize;
        let planar = self.profile.1 == PixelFormat::Yuv444;
        if n > 3840 * 2160 || !f.is_keyframe || (f.codec, f.pixel_format) != self.profile {
            return Err(CodecError::Decode("invalid intra frame".into()));
        }
        let mut y = self
            .expand(&f.data, if planar { n * 3 } else { n * 3 / 2 })
            .ok_or_else(|| CodecError::Decode(format!("{:?} decoder failed", self.device)))?;
        let mut chroma = y.split_off(n);
        let (uv_plane, u_plane, v_plane) = if planar {
            let v = chroma.split_off(n);
            (vec![], chroma, v)
        } else {
            (chroma, vec![], vec![])
        };
        Ok(Some(DecodedFrame {
            seq: f.seq,
            timestamp_us: f.timestamp_us,
            width: f.width,
            height: f.height,
            pixel_format: self.profile.1,
            color_space: self.cfg.color_space,
            y_plane: y,
            uv_plane,
            u_plane,
            v_plane,
        }))
    }
}

fn verified(profile: Profile, device: Device, cfg: EncoderConfig) -> bool {
    let c = Codec::new(profile, device, cfg);
    let n = (cfg.width * cfg.height) as usize;
    let planar = profile.1 == PixelFormat::Yuv444;
    let raw = vec![128; if planar { n * 3 } else { n * 3 / 2 }];
    let Some(data) = c.compress(&raw) else {
        return false;
    };
    let mut probe = Command::new("ffprobe");
    probe.args([
        "-v",
        "error",
        "-f",
        c.format().0,
        "-show_entries",
        "stream=pix_fmt",
        "-of",
        "csv=p=0",
        "pipe:0",
    ]);
    let Some(fmt) = run(probe, &data, 64) else {
        return false;
    };
    let expected = if planar { "yuv444p" } else { "yuv420p" };
    String::from_utf8_lossy(&fmt).trim() == expected && c.expand(&data, raw.len()).is_some()
}
pub(super) fn probe(w: u32, h: u32) -> Vec<(Profile, Device)> {
    let cfg = EncoderConfig::low_latency_default(w, h);
    let devices = if std::env::var("RA_HW").as_deref() == Ok("reference") {
        vec![Device::Reference]
    } else if cfg!(target_os = "macos") {
        vec![Device::Apple]
    } else if cfg!(windows) {
        vec![Device::Nvidia]
    } else {
        let mut list = Vec::new();
        if std::env::var_os("RA_DRI").is_some() {
            list.push(Device::Vaapi(128));
        } else {
            for id in 128..132 {
                if std::path::Path::new(&format!("/dev/dri/renderD{id}")).exists() {
                    list.push(Device::Vaapi(id));
                }
            }
        }
        list.push(Device::Nvidia);
        list
    };
    remote_assist_protocol::handshake::PROFILES
        .into_iter()
        .filter_map(|profile| {
            let device = devices
                .iter()
                .copied()
                .find(|&d| verified(profile, d, cfg))?;
            tracing::info!(?device, ?profile, "verified video profile");
            Some((profile, device))
        })
        .collect()
}

#[test]
#[ignore = "requires hardware device and matching system FFmpeg"]
fn hardware_round_trip() {
    let profiles = probe(1280, 720);
    eprintln!("verified {profiles:?}");
    assert!(
        profiles
            .iter()
            .any(|(_, device)| !matches!(device, Device::Reference))
    );
}
