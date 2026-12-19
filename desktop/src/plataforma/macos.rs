//! macOS: CoreAudio y CoreMediaIO informan si un dispositivo está en marcha en algún proceso.
//! Leer esas propiedades no requiere permisos de cámara ni de micrófono y no enciende el
//! indicador de privacidad.
//!
//! Micrófono: desde macOS 14 se pregunta por procesos con *entrada* activa. Así, reproducir
//! música en unos audífonos con micrófono no cuenta. En versiones anteriores solo se puede
//! preguntar por dispositivo, sin distinguir entrada de salida.
use std::collections::HashSet;
use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, sync_channel};

use objc2_core_audio as ca;
use objc2_core_media_io as cmio;

use super::RELECTURA;
use crate::deteccion::Lectura;

/// Código de error de CoreAudio/CoreMediaIO.
type OsStatus = i32;

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Api {
    Audio,
    Video,
}

// CoreMediaIO copia el diseño y los valores numéricos del HAL de audio (comprobado en las
// pruebas), así que los mismos selectores sirven para las dos API.
const SISTEMA: u32 = ca::kAudioObjectSystemObject as u32;
const GLOBAL: u32 = ca::kAudioObjectPropertyScopeGlobal;
const ENTRADA: u32 = ca::kAudioObjectPropertyScopeInput;
const DISPOSITIVOS: u32 = ca::kAudioHardwarePropertyDevices;
const PROCESOS: u32 = ca::kAudioHardwarePropertyProcessObjectList;
const EN_MARCHA: u32 = ca::kAudioDevicePropertyDeviceIsRunningSomewhere;
const PROCESO_CON_ENTRADA: u32 = ca::kAudioProcessPropertyIsRunningInput;
const CANALES: u32 = ca::kAudioDevicePropertyStreams;

fn comprobar(estado: OsStatus) -> Result<(), OsStatus> {
    if estado == 0 { Ok(()) } else { Err(estado) }
}

fn tamano(api: Api, objeto: u32, selector: u32, ambito: u32) -> Result<usize, OsStatus> {
    let mut n = 0u32;
    // SAFETY: la dirección y `n` viven durante la llamada, y no se pasa calificador.
    comprobar(unsafe {
        match api {
            Api::Audio => {
                let d = ca::AudioObjectPropertyAddress {
                    mSelector: selector,
                    mScope: ambito,
                    mElement: 0,
                };
                ca::AudioObjectGetPropertyDataSize(
                    objeto,
                    NonNull::from(&d),
                    0,
                    null(),
                    NonNull::from(&mut n),
                )
            }
            Api::Video => {
                let d = cmio::CMIOObjectPropertyAddress {
                    mSelector: selector,
                    mScope: ambito,
                    mElement: 0,
                };
                cmio::CMIOObjectGetPropertyDataSize(objeto, &d, 0, null(), &mut n)
            }
        }
    })?;
    Ok(n as usize)
}

/// Lee una propiedad formada por enteros de 32 bits (un valor o una lista de objetos).
fn leer(api: Api, objeto: u32, selector: u32) -> Result<Vec<u32>, OsStatus> {
    let mut v = vec![0u32; tamano(api, objeto, selector, GLOBAL)? / 4];
    let Some(destino) = NonNull::new(v.as_mut_ptr().cast::<c_void>()) else {
        return Ok(v);
    };
    let capacidad = (v.len() * 4) as u32;
    let mut usados = capacidad;
    // SAFETY: `destino` apunta a `capacidad` bytes escribibles y el sistema no escribe más que
    // eso. Si la lista está vacía la capacidad es 0 y no se escribe nada.
    comprobar(unsafe {
        match api {
            Api::Audio => {
                let d = ca::AudioObjectPropertyAddress {
                    mSelector: selector,
                    mScope: GLOBAL,
                    mElement: 0,
                };
                ca::AudioObjectGetPropertyData(
                    objeto,
                    NonNull::from(&d),
                    0,
                    null(),
                    NonNull::from(&mut usados),
                    destino,
                )
            }
            Api::Video => {
                let d = cmio::CMIOObjectPropertyAddress {
                    mSelector: selector,
                    mScope: GLOBAL,
                    mElement: 0,
                };
                cmio::CMIOObjectGetPropertyData(
                    objeto,
                    &d,
                    0,
                    null(),
                    capacidad,
                    &mut usados,
                    destino.as_ptr(),
                )
            }
        }
    })?;
    v.truncate(usados as usize / 4);
    Ok(v)
}

fn activo(api: Api, objeto: u32, selector: u32) -> Result<bool, OsStatus> {
    Ok(leer(api, objeto, selector)?
        .first()
        .is_some_and(|v| *v != 0))
}

/// Canal hacia el vigilante. Capacidad 1: varias notificaciones seguidas son una sola relectura.
static CAMBIO: OnceLock<SyncSender<()>> = OnceLock::new();

fn notificar() {
    if let Some(tx) = CAMBIO.get() {
        let (Ok(()) | Err(TrySendError::Full(()) | TrySendError::Disconnected(()))) =
            tx.try_send(());
    }
}

unsafe extern "C-unwind" fn al_cambiar_audio(
    _: u32,
    _: u32,
    _: NonNull<ca::AudioObjectPropertyAddress>,
    _: *mut c_void,
) -> OsStatus {
    notificar();
    0
}

unsafe extern "C-unwind" fn al_cambiar_video(
    _: u32,
    _: u32,
    _: *mut cmio::CMIOObjectPropertyAddress,
    _: *mut c_void,
) -> OsStatus {
    notificar();
    0
}

fn escuchar(api: Api, objeto: u32, selector: u32) -> Result<(), OsStatus> {
    // SAFETY: las funciones de aviso son estáticas, no usan el puntero de datos y solo envían
    // por un canal, así que pueden llamarse desde cualquier hilo mientras viva el proceso.
    comprobar(unsafe {
        match api {
            Api::Audio => {
                let d = ca::AudioObjectPropertyAddress {
                    mSelector: selector,
                    mScope: GLOBAL,
                    mElement: 0,
                };
                ca::AudioObjectAddPropertyListener(
                    objeto,
                    NonNull::from(&d),
                    Some(al_cambiar_audio),
                    null_mut(),
                )
            }
            Api::Video => {
                let d = cmio::CMIOObjectPropertyAddress {
                    mSelector: selector,
                    mScope: GLOBAL,
                    mElement: 0,
                };
                cmio::CMIOObjectAddPropertyListener(objeto, &d, Some(al_cambiar_video), null_mut())
            }
        }
    })
}

#[derive(Default)]
struct Vigilante {
    escuchados: HashSet<(Api, u32, u32)>,
}

impl Vigilante {
    fn suscribir(&mut self, api: Api, objeto: u32, selector: u32) {
        if self.escuchados.insert((api, objeto, selector))
            && let Err(e) = escuchar(api, objeto, selector)
        {
            tracing::debug!(
                objeto,
                error = e,
                "sin avisos de este objeto; lo cubre la relectura"
            );
            self.escuchados.remove(&(api, objeto, selector));
        }
    }

    /// ¿Alguno de los objetos está activo? Se suscribe antes de leer, para no perder cambios.
    /// Con uno activo basta; si ninguno lo está pero alguno falló, no se sabe.
    fn alguno(&mut self, api: Api, objetos: &[u32], selector: u32) -> Option<bool> {
        let mut fallo = false;
        let mut activo_ = false;
        for &o in objetos {
            self.suscribir(api, o, selector);
            match activo(api, o, selector) {
                Ok(a) => activo_ |= a,
                // El objeto desapareció entre la lista y la lectura: no es un fallo.
                Err(e) if e == ca::kAudioHardwareBadObjectError => {}
                Err(e) => {
                    tracing::debug!(objeto = o, error = e, "no se pudo leer el dispositivo");
                    fallo = true;
                }
            }
        }
        if activo_ {
            Some(true)
        } else if fallo {
            None
        } else {
            Some(false)
        }
    }

    fn microfono(&mut self) -> Option<bool> {
        self.suscribir(Api::Audio, SISTEMA, DISPOSITIVOS);
        let dispositivos: Vec<u32> = leer(Api::Audio, SISTEMA, DISPOSITIVOS)
            .inspect_err(|e| tracing::warn!(error = e, "no se pueden listar los micrófonos"))
            .ok()?
            .into_iter()
            .filter(|d| tamano(Api::Audio, *d, CANALES, ENTRADA).is_ok_and(|n| n > 0))
            .collect();
        // Se consulta siempre: sus avisos también disparan la relectura por procesos.
        let por_dispositivo = self.alguno(Api::Audio, &dispositivos, EN_MARCHA);
        if por_dispositivo == Some(false) {
            return por_dispositivo;
        }
        match leer(Api::Audio, SISTEMA, PROCESOS) {
            Ok(procesos) => {
                self.suscribir(Api::Audio, SISTEMA, PROCESOS);
                self.alguno(Api::Audio, &procesos, PROCESO_CON_ENTRADA)
            }
            Err(_) => por_dispositivo, // macOS 13 o anterior
        }
    }

    fn camara(&mut self) -> Option<bool> {
        self.suscribir(Api::Video, SISTEMA, DISPOSITIVOS);
        let camaras = leer(Api::Video, SISTEMA, DISPOSITIVOS)
            .inspect_err(|e| tracing::warn!(error = e, "no se pueden listar las cámaras"))
            .ok()?;
        self.alguno(Api::Video, &camaras, EN_MARCHA)
    }

    fn leer(&mut self) -> Lectura {
        let l = Lectura {
            camara: self.camara(),
            microfono: self.microfono(),
        };
        // El sistema reutiliza identificadores: al desaparecer un objeto hay que olvidarlo.
        let vivos: HashSet<u32> = [
            (Api::Audio, DISPOSITIVOS),
            (Api::Audio, PROCESOS),
            (Api::Video, DISPOSITIVOS),
        ]
        .into_iter()
        .flat_map(|(api, lista)| leer(api, SISTEMA, lista).unwrap_or_default())
        .chain([SISTEMA])
        .collect();
        self.escuchados.retain(|(_, o, _)| vivos.contains(o));
        l
    }
}

pub fn vigilar(tx: Sender<Lectura>) {
    let (avisar, avisos): (_, Receiver<()>) = sync_channel(1);
    let _ = CAMBIO.set(avisar);
    let mut v = Vigilante::default();
    loop {
        if tx.send(v.leer()).is_err() {
            return;
        }
        match avisos.recv_timeout(RELECTURA) {
            Ok(()) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn los_selectores_de_audio_y_video_coinciden() {
        assert_eq!(SISTEMA, cmio::kCMIOObjectSystemObject);
        assert_eq!(GLOBAL, cmio::kCMIOObjectPropertyScopeGlobal);
        assert_eq!(DISPOSITIVOS, cmio::kCMIOHardwarePropertyDevices);
        assert_eq!(EN_MARCHA, cmio::kCMIODevicePropertyDeviceIsRunningSomewhere);
    }

    #[test]
    fn un_objeto_inexistente_da_error_y_no_un_falso_libre() {
        assert!(activo(Api::Audio, 0xFFFF_FFF0, EN_MARCHA).is_err());
    }
}
