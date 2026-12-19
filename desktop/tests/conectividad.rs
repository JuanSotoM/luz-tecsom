//! Varios clientes reales contra la lógica real del servidor, por TCP.
mod soporte;

use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use luz_nucleo::protocolo::*;
use luzly::ajustes::{Ajustes, Dispositivo};
use luzly::red::{self, Aviso, Campo, DatosRegistro, Orden};
use luzly::vista::{Conexion, Vista};
use soporte::{CLAVE, Simulador};
use tokio::sync::{mpsc, watch};
use tokio::task::JoinHandle;

use Disponibilidad::{Desconocido, EnJunta, Libre};

const AZUL: Color = Color([0, 0, 255]);
const VERDE: Color = Color([0, 255, 0]);
const BLANCO: Color = Color([255, 255, 255]);
const ROJO: Color = Color([255, 0, 0]);

struct Cliente {
    ordenes: mpsc::UnboundedSender<Orden>,
    propio: watch::Sender<Disponibilidad>,
    vista: Arc<Mutex<Option<Vista>>>,
    avisos: Arc<Mutex<Vec<Aviso>>>,
    tarea: JoinHandle<()>,
}

impl Cliente {
    fn con(ajustes: Ajustes, estado: Disponibilidad) -> Self {
        let (ordenes, rx) = mpsc::unbounded_channel();
        let (propio, prx) = watch::channel(estado);
        let vista = Arc::new(Mutex::new(None));
        let avisos = Arc::new(Mutex::new(Vec::new()));
        let (v, a) = (vista.clone(), avisos.clone());
        let tarea = tokio::spawn(red::correr(ajustes, rx, prx, move |aviso| match aviso {
            Aviso::Vista(x) => *v.lock().unwrap() = Some(*x),
            otro => a.lock().unwrap().push(otro),
        }));
        Self {
            ordenes,
            propio,
            vista,
            avisos,
            tarea,
        }
    }

    /// Instalación nueva que se registra.
    async fn nuevo(s: &Simulador, nombre: &str, color: Color, estado: Disponibilidad) -> Self {
        let c = Self::con(Ajustes::nuevos().unwrap(), estado);
        c.registrar(s.dir.to_string(), CLAVE, nombre, color);
        c.hasta("conectar", |v| v.conexion == Conexion::Conectado)
            .await;
        c
    }

    fn registrar(&self, direccion: String, clave: &str, nombre: &str, color: Color) {
        let r = DatosRegistro {
            direccion,
            clave: clave.into(),
            nombre: nombre.into(),
            color,
        };
        self.ordenes.send(Orden::Registrar(r)).ok().unwrap();
    }

    fn ver(&self) -> Vista {
        self.vista.lock().unwrap().clone().unwrap()
    }

    fn ajustes(&self) -> Ajustes {
        let a = self.avisos.lock().unwrap();
        a.iter()
            .find_map(|a| {
                if let Aviso::Registro(Ok(a)) = a {
                    Some(a.clone())
                } else {
                    None
                }
            })
            .unwrap()
    }

    async fn hasta(&self, que: &str, f: impl Fn(&Vista) -> bool) {
        esperar(que, || self.vista.lock().unwrap().as_ref().is_some_and(&f)).await;
    }

    async fn respuesta(&self, campo: Campo) -> Result<(), String> {
        let buscar = || {
            let mut a = self.avisos.lock().unwrap();
            let i = a
                .iter()
                .position(|a| matches!(a, Aviso::Cambio(c, _) if *c == campo))?;
            if let Aviso::Cambio(_, r) = a.remove(i) {
                Some(r)
            } else {
                None
            }
        };
        let mut r = None;
        esperar("una respuesta", || {
            r = r.take().or_else(buscar);
            r.is_some()
        })
        .await;
        r.unwrap()
    }
}

async fn esperar(que: &str, mut f: impl FnMut() -> bool) {
    for _ in 0..1000 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("se agotó el tiempo esperando {que}");
}

fn luz(v: &Vista) -> Option<Color> {
    v.vigente().and_then(|d| d.general.color)
}

/// Todos muestran exactamente el estado del servidor.
async fn convergen(s: &Simulador, clientes: &[&Cliente]) {
    let sin_tiempo = |mut i: Instantanea| {
        i.usuarios.iter_mut().for_each(|u| u.visto_hace_s = None);
        i
    };
    for c in clientes {
        esperar("convergencia", || {
            c.ver().vigente().cloned().map(sin_tiempo) == Some(sin_tiempo(s.estado()))
        })
        .await;
    }
}

async fn simulador() -> Arc<Simulador> {
    Simulador::nuevo("Luz-SIM", "127.0.0.1:0", &[]).await
}

#[tokio::test(flavor = "multi_thread")]
async fn tres_clientes_siguen_el_ejemplo_de_la_especificacion() {
    let s = simulador().await;
    let morado = Color([128, 0, 128]);
    let salvador = Cliente::nuevo(&s, "Salvador", AZUL, Libre).await;
    let gerardo = Cliente::nuevo(&s, "Gerardo", VERDE, Libre).await;
    let juan = Cliente::nuevo(&s, "Juan", morado, Libre).await;
    let todos = [&salvador, &gerardo, &juan];
    convergen(&s, &todos).await;
    let pasos: [(&Cliente, Disponibilidad, Color); 7] = [
        (&salvador, EnJunta, AZUL),
        (&gerardo, EnJunta, ROJO),
        (&juan, EnJunta, ROJO),
        (&juan, Libre, ROJO),
        (&salvador, Libre, VERDE),
        (&gerardo, Libre, BLANCO),
        (&juan, EnJunta, morado),
    ];
    for (quien, estado, color) in pasos {
        quien.propio.send(estado).unwrap();
        for c in todos {
            c.hasta("el color", |v| luz(v) == Some(color)).await;
        }
        convergen(&s, &todos).await;
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn configuracion_confirmada_por_el_servidor() {
    let s = simulador().await;
    let a = Cliente::nuevo(&s, "A", AZUL, EnJunta).await;
    let b = Cliente::nuevo(&s, "B", VERDE, Libre).await;
    a.ordenes
        .send(Orden::Color(Campo::Color, ROJO))
        .ok()
        .unwrap();
    assert_eq!(a.respuesta(Campo::Color).await, Ok(()));
    b.hasta("el color nuevo", |v| luz(v) == Some(ROJO)).await;
    b.ordenes.send(Orden::Nombre("Beto".into())).ok().unwrap();
    assert_eq!(b.respuesta(Campo::Nombre).await, Ok(()));
    a.hasta("el nombre", |v| {
        v.vigente()
            .unwrap()
            .usuarios
            .iter()
            .any(|u| u.nombre == "Beto")
    })
    .await;
    b.ordenes.send(Orden::Nombre("  ".into())).ok().unwrap();
    assert!(b.respuesta(Campo::Nombre).await.is_err());

    // Los dos cambian el mismo color global a la vez: gana uno y todos acaban igual.
    a.ordenes
        .send(Orden::Color(Campo::Libre, AZUL))
        .ok()
        .unwrap();
    b.ordenes
        .send(Orden::Color(Campo::Libre, VERDE))
        .ok()
        .unwrap();
    let r = [
        a.respuesta(Campo::Libre).await,
        b.respuesta(Campo::Libre).await,
    ];
    assert!(r.iter().any(Result::is_ok));
    convergen(&s, &[&a, &b]).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn eventos_perdidos_y_duplicados() {
    let s = simulador().await;
    let a = Cliente::nuevo(&s, "A", AZUL, Libre).await;
    let b = Cliente::nuevo(&s, "B", VERDE, Libre).await;
    s.duplicar.store(true, Ordering::SeqCst);
    b.propio.send(EnJunta).unwrap();
    a.hasta("el evento duplicado", |v| luz(v) == Some(VERDE))
        .await;
    s.duplicar.store(false, Ordering::SeqCst);
    // Se pierde un evento y el siguiente delata el hueco.
    s.perder.store(1, Ordering::SeqCst);
    b.propio.send(Libre).unwrap();
    esperar("que se pierda", || s.perder.load(Ordering::SeqCst) == 0).await;
    b.propio.send(EnJunta).unwrap();
    convergen(&s, &[&a, &b]).await;
    // Se pierde el último evento: lo delata el siguiente latido (10 s).
    s.perder.store(1, Ordering::SeqCst);
    b.propio.send(Desconocido).unwrap();
    esperar("que se pierda", || s.perder.load(Ordering::SeqCst) == 0).await;
    convergen(&s, &[&a, &b]).await;
    assert_eq!(
        a.ver().vigente().unwrap().general.estado,
        EstadoGeneral::Desconocido
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn reinicio_del_dispositivo_y_cambio_durante_la_caida() {
    let s = simulador().await;
    let a = Cliente::nuevo(&s, "A", AZUL, Libre).await;
    let b = Cliente::nuevo(&s, "B", VERDE, EnJunta).await;
    a.ordenes
        .send(Orden::Color(Campo::Multiple, AZUL))
        .ok()
        .unwrap();
    a.respuesta(Campo::Multiple).await.unwrap();
    let (dir, guardado) = (s.dir.to_string(), s.apagar().await);
    a.hasta("notar la caída", |v| {
        matches!(v.conexion, Conexion::SinConexion(_))
    })
    .await;
    assert_eq!(
        luz(&a.ver()),
        None,
        "sin conexión no se muestra un color viejo"
    );
    // Durante la caída la detección sigue; al volver solo importa el último valor.
    a.propio.send(EnJunta).unwrap();
    a.propio.send(Libre).unwrap();
    a.propio.send(EnJunta).unwrap();
    a.ordenes
        .send(Orden::Color(Campo::Color, ROJO))
        .ok()
        .unwrap();
    assert!(
        a.respuesta(Campo::Color).await.is_err(),
        "sin conexión no se da por guardado"
    );

    let s = Simulador::nuevo("Luz-SIM", &dir, &guardado).await;
    assert_eq!(s.estado().general.estado, EstadoGeneral::SinUsuarios);
    for c in [&a, &b] {
        c.hasta("reconectar", |v| luz(v) == Some(AZUL)).await;
    }
    convergen(&s, &[&a, &b]).await;
    assert_eq!(s.estado().general.en_junta, 2);
}

#[tokio::test(flavor = "multi_thread")]
async fn salir_avisa_y_caerse_expira() {
    let s = simulador().await;
    let a = Cliente::nuevo(&s, "A", AZUL, Libre).await;
    let b = Cliente::nuevo(&s, "B", VERDE, EnJunta).await;
    let c = Cliente::nuevo(&s, "C", ROJO, EnJunta).await;
    b.ordenes.send(Orden::Salir).ok().unwrap();
    b.tarea.await.unwrap();
    a.hasta("el adiós", |v| luz(v) == Some(ROJO)).await;
    // La máquina de C muere sin despedirse: sigue en junta hasta expirar.
    c.tarea.abort();
    tokio::time::sleep(Duration::from_secs(5)).await;
    assert_eq!(luz(&a.ver()), Some(ROJO));
    a.hasta("la expiración", |v| luz(v) == Some(BLANCO)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn red_congelada_se_detecta_sin_cierre_de_socket() {
    let s = simulador().await;
    let a = Cliente::nuevo(&s, "A", AZUL, Libre).await;
    s.mudo.store(true, Ordering::SeqCst);
    a.hasta("notar el silencio", |v| {
        matches!(v.conexion, Conexion::SinConexion(_))
    })
    .await;
    s.mudo.store(false, Ordering::SeqCst);
    a.hasta("reconectar", |v| luz(v) == Some(BLANCO)).await;
}

#[tokio::test(flavor = "multi_thread")]
async fn registro_rechazos_y_versiones() {
    let s = simulador().await;
    let a = Cliente::con(Ajustes::nuevos().unwrap(), Libre);
    let errores = |c: &Cliente| {
        let a = c.avisos.lock().unwrap();
        a.iter()
            .filter(|a| matches!(a, Aviso::Registro(Err(_))))
            .count()
    };
    // El primero define la clave, y tiene que ser razonable.
    a.registrar(s.dir.to_string(), "corta", "A", AZUL);
    esperar("el rechazo", || errores(&a) == 1).await;
    a.registrar(s.dir.to_string(), CLAVE, "A", AZUL);
    a.hasta("conectar", |v| v.conexion == Conexion::Conectado)
        .await;
    let b = Cliente::con(Ajustes::nuevos().unwrap(), Libre);
    b.registrar(s.dir.to_string(), "otra-clave", "B", AZUL);
    esperar("el rechazo", || errores(&b) == 1).await;
    b.registrar("127.0.0.1:1".into(), CLAVE, "B", AZUL);
    esperar("el fallo de red", || errores(&b) == 2).await;
    assert_eq!(b.ver().conexion, Conexion::SinConfigurar);

    // Token ajeno: el dispositivo no acepta la sesión.
    let robado = Ajustes {
        token: "0".repeat(LARGO_TOKEN),
        ..a.ajustes()
    };
    let x = Cliente::con(robado, EnJunta);
    x.hasta("el rechazo", |v| {
        matches!(v.conexion, Conexion::Rechazado(_))
    })
    .await;
    assert_eq!(luz(&a.ver()), Some(BLANCO));

    // Firmware de otra versión.
    s.protocolo.store(VERSION + 1, Ordering::SeqCst);
    let v = Cliente::con(a.ajustes(), Libre);
    v.hasta(
        "incompatible",
        |v| matches!(&v.conexion, Conexion::Rechazado(t) if t.contains("actualizar")),
    )
    .await;

    // La IP guardada ahora es de otra luz: no se le entrega el token.
    let otro = Dispositivo {
        id: "Luz-OTRA".into(),
        direccion: s.dir.to_string(),
    };
    let o = Cliente::con(
        Ajustes {
            dispositivo: Some(otro),
            ..a.ajustes()
        },
        Libre,
    );
    o.hasta(
        "identidad distinta",
        |v| matches!(&v.conexion, Conexion::SinConexion(t) if t.contains("otro")),
    )
    .await;
}

#[tokio::test(flavor = "multi_thread")]
async fn diez_clientes_con_cambios_simultaneos_convergen() {
    let s = simulador().await;
    let mut clientes = Vec::new();
    for n in 0..MAX_CONEXIONES as u8 {
        clientes.push(Cliente::nuevo(&s, &format!("U{n}"), Color([n, 0, 0]), Libre).await);
    }
    for ronda in 0..20u8 {
        for (n, c) in clientes.iter().enumerate() {
            c.propio
                .send(if (n as u8 + ronda).is_multiple_of(3) {
                    EnJunta
                } else {
                    Libre
                })
                .unwrap();
            if n == usize::from(ronda % 10) {
                c.ordenes
                    .send(Orden::Color(Campo::Multiple, Color([ronda, 1, 1])))
                    .ok()
                    .unwrap();
            }
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    convergen(&s, &clientes.iter().collect::<Vec<_>>()).await;
    // El undécimo no cabe y lo sabe.
    let extra = Cliente::con(Ajustes::nuevos().unwrap(), Libre);
    extra.registrar(s.dir.to_string(), CLAVE, "Extra", AZUL);
    extra
        .hasta(
            "el límite",
            |v| matches!(&v.conexion, Conexion::Rechazado(t) if t.contains("conectados")),
        )
        .await;
}
