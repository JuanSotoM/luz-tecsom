//! Linux.
//!
//! - Micrófono: protocolo de PulseAudio, que también ofrece PipeWire (`pipewire-pulse`). Una
//!   fuente «Running» tiene al menos una grabación en curso. Se excluyen los monitores de
//!   salida (grabar lo que suena no es usar el micrófono). Por eventos.
//! - Cámara: V4L2 no informa su uso. `inotify` avisa cuándo se abre o cierra `/dev/video*` y
//!   entonces se busca en `/proc` quién la tiene abierta. Solo son visibles los procesos del
//!   propio usuario.
use std::collections::HashMap;
use std::ffi::{CString, OsStr, OsString};
use std::io::{self, BufReader};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;

use inotify::{EventMask, Inotify, WatchMask};
use pulseaudio::protocol::{self, Command, SourceInfo, SourceState, SubscriptionMask};

use crate::deteccion::Lectura;

const REINTENTO: Duration = Duration::from_secs(15);

enum Parte {
    Camara(Option<bool>),
    Microfono(Option<bool>),
}

pub fn vigilar(tx: Sender<Lectura>) {
    let (parcial, partes) = channel();
    let mic = parcial.clone();
    std::thread::spawn(move || {
        repetir(&mic, Parte::Microfono, vigilar_microfono);
    });
    std::thread::spawn(move || {
        repetir(&parcial, Parte::Camara, |avisar| {
            vigilar_camara(Path::new("/dev"), avisar)
        });
    });
    let mut l = Lectura {
        camara: None,
        microfono: None,
    };
    let mut faltan = (true, true);
    for p in partes {
        match p {
            Parte::Camara(v) => (l.camara, faltan.0) = (v, false),
            Parte::Microfono(v) => (l.microfono, faltan.1) = (v, false),
        }
        // La primera lectura se entrega completa, para no arrancar en «desconocido» sin motivo.
        if faltan == (false, false) && tx.send(l).is_err() {
            return;
        }
    }
}

/// Mantiene vivo un vigilante: si falla, el dato pasa a desconocido y se reintenta.
fn repetir(
    tx: &Sender<Parte>,
    parte: fn(Option<bool>) -> Parte,
    f: impl Fn(&mut dyn FnMut(Option<bool>) -> bool) -> io::Result<()>,
) {
    loop {
        let r = f(&mut |v| tx.send(parte(v)).is_ok());
        if let Err(e) = r {
            tracing::warn!(error = %e, "detección interrumpida; se reintenta");
        }
        if tx.send(parte(None)).is_err() {
            return;
        }
        std::thread::sleep(REINTENTO);
    }
}

// ----- Micrófono ----------------------------------------------------------------------------

fn otro(e: impl std::fmt::Display) -> io::Error {
    io::Error::other(e.to_string())
}

/// Conversación síncrona con el servidor de sonido.
struct Pulso {
    s: BufReader<UnixStream>,
    version: u16,
    secuencia: u32,
}

impl Pulso {
    fn conectar() -> io::Result<Self> {
        let ruta = pulseaudio::socket_path_from_env()
            .ok_or_else(|| otro("no hay PulseAudio ni PipeWire"))?;
        let cookie = pulseaudio::cookie_path_from_env()
            .and_then(|r| std::fs::read(r).ok())
            .unwrap_or_default();
        let mut p = Self {
            s: BufReader::new(UnixStream::connect(ruta)?),
            version: protocol::MAX_VERSION,
            secuencia: 0,
        };
        p.s.get_ref()
            .set_read_timeout(Some(Duration::from_secs(5)))?;
        let auth = protocol::AuthParams {
            version: protocol::MAX_VERSION,
            supports_shm: false,
            supports_memfd: false,
            cookie,
        };
        p.enviar(&Command::Auth(auth))?;
        let (_, r) = protocol::read_reply_message::<protocol::AuthReply>(&mut p.s, p.version)
            .map_err(otro)?;
        p.version = p.version.min(r.version);
        let mut props = protocol::Props::new();
        props.set(protocol::Prop::ApplicationName, CString::new("Luzly")?);
        p.enviar(&Command::SetClientName(props))?;
        protocol::read_reply_message::<protocol::SetClientNameReply>(&mut p.s, p.version)
            .map_err(otro)?;
        Ok(p)
    }

    fn enviar(&mut self, c: &Command) -> io::Result<()> {
        self.secuencia += 1;
        protocol::write_command_message(self.s.get_mut(), self.secuencia, c, self.version)
            .map_err(otro)
    }

    fn fuentes(&mut self) -> io::Result<Vec<SourceInfo>> {
        self.enviar(&Command::GetSourceInfoList)?;
        let (_, r) =
            protocol::read_reply_message::<protocol::SourceInfoList>(&mut self.s, self.version)
                .map_err(otro)?;
        Ok(r)
    }
}

fn microfono_en_uso(fuentes: &[SourceInfo]) -> bool {
    fuentes
        .iter()
        .any(|f| f.monitor_of_sink_index.is_none() && f.state == SourceState::Running)
}

fn vigilar_microfono(avisar: &mut dyn FnMut(Option<bool>) -> bool) -> io::Result<()> {
    // Una conexión para los eventos y otra para las consultas: así un evento nunca se cruza
    // con la respuesta a una consulta.
    let mut eventos = Pulso::conectar()?;
    eventos.enviar(&Command::Subscribe(
        SubscriptionMask::SOURCE | SubscriptionMask::SOURCE_OUTPUT,
    ))?;
    protocol::read_ack_message(&mut eventos.s).map_err(otro)?;
    eventos.s.get_ref().set_read_timeout(None)?;
    let mut consultas = Pulso::conectar()?;
    let mut anterior = None;
    loop {
        let uso = microfono_en_uso(&consultas.fuentes()?);
        if anterior != Some(uso) {
            anterior = Some(uso);
            if !avisar(Some(uso)) {
                return Ok(());
            }
        }
        protocol::read_command_message(&mut eventos.s, eventos.version).map_err(otro)?;
    }
}

// ----- Cámara -------------------------------------------------------------------------------

fn es_camara(nombre: &str) -> bool {
    nombre
        .strip_prefix("video")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

fn camaras(dev: &Path) -> io::Result<Vec<PathBuf>> {
    let mut v = Vec::new();
    for e in std::fs::read_dir(dev)? {
        let e = e?;
        if e.file_name().to_str().is_some_and(es_camara) {
            v.push(e.path());
        }
    }
    Ok(v)
}

/// ¿Algún proceso visible tiene abierta una de estas rutas?
fn abierta(rutas: &[PathBuf]) -> io::Result<bool> {
    if rutas.is_empty() {
        return Ok(false);
    }
    for p in std::fs::read_dir("/proc")?.flatten() {
        if !p
            .file_name()
            .to_str()
            .is_some_and(|n| n.bytes().all(|b| b.is_ascii_digit()))
        {
            continue;
        }
        // Los procesos ajenos o recién terminados no se pueden leer: se omiten.
        let Ok(fds) = std::fs::read_dir(p.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            if std::fs::read_link(fd.path()).is_ok_and(|destino| rutas.contains(&destino)) {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

/// Aperturas que siguen sin cerrarse desde que se vigila, por cámara.
#[derive(Default)]
struct Aperturas(HashMap<OsString, u32>);

impl Aperturas {
    fn anotar(&mut self, nombre: &OsStr, que: EventMask) {
        let n = self.0.entry(nombre.to_owned()).or_default();
        if que.contains(EventMask::OPEN) {
            *n += 1;
        } else if que.contains(EventMask::DELETE) {
            *n = 0;
        } else if que.intersects(EventMask::CLOSE_WRITE | EventMask::CLOSE_NOWRITE) {
            *n = n.saturating_sub(1); // pudo abrirse antes de empezar a vigilar
        }
    }

    fn alguna(&self) -> bool {
        self.0.values().any(|n| *n > 0)
    }
}

fn vigilar_camara(dev: &Path, avisar: &mut dyn FnMut(Option<bool>) -> bool) -> io::Result<()> {
    let mut avisos = Inotify::init()?;
    // Vigilar la carpeta informa de aperturas y cierres de sus archivos, y de cámaras que se
    // conectan o desconectan, sin abrir ningún dispositivo.
    let eventos = WatchMask::OPEN | WatchMask::CLOSE | WatchMask::CREATE | WatchMask::DELETE;
    avisos.watches().add(dev, eventos)?;
    let mut buf = [0u8; 4096];
    let mut aperturas = Aperturas::default();
    let mut anterior = None;
    loop {
        let uso = match abierta(&camaras(dev)?)? {
            true => Some(true),
            // Alguien la abrió, pero no se ve quién: no se puede afirmar que esté en reposo.
            false if aperturas.alguna() => None,
            false => Some(false),
        };
        if anterior != Some(uso) {
            anterior = Some(uso);
            if !avisar(uso) {
                return Ok(());
            }
        }
        // /dev tiene mucha actividad ajena (null, tty, pts…): se ignora sin recorrer /proc.
        let mut interesa = false;
        while !interesa {
            for e in avisos.read_events_blocking(&mut buf)? {
                if e.mask.contains(EventMask::Q_OVERFLOW) {
                    // Se perdieron eventos: la cuenta ya no vale y hay que volver a mirar.
                    aperturas = Aperturas::default();
                    interesa = true;
                } else if let Some(n) = e.name.filter(|n| n.to_str().is_some_and(es_camara)) {
                    aperturas.anotar(n, e.mask);
                    interesa = true;
                }
            }
        }
        // Enumerar cámaras produce ráfagas de aperturas: se atienden juntas.
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;

    #[test]
    fn cuenta_de_aperturas() {
        let mut a = Aperturas::default();
        let v = OsStr::new("video0");
        a.anotar(v, EventMask::CLOSE_NOWRITE); // abierta antes de vigilar
        a.anotar(v, EventMask::OPEN);
        a.anotar(v, EventMask::OPEN);
        a.anotar(v, EventMask::CLOSE_WRITE);
        assert!(a.alguna());
        a.anotar(v, EventMask::CLOSE_NOWRITE);
        assert!(!a.alguna());
        a.anotar(v, EventMask::OPEN);
        a.anotar(v, EventMask::DELETE);
        assert!(!a.alguna());
    }

    #[test]
    fn nombres_de_camara() {
        assert!(es_camara("video0") && es_camara("video12"));
        assert!(
            !es_camara("video") && !es_camara("videoX") && !es_camara("null") && !es_camara("v4l")
        );
    }

    /// Mismo mecanismo que con una cámara real, sobre un archivo normal llamado `video0`.
    #[test]
    fn detecta_apertura_y_cierre_por_eventos() {
        let dev = std::env::temp_dir().join(format!("luz-dev-{}", std::process::id()));
        std::fs::create_dir_all(&dev).unwrap();
        let dev = dev.canonicalize().unwrap();
        std::fs::write(dev.join("video0"), "").unwrap();
        let (tx, rx) = mpsc::channel();
        let d = dev.clone();
        std::thread::spawn(move || vigilar_camara(&d, &mut |v| tx.send(v).is_ok()));
        let leer = || rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert_eq!(leer(), Some(false));
        let f = std::fs::File::open(dev.join("video0")).unwrap();
        assert_eq!(leer(), Some(true));
        drop(f);
        assert_eq!(leer(), Some(false));
        std::fs::remove_dir_all(dev).unwrap();
    }

    /// Necesita un servidor de sonido: `cargo test -- --ignored` (lo ejecuta la CI de Linux).
    /// `pactl`/`parec` crean una fuente virtual y graban de ella.
    #[test]
    #[ignore = "necesita PulseAudio o PipeWire"]
    fn detecta_el_microfono_y_no_los_monitores() {
        use std::process::{Child, Command as Proceso, Stdio};
        let grabar = |fuente: &str| -> Child {
            Proceso::new("parec")
                .args(["-d", fuente])
                .stdout(Stdio::null())
                .spawn()
                .unwrap()
        };
        let cargar = |args: &[&str]| {
            assert!(
                Proceso::new("pactl")
                    .arg("load-module")
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            )
        };
        cargar(&["module-null-sink", "sink_name=luz_salida"]);
        cargar(&[
            "module-remap-source",
            "source_name=luz_mic",
            "master=luz_salida.monitor",
        ]);
        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || vigilar_microfono(&mut |v| tx.send(v).is_ok()));
        let leer = || rx.recv_timeout(Duration::from_secs(15)).ok();
        assert_eq!(leer(), Some(Some(false)));
        let mut monitor = grabar("luz_salida.monitor");
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(3)).ok(),
            None,
            "grabar la salida no es usar el micrófono"
        );
        let mut mic = grabar("luz_mic");
        assert_eq!(leer(), Some(Some(true)));
        mic.kill().unwrap();
        mic.wait().unwrap();
        assert_eq!(leer(), Some(Some(false)));
        monitor.kill().unwrap();
        monitor.wait().unwrap();
    }
}
