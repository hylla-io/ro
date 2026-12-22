//! "Report a fault" and "Ask for a feature". ro sends nothing for them: the
//! sheet in the frame shows the person every character, and only their press
//! of "Open GitHub" opens a tab at GitHub's new-issue page with the text in
//! its address. These commands only read, on this device, what the person may
//! choose to add: the device facts and the crash note.

use super::*;

/// What "Add device info" adds, and nothing more: the release, the system and
/// the model. No locale, no names, no ids.
#[derive(Clone, Debug, Serialize, specta::Type)]
pub(crate) struct ReportDevice {
    pub(crate) version: String,
    /// Product name and version, such as "macOS 26.1.0".
    pub(crate) system: String,
    /// The model identifier, such as "Mac15,3", where the system has one.
    pub(crate) model: Option<String>,
}

#[tauri::command]
#[specta::specta]
pub(crate) fn report_device(caller: WebviewWindow, app: tauri::AppHandle) -> Option<ReportDevice> {
    if !authorize(&caller, CallerPolicy::Main, "report_device") {
        return None;
    }
    Some(ReportDevice {
        version: app.package_info().version.to_string(),
        system: crate::about::os_name(),
        model: model(),
    })
}

/// The last crash note, cleaned as the diagnostics clean it; None when there
/// is no recent one.
#[tauri::command]
#[specta::specta]
pub(crate) async fn report_crash_note(
    caller: WebviewWindow,
    app: tauri::AppHandle,
) -> Option<String> {
    if !authorize(&caller, CallerPolicy::Main, "report_crash_note") {
        return None;
    }
    tauri::async_runtime::spawn_blocking(move || crate::diagnostic_report::crash_note(&app))
        .await
        .ok()
        .flatten()
}

/// True once after each crash: ro stopped on a fault and wrote its crash note.
/// Asking marks that note as told.
#[tauri::command]
#[specta::specta]
pub(crate) async fn report_crash_notice(caller: WebviewWindow) -> bool {
    if !authorize(&caller, CallerPolicy::Main, "report_crash_notice") {
        return false;
    }
    tauri::async_runtime::spawn_blocking(crate::diagnostic_report::take_new_crash)
        .await
        .unwrap_or(false)
}

#[cfg(target_os = "macos")]
fn model() -> Option<String> {
    let name = c"hw.model";
    let mut size: libc::size_t = 0;
    // SAFETY: a NUL-terminated name, and a null buffer that asks only the size.
    let sized = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            std::ptr::null_mut(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if sized != 0 || size == 0 || size > 256 {
        return None;
    }
    let mut bytes = vec![0_u8; size];
    // SAFETY: the buffer holds `size` bytes, and the call writes at most that.
    let read = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            bytes.as_mut_ptr().cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if read != 0 {
        return None;
    }
    bytes.truncate(size);
    model_identifier(&bytes)
}

#[cfg(not(target_os = "macos"))]
fn model() -> Option<String> {
    None
}

/// A model identifier as the system gives it ("Mac15,3", NUL-terminated):
/// letters, digits and commas only, or nothing.
#[cfg_attr(not(any(target_os = "macos", test)), allow(dead_code))]
fn model_identifier(raw: &[u8]) -> Option<String> {
    let text = std::str::from_utf8(raw).ok()?.trim_end_matches('\0');
    let plain = !text.is_empty()
        && text.len() <= 32
        && text
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b',');
    plain.then(|| text.to_owned())
}

#[cfg(test)]
mod tests {
    use super::model_identifier;

    #[test]
    fn a_model_is_a_plain_identifier_or_nothing() {
        assert_eq!(model_identifier(b"Mac15,3\0").as_deref(), Some("Mac15,3"));
        assert_eq!(
            model_identifier(b"MacBookPro18,1").as_deref(),
            Some("MacBookPro18,1")
        );
        assert_eq!(model_identifier(b"\0"), None);
        assert_eq!(model_identifier(b"Mac 15"), None);
        assert_eq!(model_identifier(b"Mac15,3\nuser"), None);
        assert_eq!(model_identifier(&[0xff, 0xfe]), None);
        assert_eq!(model_identifier(&[b'M'; 33]), None);
    }
}
