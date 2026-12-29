//! Optional system FFmpeg backend. Only a successful elementary-stream round
//! trip can register a profile. All hardware packets are independent IDRs.
use crate::{
    CodecError, EncoderConfig, OpenH264Decoder, OpenH264Encoder, VideoDecoder, VideoEncoder,
};
use remote_assist_protocol::{Capabilities, CodecKind, PixelFormat};
type Profile = (CodecKind, PixelFormat);

#[cfg(feature = "hwcodec")]
mod ffmpeg;

#[derive(Default)]
pub struct Registry {
    #[cfg(feature = "hwcodec")]
    devices: Vec<(Profile, ffmpeg::Device)>,
}

impl Registry {
    pub fn probe(width: u32, height: u32) -> Self {
        #[cfg(feature = "hwcodec")]
        if std::env::var("RA_HW").as_deref() != Ok("off") {
            return Self {
                devices: ffmpeg::probe(width, height),
            };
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
                if profile == (CodecKind::H264, PixelFormat::Nv12) {
                    caps.avc_intra = true;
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
        intra: bool,
        cfg: EncoderConfig,
    ) -> Result<Box<dyn VideoEncoder>, CodecError> {
        #[cfg(feature = "hwcodec")]
        if intra && let Some(&(_, device)) = self.devices.iter().find(|(p, _)| *p == profile) {
            return Ok(Box::new(ffmpeg::Codec::new(profile, device, cfg)));
        }
        if intra || profile != (CodecKind::H264, PixelFormat::Nv12) {
            return Err(CodecError::UnsupportedPixelFormat(profile.1));
        }
        Ok(Box::new(OpenH264Encoder::new(cfg)?))
    }

    pub fn decoder(
        &self,
        profile: Profile,
        intra: bool,
        cfg: EncoderConfig,
    ) -> Result<Box<dyn VideoDecoder>, CodecError> {
        #[cfg(feature = "hwcodec")]
        if intra && let Some(&(_, device)) = self.devices.iter().find(|(p, _)| *p == profile) {
            return Ok(Box::new(ffmpeg::Codec::new(profile, device, cfg)));
        }
        if intra || profile != (CodecKind::H264, PixelFormat::Nv12) {
            return Err(CodecError::UnsupportedPixelFormat(profile.1));
        }
        Ok(Box::new(OpenH264Decoder::new(cfg.color_space)?))
    }
}
