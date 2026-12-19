//! Genera las imágenes de la guía de usuario pintando la ventana real con datos de ejemplo:
//! `cargo run --example capturas -- ../docs/imagenes`
use std::path::PathBuf;

use luz_nucleo::protocolo::*;
use luzly::ajustes::Dispositivo;
use luzly::ui::icono::{Fondo, Icono, dibujar};
use luzly::ui::ventana::{Formulario, Ventana};
use luzly::vista::{Conexion, Vista};
use winit::application::ApplicationHandler;
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, EventLoop};
use winit::window::WindowId;

fn guardar(ruta: PathBuf, (w, h, px): (u32, u32, Vec<u8>)) {
    let mut c = png::Encoder::new(std::fs::File::create(ruta).unwrap(), w, h);
    c.set_color(png::ColorType::Rgba);
    c.write_header().unwrap().write_image_data(&px).unwrap();
}

fn vista(registrado: bool) -> Vista {
    let yo = Usuario {
        id: "1".into(),
        nombre: "Salvador".into(),
        color: Color([0, 90, 255]),
        estado: EstadoUsuario::Libre,
        visto_hace_s: None,
    };
    Vista {
        conexion: if registrado {
            Conexion::Conectado
        } else {
            Conexion::SinConfigurar
        },
        mi_id: "1".into(),
        propio: Disponibilidad::Libre,
        datos: registrado.then(|| Instantanea {
            protocolo: VERSION,
            arranque: 1,
            rev: 1,
            usuarios: vec![yo],
            global: Global {
                libre: Color([255; 3]),
                multiple: Color([255, 0, 0]),
                version: 1,
            },
            general: General {
                estado: EstadoGeneral::Libre,
                en_junta: 0,
                color: Some(Color([255; 3])),
                manual: false,
            },
        }),
    }
}

struct Capturas {
    destino: PathBuf,
    ventana: Option<Ventana>,
    cuadro: u32,
    formulario: Formulario,
}

impl ApplicationHandler for Capturas {
    fn resumed(&mut self, e: &ActiveEventLoop) {
        self.ventana = Some(Ventana::abrir(e, |_| {}).expect("ventana"));
    }

    fn window_event(&mut self, e: &ActiveEventLoop, _: WindowId, ev: WindowEvent) {
        let Some(v) = &mut self.ventana else { return };
        if !matches!(ev, WindowEvent::RedrawRequested) {
            return v.evento(&ev);
        }
        let d = Dispositivo {
            id: "Luz-3F2A".into(),
            direccion: "192.168.1.40".into(),
        };
        let registrado = self.cuadro >= 5;
        if self.cuadro == 1 {
            self.formulario.encontrados(vec![d.clone()]);
        }
        v.pintar(
            &mut self.formulario,
            &vista(registrado),
            true,
            registrado.then_some(&d),
        );
        match self.cuadro {
            4 => guardar(self.destino.join("registro.png"), v.capturar()),
            9 => {
                guardar(self.destino.join("configuracion.png"), v.capturar());
                return e.exit();
            }
            _ => {}
        }
        self.cuadro += 1;
        v.repintar();
    }
}

fn main() {
    let destino = PathBuf::from(
        std::env::args()
            .nth(1)
            .expect("falta la carpeta de destino"),
    );
    std::fs::create_dir_all(&destino).unwrap();
    // Los iconos tal como se ven en una barra clara y en una oscura.
    let iconos = [
        Icono::Luz(Color([255; 3])),
        Icono::Luz(Color([0, 90, 255])),
        Icono::Luz(Color([255, 59, 48])),
        Icono::Desconocido,
        Icono::SinConexion,
    ];
    const L: usize = 88;
    let (w, h) = (L * iconos.len(), L * 2);
    let mut px = vec![255u8; w * h * 4];
    for (n, i) in iconos.into_iter().enumerate() {
        for (mitad, fondo, gris) in [(0, Fondo::Claro, 240.0f32), (1, Fondo::Oscuro, 36.0)] {
            for (p, c) in dibujar(i, fondo, L as u32, 0.7).chunks(4).enumerate() {
                let o = ((p / L + mitad * L) * w + n * L + p % L) * 4;
                for k in 0..3 {
                    let a = f32::from(c[3]) / 255.0;
                    px[o + k] = (f32::from(c[k]) * a + gris * (1.0 - a)) as u8;
                }
            }
        }
    }
    guardar(destino.join("iconos.png"), (w as u32, h as u32, px));
    let mut app = Capturas {
        destino,
        ventana: None,
        cuadro: 0,
        formulario: Formulario::default(),
    };
    EventLoop::new().unwrap().run_app(&mut app).unwrap();
}
