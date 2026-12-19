//! Menú de la bandeja. [`modelo`] decide qué dice (lógica pura); [`construir`] lo convierte en
//! un menú nativo. Se reconstruye solo cuando el modelo cambia.
use luz_nucleo::protocolo::{Color, Disponibilidad, EstadoUsuario};
use tray_icon::menu::{CheckMenuItem, Icon, IconMenuItem, Menu, MenuItem, PredefinedMenuItem};

use crate::ui::icono;
use crate::vista::{Conexion, Vista, texto_general, texto_usuario};

pub const ID_CONFIGURAR: &str = "configurar";
pub const ID_INICIO: &str = "inicio";
pub const ID_SALIR: &str = "salir";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilaUsuario {
    pub texto: String,
    pub color: Color,
    pub activo: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Modelo {
    pub lineas: Vec<String>,
    pub usuarios: Vec<FilaUsuario>,
    pub inicio_auto: bool,
    /// Texto que aparece al pasar el cursor sobre el icono.
    pub resumen: String,
}

pub fn texto_conexion(c: &Conexion) -> String {
    match c {
        Conexion::SinConfigurar => "Falta configurar el dispositivo".into(),
        Conexion::Conectando => "Conectando…".into(),
        Conexion::Conectado => "Conectado al dispositivo".into(),
        Conexion::SinConexion(_) => "Sin conexión con el dispositivo".into(),
        Conexion::Rechazado(motivo) => format!("No conectado: {motivo}"),
    }
}

fn texto_propio(d: Disponibilidad) -> &'static str {
    texto_usuario(d.into())
}

/// `aviso`: algo que la persona debe saber y que no cabe en otro sitio.
pub fn modelo(v: &Vista, inicio_auto: bool, aviso: Option<&str>) -> Modelo {
    let mut lineas = vec![texto_conexion(&v.conexion)];
    let mut usuarios = Vec::new();
    let general = v.vigente().map(texto_general);
    if let Some(g) = &general {
        lineas.push(format!("Oficina: {g}"));
    }
    lineas.push(format!("Tú: {}", texto_propio(v.propio)));
    if let Some(d) = v.vigente() {
        if d.general.manual {
            lineas.push("La luz está en modo manual".into());
        }
        usuarios = d
            .usuarios
            .iter()
            .map(|u| FilaUsuario {
                texto: format!(
                    "{}{} — {}",
                    u.nombre,
                    if u.id == v.mi_id { " (tú)" } else { "" },
                    texto_usuario(u.estado)
                ),
                color: u.color,
                activo: !matches!(u.estado, EstadoUsuario::Desconectado),
            })
            .collect();
        usuarios.sort_by_key(|u: &FilaUsuario| (!u.activo, u.texto.to_lowercase()));
    }
    lineas.extend(aviso.map(str::to_owned));
    let resumen = format!(
        "Luzly: {}",
        general.unwrap_or_else(|| texto_conexion(&v.conexion))
    );
    Modelo {
        lineas,
        usuarios,
        inicio_auto,
        resumen,
    }
}

pub fn construir(m: &Modelo) -> tray_icon::menu::Result<Menu> {
    const LADO: u32 = 32;
    let menu = Menu::new();
    for l in &m.lineas {
        menu.append(&MenuItem::new(escapar(l), false, None))?;
    }
    menu.append(&PredefinedMenuItem::separator())?;
    for u in &m.usuarios {
        let punto = Icon::from_rgba(icono::punto(u.color, u.activo, LADO), LADO, LADO).ok();
        // Habilitados aunque no hagan nada: deshabilitados, el sistema los pinta en gris y se
        // pierde el color de cada persona.
        menu.append(&IconMenuItem::new(escapar(&u.texto), true, punto, None))?;
    }
    if !m.usuarios.is_empty() {
        menu.append(&PredefinedMenuItem::separator())?;
    }
    menu.append(&MenuItem::with_id(
        ID_CONFIGURAR,
        "Configuración…",
        true,
        None,
    ))?;
    menu.append(&CheckMenuItem::with_id(
        ID_INICIO,
        "Iniciar automáticamente",
        true,
        m.inicio_auto,
        None,
    ))?;
    menu.append(&PredefinedMenuItem::separator())?;
    menu.append(&MenuItem::with_id(ID_SALIR, "Salir", true, None))?;
    Ok(menu)
}

/// `&` marca un atajo de teclado en los menús; duplicado es un `&` literal.
fn escapar(s: &str) -> String {
    s.replace('&', "&&")
}

#[cfg(test)]
mod tests {
    use super::*;
    use luz_nucleo::protocolo::{EstadoGeneral, General, Global, Instantanea, Usuario};

    fn vista() -> Vista {
        let u = |id: &str, nombre: &str, estado| Usuario {
            id: id.into(),
            nombre: nombre.into(),
            color: Color([1, 2, 3]),
            estado,
            visto_hace_s: None,
        };
        Vista {
            conexion: Conexion::Conectado,
            mi_id: "1".into(),
            propio: Disponibilidad::EnJunta,
            datos: Some(Instantanea {
                protocolo: 1,
                arranque: 1,
                rev: 1,
                usuarios: vec![
                    u("4", "Miguel", EstadoUsuario::Desconectado),
                    u("1", "Salvador", EstadoUsuario::EnJunta),
                    u("2", "Gerardo", EstadoUsuario::Libre),
                    u("3", "Juan", EstadoUsuario::EnJunta),
                ],
                global: Global {
                    libre: Color([255; 3]),
                    multiple: Color([255, 0, 0]),
                    version: 1,
                },
                general: General {
                    estado: EstadoGeneral::Multiple,
                    en_junta: 2,
                    color: Some(Color([255, 0, 0])),
                    manual: false,
                },
            }),
        }
    }

    #[test]
    fn menu_del_ejemplo_de_la_especificacion() {
        let m = modelo(&vista(), true, None);
        assert_eq!(
            m.lineas,
            [
                "Conectado al dispositivo",
                "Oficina: 2 personas en junta",
                "Tú: En junta"
            ]
        );
        let textos: Vec<_> = m.usuarios.iter().map(|u| u.texto.as_str()).collect();
        assert_eq!(
            textos,
            [
                "Gerardo — Libre",
                "Juan — En junta",
                "Salvador (tú) — En junta",
                "Miguel — Desconectado"
            ]
        );
        assert_eq!(m.resumen, "Luzly: 2 personas en junta");
        assert_eq!(
            icono::Icono::de(&vista()),
            icono::Icono::Luz(Color([255, 0, 0]))
        );
    }

    #[test]
    fn sin_conexion_no_muestra_datos_viejos() {
        let v = Vista {
            conexion: Conexion::SinConexion("x".into()),
            ..vista()
        };
        let m = modelo(&v, false, None);
        assert!(m.usuarios.is_empty());
        assert_eq!(
            m.lineas,
            ["Sin conexión con el dispositivo", "Tú: En junta"]
        );
        assert_eq!(icono::Icono::de(&v), icono::Icono::SinConexion);
    }
}
