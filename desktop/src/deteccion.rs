//! De las lecturas crudas de cámara y micrófono a la disponibilidad confirmada.
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use luz_nucleo::protocolo::Disponibilidad;

use crate::plataforma;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dispositivo {
    Camara,
    Microfono,
}

/// Lo que un mecanismo del sistema operativo dice sobre un dispositivo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Testigo {
    pub mecanismo: &'static str,
    pub dispositivo: Dispositivo,
    /// `None` = no lo pudo determinar.
    pub en_uso: Option<bool>,
    /// Quién lo usa, si se sabe. Solo para el registro local: nunca sale de la computadora.
    pub programas: Vec<String>,
}

impl Testigo {
    /// Para mecanismos que dan la lista de programas: en uso si hay alguno.
    pub fn nuevo(
        mecanismo: &'static str,
        dispositivo: Dispositivo,
        programas: Option<Vec<String>>,
    ) -> Self {
        let en_uso = programas.as_ref().map(|p| !p.is_empty());
        let mut programas = programas.unwrap_or_default();
        programas.sort();
        programas.dedup();
        Self {
            mecanismo,
            dispositivo,
            en_uso,
            programas,
        }
    }
}

/// Lo que dicen todos los mecanismos en un instante.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Lectura {
    pub testigos: Vec<Testigo>,
}

impl Lectura {
    /// Basta con que un mecanismo vea actividad. Para afirmar que está en reposo, alguno tiene
    /// que haberlo comprobado y ninguno contradecirlo.
    pub fn uso(&self, d: Dispositivo) -> Option<bool> {
        let dicen = || {
            self.testigos
                .iter()
                .filter(|t| t.dispositivo == d)
                .filter_map(|t| t.en_uso)
        };
        dicen()
            .any(|u| u)
            .then_some(true)
            .or_else(|| dicen().next())
    }

    /// Basta un dispositivo en uso para estar en junta; para estar libre hacen falta los dos
    /// confirmados en reposo.
    pub fn disponibilidad(&self) -> Disponibilidad {
        match (
            self.uso(Dispositivo::Camara),
            self.uso(Dispositivo::Microfono),
        ) {
            (Some(true), _) | (_, Some(true)) => Disponibilidad::EnJunta,
            (Some(false), Some(false)) => Disponibilidad::Libre,
            _ => Disponibilidad::Desconocido,
        }
    }

    /// Un renglón por lectura: `cámara: registro=sí (chrome.exe) sensores=no · micrófono: …`
    pub fn resumen(&self) -> String {
        let de = |d| {
            let partes: Vec<String> = self
                .testigos
                .iter()
                .filter(|t| t.dispositivo == d)
                .map(|t| {
                    let uso = match t.en_uso {
                        Some(true) => "sí",
                        Some(false) => "no",
                        None => "?",
                    };
                    let quien = if t.programas.is_empty() {
                        String::new()
                    } else {
                        format!(" ({})", t.programas.join(", "))
                    };
                    format!("{}={uso}{quien}", t.mecanismo)
                })
                .collect();
            partes.join(" ")
        };
        format!(
            "cámara: {} · micrófono: {}",
            de(Dispositivo::Camara),
            de(Dispositivo::Microfono)
        )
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
            let mut anterior = None;
            loop {
                let recibido = match filtro.vence() {
                    Some(fin) => rx.recv_timeout(fin.saturating_duration_since(Instant::now())),
                    None => rx.recv().map_err(|_| RecvTimeoutError::Disconnected),
                };
                let nuevo = match recibido {
                    Ok(lectura) => {
                        let d = lectura.disponibilidad();
                        // Historial local: qué vio cada mecanismo, solo cuando cambia.
                        if anterior.as_ref() != Some(&lectura) {
                            tracing::info!("dispositivos: {}", lectura.resumen());
                            anterior = Some(lectura);
                        }
                        filtro.observar(d, Instant::now())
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
        let t = |dispositivo, en_uso| Testigo {
            mecanismo: "x",
            dispositivo,
            en_uso,
            programas: vec![],
        };
        Lectura {
            testigos: vec![
                t(Dispositivo::Camara, camara),
                t(Dispositivo::Microfono, microfono),
            ],
        }
        .disponibilidad()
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

    #[test]
    fn basta_un_mecanismo_y_un_fallo_no_tapa_a_los_demas() {
        let mic = |v: &[Option<bool>]| {
            let t = |en_uso: &Option<bool>| Testigo {
                mecanismo: "x",
                dispositivo: Dispositivo::Microfono,
                en_uso: *en_uso,
                programas: vec![],
            };
            Lectura {
                testigos: v.iter().map(t).collect(),
            }
            .uso(Dispositivo::Microfono)
        };
        assert_eq!(mic(&[Some(false), Some(true)]), Some(true));
        assert_eq!(mic(&[None, Some(true)]), Some(true));
        assert_eq!(mic(&[None, Some(false)]), Some(false));
        assert_eq!(mic(&[None, None]), None);
        assert_eq!(mic(&[]), None);
    }

    #[test]
    fn resumen_para_el_historial() {
        let chrome = || Some(vec!["chrome.exe".to_owned(), "chrome.exe".to_owned()]);
        let l = Lectura {
            testigos: vec![
                Testigo::nuevo("registro", Dispositivo::Camara, Some(vec![])),
                Testigo::nuevo("registro", Dispositivo::Microfono, None),
                Testigo::nuevo("audio", Dispositivo::Microfono, chrome()),
            ],
        };
        assert_eq!(
            l.resumen(),
            "cámara: registro=no · micrófono: registro=? audio=sí (chrome.exe)"
        );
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
