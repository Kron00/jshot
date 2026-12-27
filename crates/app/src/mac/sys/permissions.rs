//! What macOS lets jshot do.

use block2::RcBlock;
use objc2::runtime::Bool;
use objc2_av_foundation::{AVAuthorizationStatus, AVCaptureDevice, AVMediaTypeAudio};
use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_service_management::{SMAppService, SMAppServiceStatus};
use std::sync::mpsc::channel;

/// Screen Recording, the only permission jshot cannot work without.
pub fn can_capture() -> bool {
    CGPreflightScreenCaptureAccess()
}

/// Shows the system prompt the first time and adds jshot to the list in System
/// Settings. After that macOS stays silent, so open the list as well.
pub fn request_capture() {
    if !CGRequestScreenCaptureAccess() {
        super::open_url("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_ScreenCapture");
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Microphone {
    Ready,
    /// The user, or their company, said no.
    Blocked,
    /// This Mac has none.
    Missing,
    /// It is on, but not a sound comes out, as from a MacBook with the lid closed.
    Silent,
}

/// Whether jshot may listen. The first time, macOS asks the user, and this waits
/// for the answer: never call it on the main thread.
pub fn microphone() -> Microphone {
    let audio = unsafe { AVMediaTypeAudio }.expect("in every macOS");
    if unsafe { AVCaptureDevice::defaultDeviceWithMediaType(audio) }.is_none() {
        return Microphone::Missing;
    }
    let allowed = match unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) } {
        AVAuthorizationStatus::NotDetermined => {
            let (tx, rx) = channel();
            let answer = RcBlock::new(move |yes: Bool| {
                let _ = tx.send(yes.as_bool());
            });
            unsafe { AVCaptureDevice::requestAccessForMediaType_completionHandler(audio, &answer) };
            rx.recv().unwrap_or(false)
        }
        status => status == AVAuthorizationStatus::Authorized,
    };
    if allowed { Microphone::Ready } else { Microphone::Blocked }
}

/// Whether the user has turned the microphone off for jshot.
pub fn microphone_blocked() -> bool {
    let audio = unsafe { AVMediaTypeAudio }.expect("in every macOS");
    let status = unsafe { AVCaptureDevice::authorizationStatusForMediaType(audio) };
    status == AVAuthorizationStatus::Denied || status == AVAuthorizationStatus::Restricted
}

pub fn open_microphone_settings() {
    super::open_url("x-apple.systempreferences:com.apple.settings.PrivacySecurity.extension?Privacy_Microphone");
}

pub fn opens_at_login() -> bool {
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn set_opens_at_login(on: bool) -> Result<(), String> {
    let s = unsafe { SMAppService::mainAppService() };
    let r = unsafe { if on { s.registerAndReturnError() } else { s.unregisterAndReturnError() } };
    r.map_err(|e| e.localizedDescription().to_string())
}
