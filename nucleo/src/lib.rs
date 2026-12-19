//! Núcleo compartido de Luzly.
//!
//! - [`protocolo`]: mensajes y tipos que viajan entre la app y el ESP32 (`docs/protocolo.md`).
//! - [`servidor`]: registro, sesiones, configuración y cálculo del estado general. Sin red,
//!   sin reloj y sin hardware: el tiempo y los canales entran como parámetros, así que el
//!   mismo código corre en el ESP32 y en las pruebas de escritorio.
pub mod protocolo;
#[cfg(feature = "servidor")]
pub mod servidor;
