//! Monitor de sensores de Media Foundation (Windows 10 1703): avisa cuando cualquier programa
//! empieza o deja de recibir imagen de una cámara.
use std::ffi::{CStr, c_void};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex, PoisonError};

use windows::Win32::Media::MediaFoundation::{
    IMFSensorActivitiesReport, IMFSensorActivitiesReportCallback,
    IMFSensorActivitiesReportCallback_Impl, IMFSensorActivityMonitor, MF_VERSION, MFSTARTUP_LITE,
};
use windows::core::{Error, HRESULT, Interface, Ref, Result, implement};
use windows_sys::Win32::System::LibraryLoader::{
    GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
};

use super::{Evento, programa};
use crate::deteccion::{Dispositivo, Testigo};

/// `None` hasta el primer informe.
type Programas = Arc<Mutex<Option<Vec<String>>>>;

#[implement(IMFSensorActivitiesReportCallback)]
struct Receptor {
    programas: Programas,
    evento: Arc<Evento>,
}

impl IMFSensorActivitiesReportCallback_Impl for Receptor_Impl {
    fn OnActivitiesReport(&self, informe: Ref<IMFSensorActivitiesReport>) -> Result<()> {
        let activos = informe.ok().and_then(transmitiendo);
        *self
            .programas
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = activos.ok();
        self.evento.avisar();
        Ok(())
    }
}

fn transmitiendo(informe: &IMFSensorActivitiesReport) -> Result<Vec<String>> {
    let mut v = Vec::new();
    // SAFETY: llamadas COM sobre un informe vivo durante el aviso.
    unsafe {
        for i in 0..informe.GetCount()? {
            let camara = informe.GetActivityReport(i)?;
            for j in 0..camara.GetProcessCount()? {
                let p = camara.GetProcessActivity(j)?;
                if p.GetStreamingState()?.as_bool() {
                    v.push(programa(p.GetProcessId()?));
                }
            }
        }
    }
    Ok(v)
}

pub struct Monitor {
    programas: Programas,
    /// Soltarlo detiene los avisos.
    _monitor: Option<IMFSensorActivityMonitor>,
}

impl Monitor {
    pub fn iniciar(evento: Arc<Evento>) -> Self {
        let programas = Programas::default();
        let receptor = Receptor {
            programas: programas.clone(),
            evento,
        };
        let monitor = crear(&receptor.into())
            .inspect_err(|e| tracing::warn!(error = %e, "sin monitor de cámara; quedan los otros"))
            .ok();
        Self {
            programas,
            _monitor: monitor,
        }
    }

    pub fn leer(&self) -> Testigo {
        let p = self
            .programas
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        Testigo::nuevo("sensores", Dispositivo::Camara, p)
    }
}

/// Busca una función en una biblioteca de Windows. Se cargan a mano porque no existen en las
/// ediciones N sin el paquete multimedia: enlazadas de forma normal, ahí la aplicación ni
/// siquiera abriría. No se descargan nunca, así que el puntero siempre es válido.
fn funcion(dll: &str, nombre: &CStr) -> Result<unsafe extern "system" fn() -> isize> {
    let dll: Vec<u16> = dll.encode_utf16().chain([0]).collect();
    // SAFETY: cadenas terminadas en NUL; solo se busca en la carpeta del sistema.
    unsafe {
        let dll = LoadLibraryExW(dll.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if dll.is_null() {
            return Err(Error::from_thread());
        }
        GetProcAddress(dll, nombre.as_ptr().cast()).ok_or_else(Error::from_thread)
    }
}

fn crear(receptor: &IMFSensorActivitiesReportCallback) -> Result<IMFSensorActivityMonitor> {
    type Iniciar = unsafe extern "system" fn(u32, u32) -> HRESULT;
    type Crear = unsafe extern "system" fn(*mut c_void, *mut *mut c_void) -> HRESULT;
    let iniciar = funcion("mfplat.dll", c"MFStartup")?;
    let crear = funcion("mfsensorgroup.dll", c"MFCreateSensorActivityMonitor")?;
    // SAFETY: las firmas son las de `MFStartup` y `MFCreateSensorActivityMonitor`, y `monitor`
    // recibe una referencia propia. Media Foundation queda iniciado mientras viva el proceso.
    unsafe {
        let iniciar: Iniciar = std::mem::transmute(iniciar);
        let crear: Crear = std::mem::transmute(crear);
        iniciar(MF_VERSION, MFSTARTUP_LITE).ok()?;
        let mut monitor = null_mut();
        crear(receptor.as_raw(), &mut monitor).ok()?;
        let monitor = IMFSensorActivityMonitor::from_raw(monitor);
        monitor.Start()?;
        Ok(monitor)
    }
}
