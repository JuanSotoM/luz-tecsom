//! Windows 10 (1903) o posterior. Tres mecanismos independientes, porque ninguno acierta en
//! todas las computadoras; basta con que uno vea actividad:
//!
//! - [`registro`]: las marcas de *Configuración → Privacidad* (cámara y micrófono). Por eventos.
//! - [`audio`]: las sesiones de grabación del sistema de sonido (micrófono). Consulta periódica.
//! - [`camara`]: el monitor de sensores de Media Foundation (cámara). Por eventos.
//!
//! Ninguno abre los dispositivos ni necesita permisos.
use std::io;
use std::ptr::null;
use std::sync::Arc;
use std::sync::mpsc::Sender;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{
    CreateEventW, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    SetEvent, WaitForSingleObject,
};

use super::RELECTURA;
use crate::deteccion::Lectura;

mod audio;
mod camara;
mod registro;

/// Las sesiones de sonido no se pueden vigilar por eventos sin suscribirse a cada una; una
/// consulta corta es más sencilla y no deja huecos al cambiar de dispositivo.
const CONSULTA_AUDIO: Duration = Duration::from_secs(2);

/// Evento de Windows de rearme automático.
struct Evento(HANDLE);

// SAFETY: los eventos de Windows están hechos para usarse desde varios hilos.
unsafe impl Send for Evento {}
// SAFETY: igual que arriba; todas las operaciones reciben `&self` y son atómicas.
unsafe impl Sync for Evento {}

impl Evento {
    fn nuevo() -> io::Result<Self> {
        // SAFETY: todos los parámetros son opcionales o valores simples.
        let h = unsafe { CreateEventW(null(), 0, 0, null()) };
        if h.is_null() {
            Err(io::Error::last_os_error())
        } else {
            Ok(Self(h))
        }
    }

    fn avisar(&self) {
        // SAFETY: el identificador es válido mientras exista `self`.
        unsafe { SetEvent(self.0) };
    }

    /// `true` si ocurrió el evento; `false` si se agotó el tiempo.
    fn esperar(&self, limite: Duration) -> bool {
        // SAFETY: el identificador es válido mientras exista `self`.
        unsafe { WaitForSingleObject(self.0, limite.as_millis() as u32) == WAIT_OBJECT_0 }
    }
}

impl Drop for Evento {
    fn drop(&mut self) {
        // SAFETY: el identificador es nuestro y se cierra una sola vez.
        unsafe { CloseHandle(self.0) };
    }
}

/// Nombre del ejecutable de un proceso, para el historial local.
fn programa(pid: u32) -> String {
    // SAFETY: el identificador se cierra siempre, y `n` indica la capacidad de `ruta`.
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return format!("proceso {pid}");
        }
        let mut ruta = [0u16; 1024];
        let mut n = ruta.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, ruta.as_mut_ptr(), &mut n) != 0;
        CloseHandle(h);
        if !ok {
            return format!("proceso {pid}");
        }
        let ruta = String::from_utf16_lossy(&ruta[..n as usize]);
        ruta.rsplit('\\').next().unwrap_or_default().to_owned()
    }
}

pub fn vigilar(tx: Sender<Lectura>) {
    let evento = match Evento::nuevo() {
        Ok(e) => Arc::new(e),
        Err(e) => return tracing::error!(error = %e, "no se pudo crear el evento de detección"),
    };
    let mut registro = registro::Registro::new();
    let audio = audio::Audio::new();
    let camara = camara::Monitor::iniciar(evento.clone());
    let mut del_registro = Vec::new();
    let mut leido: Option<Instant> = None;
    let mut hubo_evento = true;
    loop {
        let toca = leido.is_none_or(|t| t.elapsed() >= RELECTURA);
        if hubo_evento || toca {
            if toca {
                registro.renovar();
            }
            del_registro = registro.leer(&evento);
            leido = Some(Instant::now());
        }
        let mut testigos = del_registro.clone();
        testigos.push(audio.leer());
        testigos.push(camara.leer());
        if tx.send(Lectura { testigos }).is_err() {
            return;
        }
        hubo_evento = evento.esperar(CONSULTA_AUDIO);
    }
}
