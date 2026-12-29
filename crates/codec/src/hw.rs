//! Hardware video codec backend registry and M2 extension seam.
//!
//! M1 ships with the zero-dependency OpenH264 software backend enabled by default so
//! `cargo build --workspace` succeeds everywhere without requiring system FFmpeg/VAAPI headers.
//! Hardware backends (Apple VideoToolbox, NVIDIA NVENC, Linux VAAPI) plug into this module
//! behind the `hwcodec` feature in M2.

/// Hardware-accelerated codec backends targeted for M2 across macOS, Linux, and Windows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HardwareBackend {
    /// Apple VideoToolbox (macOS H.264 / HEVC / YUV444).
    VideoToolbox,
    /// NVIDIA NVENC / NVDEC (Linux & Windows H.264 / HEVC / YUV444).
    Nvenc,
    /// Linux VA-API (Intel QuickSync / AMD VCN on Ubuntu 26).
    Vaapi,
    /// Windows Media Foundation / Direct3D11 hardware transform.
    MediaFoundation,
}

/// Reports candidate hardware backends for the current OS (compiled when `hwcodec` is enabled).
#[must_use]
pub fn candidate_hw_backends() -> &'static [HardwareBackend] {
    #[cfg(target_os = "macos")]
    {
        &[HardwareBackend::VideoToolbox]
    }
    #[cfg(target_os = "linux")]
    {
        &[HardwareBackend::Vaapi, HardwareBackend::Nvenc]
    }
    #[cfg(target_os = "windows")]
    {
        &[HardwareBackend::Nvenc, HardwareBackend::MediaFoundation]
    }
    #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
    {
        &[]
    }
}

/// Returns whether the `hwcodec` Cargo feature was enabled at compile time.
#[must_use]
pub const fn is_hwcodec_feature_enabled() -> bool {
    cfg!(feature = "hwcodec")
}
