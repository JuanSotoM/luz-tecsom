//! De las lecturas crudas de cámara y micrófono a la disponibilidad confirmada.
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use luz_nucleo::protocolo::Disponibilidad;

use crate::plataforma;

/// Uso de los dispositivos en un instante. `None` = no se pudo determinar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lectura {
    pub camara: Option<bool>,
    pub microfono: Option<bool>,
}

impl Lectura {
    /// Basta un dispositivo en uso para estar en junta; para estar libre hacen falta los dos
    /// confirmados en reposo.
    pub fn disponibilidad(self) -> Disponibilidad {
        match (self.camara, self.microfono) {
            (Some(true), _) | (_, Some(true)) => Disponibilidad::EnJunta,
            (Some(false), Some(false)) => Disponibilidad::Libre,
            _ => Disponibilidad::Desconocido,
        }
    }
}

/// Una activación más corta que esto (vista previa, prueba de micrófono, aviso de Siri) no
/// cuenta como junta.
pub const CONFIRMAR_JUNTA: Duration = Duration::from_secs(3);
/// Cambiar de audífonos o de cámara suelta los dispositivos unos segundos.
pub const CONFIRMAR_FIN: Duration = Duration::from_secs(8);

/// Antirrebote asimétrico. Sin reloj propio: la hora entra como parámetro.
pub struct Antirrebote {
    confirmado: Option<Disponibilidad>,
    candidato: Option<(Disponibilidad, Instant)>,
}

impl Default for Antirrebote {
    fn default() -> Self {
        Self::new()
    }
}

impl Antirrebote {
    pub fn new() -> Self {
        Self {
            confirmado: None,
            candidato: None,
        }
    }

    /// Registra una observación. Devuelve el estado nuevo si queda confirmado ya mismo.
    pub fn observar(&mut self, d: Disponibilidad, ahora: Instant) -> Option<Disponibilidad> {
        let Some(actual) = self.confirmado else {
            // Al arrancar no hay transición que suavizar: lo que se ve es lo que hay.
            self.confirmado = Some(d);
            return Some(d);
        };
        if d == actual {
            self.candidato = None;
        } else if self.candidato.is_none_or(|(c, _)| c != d) {
            let espera = if d == Disponibilidad::EnJunta {
                CONFIRMAR_JUNTA
            } else {
                CONFIRMAR_FIN
            };
            self.candidato = Some((d, ahora + espera));
        }
        self.tic(ahora)
    }

    /// Confirma el candidato si ya pasó su tiempo.
    pub fn tic(&mut self, ahora: Instant) -> Option<Disponibilidad> {
        let (d, _) = self.candidato.filter(|(_, fin)| ahora >= *fin)?;
        self.candidato = None;
        self.confirmado = Some(d);
        Some(d)
    }

    /// Cuándo hay que volver a llamar a [`Self::tic`].
    pub fn vence(&self) -> Option<Instant> {
        self.candidato.map(|(_, fin)| fin)
    }
}

/// Lanza la detección en segundo plano. `avisar` recibe solo estados confirmados y nuevos.
/// Sin cambios en los dispositivos, los hilos están bloqueados y no consumen CPU.
pub fn iniciar(avisar: impl Fn(Disponibilidad) + Send + 'static) -> std::io::Result<()> {
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("dispositivos".into())
        .spawn(move || plataforma::vigilar(tx))?;
    std::thread::Builder::new()
        .name("deteccion".into())
        .spawn(move || {
            let mut filtro = Antirrebote::new();
            loop {
                let recibido = match filtro.vence() {
                    Some(fin) => rx.recv_timeout(fin.saturating_duration_since(Instant::now())),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                let nuevo = match recibido {
                    Ok(lectura) => {
                        tracing::debug!(?lectura, "dispositivos");
                        filtro.observar(Lectura::disponibilidad(lectura), Instant::now())
                    }
                    Err(RecvTimeoutError::Timeout) => filtro.tic(Instant::now()),
                    Err(RecvTimeoutError::Disconnected) => {
                        // El vigilante terminó: ya no se puede afirmar nada.
                        tracing::error!("se detuvo la detección de dispositivos");
                        avisar(Disponibilidad::Desconocido);
                        return;
                    }
                };
                if let Some(d) = nuevo {
                    tracing::info!(estado = ?d, "disponibilidad propia");
                    avisar(d);
                }
            }
        })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use Disponibilidad::*;

    fn leer(camara: Option<bool>, microfono: Option<bool>) -> Disponibilidad {
        Lectura { camara, microfono }.disponibilidad()
    }

    #[test]
    fn reglas_de_deteccion() {
        assert_eq!(leer(Some(false), Some(false)), Libre);
        assert_eq!(leer(Some(true), Some(false)), EnJunta);
        assert_eq!(leer(Some(false), Some(true)), EnJunta);
        assert_eq!(leer(Some(true), Some(true)), EnJunta);
        // Sin permisos o sin servicio: nunca «libre».
        assert_eq!(leer(None, Some(false)), Desconocido);
        assert_eq!(leer(Some(false), None), Desconocido);
        assert_eq!(leer(None, Some(true)), EnJunta);
        assert_eq!(leer(None, None), Desconocido);
    }

    fn seg(base: Instant, s: f32) -> Instant {
        base + Duration::from_secs_f32(s)
    }

    #[test]
    fn el_primer_estado_se_adopta_sin_esperar() {
        let t = Instant::now();
        assert_eq!(Antirrebote::new().observar(EnJunta, t), Some(EnJunta));
    }

    #[test]
    fn una_activacion_breve_no_es_junta() {
        let t = Instant::now();
        let mut f = Antirrebote::new();
        f.observar(Libre, t);
        assert_eq!(f.observar(EnJunta, seg(t, 1.0)), None);
        assert_eq!(f.observar(Libre, seg(t, 3.5)), None);
        assert_eq!((f.vence(), f.tic(seg(t, 60.0))), (None, None));
    }

    #[test]
    fn una_activacion_sostenida_si_lo_es() {
        let t = Instant::now();
        let mut f = Antirrebote::new();
        f.observar(Libre, t);
        f.observar(EnJunta, seg(t, 1.0));
        // Encender la cámara después del micrófono no reinicia la cuenta.
        assert_eq!(f.observar(EnJunta, seg(t, 3.0)), None);
        assert_eq!(f.vence(), Some(seg(t, 1.0) + CONFIRMAR_JUNTA));
        assert_eq!(f.tic(seg(t, 4.0)), Some(EnJunta));
    }

    #[test]
    fn cambiar_de_dispositivo_no_termina_la_junta() {
        let t = Instant::now();
        let mut f = Antirrebote::new();
        f.observar(EnJunta, t);
        assert_eq!(f.observar(Libre, seg(t, 10.0)), None);
        assert_eq!(f.observar(EnJunta, seg(t, 15.0)), None);
        assert_eq!(f.tic(seg(t, 30.0)), None);
        f.observar(Libre, seg(t, 40.0));
        assert_eq!(f.tic(seg(t, 47.9)), None);
        assert_eq!(f.tic(seg(t, 48.0)), Some(Libre));
    }

    #[test]
    fn perder_la_lectura_termina_en_desconocido() {
        let t = Instant::now();
        let mut f = Antirrebote::new();
        f.observar(Libre, t);
        f.observar(Desconocido, t);
        assert_eq!(f.tic(seg(t, 8.0)), Some(Desconocido));
    }
}
