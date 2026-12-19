//! Inicio automático con la sesión del usuario, con el mecanismo propio de cada sistema:
//! un LaunchAgent en macOS, la clave `Run` en Windows y `autostart` de XDG en Linux.
//! El estado se lee siempre del sistema, que es quien manda.
use std::io;

#[cfg(not(windows))]
mod archivo {
    use std::io;
    use std::path::{Path, PathBuf};

    pub fn ruta(casa: &Path, xdg: Option<PathBuf>) -> PathBuf {
        if cfg!(target_os = "macos") {
            casa.join("Library/LaunchAgents/mx.tecsom.luzly.plist")
        } else {
            xdg.unwrap_or_else(|| casa.join(".config"))
                .join("autostart/luzly.desktop")
        }
    }

    pub fn contenido(exe: &str) -> String {
        if cfg!(target_os = "macos") {
            let exe = exe
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;");
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
	<key>Label</key><string>mx.tecsom.luzly</string>
	<key>ProgramArguments</key><array><string>{exe}</string></array>
	<key>RunAtLoad</key><true/>
	<key>ProcessType</key><string>Interactive</string>
	<key>LimitLoadToSessionType</key><string>Aqua</string>
</dict>
</plist>
"#
            )
        } else {
            // Reglas de citado de la especificación Desktop Entry.
            let exe = exe
                .replace('\\', r"\\\\")
                .replace('"', r#"\\""#)
                .replace('`', r"\\`")
                .replace('$', r"\\$")
                .replace('%', "%%");
            format!(
                "[Desktop Entry]\nType=Application\nName=Luzly\nComment=Disponibilidad de la oficina\nExec=\"{exe}\"\nIcon=luzly\nTerminal=false\nX-GNOME-Autostart-enabled=true\n"
            )
        }
    }

    fn actual() -> io::Result<PathBuf> {
        let casa = std::env::var_os("HOME").ok_or_else(|| io::Error::other("falta HOME"))?;
        Ok(ruta(
            Path::new(&casa),
            std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from),
        ))
    }

    pub fn activado() -> bool {
        actual().is_ok_and(|r| r.exists())
    }

    pub fn activar(exe: &str) -> io::Result<()> {
        let r = actual()?;
        if let Some(carpeta) = r.parent() {
            std::fs::create_dir_all(carpeta)?;
        }
        std::fs::write(r, contenido(exe))
    }

    pub fn desactivar() -> io::Result<()> {
        match std::fs::remove_file(actual()?) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    }
}

#[cfg(windows)]
mod archivo {
    use std::io;
    use std::ptr::null_mut;

    use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows_sys::Win32::System::Registry::{
        HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ, RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
    };

    fn utf16(s: &str) -> Vec<u16> {
        s.encode_utf16().chain([0]).collect()
    }

    fn clave() -> (Vec<u16>, Vec<u16>) {
        (
            utf16(r"Software\Microsoft\Windows\CurrentVersion\Run"),
            utf16("Luzly"),
        )
    }

    pub fn activado() -> bool {
        let (ruta, nombre) = clave();
        // SAFETY: cadenas terminadas en NUL; sin buffer solo se comprueba que el valor exista.
        let r = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                ruta.as_ptr(),
                nombre.as_ptr(),
                RRF_RT_REG_SZ,
                null_mut(),
                null_mut(),
                null_mut(),
            )
        };
        r == ERROR_SUCCESS
    }

    pub fn activar(exe: &str) -> io::Result<()> {
        let (ruta, nombre) = clave();
        let valor = utf16(&format!("\"{exe}\""));
        // SAFETY: cadenas terminadas en NUL y tamaño en bytes del valor, incluido el NUL.
        let r = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                ruta.as_ptr(),
                nombre.as_ptr(),
                REG_SZ,
                valor.as_ptr().cast(),
                (valor.len() * 2) as u32,
            )
        };
        if r == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(r as i32))
        }
    }

    pub fn desactivar() -> io::Result<()> {
        let (ruta, nombre) = clave();
        // SAFETY: cadenas terminadas en NUL.
        match unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, ruta.as_ptr(), nombre.as_ptr()) } {
            ERROR_SUCCESS | ERROR_FILE_NOT_FOUND => Ok(()),
            r => Err(io::Error::from_raw_os_error(r as i32)),
        }
    }
}

pub use archivo::activado;

pub fn cambiar(activar: bool) -> io::Result<()> {
    if !activar {
        return archivo::desactivar();
    }
    // En un AppImage el ejecutable es temporal; la variable apunta al archivo de verdad.
    let exe = match std::env::var_os("APPIMAGE").filter(|_| cfg!(target_os = "linux")) {
        Some(a) => a.into(),
        None => std::env::current_exe()?,
    };
    let exe = exe
        .to_str()
        .ok_or_else(|| io::Error::other("la ruta del programa no es UTF-8"))?;
    archivo::activar(exe)
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::archivo::contenido;

    #[test]
    fn las_rutas_con_caracteres_especiales_se_escapan() {
        let c = contenido("/Apps & más/Luz $1/luz");
        if cfg!(target_os = "macos") {
            assert!(c.contains("<string>/Apps &amp; más/Luz $1/luz</string>"));
        } else {
            assert!(c.contains(r#"Exec="/Apps & más/Luz \\$1/luz""#));
        }
    }
}
