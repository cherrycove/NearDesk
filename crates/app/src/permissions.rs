//! Read-only startup check. Only an explicit button click opens System Settings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Permissions {
    pub screen: bool,
    pub accessibility: bool,
}

#[derive(Clone, Copy)]
pub enum Pane {
    Screen,
    Accessibility,
}

impl Permissions {
    pub fn missing(self) -> bool {
        !self.screen || !self.accessibility
    }

    #[cfg(target_os = "macos")]
    pub fn detect() -> Option<Self> {
        #[link(name = "CoreGraphics", kind = "framework")]
        unsafe extern "C" {
            fn CGPreflightScreenCaptureAccess() -> bool;
        }
        Some(Self {
            // SAFETY: this parameterless preflight query does not request access.
            screen: unsafe { CGPreflightScreenCaptureAccess() },
            accessibility: neardesk_input::accessibility_trusted(),
        })
    }
    #[cfg(not(target_os = "macos"))]
    pub fn detect() -> Option<Self> {
        None
    }
}
impl Pane {
    #[cfg(any(target_os = "macos", test))]
    fn url(self) -> &'static str {
        match self {
            Self::Screen => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture"
            }
            Self::Accessibility => {
                "x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility"
            }
        }
    }
    pub fn open(self) -> bool {
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("/usr/bin/open")
                .arg(self.url())
                .status()
                .is_ok_and(|status| status.success())
        }
        #[cfg(not(target_os = "macos"))]
        {
            false
        }
    }
}

#[test]
fn permission_check_and_recheck() {
    for screen in [false, true] {
        for accessibility in [false, true] {
            let status = Permissions {
                screen,
                accessibility,
            };
            assert_eq!(status.missing(), !(screen && accessibility));
        }
    }
    #[cfg(not(target_os = "macos"))]
    assert!(Permissions::detect().is_none());
    assert!(Pane::Screen.url().ends_with("?Privacy_ScreenCapture"));
    assert!(
        Pane::Accessibility
            .url()
            .ends_with("?Privacy_Accessibility")
    );
}
