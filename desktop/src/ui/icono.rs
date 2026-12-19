//! Icono de la bandeja: un arco, según los diseños de `empaquetado/iconos/`.
//!
//! Se dibuja en memoria porque puede llevar cualquier color, el que publique el ESP32. Las
//! medidas son las de los SVG originales, en una cuadrícula de 16×16.
use luz_nucleo::protocolo::{Color, EstadoGeneral};

use crate::vista::Vista;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icono {
    /// Arco lleno con el color de la luz: todos libres o alguien en junta.
    Luz(Color),
    /// Arco con un punto: no se puede confirmar la disponibilidad.
    Desconocido,
    /// Arco vacío.
    SinConexion,
}

impl Icono {
    pub fn de(v: &Vista) -> Self {
        match v.vigente().map(|d| d.general) {
            None => Self::SinConexion,
            Some(g) => match (g.estado, g.color) {
                (EstadoGeneral::Desconocido, _) | (_, None) => Self::Desconocido,
                (_, Some(c)) => Self::Luz(c),
            },
        }
    }
}

/// Sobre qué se va a ver el icono.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fondo {
    Claro,
    Oscuro,
    /// El sistema no lo dice (Linux): tonos que se distinguen sobre ambos.
    Cualquiera,
}

const BLANCO: [u8; 3] = [255; 3];
const NEGRO: [u8; 3] = [0x19; 3];
const GRIS: [u8; 3] = [140; 3];
const AMBAR: [u8; 3] = [230, 140, 0];

impl Fondo {
    /// Color del arco vacío y de los contornos.
    fn trazo(self) -> [u8; 3] {
        match self {
            Self::Claro => NEGRO,
            Self::Oscuro => BLANCO,
            Self::Cualquiera => GRIS,
        }
    }

    /// ¿Se perdería este color sobre el fondo si no llevara contorno?
    fn necesita_contorno(self, color: [u8; 3]) -> bool {
        match self {
            Self::Claro => luminancia(color) > 190,
            Self::Oscuro => luminancia(color) < 60,
            Self::Cualquiera => !(60..=190).contains(&luminancia(color)),
        }
    }
}

/// 0 (negro) a 255 (blanco), según la sensibilidad del ojo.
fn luminancia([r, g, b]: [u8; 3]) -> u32 {
    (299 * u32::from(r) + 587 * u32::from(g) + 114 * u32::from(b)) / 1000
}

/// Distancia al borde del arco lleno (negativa dentro). `M2.2 13.8V8a5.8 5.8 0 0 1 11.6 0v5.8Z`
fn arco_lleno(x: f32, y: f32) -> f32 {
    let (dx, dy) = (x - 8.0, y - 8.0);
    if dy < 0.0 {
        dx.hypot(dy) - 5.8
    } else {
        (dx.abs() - 5.8).max(dy - 5.8)
    }
}

/// Distancia a la línea del arco vacío. `M3 13V8a5 5 0 0 1 10 0v5`
fn arco_linea(x: f32, y: f32) -> f32 {
    let (dx, dy) = (x - 8.0, y - 8.0);
    if dy < 0.0 {
        (dx.hypot(dy) - 5.0).abs()
    } else {
        (dx.abs() - 5.0).hypot((dy - 5.0).max(0.0))
    }
}

/// Píxeles RGBA de un icono de `lado`×`lado`. `ocupa` es la parte del lado que cubre la
/// cuadrícula del diseño; el resto queda como margen.
pub fn dibujar(icono: Icono, fondo: Fondo, lado: u32, ocupa: f32) -> Vec<u8> {
    let escala = lado as f32 * ocupa / 16.0;
    let centro = lado as f32 / 2.0;
    // Cobertura 0–1 a partir de una distancia en unidades del diseño.
    let dentro = |d: f32| (0.5 - d * escala).clamp(0.0, 1.0);
    let mut px = Vec::with_capacity((lado * lado * 4) as usize);
    for fila in 0..lado {
        for columna in 0..lado {
            let x = (columna as f32 + 0.5 - centro) / escala + 8.0;
            let y = (fila as f32 + 0.5 - centro) / escala + 8.0;
            let (color, alfa) = match icono {
                Icono::Luz(c) => {
                    let d = arco_lleno(x, y);
                    if fondo.necesita_contorno(c.0) {
                        (
                            mezclar(c.0, fondo.trazo(), dentro(-d - 0.5)),
                            dentro(d - 0.5),
                        )
                    } else {
                        (c.0, dentro(d))
                    }
                }
                Icono::Desconocido => {
                    let punto = (x - 8.0).hypot(y - 9.0) - 1.7;
                    (AMBAR, dentro(arco_linea(x, y) - 0.8).max(dentro(punto)))
                }
                Icono::SinConexion => (fondo.trazo(), dentro(arco_linea(x, y) - 0.8)),
            };
            px.extend_from_slice(&color);
            px.push((alfa * 255.0).round() as u8);
        }
    }
    px
}

/// Disco de color para la lista de usuarios; hueco si la persona no está disponible.
pub fn punto(color: Color, lleno: bool, lado: u32) -> Vec<u8> {
    let l = lado as f32;
    let radio = l * 0.36;
    let mut px = Vec::with_capacity((lado * lado * 4) as usize);
    for y in 0..lado {
        for x in 0..lado {
            let r = (x as f32 + 0.5 - l / 2.0).hypot(y as f32 + 0.5 - l / 2.0);
            let d = if lleno {
                r - radio
            } else {
                (r - radio + l * 0.06).abs() - l * 0.06
            };
            let borde = (r - radio + l * 0.06).clamp(0.0, 1.0);
            px.extend_from_slice(&if lleno {
                mezclar(color.0, GRIS, borde)
            } else {
                color.0
            });
            px.push(((0.5 - d).clamp(0.0, 1.0) * 255.0) as u8);
        }
    }
    px
}

fn mezclar(a: [u8; 3], b: [u8; 3], t: f32) -> [u8; 3] {
    std::array::from_fn(|i| {
        (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * t).round() as u8
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const LADO: u32 = 64;
    const FONDOS: [Fondo; 3] = [Fondo::Claro, Fondo::Oscuro, Fondo::Cualquiera];

    fn en(px: &[u8], x: f32, y: f32) -> [u8; 4] {
        let (x, y) = ((x * 4.0) as u32, (y * 4.0) as u32);
        px[((y * LADO + x) * 4) as usize..][..4].try_into().unwrap()
    }

    #[test]
    fn muestra_el_color_exacto_de_la_luz() {
        for c in [[255, 59, 48], [0, 0, 255], [255; 3], [0; 3], [12, 200, 7]] {
            for f in FONDOS {
                let px = dibujar(Icono::Luz(Color(c)), f, LADO, 1.0);
                assert_eq!(en(&px, 8.0, 8.0), [c[0], c[1], c[2], 255]);
                assert_eq!(en(&px, 0.5, 0.5)[3], 0);
            }
        }
    }

    #[test]
    fn el_contorno_aparece_solo_cuando_hace_falta() {
        // Como en los diseños: el blanco lo lleva sobre claro y no sobre oscuro; el rojo, nunca.
        let borde = |c: [u8; 3], f| en(&dibujar(Icono::Luz(Color(c)), f, LADO, 1.0), 2.3, 10.0);
        assert_eq!(borde([255; 3], Fondo::Claro), [0x19, 0x19, 0x19, 255]);
        assert_eq!(borde([255; 3], Fondo::Oscuro)[..3], [255; 3]);
        assert_eq!(borde([0; 3], Fondo::Oscuro), [255; 4]);
        for f in FONDOS {
            assert_eq!(borde([255, 59, 48], f)[..3], [255, 59, 48]);
        }
    }

    #[test]
    fn los_estados_se_distinguen_por_la_forma() {
        for f in FONDOS {
            let [luz, duda, sin] = [
                Icono::Luz(Color([128; 3])),
                Icono::Desconocido,
                Icono::SinConexion,
            ]
            .map(|i| dibujar(i, f, LADO, 1.0));
            assert!(en(&luz, 8.0, 12.0)[3] == 255 && en(&luz, 8.0, 9.0)[3] == 255);
            assert!(en(&duda, 8.0, 12.0)[3] == 0 && en(&duda, 8.0, 9.0)[3] == 255);
            assert!(en(&sin, 8.0, 12.0)[3] == 0 && en(&sin, 8.0, 9.0)[3] == 0);
            assert!(en(&sin, 3.0, 10.0)[3] == 255);
        }
    }
}
