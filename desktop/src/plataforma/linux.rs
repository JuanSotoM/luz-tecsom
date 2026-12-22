//! Linux.
//!
//! - Micrófono: protocolo de PulseAudio, que también ofrece PipeWire (`pipewire-pulse`), por
//!   eventos y con dos preguntas independientes: si algún micrófono está en marcha y si algún
//!   programa graba de él. Se excluyen los monitores de salida (grabar lo que suena no es usar
//!   el micrófono). Si no hay servidor de sonido, se consulta a ALSA.
//! - Cámara: V4L2 no informa su uso. `inotify` avisa cuándo se abre o cierra `/dev/video*` y
//!   entonces se busca en `/proc` quién la tiene abierta. Solo son visibles los procesos del
//!   propio usuario.
use std::collections::HashMap;
use std::ffi::{CString, OsStr, OsString};
use std::io::{self, BufReader};
use std::os::unix::net::UnixStream;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Sender, channel};
use std::time::{Duration, Instant};

use inotify::{EventMask, Inotify, WatchMask};
use pulseaudio::protocol::{
    self, Command, SourceInfo, SourceOutputInfo, SourceState, SubscriptionMask,
};

use crate::deteccion::{Dispositivo, Lectura, Testigo};

const REINTENTO: Duration = Duration::from_secs(15);
const CONSULTA_ALSA: Duration = Duration::from_secs(2);

/// Recibe lo que ve un vigilante; devuelve `false` si ya nadie escucha.
type Avisar<'a> = dyn FnMut(Vec<Testigo>) -> bool + 'a;

pub fn vigilar(tx: Sender<Lectura>) {
    let (parcial, partes) = channel();
    let mic = parcial.clone();
    std::thread::spawn(move || {
        repetir(
            &mut |t| mic.send((Dispositivo::Microfono, t)).is_ok(),
            vigilar_microfono,
            |avisar| {
                // Sin servidor de sonido solo queda ALSA; se reintenta con el servidor al terminar.
                let fin = Instant::now() + REINTENTO;
                let mut sigue = true;
                while sigue && Instant::now() < fin {
                    let p = alsa_en_uso(Path::new("/proc/asound"));
                    sigue = avisar(vec![Testigo::nuevo("alsa", Dispositivo::Microfono, p)]);
                    std::thread::sleep(CONSULTA_ALSA);
                }
                sigue
            },
        );
    });
    std::thread::spawn(move || {
        repetir(
            &mut |t| parcial.send((Dispositivo::Camara, t)).is_ok(),
            |avisar| vigilar_camara(Path::new("/dev"), avisar),
            |avisar| {
                let sigue = avisar(vec![Testigo::nuevo("v4l2", Dispositivo::Camara, None)]);
                std::thread::sleep(REINTENTO);
                sigue
            },
        );
    });
    let (mut camara, mut microfono) = (None, None);
    for (dispositivo, testigos) in partes {
        match dispositivo {
            Dispositivo::Camara => camara = Some(testigos),
            Dispositivo::Microfono => microfono = Some(testigos),
        }
        // La primera lectura se entrega completa, para no arrancar en «desconocido» sin motivo.
        if let (Some(c), Some(m)) = (&camara, &microfono) {
            let testigos = c.iter().chain(m).cloned().collect();
            if tx.send(Lectura { testigos }).is_err() {
                return;
            }
        }
    }
}

/// Mantiene vivo un vigilante: si falla, cubre `mientras` y lo reintenta.
fn repetir(
    avisar: &mut Avisar,
    vigilante: impl Fn(&mut Avisar) -> io::Result<()>,
    mientras: impl Fn(&mut Avisar) -> bool,
) {
    loop {
        if let Err(e) = vigilante(avisar) {
            tracing::warn!(error = %e, "detección interrumpida; se reintenta");
        }
        if !mientras(avisar) {
            return;
        }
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

    fn grabaciones(&mut self) -> io::Result<Vec<SourceOutputInfo>> {
        self.enviar(&Command::GetSourceOutputInfoList)?;
        let r = protocol::read_reply_message::<protocol::SourceOutputInfoList>(
            &mut self.s,
            self.version,
        );
        Ok(r.map_err(otro)?.1)
    }

    fn fuentes(&mut self) -> io::Result<Vec<SourceInfo>> {
        self.enviar(&Command::GetSourceInfoList)?;
        let (_, r) =
            protocol::read_reply_message::<protocol::SourceInfoList>(&mut self.s, self.version)
                .map_err(otro)?;
        Ok(r)
    }
}

/// Las dos formas de ver una grabación: el micrófono en marcha y el programa que graba.
fn testigos_microfono(fuentes: &[SourceInfo], grabaciones: &[SourceOutputInfo]) -> Vec<Testigo> {
    let microfonos: Vec<&SourceInfo> = fuentes
        .iter()
        .filter(|f| f.monitor_of_sink_index.is_none())
        .collect();
    let en_marcha = microfonos.iter().any(|f| f.state == SourceState::Running);
    let programas = grabaciones
        .iter()
        .filter(|g| !g.corked && microfonos.iter().any(|f| f.index == g.source_index))
        .map(|g| {
            let nombre = g.props.get(protocol::Prop::ApplicationName).unwrap_or(b"?");
            String::from_utf8_lossy(nombre)
                .trim_end_matches('\0')
                .to_owned()
        })
        .collect();
    vec![
        Testigo {
            mecanismo: "fuentes",
            dispositivo: Dispositivo::Microfono,
            en_uso: Some(en_marcha),
            programas: Vec::new(),
        },
        Testigo::nuevo("grabaciones", Dispositivo::Microfono, Some(programas)),
    ]
}

fn vigilar_microfono(avisar: &mut Avisar) -> io::Result<()> {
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
        let testigos = testigos_microfono(&consultas.fuentes()?, &consultas.grabaciones()?);
        if anterior.as_ref() != Some(&testigos) {
            anterior = Some(testigos.clone());
            if !avisar(testigos) {
                return Ok(());
            }
        }
        protocol::read_command_message(&mut eventos.s, eventos.version).map_err(otro)?;
    }
}

/// Grabaciones abiertas directamente en ALSA: `card*/pcm*c/sub*/status`.
fn alsa_en_uso(raiz: &Path) -> Option<Vec<String>> {
    let entradas = |d: &Path, empieza: &str, termina: &str| -> Option<Vec<PathBuf>> {
        let nombre_ok = |n: &str| n.starts_with(empieza) && n.ends_with(termina);
        let e = std::fs::read_dir(d).ok()?.flatten();
        Some(
            e.filter(|e| e.file_name().to_str().is_some_and(nombre_ok))
                .map(|e| e.path())
                .collect(),
        )
    };
    let mut en_uso = Vec::new();
    for tarjeta in entradas(raiz, "card", "")? {
        for pcm in entradas(&tarjeta, "pcm", "c").unwrap_or_default() {
            for sub in entradas(&pcm, "sub", "").unwrap_or_default() {
                let estado = std::fs::read_to_string(sub.join("status")).unwrap_or_default();
                if estado.lines().any(|l| l.trim_end() == "state: RUNNING") {
                    en_uso.push("ALSA".to_owned());
                }
            }
        }
    }
    Some(en_uso)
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

/// Procesos visibles que tienen abierta alguna de estas rutas.
fn quien_abre(rutas: &[PathBuf]) -> io::Result<Vec<String>> {
    let mut v = Vec::new();
    if rutas.is_empty() {
        return Ok(v);
    }
    for p in std::fs::read_dir("/proc")?.flatten() {
        let es_proceso = |n: &str| n.bytes().all(|b| b.is_ascii_digit());
        if !p.file_name().to_str().is_some_and(es_proceso) {
            continue;
        }
        // Los procesos ajenos o recién terminados no se pueden leer: se omiten.
        let Ok(fds) = std::fs::read_dir(p.path().join("fd")) else {
            continue;
        };
        let abre = |fd: std::fs::DirEntry| {
            std::fs::read_link(fd.path()).is_ok_and(|destino| rutas.contains(&destino))
        };
        if fds.flatten().any(abre) {
            let nombre = std::fs::read_to_string(p.path().join("comm")).unwrap_or_default();
            v.push(nombre.trim_end().to_owned());
        }
    }
    Ok(v)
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

fn vigilar_camara(dev: &Path, avisar: &mut Avisar) -> io::Result<()> {
    let mut avisos = Inotify::init()?;
    // Vigilar la carpeta informa de aperturas y cierres de sus archivos, y de cámaras que se
    // conectan o desconectan, sin abrir ningún dispositivo.
    let eventos = WatchMask::OPEN | WatchMask::CLOSE | WatchMask::CREATE | WatchMask::DELETE;
    avisos.watches().add(dev, eventos)?;
    let mut buf = [0u8; 4096];
    let mut aperturas = Aperturas::default();
    let mut anterior = None;
    loop {
        let quien = quien_abre(&camaras(dev)?)?;
        // Alguien la abrió, pero no se ve quién: no se puede afirmar que esté en reposo.
        let oculto = quien.is_empty() && aperturas.alguna();
        let uso = Testigo::nuevo("v4l2", Dispositivo::Camara, (!oculto).then_some(quien));
        if anterior.as_ref() != Some(&uso) {
            anterior = Some(uso.clone());
            if !avisar(vec![uso]) {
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
    fn grabaciones_directas_en_alsa() {
        let raiz = std::env::temp_dir().join(format!("luz-asound-{}", std::process::id()));
        let sub = |pcm: &str| raiz.join("card0").join(pcm).join("sub0");
        for (pcm, estado) in [("pcm0p", "state: RUNNING\n"), ("pcm0c", "closed\n")] {
            std::fs::create_dir_all(sub(pcm)).unwrap();
            std::fs::write(sub(pcm).join("status"), estado).unwrap();
        }
        assert_eq!(alsa_en_uso(&raiz), Some(vec![]), "reproducir no cuenta");
        std::fs::write(
            sub("pcm0c").join("status"),
            "state: RUNNING\nowner_pid : 1\n",
        )
        .unwrap();
        assert_eq!(alsa_en_uso(&raiz).map(|v| v.len()), Some(1));
        std::fs::remove_dir_all(&raiz).unwrap();
        assert_eq!(alsa_en_uso(&raiz), None);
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
        std::thread::spawn(move || vigilar_camara(&d, &mut |v| tx.send(v[0].en_uso).is_ok()));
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
        // Espera a que cada mecanismo, por separado, diga lo esperado.
        let hasta = |esperado: bool| {
            let fin = Instant::now() + Duration::from_secs(15);
            while let Ok(v) = rx.recv_timeout(fin.saturating_duration_since(Instant::now())) {
                if v.len() == 2 && v.iter().all(|t| t.en_uso == Some(esperado)) {
                    return v;
                }
            }
            panic!("los dos mecanismos debían decir {esperado}");
        };
        hasta(false);
        let mut monitor = grabar("luz_salida.monitor");
        std::thread::sleep(Duration::from_secs(2));
        assert!(
            rx.try_iter().flatten().all(|t| t.en_uso == Some(false)),
            "grabar la salida no es usar el micrófono"
        );
        let mut mic = grabar("luz_mic");
        assert!(!hasta(true)[1].programas.is_empty(), "se sabe quién graba");
        mic.kill().unwrap();
        mic.wait().unwrap();
        hasta(false);
        monitor.kill().unwrap();
        monitor.wait().unwrap();
    }
}
