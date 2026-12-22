//! macOS: CoreAudio y CoreMediaIO informan si un dispositivo está en marcha en algún proceso.
//! Leer esas propiedades no requiere permisos de cámara ni de micrófono y no enciende el
//! indicador de privacidad.
//!
//! Micrófono: dos preguntas independientes, y basta con que una vea actividad. Una, por los
//! procesos con *entrada* activa (macOS 14 o posterior). Otra, por los micrófonos en marcha,
//! sin contar los aparatos que también reproducen (audífonos): en ellos no se distingue
//! escuchar música de hablar. Antes de macOS 14 sí se cuentan, porque no hay otra forma.
use std::collections::HashSet;
use std::ffi::c_void;
use std::ptr::{NonNull, null, null_mut};
use std::sync::OnceLock;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender, TrySendError, sync_channel};

use objc2_core_audio as ca;
use objc2_core_media_io as cmio;

use super::RELECTURA;
use crate::deteccion::{Dispositivo, Lectura, Testigo};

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
const PROCESO_PID: u32 = ca::kAudioProcessPropertyPID;
const SALIDA: u32 = ca::kAudioObjectPropertyScopeOutput;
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

/// Nombre del proceso detrás de un objeto de audio, para el historial local.
fn nombre_proceso(objeto: u32) -> String {
    unsafe extern "C" {
        fn proc_name(pid: i32, nombre: *mut c_void, tamano: u32) -> i32;
    }
    let Some(pid) = leer(Api::Audio, objeto, PROCESO_PID)
        .ok()
        .and_then(|v| v.first().copied())
    else {
        return "?".into();
    };
    let mut b = [0u8; 256];
    // SAFETY: libproc escribe como mucho el tamaño indicado y devuelve cuántos bytes usó.
    let n = unsafe { proc_name(pid as i32, b.as_mut_ptr().cast(), b.len() as u32) };
    if n <= 0 {
        format!("proceso {pid}")
    } else {
        String::from_utf8_lossy(&b[..n as usize]).into_owned()
    }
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

    /// Cuáles de los objetos están activos. Se suscribe antes de leer, para no perder cambios.
    /// `None` si ninguno lo está pero alguno no se pudo leer.
    fn activos(&mut self, api: Api, objetos: &[u32], selector: u32) -> Option<Vec<u32>> {
        let mut fallo = false;
        let mut v = Vec::new();
        for &o in objetos {
            self.suscribir(api, o, selector);
            match activo(api, o, selector) {
                Ok(true) => v.push(o),
                Ok(false) => {}
                // El objeto desapareció entre la lista y la lectura: no es un fallo.
                Err(e) if e == ca::kAudioHardwareBadObjectError => {}
                Err(e) => {
                    tracing::debug!(objeto = o, error = e, "no se pudo leer el dispositivo");
                    fallo = true;
                }
            }
        }
        (!v.is_empty() || !fallo).then_some(v)
    }

    fn microfono(&mut self) -> [Testigo; 2] {
        self.suscribir(Api::Audio, SISTEMA, DISPOSITIVOS);
        let tiene = |d: u32, ambito| tamano(Api::Audio, d, CANALES, ambito).is_ok_and(|n| n > 0);
        let microfonos: Option<Vec<u32>> = leer(Api::Audio, SISTEMA, DISPOSITIVOS)
            .inspect_err(|e| tracing::warn!(error = e, "no se pueden listar los micrófonos"))
            .ok()
            .map(|v| v.into_iter().filter(|d| tiene(*d, ENTRADA)).collect());
        let en_marcha = microfonos.and_then(|m| self.activos(Api::Audio, &m, EN_MARCHA));

        let procesos = leer(Api::Audio, SISTEMA, PROCESOS).ok();
        let hay_procesos = procesos.is_some();
        let grabando = procesos.and_then(|p| {
            self.suscribir(Api::Audio, SISTEMA, PROCESOS);
            self.activos(Api::Audio, &p, PROCESO_CON_ENTRADA)
        });
        let programas = grabando.map(|v| v.into_iter().map(nombre_proceso).collect());
        [
            Testigo::nuevo("procesos", Dispositivo::Microfono, programas),
            Testigo {
                mecanismo: "aparatos",
                dispositivo: Dispositivo::Microfono,
                en_uso: en_marcha.map(|v| v.iter().any(|d| !hay_procesos || !tiene(*d, SALIDA))),
                programas: Vec::new(),
            },
        ]
    }

    fn camara(&mut self) -> Testigo {
        self.suscribir(Api::Video, SISTEMA, DISPOSITIVOS);
        let camaras = leer(Api::Video, SISTEMA, DISPOSITIVOS)
            .inspect_err(|e| tracing::warn!(error = e, "no se pueden listar las cámaras"))
            .ok();
        let activas = camaras.and_then(|c| self.activos(Api::Video, &c, EN_MARCHA));
        Testigo {
            mecanismo: "aparatos",
            dispositivo: Dispositivo::Camara,
            en_uso: activas.map(|v| !v.is_empty()),
            programas: Vec::new(), // el sistema no dice quién
        }
    }

    fn leer(&mut self) -> Lectura {
        let mut testigos = vec![self.camara()];
        testigos.extend(self.microfono());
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
        Lectura { testigos }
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
