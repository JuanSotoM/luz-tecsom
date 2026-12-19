//! Si la barra donde vive el icono es clara u oscura.
use tray_icon::TrayIcon;

use crate::ui::icono::Fondo;

/// macOS lo decide según el fondo de pantalla, no solo por el modo claro u oscuro: hay que
/// preguntárselo al propio botón de la barra.
#[cfg(target_os = "macos")]
pub fn fondo(bandeja: &TrayIcon) -> Fondo {
    use objc2_app_kit::NSAppearanceCustomization;
    let boton = objc2::MainThreadMarker::new().and_then(|m| bandeja.ns_status_item()?.button(m));
    match boton.map(|b| b.effectiveAppearance().name().to_string()) {
        Some(n) if n.contains("Dark") => Fondo::Oscuro,
        Some(_) => Fondo::Claro,
        None => Fondo::Cualquiera,
    }
}

#[cfg(windows)]
pub fn fondo(_: &TrayIcon) -> Fondo {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::ERROR_SUCCESS;
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RRF_RT_REG_DWORD, RegGetValueW};

    let utf16 = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
    let ruta = utf16(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
    let valor = utf16("SystemUsesLightTheme");
    let (mut claro, mut n) = (0u32, 4u32);
    // SAFETY: cadenas terminadas en NUL y `claro` tiene los 4 bytes que exige RRF_RT_REG_DWORD.
    let r = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            ruta.as_ptr(),
            valor.as_ptr(),
            RRF_RT_REG_DWORD,
            null_mut(),
            (&raw mut claro).cast(),
            &mut n,
        )
    };
    match (r, claro) {
        (ERROR_SUCCESS, 1) => Fondo::Claro,
        (ERROR_SUCCESS, _) => Fondo::Oscuro,
        _ => Fondo::Cualquiera,
    }
}

/// Cada escritorio pinta su panel a su manera y no hay una forma común de saberlo.
#[cfg(target_os = "linux")]
pub fn fondo(_: &TrayIcon) -> Fondo {
    Fondo::Cualquiera
}
