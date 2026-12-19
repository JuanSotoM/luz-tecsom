//! Ensamblado: el hilo principal es dueño de la bandeja y la ventana (macOS lo exige); la red
//! y la detección viven en sus hilos y se comunican por mensajes.
use std::path::PathBuf;
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use luz_nucleo::protocolo::Disponibilidad;
use tokio::sync::{mpsc, watch};
use tray_icon::menu::MenuEvent;
use tray_icon::{Icon, TrayIcon, TrayIconBuilder};
use winit::application::ApplicationHandler;
use winit::event::{StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::WindowId;

use crate::ajustes::Ajustes;
use crate::deteccion;
use crate::plataforma::{inicio_auto, tema};
use crate::red::{self, Aviso, Orden};
use crate::ui::icono::{self, Fondo, Icono};
use crate::ui::menu::{self, Modelo};
use crate::ui::ventana::{Accion, Formulario, Ventana};
use crate::vista::{Conexion, Vista};

/// Margen para despedirse del dispositivo al salir.
const LIMITE_DESPEDIDA: Duration = Duration::from_secs(2);
const LADO_ICONO: u32 = if cfg!(windows) { 32 } else { 44 };
/// macOS da 22 puntos de alto; con margen, el arco queda del tamaño de los demás iconos.
const OCUPA: f32 = if cfg!(target_os = "macos") { 0.82 } else { 1.0 };

pub enum Evento {
    Red(Aviso),
    Menu(MenuEvent),
    Repintar(Duration),
}

struct App {
    carpeta: PathBuf,
    ajustes: Ajustes,
    vista: Vista,
    inicio_auto: bool,
    ordenes: mpsc::UnboundedSender<Orden>,
    hilo_red: Option<JoinHandle<()>>,
    proxy: EventLoopProxy<Evento>,
    bandeja: Option<TrayIcon>,
    pintado: Option<((Icono, Fondo), Modelo)>,
    ventana: Option<Ventana>,
    /// Vive más que la ventana: conserva el resultado de lo último que se intentó guardar.
    formulario: Formulario,
    aviso: Option<String>,
    /// Mantiene abierto el canal del estado propio aunque termine el hilo de detección.
    _propio: watch::Sender<Disponibilidad>,
}

pub fn ejecutar(carpeta: PathBuf, ajustes: Ajustes) -> Result<(), Box<dyn std::error::Error>> {
    let mut constructor = EventLoop::<Evento>::with_user_event();
    #[cfg(target_os = "macos")]
    {
        use winit::platform::macos::{ActivationPolicy, EventLoopBuilderExtMacOS};
        // Solo barra de menús: sin icono en el Dock.
        constructor.with_activation_policy(ActivationPolicy::Accessory);
    }
    let eventos = constructor.build()?;
    let proxy = eventos.create_proxy();

    let (propio_tx, propio) = watch::channel(Disponibilidad::Desconocido);
    let propio_vivo = propio_tx.clone();
    deteccion::iniciar(move |d| {
        propio_tx.send_replace(d);
    })?;

    let (ordenes, rx) = mpsc::unbounded_channel();
    let (p, a) = (proxy.clone(), ajustes.clone());
    let vista = Vista {
        conexion: if ajustes.dispositivo.is_some() {
            Conexion::Conectando
        } else {
            Conexion::SinConfigurar
        },
        mi_id: ajustes.id.clone(),
        propio: Disponibilidad::Desconocido,
        datos: None,
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let hilo_red = std::thread::Builder::new()
        .name("red".into())
        .spawn(move || {
            runtime.block_on(red::correr(a, rx, propio, move |aviso| {
                let _ = p.send_event(Evento::Red(aviso));
            }));
            // No esperar a una búsqueda o un registro que siga en curso.
            runtime.shutdown_background();
        })?;

    let p = proxy.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |e| {
        let _ = p.send_event(Evento::Menu(e));
    })));

    let mut app = App {
        carpeta,
        ajustes,
        vista,
        inicio_auto: inicio_auto::activado(),
        ordenes,
        hilo_red: Some(hilo_red),
        proxy,
        bandeja: None,
        pintado: None,
        ventana: None,
        formulario: Formulario::default(),
        aviso: None,
        _propio: propio_vivo,
    };
    eventos.run_app(&mut app)?;
    Ok(())
}

impl App {
    /// Actualiza el icono y el menú, solo si cambió lo que muestran.
    fn refrescar_bandeja(&mut self) {
        let Some(b) = &self.bandeja else { return };
        let nuevo = (
            (Icono::de(&self.vista), tema::fondo(b)),
            menu::modelo(&self.vista, self.inicio_auto, self.aviso.as_deref()),
        );
        if self.pintado.as_ref() == Some(&nuevo) {
            return;
        }
        let (icono_antes, modelo_antes) = self.pintado.take().unzip();
        if icono_antes != Some(nuevo.0) {
            match Icon::from_rgba(
                icono::dibujar(nuevo.0.0, nuevo.0.1, LADO_ICONO, OCUPA),
                LADO_ICONO,
                LADO_ICONO,
            ) {
                Ok(i) => {
                    if let Err(e) = b.set_icon(Some(i)) {
                        tracing::warn!(error = %e, "no se pudo cambiar el icono");
                    }
                }
                Err(e) => tracing::error!(error = %e, "icono inválido"),
            }
        }
        if modelo_antes.as_ref() != Some(&nuevo.1) {
            match menu::construir(&nuevo.1) {
                Ok(m) => b.set_menu(Some(Box::new(m))),
                Err(e) => tracing::error!(error = %e, "no se pudo construir el menú"),
            }
            let _ = b.set_tooltip(Some(&nuevo.1.resumen));
        }
        tracing::debug!(icono = ?nuevo.0, "bandeja");
        self.pintado = Some(nuevo);
    }

    fn abrir_ventana(&mut self, eventos: &ActiveEventLoop) {
        if let Some(v) = &self.ventana {
            v.al_frente();
            return;
        }
        let p = self.proxy.clone();
        match Ventana::abrir(eventos, move |d| {
            let _ = p.send_event(Evento::Repintar(d));
        }) {
            Ok(v) => {
                self.ventana = Some(v);
                self.aviso = None;
            }
            Err(e) => {
                tracing::error!(error = %e, "no se pudo abrir la configuración");
                self.aviso = Some(format!("No se pudo abrir la configuración: {e}"));
            }
        }
    }

    fn guardar(&mut self, a: Ajustes) -> Result<(), String> {
        self.ajustes = a;
        self.ajustes.guardar(&self.carpeta).map_err(|e| {
            tracing::error!(error = %e, "no se pudieron guardar los ajustes");
            format!("conectado, pero no se pudieron guardar los ajustes en esta computadora: {e}")
        })
    }

    /// Cierra la ventana enviando antes lo que se estaba editando.
    fn cerrar_ventana(&mut self) {
        self.ventana = None;
        for a in self.formulario.cerrar(&self.vista) {
            self.accion(a);
        }
    }

    fn cambiar_inicio(&mut self, activar: bool) {
        if let Err(e) = inicio_auto::cambiar(activar) {
            tracing::error!(error = %e, "no se pudo cambiar el inicio automático");
        }
        // La marca refleja lo que quedó en el sistema, no lo que se pidió.
        self.inicio_auto = inicio_auto::activado();
        self.pintado = None;
    }

    fn accion(&mut self, a: Accion) {
        let orden = match a {
            Accion::Buscar => Orden::Buscar,
            Accion::Registrar(r) => Orden::Registrar(r),
            Accion::Nombre(n) => Orden::Nombre(n),
            Accion::Color(campo, c) => Orden::Color(campo, c),
            Accion::InicioAuto(activar) => {
                self.cambiar_inicio(activar);
                self.refrescar_bandeja();
                return;
            }
        };
        let _ = self.ordenes.send(orden);
    }

    fn aviso(&mut self, a: Aviso) {
        match a {
            Aviso::Vista(v) => {
                self.vista = *v;
                self.refrescar_bandeja();
            }
            Aviso::Reubicado(a) => {
                let _ = self.guardar(a); // ya quedó en el registro; se volverá a buscar
            }
            Aviso::Registro(r) => {
                let r = r.and_then(|a| self.guardar(a));
                self.formulario.registrado(r);
            }
            Aviso::Encontrados(d) => self.formulario.encontrados(d),
            Aviso::Cambio(campo, r) => {
                if let Err(e) = &r {
                    tracing::warn!(?campo, error = %e, "no se guardó un cambio");
                    if self.ventana.is_none() {
                        self.aviso = Some("Un cambio no se guardó; abre Configuración".into());
                        self.refrescar_bandeja();
                    }
                }
                self.formulario.cambio(campo, r);
            }
        }
        if let Some(v) = &self.ventana {
            v.repintar();
        }
    }

    fn despedirse(&mut self) {
        let _ = self.ordenes.send(Orden::Salir);
        if let Some(h) = self.hilo_red.take() {
            let fin = Instant::now() + LIMITE_DESPEDIDA;
            while !h.is_finished() && Instant::now() < fin {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
    }
}

impl ApplicationHandler<Evento> for App {
    fn new_events(&mut self, eventos: &ActiveEventLoop, causa: StartCause) {
        match causa {
            StartCause::Init => {
                eventos.set_control_flow(ControlFlow::Wait);
                // En macOS la bandeja solo se puede crear con el bucle de eventos en marcha.
                match TrayIconBuilder::new().build() {
                    Ok(b) => self.bandeja = Some(b),
                    Err(e) => tracing::error!(error = %e, "no hay bandeja del sistema"),
                }
                if self.ajustes.dispositivo.is_none() {
                    self.abrir_ventana(eventos);
                }
                self.refrescar_bandeja();
            }
            StartCause::ResumeTimeReached { .. } => {
                if let Some(v) = &mut self.ventana {
                    v.repintar_en = None;
                    v.repintar();
                }
            }
            _ => {}
        }
    }

    fn resumed(&mut self, _: &ActiveEventLoop) {}

    fn user_event(&mut self, eventos: &ActiveEventLoop, e: Evento) {
        match e {
            Evento::Red(a) => self.aviso(a),
            Evento::Menu(m) => match m.id.as_ref() {
                menu::ID_CONFIGURAR => {
                    self.abrir_ventana(eventos);
                    self.refrescar_bandeja();
                }
                menu::ID_INICIO => {
                    self.cambiar_inicio(!self.inicio_auto);
                    self.refrescar_bandeja();
                }
                menu::ID_SALIR => eventos.exit(),
                _ => {}
            },
            Evento::Repintar(d) => {
                if let Some(v) = &mut self.ventana {
                    let cuando = Instant::now().checked_add(d);
                    v.repintar_en = match (v.repintar_en, cuando) {
                        (Some(a), Some(b)) => Some(a.min(b)),
                        (a, b) => a.or(b),
                    };
                }
            }
        }
    }

    fn window_event(&mut self, _: &ActiveEventLoop, id: WindowId, e: WindowEvent) {
        let Some(v) = self.ventana.as_mut().filter(|v| v.id() == id) else {
            return;
        };
        match e {
            WindowEvent::CloseRequested => self.cerrar_ventana(),
            WindowEvent::RedrawRequested => {
                let dispositivo = self.ajustes.dispositivo.as_ref();
                for a in v.pintar(
                    &mut self.formulario,
                    &self.vista,
                    self.inicio_auto,
                    dispositivo,
                ) {
                    self.accion(a);
                }
            }
            e => v.evento(&e),
        }
    }

    fn about_to_wait(&mut self, eventos: &ActiveEventLoop) {
        // Cambiar de tema o de fondo de pantalla despierta el bucle de eventos: es el momento de
        // comprobarlo, sin un temporizador.
        if let (Some(b), Some(((_, antes), _))) = (&self.bandeja, &self.pintado)
            && tema::fondo(b) != *antes
        {
            self.refrescar_bandeja();
        }
        // Con la ventana cerrada no hay nada programado: el proceso duerme.
        eventos.set_control_flow(match self.ventana.as_ref().and_then(|v| v.repintar_en) {
            Some(t) => ControlFlow::WaitUntil(t),
            None => ControlFlow::Wait,
        });
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.cerrar_ventana();
        self.bandeja = None;
        self.despedirse();
    }
}
