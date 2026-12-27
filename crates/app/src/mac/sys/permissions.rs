//! What macOS lets jshot do.

use objc2_core_graphics::{CGPreflightScreenCaptureAccess, CGRequestScreenCaptureAccess};
use objc2_service_management::{SMAppService, SMAppServiceStatus};

/// Screen Recording, the only permission jshot needs.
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

pub fn opens_at_login() -> bool {
    unsafe { SMAppService::mainAppService().status() == SMAppServiceStatus::Enabled }
}

pub fn set_opens_at_login(on: bool) -> Result<(), String> {
    let s = unsafe { SMAppService::mainAppService() };
    let r = unsafe { if on { s.registerAndReturnError() } else { s.unregisterAndReturnError() } };
    r.map_err(|e| e.localizedDescription().to_string())
}
