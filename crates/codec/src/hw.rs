//! Optional system FFmpeg backend. Only a successful elementary-stream round
//! trip can register a profile.
use crate::{
    CodecError, EncoderConfig, OpenH264Decoder, OpenH264Encoder, VideoDecoder, VideoEncoder,
};
use remote_assist_protocol::{Capabilities, CodecKind, PixelFormat};
type Profile = (CodecKind, PixelFormat);

#[cfg(feature = "hwcodec")]
mod ffmpeg;

#[derive(Default, Clone)]
pub struct Registry {
    #[cfg(feature = "hwcodec")]
    devices: Vec<(Profile, ffmpeg::Device)>,
}

impl Registry {
    pub fn probe(width: u32, height: u32) -> Self {
        #[cfg(feature = "hwcodec")]
        if std::env::var("RA_HW").as_deref() != Ok("off") {
            use std::{
                sync::{Mutex, OnceLock},
                time::Instant,
            };
            type Entry = ((u32, u32), Instant, Registry);
            static CACHE: OnceLock<Mutex<Vec<Entry>>> = OnceLock::new();
            let mut cache = CACHE
                .get_or_init(Default::default)
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            cache.retain(|(_, t, _)| t.elapsed().as_secs() < 60);
            if let Some((_, _, r)) = cache.iter().find(|(k, _, _)| *k == (width, height)) {
                return r.clone();
            }
            let r = Self {
                devices: ffmpeg::probe(width, height),
            };
            if cache.len() >= 8 {
                cache.remove(0);
            }
            cache.push(((width, height), Instant::now(), r.clone()));
            return r;
        }
        let _ = (width, height);
        Self::default()
    }

    pub fn capabilities(&self) -> Capabilities {
        #[cfg(feature = "hwcodec")]
        {
            let mut caps = Capabilities::software();
            for &(profile, _) in &self.devices {
                if !caps.profiles.contains(&profile) {
                    caps.profiles.push(profile);
                }
            }
            caps
        }
        #[cfg(not(feature = "hwcodec"))]
        Capabilities::software()
    }

    pub fn encoder(
        &self,
        profile: Profile,
        cfg: EncoderConfig,
    ) -> Result<Box<dyn VideoEncoder>, CodecError> {
        #[cfg(feature = "hwcodec")]
        if let Some(&(_, device)) = self.devices.iter().find(|(p, _)| *p == profile) {
            return Ok(Box::new(ffmpeg::Codec::new(profile, device, cfg)));
        }
        if profile != (CodecKind::H264, PixelFormat::Nv12) {
            return Err(CodecError::UnsupportedPixelFormat(profile.1));
        }
        Ok(Box::new(OpenH264Encoder::new(cfg)?))
    }

    pub fn decoder(
        &self,
        profile: Profile,
        cfg: EncoderConfig,
    ) -> Result<Box<dyn VideoDecoder>, CodecError> {
        #[cfg(feature = "hwcodec")]
        if let Some(&(_, device)) = self.devices.iter().find(|(p, _)| *p == profile) {
            return Ok(Box::new(ffmpeg::Codec::new(profile, device, cfg)));
        }
        if profile != (CodecKind::H264, PixelFormat::Nv12) {
            return Err(CodecError::UnsupportedPixelFormat(profile.1));
        }
        Ok(Box::new(OpenH264Decoder::new(cfg.color_space)?))
    }
}
