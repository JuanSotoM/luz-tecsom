//! Lo que depende del sistema operativo: uso de cámara y micrófono, e inicio automático.
//!
//! Cada módulo expone `vigilar(tx)`, que bloquea su hilo, envía una [`Lectura`] al empezar y
//! otra tras cada cambio, y nunca abre los dispositivos ni lee su contenido.
//!
//! [`Lectura`]: crate::deteccion::Lectura
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
pub use linux::vigilar;
#[cfg(target_os = "macos")]
pub use macos::vigilar;
#[cfg(windows)]
pub use windows::vigilar;

pub mod inicio_auto;
pub mod tema;

/// Relectura de seguridad, por si se perdiera un evento (por ejemplo, tras una suspensión).
/// La detección normal es por eventos; esto es una consulta por minuto.
#[cfg(not(target_os = "linux"))]
const RELECTURA: std::time::Duration = std::time::Duration::from_secs(60);
