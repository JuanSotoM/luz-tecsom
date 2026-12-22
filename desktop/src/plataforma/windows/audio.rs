//! Sesiones de grabación activas en cualquier micrófono (WASAPI).
use windows::Win32::Media::Audio::{
    AudioSessionStateActive, DEVICE_STATE_ACTIVE, IAudioSessionControl2, IAudioSessionManager2,
    IMMDeviceEnumerator, MMDeviceEnumerator, eCapture,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
};
use windows::core::{Interface, Result};

use super::programa;
use crate::deteccion::{Dispositivo, Testigo};

pub struct Audio;

impl Audio {
    /// Prepara COM en el hilo que llama, que debe ser el mismo que después lea.
    pub fn new() -> Self {
        // SAFETY: sin parámetros por referencia; repetir la inicialización es inofensivo.
        let r = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if r.is_err() {
            tracing::warn!(error = %r.message(), "COM no disponible");
        }
        Self
    }

    pub fn leer(&self) -> Testigo {
        let r = activas().inspect_err(|e| tracing::debug!(error = %e, "sin sesiones de audio"));
        Testigo::nuevo("audio", Dispositivo::Microfono, r.ok())
    }
}

/// Programas con una grabación en curso. Se enumera todo cada vez: los micrófonos se conectan
/// y desconectan, y una lista guardada no incluye las sesiones nuevas.
fn activas() -> Result<Vec<String>> {
    let mut programas = Vec::new();
    // SAFETY: llamadas COM con interfaces que se liberan solas, en un hilo con COM iniciado.
    unsafe {
        let enumerador: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let microfonos = enumerador.EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)?;
        for i in 0..microfonos.GetCount()? {
            // Un micrófono que se desconecta a media lectura no invalida a los demás.
            let Ok(sesiones) = microfonos
                .Item(i)
                .and_then(|m| m.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None))
                .and_then(|m| m.GetSessionEnumerator())
            else {
                continue;
            };
            for j in 0..sesiones.GetCount().unwrap_or(0) {
                let Ok(s) = sesiones.GetSession(j) else {
                    continue;
                };
                if s.GetState() == Ok(AudioSessionStateActive) {
                    let pid = s
                        .cast::<IAudioSessionControl2>()
                        .and_then(|s| s.GetProcessId());
                    programas.push(programa(pid.unwrap_or(0)));
                }
            }
        }
    }
    Ok(programas)
}
