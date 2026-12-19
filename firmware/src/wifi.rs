//! Wi-Fi: estación con respaldo en AP (modo mixto AP+STA). Ver docs/TAREA.md §4.4.
//!
//! - Con SSID guardado: STA con 30 s de límite.
//! - Sin SSID, o si falla: AP+STA, AP `Luz-XXXX` (últimos 2 bytes de la MAC del AP en hex),
//!   WPA2 con la clave [`AP_CLAVE`], canal 1, IP 192.168.71.1/24 con DHCP. Esa IP es la que
//!   ya trae por defecto `esp-idf-svc` para la interfaz AP (`RouterConfiguration::default()`
//!   en embedded-svc 0.29), por eso no se configura a mano.
//! - Mientras está en AP, reintenta como STA cada 30 s (si no hay clientes en el AP). Cuando la
//!   STA conecta, el AP sigue [`GRACIA_AP`] más (para que el celular vea la IP nueva en la
//!   página) y luego se apaga.
//! - En STA, si se pierde la conexión se reintenta 30 s y, si falla, se vuelve al AP.
//! - mDNS (`luz.local`, `_http._tcp` y `_luzly._tcp` :80) solo con la feature de cargo `mdns`, que requiere el
//!   componente remoto `espressif/mdns` (ver el informe de integración).
//!
//! Todo el driver vive en un hilo supervisor; el resto del firmware usa el handle [`Wifi`].
// La feature `mdns` puede no estar declarada todavía en Cargo.toml.

use std::net::Ipv4Addr;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use anyhow::{Result, anyhow};
use esp_idf_svc::eventloop::EspSystemEventLoop;
use esp_idf_svc::hal::modem::Modem;
use esp_idf_svc::nvs::EspDefaultNvsPartition;
use esp_idf_svc::sys;
use esp_idf_svc::wifi::{
    AccessPointConfiguration, AuthMethod, BlockingWifi, ClientConfiguration, Configuration,
    EspWifi, PmfConfiguration, WifiDeviceId,
};
use log::{info, warn};

use crate::config::bloquear;

/// Clave WPA2 del AP de configuración (documentada).
pub const AP_CLAVE: &str = "luz12345";
pub const AP_CANAL: u8 = 1;
/// IP del AP (valor por defecto de esp-idf-svc; ver el comentario del módulo).
pub const AP_IP: Ipv4Addr = Ipv4Addr::new(192, 168, 71, 1);
/// Nombre mDNS (`luz.local`).
#[cfg_attr(not(feature = "mdns"), allow(dead_code))]
pub const HOSTNAME: &str = "luz";

/// Límite para conectar como STA (asociación + DHCP) al arrancar o al perder la red.
const LIMITE_STA: Duration = Duration::from_secs(30);
/// Límite de cada reintento periódico desde el modo AP (más corto para molestar menos al AP).
const LIMITE_STA_DESDE_AP: Duration = Duration::from_secs(15);
/// Pausa entre reintentos como STA mientras está en AP.
const REINTENTO_DESDE_AP: Duration = Duration::from_secs(30);
/// Cada `connect()` dentro de un intento espera como mucho esto antes de reintentar.
const PASO_CONEXION: Duration = Duration::from_secs(10);
/// Tiempo que el AP sigue activo después de que la STA conecta.
pub const GRACIA_AP: Duration = Duration::from_secs(60);
const PERIODO_SUPERVISOR: Duration = Duration::from_secs(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modo {
    /// Solo estación (AP apagado).
    Sta,
    /// AP+STA: AP de configuración activo (la STA puede estar conectada o no).
    Ap,
}

impl Modo {
    /// `"sta"` | `"ap"` para `/api/info`.
    pub fn como_str(self) -> &'static str {
        match self {
            Modo::Sta => "sta",
            Modo::Ap => "ap",
        }
    }
}

/// Foto del estado del Wi-Fi para `/api/info` y `/api/wifi`. La actualiza el supervisor
/// cada segundo.
#[derive(Clone, Debug)]
pub struct InfoWifi {
    pub modo: Modo,
    /// SSID configurado para la STA (no la clave).
    pub ssid: Option<String>,
    /// La STA está asociada y tiene IP.
    pub conectado: bool,
    pub ip_sta: Option<Ipv4Addr>,
    pub ip_ap: Option<Ipv4Addr>,
    /// RSSI de la STA en dBm (None si no está conectada).
    pub rssi: Option<i32>,
    /// SSID del AP de configuración (`Luz-XXXX`).
    pub ssid_ap: String,
}

impl InfoWifi {
    /// IP principal: la de la STA si está conectada; si no, la del AP.
    pub fn ip(&self) -> Option<Ipv4Addr> {
        self.ip_sta.or(self.ip_ap)
    }
}

enum Comando {
    Credenciales { ssid: Option<String>, clave: String },
    Escanear { resp: Sender<Result<Vec<RedEncontrada>>> },
}

/// Red Wi-Fi encontrada en un escaneo (para `GET /api/wifi/redes`).
#[derive(Clone, Debug, serde::Serialize)]
pub struct RedEncontrada {
    pub ssid: String,
    /// dBm (más cerca de 0 = mejor señal).
    pub rssi: i8,
    pub canal: u8,
    /// `false` = red abierta.
    pub segura: bool,
}

/// Handle clonable (Send + Sync) hacia el supervisor Wi-Fi.
#[derive(Clone)]
pub struct Wifi {
    info: Arc<Mutex<InfoWifi>>,
    tx: Sender<Comando>,
}

impl Wifi {
    pub fn info(&self) -> InfoWifi {
        bloquear(&self.info).clone()
    }

    /// Cambia las credenciales en caliente (no las guarda en NVS: eso es `Config::guardar_wifi`).
    /// `ssid = None` (o vacío) olvida la red y deja el equipo en AP. Vuelve de inmediato: la
    /// reconexión la hace el supervisor ~0.5 s después (para que salga la respuesta HTTP).
    pub fn cambiar_credenciales(&self, ssid: Option<String>, clave: String) -> Result<()> {
        let ssid = ssid.filter(|s| !s.is_empty());
        self.tx
            .send(Comando::Credenciales { ssid, clave })
            .map_err(|_| anyhow!("el supervisor Wi-Fi no está corriendo"))
    }

    /// Escanea las redes visibles (bloquea hasta ~10 s). Redes únicas por SSID, la de mejor
    /// señal primero. En modo AP el escaneo puede cortar un instante a los clientes del AP.
    pub fn escanear(&self) -> Result<Vec<RedEncontrada>> {
        let (resp, rx) = std::sync::mpsc::channel();
        self.tx
            .send(Comando::Escanear { resp })
            .map_err(|_| anyhow!("el supervisor Wi-Fi no está corriendo"))?;
        rx.recv_timeout(Duration::from_secs(15))
            .map_err(|_| anyhow!("el escaneo no respondió a tiempo"))?
    }
}

/// Crea el driver, hace el primer intento de conexión (bloquea hasta ~30 s si hay SSID) y
/// lanza el hilo supervisor. Al volver, la red está arriba en STA o en AP.
pub fn iniciar(
    modem: Modem<'static>,
    sysloop: EspSystemEventLoop,
    nvs: Option<EspDefaultNvsPartition>,
    ssid: Option<String>,
    clave: String,
) -> Result<Wifi> {
    let esp_wifi = EspWifi::new(modem, sysloop.clone(), nvs)?;
    let wifi = BlockingWifi::wrap(esp_wifi, sysloop)?;

    let mac = wifi.wifi().get_mac(WifiDeviceId::Ap)?;
    let ssid_ap = format!("Luz-{:02X}{:02X}", mac[4], mac[5]);
    let ap_conf = AccessPointConfiguration {
        ssid: ssid_ap.as_str().try_into().map_err(|_| anyhow!("SSID del AP inválido"))?,
        channel: AP_CANAL,
        auth_method: AuthMethod::WPA2Personal,
        password: AP_CLAVE.try_into().map_err(|_| anyhow!("clave del AP inválida"))?,
        max_connections: 4,
        ..Default::default()
    };

    let ssid = ssid.filter(|s| !s.is_empty());
    let info = Arc::new(Mutex::new(InfoWifi {
        modo: Modo::Ap,
        ssid: ssid.clone(),
        conectado: false,
        ip_sta: None,
        ip_ap: None,
        rssi: None,
        ssid_ap: ssid_ap.clone(),
    }));

    let mut sup = Supervisor {
        wifi,
        ssid,
        clave,
        ap_conf,
        modo: Modo::Ap,
        info: info.clone(),
        sta_ok_desde: None,
        proximo_reintento: Instant::now() + REINTENTO_DESDE_AP,
        forzar_reintento: false,
        #[cfg(feature = "mdns")]
        _mdns: None,
    };
    sup.arrancar()?;

    #[cfg(feature = "mdns")]
    {
        match iniciar_mdns(&ssid_ap) {
            Ok(m) => sup._mdns = Some(m),
            Err(e) => warn!("wifi: mDNS no disponible: {e:?}"),
        }
    }

    sup.publicar_info();

    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("wifi".into())
        .stack_size(8192)
        .spawn(move || sup.correr(rx))?;

    Ok(Wifi { info, tx })
}

#[cfg(feature = "mdns")]
fn iniciar_mdns(id: &str) -> Result<esp_idf_svc::mdns::EspMdns> {
    let mut mdns = esp_idf_svc::mdns::EspMdns::take()?;
    mdns.set_hostname(HOSTNAME)?;
    // El nombre lleva el identificador: puede haber varias luces en la misma red.
    mdns.set_instance_name(id)?;
    mdns.add_service(Some(id), "_http", "_tcp", 80, &[("path", "/")])?;
    let version = luz_nucleo::protocolo::VERSION.to_string();
    mdns.add_service(Some(id), "_luzly", "_tcp", 80, &[("id", id), ("proto", version.as_str())])?;
    info!("wifi: mDNS activo como {HOSTNAME}.local");
    Ok(mdns)
}

struct Supervisor {
    wifi: BlockingWifi<EspWifi<'static>>,
    ssid: Option<String>,
    clave: String,
    ap_conf: AccessPointConfiguration,
    modo: Modo,
    info: Arc<Mutex<InfoWifi>>,
    /// Momento en que la STA quedó conectada estando en modo AP (para la gracia).
    sta_ok_desde: Option<Instant>,
    proximo_reintento: Instant,
    /// Reintentar aunque haya clientes en el AP (credenciales recién cambiadas).
    forzar_reintento: bool,
    #[cfg(feature = "mdns")]
    _mdns: Option<esp_idf_svc::mdns::EspMdns>,
}

impl Supervisor {
    fn conf_cliente(&self) -> Result<ClientConfiguration> {
        let Some(ssid) = self.ssid.as_deref() else {
            return Ok(ClientConfiguration::default());
        };
        Ok(ClientConfiguration {
            ssid: ssid.try_into().map_err(|_| anyhow!("SSID demasiado largo"))?,
            password: self.clave.as_str().try_into().map_err(|_| anyhow!("clave demasiado larga"))?,
            auth_method: if self.clave.is_empty() {
                AuthMethod::None
            } else {
                AuthMethod::WPA2Personal
            },
            pmf_cfg: PmfConfiguration::Capable { required: false },
            ..Default::default()
        })
    }

    /// Primer arranque: STA si hay SSID y conecta en 30 s; si no, AP+STA.
    fn arrancar(&mut self) -> Result<()> {
        if self.ssid.is_some() {
            let conf = self.conf_cliente()?;
            self.wifi.set_configuration(&Configuration::Client(conf))?;
            self.wifi.start()?;
            self.modo = Modo::Sta;
            if self.intentar_sta(LIMITE_STA) {
                return Ok(());
            }
            warn!("wifi: no se pudo conectar a {:?}; se activa el AP", self.ssid);
            self.wifi.stop()?;
        }
        self.configurar_ap()?;
        self.wifi.start()?;
        Ok(())
    }

    fn configurar_ap(&mut self) -> Result<()> {
        let conf = self.conf_cliente()?;
        self.wifi
            .set_configuration(&Configuration::Mixed(conf, self.ap_conf.clone()))?;
        self.modo = Modo::Ap;
        self.sta_ok_desde = None;
        self.proximo_reintento = Instant::now() + REINTENTO_DESDE_AP;
        info!(
            "wifi: AP \"{}\" activo (clave {AP_CLAVE}, canal {AP_CANAL}, IP {AP_IP})",
            self.ap_conf.ssid
        );
        Ok(())
    }

    /// Pasa de STA a AP+STA (reinicia el driver).
    fn activar_ap(&mut self) {
        let _ = self.wifi.wifi_mut().disconnect();
        if let Err(e) = self.wifi.stop() {
            warn!("wifi: stop: {e}");
        }
        if let Err(e) = self.configurar_ap() {
            warn!("wifi: configurando AP: {e:?}");
        }
        if let Err(e) = self.wifi.start() {
            warn!("wifi: start (AP): {e}");
        }
    }

    /// Apaga el AP sin tocar la conexión STA (mismo método que usa wifi_provisioning).
    fn desactivar_ap(&mut self) {
        let r = sys::esp!(unsafe { sys::esp_wifi_set_mode(sys::wifi_mode_t_WIFI_MODE_STA) });
        match r {
            Ok(()) => {
                info!("wifi: STA estable; AP apagado");
                self.modo = Modo::Sta;
                self.sta_ok_desde = None;
            }
            Err(e) => warn!("wifi: no se pudo apagar el AP: {e}"),
        }
    }

    fn sta_conectada(&self) -> bool {
        self.wifi.wifi().driver().is_sta_connected().unwrap_or(false)
            && self.wifi.wifi().sta_netif().is_up().unwrap_or(false)
    }

    fn clientes_en_ap(&self) -> usize {
        let mut lista: sys::wifi_sta_list_t = Default::default();
        if unsafe { sys::esp_wifi_ap_get_sta_list(&mut lista) } == sys::ESP_OK {
            lista.num.max(0) as usize
        } else {
            0
        }
    }

    /// Intenta conectar la STA (asociación + IP) dentro de `limite`. Usa la configuración de
    /// cliente que ya tiene el driver.
    fn intentar_sta(&mut self, limite: Duration) -> bool {
        let Some(ssid) = self.ssid.clone() else {
            return false;
        };
        info!("wifi: conectando a \"{ssid}\" (límite {limite:?})");
        let fin = Instant::now() + limite;
        loop {
            let resto = fin.saturating_duration_since(Instant::now());
            if resto.is_zero() {
                break;
            }
            if let Err(e) = self.wifi.wifi_mut().connect() {
                warn!("wifi: connect: {e}");
            }
            let paso = resto.min(PASO_CONEXION);
            let _ = self.wifi.wifi_wait_while(
                || self.wifi.wifi().driver().is_sta_connected().map(|c| !c),
                Some(paso),
            );
            if self.wifi.wifi().driver().is_sta_connected().unwrap_or(false) {
                let resto = fin
                    .saturating_duration_since(Instant::now())
                    .max(Duration::from_secs(5));
                let _ = self.wifi.ip_wait_while(
                    || self.wifi.wifi().sta_netif().is_up().map(|u| !u),
                    Some(resto),
                );
                if self.sta_conectada() {
                    if let Ok(ip) = self.wifi.wifi().sta_netif().get_ip_info() {
                        info!("wifi: conectado a \"{ssid}\", IP {}", ip.ip);
                    }
                    return true;
                }
            }
            // Cancelar el intento en curso antes del siguiente connect().
            let _ = self.wifi.wifi_mut().disconnect();
        }
        warn!("wifi: no se pudo conectar a \"{ssid}\"");
        false
    }

    fn aplicar_credenciales(&mut self, ssid: Option<String>, clave: String) {
        // Dar tiempo a que salga la respuesta HTTP de POST /api/wifi.
        std::thread::sleep(Duration::from_millis(500));
        info!("wifi: nuevas credenciales (ssid={ssid:?})");
        self.ssid = ssid;
        self.clave = clave;

        let _ = self.wifi.wifi_mut().disconnect();
        let _ = self.wifi.wifi_wait_while(
            || self.wifi.wifi().driver().is_sta_connected(),
            Some(Duration::from_secs(5)),
        );

        let conf = match self.conf_cliente() {
            Ok(c) => c,
            Err(e) => {
                warn!("wifi: credenciales inválidas: {e:?}");
                return;
            }
        };

        match self.modo {
            Modo::Ap => {
                // Se mantiene el AP y se intenta en el próximo ciclo, aunque haya clientes.
                if let Err(e) = self
                    .wifi
                    .set_configuration(&Configuration::Mixed(conf, self.ap_conf.clone()))
                {
                    warn!("wifi: set_configuration (AP+STA): {e}");
                }
                self.sta_ok_desde = None;
                self.proximo_reintento = Instant::now();
                self.forzar_reintento = self.ssid.is_some();
            }
            Modo::Sta => {
                if self.ssid.is_none() {
                    self.activar_ap();
                    return;
                }
                if let Err(e) = self.wifi.set_configuration(&Configuration::Client(conf)) {
                    warn!("wifi: set_configuration (STA): {e}");
                }
                if !self.intentar_sta(LIMITE_STA) {
                    self.activar_ap();
                }
            }
        }
    }

    fn vigilar(&mut self) {
        let ahora = Instant::now();
        match self.modo {
            Modo::Sta => {
                if !self.sta_conectada() {
                    warn!("wifi: se perdió la conexión STA; reintentando");
                    if !self.intentar_sta(LIMITE_STA) {
                        self.activar_ap();
                    }
                }
            }
            Modo::Ap => {
                if self.sta_conectada() {
                    let desde = *self.sta_ok_desde.get_or_insert(ahora);
                    if ahora.duration_since(desde) >= GRACIA_AP {
                        self.desactivar_ap();
                    }
                    return;
                }
                self.sta_ok_desde = None;
                if self.ssid.is_none() || ahora < self.proximo_reintento {
                    return;
                }
                if !self.forzar_reintento && self.clientes_en_ap() > 0 {
                    // Alguien está usando el AP (p. ej. configurando): no molestar.
                    self.proximo_reintento = ahora + REINTENTO_DESDE_AP;
                    return;
                }
                let limite = if self.forzar_reintento { LIMITE_STA } else { LIMITE_STA_DESDE_AP };
                self.forzar_reintento = false;
                if self.intentar_sta(limite) {
                    self.sta_ok_desde = Some(Instant::now());
                } else {
                    self.proximo_reintento = Instant::now() + REINTENTO_DESDE_AP;
                }
            }
        }
    }

    fn publicar_info(&self) {
        let w = self.wifi.wifi();
        let conectado = self.sta_conectada();
        let ip_sta = if conectado {
            w.sta_netif().get_ip_info().ok().map(|i| i.ip).filter(|ip| !ip.is_unspecified())
        } else {
            None
        };
        let ip_ap = if self.modo == Modo::Ap {
            w.ap_netif().get_ip_info().ok().map(|i| i.ip)
        } else {
            None
        };
        let rssi = if conectado { w.driver().get_rssi().ok() } else { None };

        let mut info = bloquear(&self.info);
        info.modo = self.modo;
        info.ssid = self.ssid.clone();
        info.conectado = conectado;
        info.ip_sta = ip_sta;
        info.ip_ap = ip_ap;
        info.rssi = rssi;
    }

    fn escanear(&mut self) -> Result<Vec<RedEncontrada>> {
        let mut redes: Vec<RedEncontrada> = Vec::new();
        for ap in self.wifi.scan()? {
            if ap.ssid.is_empty() {
                continue; // redes ocultas
            }
            let segura = !matches!(ap.auth_method, None | Some(AuthMethod::None));
            match redes.iter_mut().find(|r| r.ssid == ap.ssid.as_str()) {
                Some(r) if r.rssi >= ap.signal_strength => {}
                Some(r) => {
                    r.rssi = ap.signal_strength;
                    r.canal = ap.channel;
                    r.segura = segura;
                }
                None => redes.push(RedEncontrada {
                    ssid: ap.ssid.as_str().to_string(),
                    rssi: ap.signal_strength,
                    canal: ap.channel,
                    segura,
                }),
            }
        }
        redes.sort_by(|a, b| b.rssi.cmp(&a.rssi));
        log::info!("wifi: escaneo encontró {} redes", redes.len());
        Ok(redes)
    }

    fn correr(mut self, rx: Receiver<Comando>) {
        loop {
            match rx.recv_timeout(PERIODO_SUPERVISOR) {
                Ok(Comando::Credenciales { ssid, clave }) => {
                    self.aplicar_credenciales(ssid, clave);
                    self.publicar_info();
                }
                Ok(Comando::Escanear { resp }) => {
                    let _ = resp.send(self.escanear());
                }
                Err(RecvTimeoutError::Timeout) => {}
                // Todos los handles se soltaron: el driver sigue vivo igual.
                Err(RecvTimeoutError::Disconnected) => std::thread::sleep(PERIODO_SUPERVISOR),
            }
            self.vigilar();
            self.publicar_info();
        }
    }
}
