//! Marcas de uso que Windows anota en el registro (es lo que muestra Configuración →
//! Privacidad). Mientras dura el uso, `LastUsedTimeStop` vale 0.
use std::io;
use std::ptr::{null, null_mut};

use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_NO_MORE_ITEMS, ERROR_SUCCESS, FILETIME,
};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_LAST_SET,
    REG_NOTIFY_CHANGE_NAME, RRF_RT_REG_QWORD, RegCloseKey, RegEnumKeyExW, RegGetValueW,
    RegNotifyChangeKeyValue, RegOpenKeyExW,
};
use windows_sys::Win32::System::SystemInformation::{GetSystemTimeAsFileTime, GetTickCount64};

use super::Evento;
use crate::deteccion::{Dispositivo, Testigo};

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

/// Programas que están usando `capacidad` (`webcam` o `microphone`). Las aplicaciones de la
/// tienda cuelgan directamente de ella; las clásicas, de `NonPackaged`.
fn en_curso(raiz: &Clave, capacidad: &str) -> io::Result<Vec<String>> {
    let base = Clave::abrir(raiz.0, capacidad)?;
    let mut padres = vec![base];
    match Clave::abrir(padres[0].0, "NonPackaged") {
        Ok(clasicas) => padres.push(clasicas),
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e),
    }
    let arranque = arranque();
    let mut programas = Vec::new();
    for padre in &padres {
        for nombre in padre.subclaves()? {
            let marcas = Clave::abrir(padre.0, &nombre)
                .and_then(|a| Ok((a.qword("LastUsedTimeStart")?, a.qword("LastUsedTimeStop")?)));
            match marcas {
                Ok((inicio, fin)) if en_uso(inicio, fin, arranque) => {
                    programas.push(nombre.rsplit('#').next().unwrap_or_default().to_owned());
                }
                Ok(_) => {}
                // Una entrada ilegible no puede tapar a las demás.
                Err(e) => tracing::debug!(%nombre, error = %e, "marca de uso ilegible"),
            }
        }
    }
    Ok(programas)
}

pub struct Registro {
    raiz: Option<Clave>,
}

impl Registro {
    pub fn new() -> Self {
        Self { raiz: None }
    }

    /// Vuelve a abrir la clave en la próxima lectura. Cerrarla descarta los avisos pendientes,
    /// que de otro modo se acumularían con cada relectura.
    pub fn renovar(&mut self) {
        self.raiz = None;
    }

    /// Lee las marcas y pide que `evento` se active con el próximo cambio.
    pub fn leer(&mut self, evento: &Evento) -> Vec<Testigo> {
        if self.raiz.is_none() {
            self.raiz = Clave::abrir(HKEY_CURRENT_USER, CONSENTIMIENTOS)
                .inspect_err(|e| tracing::warn!(error = %e, "sin registro de privacidad"))
                .ok();
        }
        let una = |raiz: Option<&Clave>, capacidad: &str, d| {
            let p = raiz.and_then(|r| {
                en_curso(r, capacidad)
                    .inspect_err(|e| tracing::warn!(capacidad, error = %e, "sin marcas de uso"))
                    .ok()
            });
            Testigo::nuevo("registro", d, p)
        };
        // Primero el aviso y después la lectura: así no se escapa ningún cambio.
        if let Some(raiz) = &self.raiz
            && let Err(e) = raiz.avisar_cambio(evento)
        {
            tracing::warn!(error = %e, "sin avisos del registro; lo cubre la relectura");
        }
        let raiz = self.raiz.as_ref();
        vec![
            una(raiz, "webcam", Dispositivo::Camara),
            una(raiz, "microphone", Dispositivo::Microfono),
        ]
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
