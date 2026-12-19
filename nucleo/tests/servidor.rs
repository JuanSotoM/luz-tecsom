//! Reglas del servidor central: un caso por fila de `docs/reglas-estado.md` y los escenarios
//! de estados, colores, sesiones, persistencia y suplantación de la especificación.
use luz_nucleo::protocolo::*;
use luz_nucleo::servidor::*;

const CLAVE: &str = "clave-de-prueba";
const AZUL: Color = Color([0, 0, 255]);
const VERDE: Color = Color([0, 255, 0]);
const MORADO: Color = Color([128, 0, 128]);
const BLANCO: Color = Color([255, 255, 255]);
const ROJO: Color = Color([255, 0, 0]);

fn id(n: u32) -> String {
    format!("00000000-0000-4000-8000-{n:012x}")
}
fn token(n: u32) -> String {
    format!("{n:032x}")
}
fn registro(n: u32, nombre: &str, color: Color) -> Registro {
    Registro {
        protocolo: VERSION,
        id: id(n),
        token: token(n),
        nombre: nombre.into(),
        color,
        clave: CLAVE.into(),
    }
}

struct Prueba {
    s: Servidor,
    ahora: u64,
}

impl Prueba {
    /// Salvador (1, azul), Gerardo (2, verde) y Juan (3, morado), como en la especificación.
    fn nueva() -> Self {
        let mut s = Servidor::cargar(&[], [7; 16]).0;
        for (n, nombre, color) in [
            (1, "Salvador", AZUL),
            (2, "Gerardo", VERDE),
            (3, "Juan", MORADO),
        ] {
            let _ = s.registrar(&registro(n, nombre, color), 0).unwrap();
        }
        Self { s, ahora: 0 }
    }
    fn enviar(&mut self, canal: u32, m: &DeCliente) -> Vec<(Vec<u32>, DeServidor)> {
        let salida = self
            .s
            .recibir(canal, &serde_json::to_string(m).unwrap(), self.ahora);
        leer(&salida)
    }
    fn entrar(&mut self, n: u32, estado: Disponibilidad) -> Vec<(Vec<u32>, DeServidor)> {
        let _ = self.s.abrir(n, self.ahora);
        self.enviar(
            n,
            &DeCliente::Hola {
                protocolo: VERSION,
                id: id(n),
                token: token(n),
                estado,
            },
        )
    }
    fn estado(&mut self, n: u32, estado: Disponibilidad) -> Vec<(Vec<u32>, DeServidor)> {
        self.enviar(n, &DeCliente::Estado { estado })
    }
    fn luz(&self) -> (EstadoGeneral, Option<Color>) {
        (self.s.general().estado, self.s.general().color)
    }
    fn de(&self, n: u32) -> EstadoUsuario {
        self.s
            .instantanea(self.ahora)
            .usuarios
            .iter()
            .find(|u| u.id == id(n))
            .unwrap()
            .estado
    }
}

fn leer(s: &Salida) -> Vec<(Vec<u32>, DeServidor)> {
    s.envios
        .iter()
        .map(|e| (e.canales.clone(), serde_json::from_str(&e.texto).unwrap()))
        .collect()
}

use Disponibilidad::{Desconocido, EnJunta, Libre};

#[test]
fn ejemplo_completo_de_la_especificacion() {
    let mut p = Prueba::nueva();
    assert_eq!(p.luz(), (EstadoGeneral::SinUsuarios, None));
    for n in 1..=3 {
        p.entrar(n, Libre);
    }
    assert_eq!(p.luz(), (EstadoGeneral::Libre, Some(BLANCO)));
    for (n, color) in [(1, AZUL), (2, VERDE), (3, MORADO)] {
        p.estado(n, EnJunta);
        assert_eq!(p.luz(), (EstadoGeneral::Individual, Some(color)));
        p.estado(n, Libre);
    }
    p.estado(1, EnJunta);
    p.estado(2, EnJunta);
    assert_eq!(p.luz(), (EstadoGeneral::Multiple, Some(ROJO)));
    p.estado(3, EnJunta);
    assert_eq!(p.luz(), (EstadoGeneral::Multiple, Some(ROJO)));
    p.estado(3, Libre);
    p.estado(1, Libre);
    assert_eq!(p.luz(), (EstadoGeneral::Individual, Some(VERDE)));
    p.estado(2, Libre);
    assert_eq!(p.luz(), (EstadoGeneral::Libre, Some(BLANCO)));
}

#[test]
fn desconocido_nunca_se_presenta_como_libre() {
    let mut p = Prueba::nueva();
    p.entrar(1, Libre);
    p.entrar(2, Desconocido);
    assert_eq!(p.luz(), (EstadoGeneral::Desconocido, None));
    // Una junta confirmada sí se muestra aunque haya alguien desconocido.
    p.estado(1, EnJunta);
    assert_eq!(p.luz(), (EstadoGeneral::Individual, Some(AZUL)));
    p.estado(1, Libre);
    p.estado(2, Libre);
    assert_eq!(p.luz(), (EstadoGeneral::Libre, Some(BLANCO)));
}

#[test]
fn cambios_de_color_se_aplican_de_inmediato() {
    let mut p = Prueba::nueva();
    p.entrar(1, EnJunta);
    p.entrar(2, Libre);
    let rosa = Color([255, 0, 128]);
    let r = p.enviar(
        1,
        &DeCliente::Perfil {
            n: 5,
            nombre: None,
            color: Some(rosa),
        },
    );
    assert_eq!(p.luz().1, Some(rosa));
    // Un solo evento para los dos clientes, y la confirmación solo para quien lo pidió.
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].0, vec![1, 2]);
    assert!(
        matches!(&r[0].1, DeServidor::Cambio(c) if c.usuario.is_some() && c.general.unwrap().color == Some(rosa))
    );
    assert_eq!(r[1], (vec![1], DeServidor::Ok { n: 5 }));

    // Cambiar un color global que no está a la vista no toca el estado general.
    let r = p.enviar(
        2,
        &DeCliente::Global {
            n: 1,
            version: 1,
            libre: Some(VERDE),
            multiple: None,
        },
    );
    assert!(matches!(&r[0].1, DeServidor::Cambio(c) if c.global.is_some() && c.general.is_none()));
    p.estado(1, Libre);
    assert_eq!(p.luz().1, Some(VERDE));
    p.enviar(
        2,
        &DeCliente::Global {
            n: 2,
            version: 2,
            libre: None,
            multiple: Some(MORADO),
        },
    );
    p.estado(1, EnJunta);
    p.estado(2, EnJunta);
    assert_eq!(p.luz().1, Some(MORADO));
}

#[test]
fn modificaciones_globales_simultaneas() {
    let mut p = Prueba::nueva();
    p.entrar(1, Libre);
    p.entrar(2, Libre);
    p.enviar(
        1,
        &DeCliente::Global {
            n: 1,
            version: 1,
            libre: Some(VERDE),
            multiple: None,
        },
    );
    // Gerardo todavía veía la versión 1: su cambio no pisa el de Salvador.
    let r = p.enviar(
        2,
        &DeCliente::Global {
            n: 9,
            version: 1,
            libre: Some(AZUL),
            multiple: None,
        },
    );
    assert!(
        matches!(&r[0].1, DeServidor::Error { n: Some(9), error } if error.codigo == Codigo::Conflicto)
    );
    assert_eq!(p.s.instantanea(0).global.libre, VERDE);
    // Repetir un cambio ya aplicado es idempotente.
    let r = p.enviar(
        2,
        &DeCliente::Global {
            n: 10,
            version: 1,
            libre: Some(VERDE),
            multiple: None,
        },
    );
    assert_eq!(r, vec![(vec![2], DeServidor::Ok { n: 10 })]);
}

#[test]
fn expira_quien_pierde_la_conexion_en_junta() {
    let mut p = Prueba::nueva();
    p.entrar(1, EnJunta);
    p.entrar(2, Libre);
    p.s.cerrado(1);
    p.ahora = 29_000;
    p.estado(2, Libre);
    let _ = p.s.tic(p.ahora);
    assert_eq!(
        p.de(1),
        EstadoUsuario::EnJunta,
        "una caída breve no cambia la luz"
    );
    p.ahora = 30_000;
    let r = leer(&p.s.tic(p.ahora));
    assert_eq!(p.de(1), EstadoUsuario::Desconectado);
    assert_eq!(p.luz(), (EstadoGeneral::Libre, Some(BLANCO)));
    assert_eq!(r[0].0, vec![2]);
}

#[test]
fn expira_aunque_el_socket_siga_abierto() {
    let mut p = Prueba::nueva();
    p.entrar(1, EnJunta);
    let s = p.s.tic(30_000);
    assert_eq!(s.cerrar, vec![1]);
    assert_eq!(p.luz(), (EstadoGeneral::SinUsuarios, None));
    assert_eq!(p.s.num_conexiones(), 0);
}

#[test]
fn adios_desconecta_sin_esperar() {
    let mut p = Prueba::nueva();
    p.entrar(1, EnJunta);
    p.entrar(2, EnJunta);
    p.enviar(1, &DeCliente::Adios);
    assert_eq!(p.de(1), EstadoUsuario::Desconectado);
    assert_eq!(p.luz(), (EstadoGeneral::Individual, Some(VERDE)));
}

#[test]
fn reconexion_reemplaza_la_sesion_anterior_sin_parpadeo() {
    let mut p = Prueba::nueva();
    p.entrar(1, EnJunta);
    let rev = p.s.instantanea(0).rev;
    let _ = p.s.abrir(50, 0);
    let s = p.s.recibir(
        50,
        &serde_json::to_string(&DeCliente::Hola {
            protocolo: VERSION,
            id: id(1),
            token: token(1),
            estado: EnJunta,
        })
        .unwrap(),
        0,
    );
    assert_eq!(s.cerrar, vec![1]);
    assert_eq!(p.s.instantanea(0).rev, rev, "nada visible cambió");
    // El cierre tardío del socket viejo no afecta a la sesión nueva.
    p.s.cerrado(1);
    assert!(matches!(
        &p.enviar(50, &DeCliente::Sincronizar)[0].1,
        DeServidor::Instantanea(_)
    ));
}

#[test]
fn reinicio_recupera_configuracion_pero_no_sesiones() {
    let mut p = Prueba::nueva();
    p.entrar(1, EnJunta);
    p.enviar(
        1,
        &DeCliente::Global {
            n: 1,
            version: 1,
            libre: Some(VERDE),
            multiple: Some(AZUL),
        },
    );
    p.enviar(
        1,
        &DeCliente::Perfil {
            n: 2,
            nombre: Some("Chava".into()),
            color: None,
        },
    );
    p.s.fijar_brillo(90);
    let guardado = p.s.entradas();
    assert!(
        guardado
            .iter()
            .all(|(k, v)| k.len() <= 15 && v.len() < 400 && Servidor::claves().contains(k))
    );
    assert!(
        !guardado
            .iter()
            .any(|(_, v)| v.contains(CLAVE) || v.contains(&token(1))),
        "no se guardan secretos en claro"
    );

    let (s, malas) = Servidor::cargar(&guardado, [9; 16]);
    let mut p = Prueba { s, ahora: 0 };
    assert!(malas.is_empty());
    assert_eq!(p.luz(), (EstadoGeneral::SinUsuarios, None));
    let i = p.s.instantanea(0);
    assert_eq!(
        (i.usuarios.len(), i.usuarios[0].nombre.as_str()),
        (3, "Chava")
    );
    assert!(
        i.usuarios
            .iter()
            .all(|u| u.estado == EstadoUsuario::Desconectado)
    );
    assert_eq!(
        (i.global.libre, i.global.multiple, p.s.brillo()),
        (VERDE, AZUL, 90)
    );
    p.entrar(1, EnJunta);
    assert_eq!(p.luz(), (EstadoGeneral::Individual, Some(AZUL)));
}

#[test]
fn entrada_corrupta_no_impide_arrancar() {
    let p = Prueba::nueva();
    let mut e = p.s.entradas();
    e.iter_mut().find(|(k, _)| k == "n_u01").unwrap().1 = "{roto".into();
    let (s, malas) = Servidor::cargar(&e, [0; 16]);
    assert_eq!((malas, s.num_usuarios()), (vec!["n_u01".to_owned()], 2));
}

#[test]
fn latidos_y_estados_no_tocan_la_flash_ni_generan_eventos_repetidos() {
    let mut p = Prueba::nueva();
    p.entrar(1, Libre);
    let (datos, rev) = (p.s.version_datos(), p.s.instantanea(0).rev);
    for t in 0..100 {
        p.ahora = t * 10_000;
        let r = p.estado(1, Libre);
        assert_eq!(r, vec![(vec![1], DeServidor::Latido { rev })]);
        let _ = p.s.tic(p.ahora);
    }
    p.estado(1, EnJunta);
    assert_eq!(p.s.version_datos(), datos);
}

#[test]
fn las_revisiones_son_consecutivas_y_reconstruyen_el_estado() {
    let mut p = Prueba::nueva();
    let r = p.entrar(1, Libre);
    let DeServidor::Instantanea(mut i) = r[0].1.clone() else {
        panic!()
    };
    let mut eventos: Vec<_> = r[1..].to_vec();
    eventos.extend(p.entrar(2, EnJunta));
    eventos.extend(p.estado(1, EnJunta));
    eventos.extend(p.enviar(
        2,
        &DeCliente::Perfil {
            n: 1,
            nombre: Some("G".into()),
            color: None,
        },
    ));
    eventos.extend(p.enviar(2, &DeCliente::Adios));
    eventos.extend(leer(&p.s.eliminar(&id(3)).unwrap()));
    for (canales, m) in eventos {
        let DeServidor::Cambio(c) = m else { continue };
        assert!(canales.contains(&1));
        assert_eq!(c.rev, i.rev + 1);
        i.rev = c.rev;
        if let Some(u) = c.usuario {
            *i.usuarios.iter_mut().find(|x| x.id == u.id).unwrap() = u.clone();
        }
        i.usuarios.retain(|u| Some(&u.id) != c.eliminado.as_ref());
        i.general = c.general.unwrap_or(i.general);
    }
    let mut real = p.s.instantanea(0);
    for u in real.usuarios.iter_mut().chain(&mut i.usuarios) {
        u.visto_hace_s = None;
    }
    assert_eq!(i, real);
}

#[test]
fn nadie_puede_suplantar_a_otro() {
    let mut p = Prueba::nueva();
    let _ = p.s.abrir(9, 0);
    // Con el id de otra persona y un token propio.
    let r = p.enviar(
        9,
        &DeCliente::Hola {
            protocolo: VERSION,
            id: id(1),
            token: token(2),
            estado: EnJunta,
        },
    );
    assert!(
        matches!(&r[0].1, DeServidor::Error { error, .. } if error.codigo == Codigo::NoAutorizado)
    );
    assert_eq!(p.de(1), EstadoUsuario::Desconectado);
    // Sin saludar.
    let _ = p.s.abrir(10, 0);
    let r = p.estado(10, EnJunta);
    assert!(
        matches!(&r[0].1, DeServidor::Error { error, .. } if error.codigo == Codigo::NoAutorizado)
    );
    // Registrarse con el id de otra persona, aun conociendo la clave del dispositivo.
    let robo = Registro {
        token: token(99),
        ..registro(1, "Salvador", ROJO)
    };
    assert_eq!(p.s.registrar(&robo, 0).unwrap_err().codigo, Codigo::IdEnUso);
    assert!(p.s.autenticar(&id(1), &token(1)) && !p.s.autenticar(&id(1), &token(99)));
}

#[test]
fn registro_idempotente_validado_y_con_limite() {
    let mut p = Prueba::nueva();
    let datos = p.s.version_datos();
    let _ = p.s.registrar(&registro(1, "Salvador", AZUL), 0).unwrap();
    assert_eq!((p.s.num_usuarios(), p.s.version_datos()), (3, datos));
    let malo = |f: fn(&mut Registro)| {
        let mut r = registro(40, "X", AZUL);
        f(&mut r);
        r
    };
    for (r, codigo) in [
        (malo(|r| r.protocolo = 99), Codigo::ProtocoloIncompatible),
        (malo(|r| r.id = "1".into()), Codigo::Invalido),
        (malo(|r| r.token = "corto".into()), Codigo::Invalido),
        (malo(|r| r.nombre = "  ".into()), Codigo::Invalido),
        (malo(|r| r.clave = "otra".into()), Codigo::ClaveIncorrecta),
    ] {
        assert_eq!(p.s.registrar(&r, 0).unwrap_err().codigo, codigo);
    }
    for n in 4..=MAX_USUARIOS as u32 {
        let _ = p.s.registrar(&registro(n, "Igual", AZUL), 0).unwrap(); // nombres repetidos: permitido
    }
    assert_eq!(
        p.s.registrar(&registro(90, "X", AZUL), 0)
            .unwrap_err()
            .codigo,
        Codigo::RegistroLleno
    );
    let _ = p.s.eliminar(&id(2)).unwrap();
    let _ = p.s.registrar(&registro(90, "X", AZUL), 0).unwrap();
    assert_eq!(p.s.eliminar(&id(2)).unwrap_err().codigo, Codigo::NoExiste);
}

#[test]
fn clave_del_dispositivo() {
    let mut s = Servidor::cargar(&[], [1; 16]).0;
    assert!(!s.reclamado());
    assert_eq!(
        s.verificar_clave("x", 0).unwrap_err().codigo,
        Codigo::SinReclamar
    );
    assert_eq!(
        s.cambiar_clave(None, "corta", 0).unwrap_err().codigo,
        Codigo::Invalido
    );
    s.cambiar_clave(None, CLAVE, 0).unwrap();
    assert_eq!(
        s.cambiar_clave(None, "otra-clave", 0).unwrap_err().codigo,
        Codigo::YaReclamado
    );
    // Repetir la misma clave vieja no bloquea a los demás; probar distintas, sí.
    for _ in 0..50 {
        assert!(s.verificar_clave("mala0", 1000).is_err());
    }
    s.verificar_clave(CLAVE, 1000).unwrap();
    for n in 1..=5 {
        assert_eq!(
            s.verificar_clave(&format!("mala{n}"), 1000)
                .unwrap_err()
                .codigo,
            Codigo::ClaveIncorrecta
        );
    }
    assert_eq!(
        s.verificar_clave(CLAVE, 2000).unwrap_err().codigo,
        Codigo::Bloqueado
    );
    s.verificar_clave(CLAVE, 61_000).unwrap();
    s.cambiar_clave(Some(CLAVE), "nueva-clave", 61_000).unwrap();
    assert!(s.verificar_clave(CLAVE, 61_000).is_err());
    s.olvidar_clave();
    assert!(!s.reclamado());
}

#[test]
fn mensajes_invalidos_exceso_y_limite_de_conexiones() {
    let mut p = Prueba::nueva();
    let largo = " ".repeat(MAX_MENSAJE + 1);
    for (canal, texto) in [
        (1, "no es json"),
        (2, "{\"t\":\"nada\"}"),
        (3, largo.as_str()),
    ] {
        let _ = p.s.abrir(canal, 0);
        assert_eq!(p.s.recibir(canal, texto, 0).cerrar, vec![canal]);
    }
    p.entrar(1, Libre);
    let cierre = (0..40)
        .map(|_| p.s.recibir(1, "{\"t\":\"sincronizar\"}", 0))
        .find(|s| !s.cerrar.is_empty());
    assert!(leer(&cierre.unwrap()).iter().any(
        |(_, m)| matches!(m, DeServidor::Error { error, .. } if error.codigo == Codigo::DemasiadasSolicitudes)
    ));
    // Las conexiones que nunca se identifican ocupan pocos lugares y se cierran solas.
    assert!(p.s.abrir(100, 0).cerrar.is_empty() && p.s.abrir(101, 0).cerrar.is_empty());
    assert_eq!(p.s.abrir(102, 0).cerrar, vec![102]);
    assert_eq!(p.s.tic(5_000).cerrar, vec![100, 101]);
    assert!(p.s.abrir(103, 5_000).cerrar.is_empty());
}

#[test]
fn limite_de_clientes_conectados() {
    let mut p = Prueba::nueva();
    let ultimo = MAX_CONEXIONES as u32 + 1;
    for n in 4..=ultimo {
        let _ = p.s.registrar(&registro(n, "X", AZUL), 0).unwrap();
    }
    for n in 1..ultimo {
        assert!(matches!(
            p.entrar(n, Libre)[0].1,
            DeServidor::Instantanea(_)
        ));
    }
    let r = p.entrar(ultimo, Libre);
    assert!(
        matches!(&r[0].1, DeServidor::Error { error, .. } if error.codigo == Codigo::DemasiadasConexiones)
    );
    // Lleno, pero quien ya tenía sesión puede reconectar y ocupar su propio lugar.
    let _ = p.s.abrir(500, 0);
    let hola = DeCliente::Hola {
        protocolo: VERSION,
        id: id(1),
        token: token(1),
        estado: Libre,
    };
    let r = p.enviar(500, &hola);
    assert!(
        r.iter()
            .any(|(c, m)| c == &[500] && matches!(m, DeServidor::Instantanea(_)))
    );
    assert_eq!(p.s.num_conexiones(), MAX_CONEXIONES);
}

#[test]
fn version_incompatible() {
    let mut p = Prueba::nueva();
    let _ = p.s.abrir(1, 0);
    let r = p.enviar(
        1,
        &DeCliente::Hola {
            protocolo: 2,
            id: id(1),
            token: token(1),
            estado: Libre,
        },
    );
    assert!(
        matches!(&r[0].1, DeServidor::Error { error, .. } if error.codigo == Codigo::ProtocoloIncompatible)
    );
}

#[test]
fn modo_manual_avisa_y_caduca_solo() {
    let mut p = Prueba::nueva();
    p.entrar(1, EnJunta);
    assert!(p.s.fijar_manual(61, 0).is_err());
    let r = leer(&p.s.fijar_manual(1, 0).unwrap());
    assert!(matches!(&r[0].1, DeServidor::Cambio(c) if c.general.unwrap().manual));
    assert_eq!(
        p.luz().1,
        Some(AZUL),
        "el estado de la oficina se sigue calculando"
    );
    p.ahora = 20_000;
    p.estado(1, EnJunta);
    p.ahora = 40_000;
    p.estado(1, EnJunta);
    assert_eq!(leer(&p.s.tic(60_000)).len(), 1);
    assert!(!p.s.general().manual);
}

#[test]
fn la_instantanea_mas_grande_cabe_en_4_kib() {
    let mut s = Servidor::cargar(&[], [0; 16]).0;
    for n in 0..MAX_USUARIOS as u32 {
        let _ = s
            .registrar(&registro(n, &"ñ".repeat(MAX_NOMBRE), AZUL), 0)
            .unwrap();
    }
    let json = serde_json::to_string(&DeServidor::Instantanea(s.instantanea(0))).unwrap();
    println!("instantánea máxima: {} bytes", json.len());
    assert!(json.len() < 4096);
}
