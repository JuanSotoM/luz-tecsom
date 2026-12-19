//! Ventana de configuración. La ventana, el contexto OpenGL y egui se crean al abrirla y se
//! destruyen al cerrarla: cerrada no consume CPU ni memoria gráfica.
use std::ffi::CString;
use std::num::NonZeroU32;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{Color32, RichText};
use egui_glow::EguiGlow;
use glow::HasContext as _;
use glutin::config::ConfigTemplateBuilder;
use glutin::context::{
    ContextApi, ContextAttributesBuilder, NotCurrentGlContext as _, PossiblyCurrentContext,
};
use glutin::display::{GetGlDisplay as _, GlDisplay as _};
use glutin::surface::{
    GlSurface as _, Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface,
};
use glutin_winit::{ApiPreference, DisplayBuilder};
use luz_nucleo::protocolo::{Color, MAX_CLAVE, MAX_NOMBRE};
use winit::dpi::LogicalSize;
use winit::event::WindowEvent;
use winit::event_loop::ActiveEventLoop;
use winit::raw_window_handle::HasWindowHandle as _;
use winit::window::{Window, WindowAttributes, WindowId};

use crate::ajustes::Dispositivo;
use crate::red::{Campo, DatosRegistro};
use crate::ui::menu::texto_conexion;
use crate::vista::{Conexion, Vista};

const ANCHO: f32 = 380.0;
const ALTO: f32 = 470.0;
/// Se espera a que la persona suelte el selector antes de enviar un color.
const REPOSO_COLOR: Duration = Duration::from_millis(400);
const VERDE: Color32 = Color32::from_rgb(40, 150, 80);
const ROJO: Color32 = Color32::from_rgb(215, 75, 65);
const AMBAR: Color32 = Color32::from_rgb(205, 130, 20);

pub enum Accion {
    Buscar,
    Registrar(DatosRegistro),
    Nombre(String),
    Color(Campo, Color),
    InicioAuto(bool),
}

// ----- Formulario (sin dependencias de la ventana) ------------------------------------------

/// Un color editable: muestra lo que dice el servidor salvo mientras se edita.
#[derive(Default)]
struct EditorColor {
    edicion: Option<([u8; 3], Instant)>,
}

impl EditorColor {
    fn mostrar(&mut self, ui: &mut egui::Ui, servidor: Color, editable: bool) -> Option<Color> {
        let mut rgb = self.edicion.map_or(servidor.0, |(c, _)| c);
        let r = ui
            .add_enabled_ui(editable, |ui| ui.color_edit_button_srgb(&mut rgb))
            .inner;
        if r.changed() {
            self.edicion = Some((rgb, Instant::now()));
        }
        let (c, cuando) = self.edicion?;
        let falta = REPOSO_COLOR.saturating_sub(cuando.elapsed());
        if !falta.is_zero() || ui.input(|i| i.pointer.any_down()) {
            ui.ctx()
                .request_repaint_after(falta.max(Duration::from_millis(50)));
            return None;
        }
        self.edicion = None;
        (c != servidor.0).then_some(Color(c))
    }
}

/// Cómo va el último cambio de cada campo.
enum Progreso {
    Guardando,
    Guardado(Instant),
    Error(String),
}

pub struct Formulario {
    nombre: String,
    /// La persona está escribiendo: no sustituir por lo que llegue del servidor.
    nombre_editado: bool,
    color: EditorColor,
    libre: EditorColor,
    multiple: EditorColor,
    progreso: Vec<(Campo, Progreso)>,
    // --- Registro ---
    registrando: bool,
    cambiar_dispositivo: bool,
    encontrados: Option<Vec<Dispositivo>>,
    buscando: bool,
    direccion: String,
    clave: String,
    color_nuevo: [u8; 3],
    inicio_nuevo: bool,
    error_registro: Option<String>,
}

impl Default for Formulario {
    fn default() -> Self {
        Self {
            nombre: String::new(),
            nombre_editado: false,
            color: EditorColor::default(),
            libre: EditorColor::default(),
            multiple: EditorColor::default(),
            progreso: Vec::new(),
            registrando: false,
            cambiar_dispositivo: false,
            encontrados: None,
            buscando: false,
            direccion: String::new(),
            clave: String::new(),
            color_nuevo: [40, 110, 255],
            inicio_nuevo: true,
            error_registro: None,
        }
    }
}

impl Formulario {
    /// La ventana se cierra: devuelve lo que se estaba editando y aún no se había enviado, y
    /// olvida lo que no debe quedar en memoria. Los errores se conservan para la próxima vez.
    pub fn cerrar(&mut self, v: &Vista) -> Vec<Accion> {
        let mut acciones = Vec::new();
        if let Some(d) = v.vigente() {
            let yo = d.usuarios.iter().find(|u| u.id == v.mi_id);
            let nombre = self.nombre.trim();
            if self.nombre_editado && yo.is_some_and(|u| u.nombre != nombre) {
                acciones.push(Accion::Nombre(nombre.to_owned()));
            }
            for (campo, editor) in [
                (Campo::Color, &self.color),
                (Campo::Libre, &self.libre),
                (Campo::Multiple, &self.multiple),
            ] {
                if let Some((c, _)) = editor.edicion {
                    acciones.push(Accion::Color(campo, Color(c)));
                }
            }
        }
        *self = Self {
            progreso: std::mem::take(&mut self.progreso),
            ..Self::default()
        };
        self.progreso
            .retain(|(_, p)| matches!(p, Progreso::Error(_)));
        acciones
    }

    pub fn encontrados(&mut self, d: Vec<Dispositivo>) {
        self.buscando = false;
        if let ([unico], true) = (d.as_slice(), self.direccion.is_empty()) {
            self.direccion = unico.direccion.clone();
        }
        self.encontrados = Some(d);
    }

    pub fn registrado(&mut self, r: Result<(), String>) {
        self.registrando = false;
        match r {
            Ok(()) => {
                self.clave.clear();
                self.cambiar_dispositivo = false;
                self.error_registro = None;
                self.nombre_editado = false;
            }
            Err(e) => self.error_registro = Some(e),
        }
    }

    pub fn cambio(&mut self, campo: Campo, r: Result<(), String>) {
        if campo == Campo::Nombre {
            self.nombre_editado = false; // se vuelve a mostrar lo que diga el servidor
        }
        self.anotar(
            campo,
            match r {
                Ok(()) => Progreso::Guardado(Instant::now()),
                Err(e) => Progreso::Error(e),
            },
        );
    }

    fn anotar(&mut self, campo: Campo, p: Progreso) {
        self.progreso.retain(|(c, _)| *c != campo);
        self.progreso.push((campo, p));
    }

    fn mostrar_progreso(&self, ui: &mut egui::Ui, campo: Campo) {
        match self
            .progreso
            .iter()
            .find(|(c, _)| *c == campo)
            .map(|(_, p)| p)
        {
            Some(Progreso::Guardando) => {
                ui.weak("Guardando…");
            }
            Some(Progreso::Guardado(t)) if t.elapsed() < Duration::from_secs(3) => {
                ui.colored_label(VERDE, "Guardado");
                ui.ctx().request_repaint_after(Duration::from_secs(3));
            }
            _ => {}
        }
    }

    fn mostrar_error(&self, ui: &mut egui::Ui, campos: &[Campo]) {
        for (c, p) in &self.progreso {
            if let (true, Progreso::Error(e)) = (campos.contains(c), p) {
                ui.colored_label(ROJO, format!("No se guardó: {e}"));
            }
        }
    }

    pub fn mostrar(
        &mut self,
        ui: &mut egui::Ui,
        v: &Vista,
        inicio_auto: bool,
        dispositivo: Option<&Dispositivo>,
    ) -> Vec<Accion> {
        let mut acciones = Vec::new();
        egui::ScrollArea::vertical()
            .auto_shrink(false)
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                if dispositivo.is_none() || self.cambiar_dispositivo {
                    self.registro(ui, dispositivo.is_some(), &mut acciones);
                } else {
                    self.configuracion(ui, v, inicio_auto, dispositivo, &mut acciones);
                }
            });
        acciones
    }

    fn registro(&mut self, ui: &mut egui::Ui, cambio: bool, acciones: &mut Vec<Accion>) {
        if self.encontrados.is_none() && !self.buscando {
            self.buscando = true;
            acciones.push(Accion::Buscar);
        }
        ui.heading(if cambio {
            "Cambiar de dispositivo"
        } else {
            "Conecta con la luz de la oficina"
        });
        grupo(ui, "Dispositivo", None, |ui| {
            if self.buscando {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Buscando en la red…");
                });
            } else {
                let vacio = self.encontrados.as_ref().is_none_or(Vec::is_empty);
                for d in self.encontrados.iter().flatten() {
                    ui.radio_value(
                        &mut self.direccion,
                        d.direccion.clone(),
                        format!("{} ({})", d.id, d.direccion),
                    );
                }
                if vacio {
                    ui.label(
                        "No se encontró ninguno. Escribe su dirección; suele funcionar luz.local.",
                    );
                }
                if ui.button("Buscar de nuevo").clicked() {
                    self.buscando = true;
                    acciones.push(Accion::Buscar);
                }
            }
            etiqueta(ui, "Dirección IP o nombre");
            ui.add(
                egui::TextEdit::singleline(&mut self.direccion)
                    .hint_text("luz.local")
                    .desired_width(f32::INFINITY),
            );
            etiqueta(ui, "Clave del dispositivo");
            ui.add(
                egui::TextEdit::singleline(&mut self.clave)
                    .password(true)
                    .char_limit(MAX_CLAVE)
                    .desired_width(f32::INFINITY),
            );
            ui.weak("Pídela a tu equipo. Si la luz es nueva, la clave que escribas será la suya.");
        });
        grupo(ui, "Sobre ti", None, |ui| {
            etiqueta(ui, "Tu nombre");
            ui.add(
                egui::TextEdit::singleline(&mut self.nombre)
                    .char_limit(MAX_NOMBRE)
                    .desired_width(f32::INFINITY),
            );
            ui.horizontal(|ui| {
                ui.color_edit_button_srgb(&mut self.color_nuevo);
                ui.label("Color de la luz cuando solo tú estés en junta");
            });
            if !cambio {
                ui.checkbox(
                    &mut self.inicio_nuevo,
                    "Iniciar automáticamente con la computadora",
                );
            }
        });
        if let Some(e) = &self.error_registro {
            ui.colored_label(ROJO, e);
        }
        ui.horizontal(|ui| {
            let listo = !self.registrando
                && !self.nombre.trim().is_empty()
                && !self.direccion.trim().is_empty()
                && !self.clave.is_empty();
            if ui
                .add_enabled(listo, egui::Button::new("Conectar"))
                .clicked()
            {
                self.registrando = true;
                self.error_registro = None;
                acciones.push(Accion::Registrar(DatosRegistro {
                    direccion: self.direccion.clone(),
                    clave: self.clave.clone(),
                    nombre: self.nombre.clone(),
                    color: Color(self.color_nuevo),
                }));
                if !cambio {
                    acciones.push(Accion::InicioAuto(self.inicio_nuevo));
                }
            }
            if cambio && ui.button("Cancelar").clicked() {
                self.cambiar_dispositivo = false;
                self.error_registro = None;
            }
            if self.registrando {
                ui.spinner();
            }
        });
    }

    fn configuracion(
        &mut self,
        ui: &mut egui::Ui,
        v: &Vista,
        inicio_auto: bool,
        dispositivo: Option<&Dispositivo>,
        acciones: &mut Vec<Accion>,
    ) {
        let conectado = v.vigente().is_some();
        // Sin conexión se muestra lo último conocido, pero no se puede editar.
        if let Some(d) = &v.datos {
            if let Some(yo) = d.usuarios.iter().find(|u| u.id == v.mi_id) {
                if !self.nombre_editado {
                    self.nombre.clone_from(&yo.nombre);
                }
                grupo(
                    ui,
                    "Personal",
                    Some(RichText::new("Solo te afecta a ti.").weak()),
                    |ui| {
                        etiqueta(ui, "Tu nombre");
                        ui.horizontal(|ui| {
                            let campo = egui::TextEdit::singleline(&mut self.nombre)
                                .char_limit(MAX_NOMBRE)
                                .desired_width(200.0);
                            let r = ui.add_enabled(conectado, campo);
                            self.nombre_editado |= r.changed();
                            if r.lost_focus() && self.nombre_editado {
                                if self.nombre.trim() == yo.nombre {
                                    self.nombre_editado = false;
                                } else {
                                    self.anotar(Campo::Nombre, Progreso::Guardando);
                                    acciones.push(Accion::Nombre(self.nombre.clone()));
                                }
                            }
                            self.mostrar_progreso(ui, Campo::Nombre);
                        });
                        self.fila_color(
                            ui,
                            Campo::Color,
                            "Luz cuando solo tú estás en junta",
                            yo.color,
                            conectado,
                            acciones,
                        );
                        self.mostrar_error(ui, &[Campo::Nombre, Campo::Color]);
                    },
                );
            }
            grupo(
                ui,
                "Toda la oficina",
                Some(RichText::new("Estos colores cambian para todas las personas.").color(AMBAR)),
                |ui| {
                    self.fila_color(
                        ui,
                        Campo::Libre,
                        "Todos libres",
                        d.global.libre,
                        conectado,
                        acciones,
                    );
                    self.fila_color(
                        ui,
                        Campo::Multiple,
                        "Dos o más personas en junta",
                        d.global.multiple,
                        conectado,
                        acciones,
                    );
                    self.mostrar_error(ui, &[Campo::Libre, Campo::Multiple]);
                },
            );
        }
        grupo(ui, "Esta computadora", None, |ui| {
            let mut activo = inicio_auto;
            if ui
                .checkbox(&mut activo, "Iniciar automáticamente")
                .changed()
            {
                acciones.push(Accion::InicioAuto(activo));
            }
        });
        grupo(ui, "Conexión", None, |ui| {
            let color = if conectado { VERDE } else { ROJO };
            ui.colored_label(color, texto_conexion(&v.conexion));
            if let Conexion::SinConexion(motivo) = &v.conexion {
                ui.weak(motivo);
            }
            if let Some(d) = dispositivo {
                ui.weak(format!("{} en {}", d.id, d.direccion));
            }
            if ui.small_button("Cambiar de dispositivo…").clicked() {
                self.cambiar_dispositivo = true;
                // Registrarse de nuevo conserva el color; no debe volver al de fábrica.
                let yo = v
                    .datos
                    .as_ref()
                    .and_then(|d| d.usuarios.iter().find(|u| u.id == v.mi_id));
                if let Some(yo) = yo {
                    self.nombre.clone_from(&yo.nombre);
                    self.color_nuevo = yo.color.0;
                }
                self.encontrados = None;
                self.direccion.clear();
            }
        });
    }

    fn fila_color(
        &mut self,
        ui: &mut egui::Ui,
        campo: Campo,
        texto: &str,
        servidor: Color,
        conectado: bool,
        acciones: &mut Vec<Accion>,
    ) {
        ui.horizontal(|ui| {
            let editor = match campo {
                Campo::Libre => &mut self.libre,
                Campo::Multiple => &mut self.multiple,
                _ => &mut self.color,
            };
            if let Some(c) = editor.mostrar(ui, servidor, conectado) {
                self.anotar(campo, Progreso::Guardando);
                acciones.push(Accion::Color(campo, c));
            }
            ui.label(texto);
            self.mostrar_progreso(ui, campo);
        });
    }
}

fn grupo(ui: &mut egui::Ui, titulo: &str, nota: Option<RichText>, f: impl FnOnce(&mut egui::Ui)) {
    ui.group(|ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(titulo).strong().size(15.0));
        if let Some(n) = nota {
            ui.label(n);
        }
        f(ui);
    });
}

fn etiqueta(ui: &mut egui::Ui, texto: &str) {
    ui.label(RichText::new(texto).small());
}

// ----- Ventana ------------------------------------------------------------------------------

pub struct Ventana {
    egui: EguiGlow,
    gl: Arc<glow::Context>,
    superficie: Surface<WindowSurface>,
    contexto: PossiblyCurrentContext,
    ventana: Window,
    pub repintar_en: Option<Instant>,
}

/// El icono de la aplicación, para la barra de tareas de Windows y X11 (64×64, RGBA).
fn icono_ventana() -> Option<winit::window::Icon> {
    let px = include_bytes!("../../empaquetado/iconos/luzly-64.rgba");
    winit::window::Icon::from_rgba(px.to_vec(), 64, 64).ok()
}

impl Ventana {
    /// Abre la ventana sin que un fallo gráfico termine la aplicación: sin OpenGL 2 (escritorio
    /// remoto, máquinas virtuales), glutin y egui entran en pánico en vez de devolver un error.
    pub fn abrir(
        eventos: &ActiveEventLoop,
        al_repintar: impl Fn(Duration) + Send + Sync + 'static,
    ) -> Result<Self, String> {
        let crear = std::panic::AssertUnwindSafe(|| Self::crear(eventos, al_repintar));
        match std::panic::catch_unwind(crear) {
            Ok(r) => r.map_err(|e| e.to_string()),
            Err(_) => Err("los gráficos de este equipo no admiten OpenGL 2".into()),
        }
    }

    /// Crea la ventana. `al_repintar` se llama cuando egui pide otro cuadro desde fuera.
    fn crear(
        eventos: &ActiveEventLoop,
        al_repintar: impl Fn(Duration) + Send + Sync + 'static,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let atributos = WindowAttributes::default()
            .with_title("Luzly")
            .with_inner_size(LogicalSize::new(ANCHO, ALTO))
            .with_min_inner_size(LogicalSize::new(ANCHO, 320.0))
            .with_window_icon(icono_ventana())
            .with_visible(false);
        let (ventana, config) = DisplayBuilder::new()
            .with_preference(ApiPreference::FallbackEgl)
            .with_window_attributes(Some(atributos))
            .build(
                eventos,
                ConfigTemplateBuilder::new()
                    .with_depth_size(0)
                    .with_stencil_size(0),
                |mut c| {
                    // glutin exige devolver una; si no hay ninguna, no hay OpenGL utilizable.
                    c.next().expect("el sistema no ofrece OpenGL")
                },
            )?;
        let ventana = ventana.ok_or("no se pudo crear la ventana")?;
        let asa = ventana.window_handle()?.as_raw();
        let pantalla = config.display();
        // SAFETY: `asa` pertenece a `ventana`, que vive más que el contexto y la superficie.
        let contexto = unsafe {
            pantalla
                .create_context(&config, &ContextAttributesBuilder::new().build(Some(asa)))
                .or_else(|_| {
                    let gles = ContextAttributesBuilder::new()
                        .with_context_api(ContextApi::Gles(None))
                        .build(Some(asa));
                    pantalla.create_context(&config, &gles)
                })?
        };
        let t = ventana.inner_size();
        let lado = |n| NonZeroU32::new(n).unwrap_or(NonZeroU32::MIN);
        let atributos = SurfaceAttributesBuilder::<WindowSurface>::new().build(
            asa,
            lado(t.width),
            lado(t.height),
        );
        // SAFETY: igual que arriba.
        let superficie = unsafe { pantalla.create_window_surface(&config, &atributos)? };
        let contexto = contexto.make_current(&superficie)?;
        let _ = superficie.set_swap_interval(&contexto, SwapInterval::Wait(NonZeroU32::MIN));
        // SAFETY: el contexto recién creado es el actual en este hilo.
        let gl = Arc::new(unsafe {
            glow::Context::from_loader_function(|s| {
                CString::new(s).map_or(std::ptr::null(), |s| pantalla.get_proc_address(&s))
            })
        });
        let egui = EguiGlow::new(eventos, gl.clone(), None, None, true);
        // Los textos secundarios de egui son demasiado tenues para leerse con comodidad.
        egui.egui_ctx
            .all_styles_mut(|s| s.visuals.weak_text_alpha = 0.85);
        egui.egui_ctx
            .set_request_repaint_callback(move |i| al_repintar(i.delay));
        ventana.set_visible(true);
        ventana.focus_window();
        ventana.request_redraw();
        Ok(Self {
            egui,
            gl,
            superficie,
            contexto,
            ventana,
            repintar_en: None,
        })
    }

    pub fn id(&self) -> WindowId {
        self.ventana.id()
    }

    pub fn al_frente(&self) {
        self.ventana.set_minimized(false);
        self.ventana.focus_window();
    }

    pub fn repintar(&self) {
        self.ventana.request_redraw();
    }

    /// Entrega un evento de la ventana a egui.
    pub fn evento(&mut self, e: &WindowEvent) {
        if let WindowEvent::Resized(t) = e
            && let (Some(w), Some(h)) = (NonZeroU32::new(t.width), NonZeroU32::new(t.height))
        {
            self.superficie.resize(&self.contexto, w, h);
        }
        if self.egui.on_window_event(&self.ventana, e).repaint {
            self.repintar();
        }
    }

    pub fn pintar(
        &mut self,
        formulario: &mut Formulario,
        v: &Vista,
        inicio_auto: bool,
        dispositivo: Option<&Dispositivo>,
    ) -> Vec<Accion> {
        let mut acciones = Vec::new();
        self.egui.run(&self.ventana, |ui| {
            egui::Frame::central_panel(ui.style()).show(ui, |ui| {
                acciones = formulario.mostrar(ui, v, inicio_auto, dispositivo);
            });
        });
        // SAFETY: el contexto de esta ventana es el único y sigue siendo el actual.
        unsafe {
            self.gl.clear_color(0.5, 0.5, 0.5, 1.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
        self.egui.paint(&self.ventana);
        if let Err(e) = self.superficie.swap_buffers(&self.contexto) {
            tracing::warn!(error = %e, "no se pudo pintar la ventana");
        }
        acciones
    }

    /// Contenido actual en RGBA, de arriba abajo. Lo usa `examples/capturas.rs` para las
    /// imágenes de la guía; hay que llamarla después de [`Self::pintar`].
    pub fn capturar(&self) -> (u32, u32, Vec<u8>) {
        let t = self.ventana.inner_size();
        let fila = t.width as usize * 4;
        let mut px = vec![0u8; fila * t.height as usize];
        // SAFETY: el buffer tiene exactamente el tamaño pedido y el contexto es el actual.
        unsafe {
            self.gl.read_buffer(glow::FRONT);
            self.gl.read_pixels(
                0,
                0,
                t.width as i32,
                t.height as i32,
                glow::RGBA,
                glow::UNSIGNED_BYTE,
                glow::PixelPackData::Slice(Some(&mut px)),
            );
        }
        let derecha = px.chunks(fila).rev().flatten().copied().collect();
        (t.width, t.height, derecha)
    }
}

impl Drop for Ventana {
    fn drop(&mut self) {
        self.egui.destroy();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luz_nucleo::protocolo::*;

    fn vista(conexion: Conexion) -> Vista {
        let yo = Usuario {
            id: "1".into(),
            nombre: "Ana".into(),
            color: Color([1, 2, 3]),
            estado: EstadoUsuario::Libre,
            visto_hace_s: None,
        };
        Vista {
            conexion,
            mi_id: "1".into(),
            propio: Disponibilidad::Libre,
            datos: Some(Instantanea {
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

    fn editado() -> Formulario {
        Formulario {
            nombre: " Ana María ".into(),
            nombre_editado: true,
            clave: "secreta".into(),
            libre: EditorColor {
                edicion: Some(([9, 9, 9], Instant::now())),
            },
            ..Formulario::default()
        }
    }

    #[test]
    fn cerrar_envia_lo_que_se_estaba_editando() {
        let mut f = editado();
        let a = f.cerrar(&vista(Conexion::Conectado));
        assert!(matches!(&a[0], Accion::Nombre(n) if n == "Ana María"));
        assert!(matches!(
            a[1],
            Accion::Color(Campo::Libre, Color([9, 9, 9]))
        ));
        assert_eq!(a.len(), 2);
        assert!(f.clave.is_empty(), "la clave no se queda en memoria");
        assert!(f.cerrar(&vista(Conexion::Conectado)).is_empty());
    }

    #[test]
    fn los_errores_sobreviven_al_cierre_y_los_aciertos_no() {
        let mut f = Formulario::default();
        f.cambio(Campo::Color, Err("sin conexión".into()));
        f.cambio(Campo::Libre, Ok(()));
        f.cerrar(&vista(Conexion::Conectado));
        assert!(matches!(
            f.progreso.as_slice(),
            [(Campo::Color, Progreso::Error(_))]
        ));
    }

    #[test]
    fn sin_conexion_no_se_envia_nada() {
        assert!(editado().cerrar(&vista(Conexion::Conectando)).is_empty());
    }
}
