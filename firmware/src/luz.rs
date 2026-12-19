//! Del estado general de la oficina a lo que muestran las tiras. Lógica pura.
//! Es la única traducción entre ambos: ver `docs/reglas-estado.md`.
use luz_nucleo::protocolo::{EstadoGeneral, General};

use crate::estado::{Efecto, Estado, EstadoTira};

/// Ámbar que «respira» cuando no se puede confirmar la disponibilidad. La pulsación lo
/// distingue de cualquier color personal, que siempre se muestra fijo.
pub const COLOR_DESCONOCIDO: [u8; 3] = [255, 120, 0];

pub fn automatica(general: &General, brillo: u8) -> Estado {
    let tira = match (general.estado, general.color) {
        (EstadoGeneral::Desconocido, _) => {
            Some(EstadoTira { efecto: Efecto::Respirar, color: COLOR_DESCONOCIDO, velocidad: 25 })
        }
        (_, Some(c)) => Some(EstadoTira { efecto: Efecto::Solido, color: c.0, velocidad: 50 }),
        // Nadie conectado: apagada. No se afirma una disponibilidad que nadie reportó.
        (_, None) => None,
    };
    match tira {
        Some(t) => Estado { encendido: true, brillo, tiras: [t.clone(), t] },
        None => Estado { encendido: false, brillo, ..Estado::default() },
    }
}
