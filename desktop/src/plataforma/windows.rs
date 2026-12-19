//! Windows 10 (1903) o posterior: el propio sistema anota en el registro qué aplicación usa la
//! cámara y el micrófono (es lo que muestra Configuración → Privacidad). Mientras dura el uso,
//! `LastUsedTimeStop` vale 0. Se lee sin permisos especiales y se vigila por eventos.
use std::io;
use std::ptr::{null, null_mut};
use std::sync::mpsc::Sender;
use std::time::Duration;

use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, FILETIME, HANDLE,
    WAIT_OBJECT_0,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};
use windows_sys::Win32::System::Threading::{CreateEventW, WaitForSingleObject};

use super::RELECTURA;
use crate::deteccion::Lectura;

const CONSENTIMIENTOS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

/// Clave abierta del registro; se cierra al soltarla.
struct Clave(HKEY);

impl Drop for Clave {
    fn drop(&mut self) {
        // SAFETY: el identificador es nuestro y se cierra una sola vez.
        unsafe { RegCloseKey(self.0) };
    }
}

fn utf16(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}

fn resultado(codigo: u32) -> io::Result<()> {
    if codigo == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(codigo as i32))
    }
}

impl Clave {
    fn abrir(padre: HKEY, ruta: &str) -> io::Result<Self> {
        let ruta = utf16(ruta);
        let mut k: HKEY = null_mut();
        // SAFETY: `ruta` termina en NUL y `k` recibe el identificador.
        resultado(unsafe {
            RegOpenKeyExW(padre, ruta.as_ptr(), 0, KEY_READ | KEY_NOTIFY, &mut k)
        })?;
        Ok(Self(k))
    }

    fn subclaves(&self) -> io::Result<Vec<String>> {
        let mut v = Vec::new();
        loop {
            // 255 caracteres es el máximo del nombre de una clave, más el NUL.
            let mut nombre = [0u16; 256];
            let mut n = nombre.len() as u32;
            // SAFETY: `n` indica la capacidad de `nombre`; los demás parámetros son opcionales.
            let r = unsafe {
                RegEnumKeyExW(
                    self.0,
                    v.len() as u32,
                    nombre.as_mut_ptr(),
                    &mut n,
                    null(),
                    null_mut(),
                    null_mut(),
                    null_mut(),
                )
            };
            if r == ERROR_NO_MORE_ITEMS {
                return Ok(v);
            }
            resultado(r)?;
            v.push(String::from_utf16_lossy(&nombre[..n as usize]));
        }
    }

    fn qword(&self, valor: &str) -> io::Result<Option<u64>> {
        let valor = utf16(valor);
        let mut dato = 0u64;
        let mut n = 8u32;
        // SAFETY: `dato` tiene los 8 bytes que exige RRF_RT_REG_QWORD.
        let r = unsafe {
            RegGetValueW(
                self.0,
                null(),
                valor.as_ptr(),
                RRF_RT_REG_QWORD,
                null_mut(),
                (&raw mut dato).cast(),
                &mut n,
            )
        };
        if r == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        resultado(r)?;
        Ok(Some(dato))
    }

    /// Pide que `evento` se active con el próximo cambio dentro de la clave.
    fn avisar_cambio(&self, evento: &Evento) -> io::Result<()> {
        let filtro = REG_NOTIFY_CHANGE_NAME | REG_NOTIFY_CHANGE_LAST_SET;
        // SAFETY: la clave y el evento siguen vivos mientras el aviso está pendiente.
        resultado(unsafe { RegNotifyChangeKeyValue(self.0, 1, filtro, evento.0, 1) })
    }
}

/// Evento de Windows de rearme automático.
struct Evento(HANDLE);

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

/// ¿El uso sigue en curso? Las marcas anteriores al arranque de Windows son restos de un
/// apagado brusco: nadie llegó a escribir la hora de fin.
fn en_uso(inicio: Option<u64>, fin: Option<u64>, arranque: u64) -> bool {
    matches!((inicio, fin), (Some(i), Some(0)) if i > 0 && i >= arranque)
}

/// Hora de arranque como FILETIME (unidades de 100 ns).
fn arranque() -> u64 {
    let mut f = FILETIME {
        dwLowDateTime: 0,
        dwHighDateTime: 0,
    };
    // SAFETY: ambas funciones solo leen relojes del sistema; `f` es una salida válida.
    let encendido_ms = unsafe {
        GetSystemTimeAsFileTime(&mut f);
        GetTickCount64()
    };
    let ahora = (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    ahora.saturating_sub(encendido_ms * 10_000)
}

/// `capacidad` es `webcam` o `microphone`. Las aplicaciones de la tienda cuelgan directamente
/// de ella; las clásicas, de `NonPackaged`.
fn capacidad_en_uso(raiz: &Clave, capacidad: &str) -> io::Result<bool> {
    let base = Clave::abrir(raiz.0, capacidad)?;
    let arranque = arranque();
    let revisar = |padre: &Clave| -> io::Result<bool> {
        for nombre in padre.subclaves()? {
            let app = match Clave::abrir(padre.0, &nombre) {
                Ok(a) => a,
                Err(e) if e.kind() == io::ErrorKind::NotFound => continue, // se desinstaló
                Err(e) => return Err(e),
            };
            if en_uso(
                app.qword("LastUsedTimeStart")?,
                app.qword("LastUsedTimeStop")?,
                arranque,
            ) {
                return Ok(true);
            }
        }
        Ok(false)
    };
    if revisar(&base)? {
        return Ok(true);
    }
    match Clave::abrir(base.0, "NonPackaged") {
        Ok(clasicas) => revisar(&clasicas),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn leer(raiz: &Clave) -> Lectura {
    let una = |capacidad| {
        capacidad_en_uso(raiz, capacidad)
            .inspect_err(|e| tracing::warn!(capacidad, error = %e, "no se pudo consultar el uso"))
            .ok()
    };
    Lectura {
        camara: una("webcam"),
        microfono: una("microphone"),
    }
}

pub fn vigilar(tx: Sender<Lectura>) {
    loop {
        let r = Clave::abrir(HKEY_CURRENT_USER, CONSENTIMIENTOS).and_then(|raiz| {
            let evento = Evento::nuevo()?;
            let mut armado = false; // hay un aviso pendiente: no acumular otro
            loop {
                // Primero el aviso y después la lectura: así no se escapa ningún cambio.
                if !armado {
                    raiz.avisar_cambio(&evento)?;
                }
                if tx.send(leer(&raiz)).is_err() {
                    return Ok(());
                }
                armado = !evento.esperar(RELECTURA);
            }
        });
        let Err(e) = r else { return };
        tracing::warn!(error = %e, "el registro de privacidad no está disponible");
        if tx
            .send(Lectura {
                camara: None,
                microfono: None,
            })
            .is_err()
        {
            return;
        }
        std::thread::sleep(RELECTURA);
    }
}

#[cfg(test)]
mod tests {
    use super::en_uso;

    #[test]
    fn interpreta_las_marcas_de_uso() {
        assert!(en_uso(Some(200), Some(0), 100));
        assert!(!en_uso(Some(200), Some(300), 100));
        assert!(
            !en_uso(Some(50), Some(0), 100),
            "resto de antes del arranque"
        );
        assert!(!en_uso(Some(0), Some(0), 0), "nunca se usó");
        assert!(!en_uso(None, Some(0), 0));
        assert!(!en_uso(Some(200), None, 100));
    }
}
