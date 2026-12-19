//! Configuración local: identidad de esta instalación y dispositivo elegido.
//!
//! El nombre y el color autoritativos están en el ESP32; aquí no se duplican.
use std::fs::{self, File, TryLockError};
use std::io::{self, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dispositivo {
    /// Identificador estable que publica el ESP32; sirve para reencontrarlo si cambia de IP.
    pub id: String,
    /// `host` o `host:puerto`.
    pub direccion: String,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ajustes {
    /// UUID de esta instalación.
    pub id: String,
    /// Secreto que demuestra ante el ESP32 que somos ese usuario.
    pub token: String,
    /// `None` hasta completar el registro.
    #[serde(default)]
    pub dispositivo: Option<Dispositivo>,
}

impl std::fmt::Debug for Ajustes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ajustes")
            .field("id", &self.id)
            .field("dispositivo", &self.dispositivo)
            .finish_non_exhaustive()
    }
}

impl Ajustes {
    /// Identidad nueva con 122 + 128 bits aleatorios del sistema.
    pub fn nuevos() -> io::Result<Self> {
        let mut b = [0u8; 32];
        getrandom::fill(&mut b).map_err(|e| io::Error::other(e.to_string()))?;
        b[6] = (b[6] & 0x0f) | 0x40; // UUID versión 4
        b[8] = (b[8] & 0x3f) | 0x80;
        let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
        Ok(Self {
            id: format!(
                "{}-{}-{}-{}-{}",
                &hex[..8],
                &hex[8..12],
                &hex[12..16],
                &hex[16..20],
                &hex[20..32]
            ),
            token: hex[32..].to_owned(),
            dispositivo: None,
        })
    }

    /// Lee los ajustes o crea una identidad nueva. Un archivo dañado se aparta, no se borra.
    pub fn cargar(carpeta: &Path) -> io::Result<Self> {
        let ruta = carpeta.join(ARCHIVO);
        match fs::read(&ruta) {
            Ok(datos) => match serde_json::from_slice(&datos) {
                Ok(a) => return Ok(a),
                Err(e) => {
                    tracing::error!(error = %e, "ajustes dañados; se aparta el archivo y se crea otra identidad");
                    fs::rename(&ruta, carpeta.join("ajustes.danado.json"))?;
                }
            },
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e),
        }
        let a = Self::nuevos()?;
        a.guardar(carpeta)?;
        Ok(a)
    }

    /// Escritura atómica: nunca deja un archivo a medias.
    pub fn guardar(&self, carpeta: &Path) -> io::Result<()> {
        let temporal = carpeta.join("ajustes.tmp");
        let mut opciones = fs::OpenOptions::new();
        opciones.write(true).create(true).truncate(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut opciones, 0o600);
        let mut f = opciones.open(&temporal)?;
        f.write_all(&serde_json::to_vec_pretty(self)?)?;
        f.sync_all()?;
        fs::rename(temporal, carpeta.join(ARCHIVO))
    }
}

const ARCHIVO: &str = "ajustes.json";
const CARPETA: &str = "Luzly";

/// Carpeta de datos del usuario. `LUZLY_DIR` la reemplaza (pruebas con varias instancias).
pub fn carpeta() -> io::Result<PathBuf> {
    let variable = |n: &str| {
        std::env::var_os(n)
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    };
    let base = if let Some(d) = variable("LUZLY_DIR") {
        Some(d)
    } else if cfg!(target_os = "macos") {
        variable("HOME").map(|h| h.join("Library/Application Support").join(CARPETA))
    } else if cfg!(windows) {
        variable("APPDATA").map(|d| d.join(CARPETA))
    } else {
        variable("XDG_CONFIG_HOME")
            .or_else(|| variable("HOME").map(|h| h.join(".config")))
            .map(|d| d.join("luzly"))
    };
    let d = base.ok_or_else(|| io::Error::other("no se encontró la carpeta del usuario"))?;
    fs::create_dir_all(&d)?;
    Ok(d)
}

/// Candado de instancia única. `None` si ya hay otra en marcha. El sistema lo suelta al
/// terminar el proceso, aunque termine mal.
pub fn instancia_unica(carpeta: &Path) -> io::Result<Option<File>> {
    let f = File::create(carpeta.join("instancia.lock"))?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(TryLockError::WouldBlock) => Ok(None),
        Err(TryLockError::Error(e)) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luz_nucleo::protocolo::{es_token, es_uuid};

    fn temporal(nombre: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("luz-{}-{nombre}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn la_identidad_es_valida_y_persiste() {
        let d = temporal("ajustes");
        let mut a = Ajustes::cargar(&d).unwrap();
        assert!(es_uuid(&a.id) && es_token(&a.token));
        a.dispositivo = Some(Dispositivo {
            id: "Luz-1".into(),
            direccion: "10.0.0.2".into(),
        });
        a.guardar(&d).unwrap();
        assert_eq!(Ajustes::cargar(&d).unwrap(), a);
        assert!(
            !format!("{a:?}").contains(&a.token),
            "el token no debe llegar a los registros"
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(
                fs::metadata(d.join(ARCHIVO)).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
        fs::write(d.join(ARCHIVO), "{roto").unwrap();
        assert_ne!(Ajustes::cargar(&d).unwrap().id, a.id);
        assert!(d.join("ajustes.danado.json").exists());
        fs::remove_dir_all(d).unwrap();
    }

    #[test]
    fn solo_una_instancia() {
        let d = temporal("candado");
        let primera = instancia_unica(&d).unwrap();
        assert!(primera.is_some());
        assert!(instancia_unica(&d).unwrap().is_none());
        drop(primera);
        assert!(instancia_unica(&d).unwrap().is_some());
        fs::remove_dir_all(d).unwrap();
    }
}
