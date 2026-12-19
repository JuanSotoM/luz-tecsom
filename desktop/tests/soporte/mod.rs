//! Simulador del ESP32: la lógica real del firmware (`luz_nucleo::servidor`) detrás de un
//! servidor HTTP/WebSocket de escritorio, con fallos que se pueden provocar a voluntad.
//! Solo existe en pruebas y ejemplos; la aplicación no incluye ningún servidor.
#![allow(dead_code)]
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures_util::{SinkExt, StreamExt};
use luz_nucleo::protocolo::*;
use luz_nucleo::servidor::{Entrada, Salida, Servidor};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::JoinHandle;
use tokio_tungstenite::tungstenite::Message;

pub const CLAVE: &str = "clave-de-prueba";

struct Interno {
    servidor: Servidor,
    canales: HashMap<u32, UnboundedSender<Option<String>>>,
    siguiente: u32,
}

pub struct Simulador {
    interno: Mutex<Interno>,
    inicio: Instant,
    pub id: String,
    pub dir: SocketAddr,
    tareas: Mutex<Vec<JoinHandle<()>>>,
    // --- Fallos ---
    /// Descarta este número de eventos `cambio` antes de enviarlos.
    pub perder: AtomicU32,
    pub duplicar: AtomicBool,
    /// Deja de responder sin cerrar los sockets.
    pub mudo: AtomicBool,
    pub protocolo: AtomicU32,
}

impl Simulador {
    pub async fn nuevo(id: &str, escuchar: &str, guardado: &[Entrada]) -> Arc<Self> {
        let oyente = TcpListener::bind(escuchar).await.expect("puerto libre");
        let mut azar = [0u8; 16];
        getrandom::fill(&mut azar).unwrap();
        let s = Arc::new(Self {
            interno: Mutex::new(Interno {
                servidor: Servidor::cargar(guardado, azar).0,
                canales: HashMap::new(),
                siguiente: 1,
            }),
            inicio: Instant::now(),
            id: id.into(),
            dir: oyente.local_addr().unwrap(),
            tareas: Mutex::default(),
            perder: AtomicU32::new(0),
            duplicar: AtomicBool::new(false),
            mudo: AtomicBool::new(false),
            protocolo: AtomicU32::new(VERSION),
        });
        let c = s.clone();
        let aceptar = tokio::spawn(async move {
            while let Ok((tcp, _)) = oyente.accept().await {
                let c2 = c.clone();
                let t = tokio::spawn(async move { c2.conexion(tcp).await });
                c.tareas.lock().unwrap().push(t);
            }
        });
        let c = s.clone();
        let tic = tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(200)).await;
                let ahora = c.ahora();
                c.operar(|s| s.tic(ahora));
            }
        });
        s.tareas.lock().unwrap().extend([aceptar, tic]);
        s
    }

    /// Apagón: corta todo y devuelve lo que había en la memoria no volátil.
    pub async fn apagar(&self) -> Vec<Entrada> {
        for t in self.tareas.lock().unwrap().drain(..) {
            t.abort();
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
        self.interno.lock().unwrap().servidor.entradas()
    }

    fn ahora(&self) -> u64 {
        self.inicio.elapsed().as_millis() as u64
    }

    pub fn estado(&self) -> Instantanea {
        self.interno
            .lock()
            .unwrap()
            .servidor
            .instantanea(self.ahora())
    }

    /// Opera sobre el servidor y reparte lo que produzca.
    pub fn operar(&self, f: impl FnOnce(&mut Servidor) -> Salida) {
        let mut i = self.interno.lock().unwrap();
        let salida = f(&mut i.servidor);
        self.repartir(&mut i, salida);
    }

    fn repartir(&self, i: &mut Interno, salida: Salida) {
        for e in salida.envios {
            let cambio = e.texto.starts_with("{\"t\":\"cambio\"");
            if cambio
                && self
                    .perder
                    .try_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1))
                    .is_ok()
            {
                continue;
            }
            let veces = if cambio && self.duplicar.load(Ordering::SeqCst) {
                2
            } else {
                1
            };
            for c in &e.canales {
                for _ in 0..veces {
                    if let Some(tx) = i.canales.get(c) {
                        let _ = tx.send(Some(e.texto.clone()));
                    }
                }
            }
        }
        for c in salida.cerrar {
            if let Some(tx) = i.canales.remove(&c) {
                let _ = tx.send(None);
            }
        }
    }

    async fn conexion(self: Arc<Self>, tcp: TcpStream) {
        let mut vistazo = [0u8; 64];
        let Ok(n) = tcp.peek(&mut vistazo).await else {
            return;
        };
        if String::from_utf8_lossy(&vistazo[..n]).contains(RUTA_WS) {
            self.websocket(tcp).await;
        } else {
            self.http(tcp).await;
        }
    }

    async fn websocket(&self, tcp: TcpStream) {
        let Ok(ws) = tokio_tungstenite::accept_async(tcp).await else {
            return;
        };
        let (mut salida, mut entrada) = ws.split();
        let (tx, mut rx) = unbounded_channel();
        let canal = {
            let mut i = self.interno.lock().unwrap();
            let canal = i.siguiente;
            i.siguiente += 1;
            i.canales.insert(canal, tx);
            let s = i.servidor.abrir(canal, self.ahora());
            self.repartir(&mut i, s);
            canal
        };
        loop {
            tokio::select! {
                m = rx.recv() => match m {
                    Some(Some(t)) => {
                        if !self.mudo.load(Ordering::SeqCst) && salida.send(Message::text(t)).await.is_err() {
                            break;
                        }
                    }
                    _ => { let _ = salida.close().await; break }
                },
                m = entrada.next() => match m {
                    Some(Ok(Message::Text(t))) => {
                        if !self.mudo.load(Ordering::SeqCst) {
                            let ahora = self.ahora();
                            self.operar(|s| s.recibir(canal, &t, ahora));
                        }
                    }
                    Some(Ok(Message::Close(_)) | Err(_)) | None => break,
                    Some(Ok(_)) => {}
                }
            }
        }
        let mut i = self.interno.lock().unwrap();
        i.canales.remove(&canal);
        i.servidor.cerrado(canal);
    }

    /// Lo mínimo de HTTP/1.1 para las rutas que usa la aplicación.
    async fn http(&self, mut tcp: TcpStream) {
        let mut datos = Vec::new();
        let mut buf = [0u8; 2048];
        let (cabecera, cuerpo) = loop {
            let Ok(n) = tcp.read(&mut buf).await else {
                return;
            };
            if n == 0 {
                return;
            }
            datos.extend_from_slice(&buf[..n]);
            let texto = String::from_utf8_lossy(&datos).into_owned();
            let Some((c, resto)) = texto.split_once("\r\n\r\n") else {
                continue;
            };
            let largo = c
                .lines()
                .filter_map(|l| l.split_once(':'))
                .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, v)| v.trim().parse().ok())
                .unwrap_or(0);
            if resto.len() >= largo {
                break (c.to_owned(), resto.to_owned());
            }
        };
        let r: Result<String, ErrorApi> = if cabecera.starts_with(&format!("GET {RUTA_INFO} ")) {
            let i = self.interno.lock().unwrap();
            Ok(serde_json::to_string(&Info {
                producto: PRODUCTO.into(),
                id: self.id.clone(),
                protocolo: self.protocolo.load(Ordering::SeqCst),
                firmware: "simulador".into(),
                reclamado: i.servidor.reclamado(),
                usuarios: i.servidor.num_usuarios() as u8,
                conexiones: i.servidor.num_conexiones() as u8,
                max_usuarios: MAX_USUARIOS as u8,
                max_conexiones: MAX_CONEXIONES as u8,
                uptime_s: 0,
                memoria_libre: 0,
                memoria_minima: 0,
            })
            .unwrap())
        } else if cabecera.starts_with(&format!("POST {RUTA_USUARIOS} ")) {
            serde_json::from_str::<Registro>(&cuerpo)
                .map_err(|e| ErrorApi::new(Codigo::Invalido, e.to_string()))
                .and_then(|r| {
                    let mut i = self.interno.lock().unwrap();
                    let s = i.servidor.registrar(&r, self.ahora())?;
                    self.repartir(&mut i, s);
                    Ok("{\"ok\":true}".to_owned())
                })
        } else {
            self.administracion(&cabecera, &cuerpo)
        };
        let (estado, cuerpo) = match r {
            Ok(c) => (200, c),
            Err(e) => (e.codigo.http(), serde_json::to_string(&e).unwrap()),
        };
        let tipo = if cuerpo.starts_with('<') {
            "text/html"
        } else {
            "application/json"
        };
        let respuesta = format!(
            "HTTP/1.1 {estado} X\r\nContent-Type: {tipo}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{cuerpo}",
            cuerpo.len()
        );
        let _ = tcp.write_all(respuesta.as_bytes()).await;
    }

    /// Rutas que usa la página web del dispositivo, para poder probarla sin hardware.
    fn administracion(&self, cabecera: &str, cuerpo: &str) -> Result<String, ErrorApi> {
        let linea = cabecera.lines().next().unwrap_or_default();
        let mut partes = linea.split(' ');
        let (metodo, ruta) = (
            partes.next().unwrap_or_default(),
            partes.next().unwrap_or_default(),
        );
        let clave = cabecera
            .lines()
            .filter_map(|l| l.split_once(':'))
            .find(|(k, _)| k.eq_ignore_ascii_case("x-api-key"))
            .map(|(_, v)| v.trim().to_owned())
            .unwrap_or_default();
        let json: serde_json::Value = serde_json::from_str(cuerpo).unwrap_or_default();
        let ahora = self.ahora();
        if (metodo, ruta) == ("GET", "/") {
            return Ok(include_str!("../../../firmware/src/web/index.html").into());
        }
        let mut i = self.interno.lock().unwrap();
        if (metodo, ruta) == ("POST", RUTA_CLAVE) {
            let nueva = json["nueva"].as_str().unwrap_or_default();
            i.servidor
                .cambiar_clave(json["actual"].as_str(), nueva, ahora)?;
            return Ok("{\"ok\":true}".into());
        }
        i.servidor.verificar_clave(&clave, ahora)?;
        let salida = match (metodo, ruta) {
            ("GET", RUTA_INSTANTANEA) => {
                return Ok(serde_json::to_string(&i.servidor.instantanea(ahora)).unwrap());
            }
            ("POST", RUTA_MANUAL) => i
                .servidor
                .fijar_manual(json["minutos"].as_u64().unwrap_or(0) as u32, ahora)?,
            ("DELETE", r) if r.starts_with(RUTA_USUARIOS) => i
                .servidor
                .eliminar(r.rsplit('/').next().unwrap_or_default())?,
            _ => return Err(ErrorApi::new(Codigo::NoExiste, "ruta no simulada")),
        };
        self.repartir(&mut i, salida);
        Ok("{\"ok\":true}".into())
    }
}
