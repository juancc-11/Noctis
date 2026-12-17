//! Acción 3: registrar o actualizar equipos (inventario persistente, sin contraseñas)
//! y preferencias (tiempos de espera, rutas base, carpeta local).

use std::time::Instant;

use serde::Deserialize;
use tauri::State;

use super::lock_err;
use crate::evidence::{self, EvidenceRecord};
use crate::models::{elapsed_ms, OperationResult};
use crate::session::SessionState;
use crate::store::{write_json_atomic, AppStore, Device, Platform, Preferences, Protocolo, INVENTORY_FILE, PREFERENCES_FILE};
use crate::validators;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeviceInput {
    pub id: Option<String>,
    pub nombre: String,
    pub direccion: String,
    pub sistema: Platform,
    pub descripcion: String,
    pub puerto_ssh: u16,
    #[serde(default)]
    pub protocolo: Protocolo,
    #[serde(default)]
    pub servicios_autorizados: Vec<String>,
    #[serde(default)]
    pub recuperacion_autorizada: bool,
}

fn validate_device(input: &DeviceInput) -> Result<(String, String, String, u16), String> {
    Ok((
        validators::validate_device_name(&input.nombre)?,
        validators::validate_address(&input.direccion)?,
        validators::validate_description(&input.descripcion)?,
        validators::validate_port(input.puerto_ssh)?,
    ))
}

#[tauri::command]
pub async fn save_device(
    input: DeviceInput,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<Vec<Device>>, String> {
    let start = Instant::now();
    let destino = input.nombre.trim().to_string();
    let (nombre, direccion, descripcion, puerto_ssh) = match validate_device(&input) {
        Ok(v) => v,
        Err(msg) => return Ok(OperationResult::failed(destino, msg, elapsed_ms(start))),
    };

    let mut devices = store.devices();
    let editing = input.id.as_deref();
    let was_local = editing.and_then(|id| devices.iter().find(|d| d.id == id)).is_some_and(|d| d.local);
    // WinRM/PSRP solo administra Windows; «Este equipo» siempre usa el puente local (SSH).
    let protocolo = if was_local { Protocolo::Ssh } else { input.protocolo };
    if protocolo == Protocolo::Winrm && input.sistema != Platform::Windows {
        return Ok(OperationResult::failed(destino, "WinRM/PSRP solo está disponible para equipos Windows. Usa SSH para Linux.", elapsed_ms(start)));
    }
    if let Some(id) = editing {
        if !devices.iter().any(|d| d.id == id) {
            return Ok(OperationResult::failed(destino, "El equipo que intentas actualizar ya no existe.", elapsed_ms(start)));
        }
        if session.connection(id).is_some() {
            return Ok(OperationResult::failed(
                destino,
                "Cierra la conexión con este equipo antes de modificar sus datos.",
                elapsed_ms(start),
            ));
        }
    }
    // Duplicados: nombre (sin distinguir mayúsculas) o misma dirección y puerto.
    let others = devices.iter().filter(|d| Some(d.id.as_str()) != editing);
    for other in others {
        if other.nombre.eq_ignore_ascii_case(&nombre) {
            return Ok(OperationResult::failed(destino, format!("Ya existe un equipo llamado «{}».", other.nombre), elapsed_ms(start)));
        }
        if other.direccion == direccion && other.puerto_ssh == puerto_ssh {
            return Ok(OperationResult::failed(
                destino,
                format!("La dirección {direccion}:{puerto_ssh} ya está registrada para «{}».", other.nombre),
                elapsed_ms(start),
            ));
        }
    }

    // Servicios de práctica: nombres válidos para la plataforma y nunca el acceso administrativo.
    let mut servicios_autorizados = Vec::new();
    for raw in input.servicios_autorizados.iter().map(|s| s.trim()).filter(|s| !s.is_empty()) {
        let name = match crate::services::validate_service_name(input.sistema, raw) {
            Ok(n) => n,
            Err(e) => return Ok(OperationResult::failed(destino, e, elapsed_ms(start))),
        };
        if crate::services::is_protected(&name) {
            return Ok(OperationResult::failed(
                destino,
                format!("«{name}» mantiene el acceso administrativo o la red y no puede autorizarse."),
                elapsed_ms(start),
            ));
        }
        if !servicios_autorizados.iter().any(|s: &String| s.eq_ignore_ascii_case(&name)) {
            servicios_autorizados.push(name);
        }
    }

    let device = Device {
        id: editing.map(str::to_string).unwrap_or_else(|| uuid::Uuid::new_v4().to_string()),
        nombre: nombre.clone(),
        direccion: direccion.clone(),
        sistema: input.sistema,
        descripcion,
        puerto_ssh,
        protocolo,
        servicios_autorizados,
        recuperacion_autorizada: input.recuperacion_autorizada,
        // Editar «Este equipo» desde el formulario no le quita su condición de equipo local.
        local: was_local,
    };
    match devices.iter_mut().find(|d| d.id == device.id) {
        Some(existing) => *existing = device.clone(),
        None => devices.push(device.clone()),
    }

    let dir = store.data_dir()?;
    {
        let _guard = store.write_lock.lock().await;
        if let Err(err) = write_json_atomic(&dir.join(INVENTORY_FILE), &devices).await {
            return Ok(OperationResult::failed(nombre, err, elapsed_ms(start)));
        }
    }
    *store.devices.lock().map_err(lock_err)? = devices.clone();

    let mut rec = EvidenceRecord::new(&session, "3 Registrar o actualizar equipo", &nombre, None);
    rec.parametros = format!(
        "operacion={}; direccion={direccion}; puerto={puerto_ssh}; protocolo={}; sistema={}",
        if editing.is_some() { "actualizar" } else { "registrar" },
        device.protocolo.label(),
        device.sistema.label()
    );
    rec.resultado = "completado".into();
    rec.verificado = true;
    rec.evidencia = Some(INVENTORY_FILE.into());
    evidence::record(&store, &session, rec).await;

    Ok(OperationResult::completed(nombre, devices, elapsed_ms(start)))
}

#[tauri::command]
pub async fn delete_device(
    id: String,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<Vec<Device>>, String> {
    let start = Instant::now();
    let mut devices = store.devices();
    let Some(pos) = devices.iter().position(|d| d.id == id) else {
        return Ok(OperationResult::failed("inventario", "El equipo ya no existe.", elapsed_ms(start)));
    };
    let nombre = devices[pos].nombre.clone();
    if session.connection(&id).is_some() {
        return Ok(OperationResult::failed(nombre, "Cierra la conexión antes de eliminar el equipo.", elapsed_ms(start)));
    }
    devices.remove(pos);
    let dir = store.data_dir()?;
    {
        let _guard = store.write_lock.lock().await;
        if let Err(err) = write_json_atomic(&dir.join(INVENTORY_FILE), &devices).await {
            return Ok(OperationResult::failed(nombre, err, elapsed_ms(start)));
        }
    }
    *store.devices.lock().map_err(lock_err)? = devices.clone();

    let mut rec = EvidenceRecord::new(&session, "3 Eliminar equipo del inventario", &nombre, None);
    rec.resultado = "completado".into();
    rec.verificado = true;
    evidence::record(&store, &session, rec).await;
    Ok(OperationResult::completed(nombre, devices, elapsed_ms(start)))
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PreferencesInput {
    pub carpeta_local: Option<String>,
    pub timeout_conexion_ms: u64,
    pub timeout_operacion_ms: u64,
    pub intervalo_monitoreo_ms: u64,
    pub ruta_base_windows: String,
    pub ruta_base_linux: String,
    pub usuario_predeterminado: String,
}

#[tauri::command]
pub async fn save_preferences(
    input: PreferencesInput,
    store: State<'_, AppStore>,
) -> Result<OperationResult<Preferences>, String> {
    let start = Instant::now();
    let fail = |msg: String| Ok(OperationResult::failed("local", msg, elapsed_ms(start)));

    // Mínimo 3 s: Windows tarda ~2 s en informar un rechazo TCP (ver netdiag::MIN_TCP_TIMEOUT).
    if !(3_000..=60_000).contains(&input.timeout_conexion_ms) {
        return fail("La espera de conexión debe estar entre 3 y 60 s (Windows tarda ~2 s en informar un rechazo).".into());
    }
    if !(1_000..=600_000).contains(&input.timeout_operacion_ms) {
        return fail("La espera de operación debe estar entre 1 y 600 s.".into());
    }
    if !(1_000..=3_600_000).contains(&input.intervalo_monitoreo_ms) {
        return fail("El intervalo de monitoreo debe estar entre 1 s y 1 h.".into());
    }
    let ruta_base_windows = match validators::validate_base_path(Platform::Windows, &input.ruta_base_windows) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let ruta_base_linux = match validators::validate_base_path(Platform::Linux, &input.ruta_base_linux) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let usuario_predeterminado = match validators::validate_username(&input.usuario_predeterminado) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let carpeta_local = match input.carpeta_local.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        None => None,
        Some(path) => match tokio::fs::metadata(path).await {
            Ok(meta) if meta.is_dir() => Some(path.to_string()),
            _ => return fail(format!("La carpeta local «{path}» no existe o no es accesible.")),
        },
    };

    let mut prefs = store.preferences();
    prefs.carpeta_local = carpeta_local;
    prefs.timeout_conexion_ms = input.timeout_conexion_ms;
    prefs.timeout_operacion_ms = input.timeout_operacion_ms;
    prefs.intervalo_monitoreo_ms = input.intervalo_monitoreo_ms;
    prefs.ruta_base_windows = ruta_base_windows;
    prefs.ruta_base_linux = ruta_base_linux;
    prefs.usuario_predeterminado = usuario_predeterminado;

    let dir = store.data_dir()?;
    {
        let _guard = store.write_lock.lock().await;
        if let Err(err) = write_json_atomic(&dir.join(PREFERENCES_FILE), &prefs).await {
            return fail(err);
        }
    }
    *store.preferences.lock().map_err(lock_err)? = prefs.clone();
    Ok(OperationResult::completed("local", prefs, elapsed_ms(start)))
}
