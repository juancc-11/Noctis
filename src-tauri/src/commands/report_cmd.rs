//! Acción 30: informe individual de evaluación.
//! Copia local en `<carpeta local>/<ID>/Informes` y copia en `Informes` de cada equipo disponible,
//! verificada con SHA-256. Los equipos no disponibles quedan como copia pendiente (se sincroniza
//! después sin duplicar). El informe nunca afirma una copia remota que no se verificó.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Instant;

use serde::{Deserialize, Serialize};
use tauri::State;
use tokio_util::sync::CancellationToken;

use super::files_cmd::{open_space, run_remote, sftp_err};
use crate::evidence::{self, now_rfc3339, EvidenceRecord, RegistroEstado, PENDING_FILE};
use crate::files;
use crate::models::{elapsed_ms, OperationResult};
use crate::session::{SessionState, StudentIdentity};
use crate::store::{write_json_atomic, AppStore, Device};
use crate::transfer;

const PENDING_REPORTS_FILE: &str = "informes_pendientes.json";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PendingReport {
    pub device_id: String,
    pub equipo: String,
    pub estudiante: String,
    pub nombre: String,
    pub archivo_local: String,
    pub motivo: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RemoteCopy {
    pub device_id: String,
    pub equipo: String,
    /// verificada, fallida o pendiente.
    pub estado: String,
    pub ruta: Option<String>,
    pub sha256: Option<String>,
    pub detalle: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportResult {
    pub nombre: String,
    pub archivo_local: String,
    pub sha256: String,
    pub bytes: u64,
    pub registros: usize,
    pub copias: Vec<RemoteCopy>,
    pub fecha: String,
}

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn field<'a>(evidencia: &'a str, key: &str) -> Option<&'a str> {
    evidencia.split("; ").find_map(|p| p.strip_prefix(&format!("{key}=")))
}

/// Construye el informe HTML (autónomo, imprimible, con la paleta de Noctis).
fn build_html(student: &StudentIdentity, devices: &[(Device, String)], records: &[EvidenceRecord], pending_ids: &[String], fecha: &str) -> String {
    let mut by_action: BTreeMap<&str, (usize, usize, usize, usize)> = BTreeMap::new();
    for r in records {
        let e = by_action.entry(r.accion.as_str()).or_default();
        e.0 += 1;
        if r.resultado == "completado" {
            e.1 += 1;
        }
        if r.resultado == "fallido" || r.error.is_some() {
            e.2 += 1;
        }
        if r.verificado {
            e.3 += 1;
        }
    }
    let errors: Vec<&EvidenceRecord> = records.iter().filter(|r| r.resultado == "fallido" || r.error.is_some()).collect();
    let transfers: Vec<&EvidenceRecord> = records.iter().filter(|r| ["22 ", "23 ", "31 Recuperar"].iter().any(|p| r.accion.starts_with(p))).collect();
    let pending = records.iter().filter(|r| pending_ids.contains(&r.operacion)).count();

    let mut h = String::new();
    h.push_str(&format!(
        r#"<!doctype html><html lang="es"><head><meta charset="utf-8"><title>Informe Noctis · {id} · {sesion}</title>
<style>
:root{{--mid:#1F1B71;--daisy:#4E30A1;--mystic:#5946B2;--chalky:#ECD595;--gold:#B8870B;--rum:#A5730C;--ivory:#FAF8F5}}
body{{margin:0;padding:32px;font:14px/1.5 "Segoe UI",system-ui,sans-serif;background:var(--mid);color:var(--ivory)}}
h1{{color:var(--chalky);margin:0 0 4px}} h2{{color:var(--chalky);border-bottom:1px solid var(--mystic);padding-bottom:4px;margin-top:28px}}
table{{width:100%;border-collapse:collapse;font-size:13px}} th,td{{text-align:left;padding:6px 8px;border-bottom:1px solid rgba(89,70,178,.5);vertical-align:top}}
th{{color:var(--chalky);font-size:12px;text-transform:uppercase}} .mono{{font-family:Consolas,monospace;font-size:12px;word-break:break-all}}
.ok{{color:#5FD6A4}} .err{{color:#FF8A7A}} .warn{{color:#F2B65A}} .card{{background:rgba(78,48,161,.35);border:1px solid var(--mystic);border-radius:12px;padding:14px 18px;margin:12px 0}}
.kv td:first-child{{width:220px;color:var(--chalky)}}
@media print{{body{{background:#fff;color:#111}} h1,h2,th,.kv td:first-child{{color:#1F1B71}} .card{{background:#f5f3ff}}}}
</style></head><body>
<h1>Informe individual de evaluación — Noctis</h1>
<p>Generado el {fecha} por Noctis v0.1.0. Solo contiene parámetros no sensibles: ninguna contraseña ni secreto.</p>
<div class="card"><table class="kv">
<tr><td>Estudiante</td><td>{nombre}</td></tr><tr><td>Grupo</td><td>{grupo}</td></tr>
<tr><td>Identificador</td><td class="mono">{id}</td></tr><tr><td>Sesión</td><td class="mono">{sesion}</td></tr>
<tr><td>Inicio de la sesión</td><td>{inicio}</td></tr><tr><td>Operaciones registradas</td><td>{total} ({pending} con evidencia remota pendiente)</td></tr>
</table></div>"#,
        id = esc(&student.id),
        sesion = esc(&student.sesion),
        nombre = esc(&student.nombre_completo),
        grupo = esc(&student.grupo),
        inicio = esc(&student.registrado_en),
        fecha = esc(fecha),
        total = records.len(),
        pending = pending,
    ));

    h.push_str("<h2>Dispositivos</h2><table><tr><th>Equipo</th><th>Dirección</th><th>Sistema</th><th>Estado al generar el informe</th></tr>");
    for (d, estado) in devices {
        h.push_str(&format!(
            "<tr><td>{}</td><td class=\"mono\">{}:{}</td><td>{}</td><td>{}</td></tr>",
            esc(&d.nombre),
            esc(&d.direccion),
            d.puerto_ssh,
            d.sistema.label(),
            esc(estado)
        ));
    }
    h.push_str("</table><p>El resultado de cada copia remota de este informe se registra en el historial y en actividad.csv del equipo correspondiente; aquí no se afirma ninguna copia que no se haya verificado.</p>");

    h.push_str("<h2>Acciones realizadas</h2><table><tr><th>Acción</th><th>Intentos</th><th>Completadas</th><th>Con error</th><th>Verificadas</th></tr>");
    for (accion, (n, ok, err, ver)) in &by_action {
        h.push_str(&format!("<tr><td>{}</td><td>{n}</td><td class=\"ok\">{ok}</td><td class=\"err\">{err}</td><td>{ver}</td></tr>", esc(accion)));
    }
    h.push_str("</table>");

    h.push_str(&format!("<h2>Errores ({})</h2>", errors.len()));
    if errors.is_empty() {
        h.push_str("<p class=\"ok\">No se registraron errores en esta sesión.</p>");
    } else {
        h.push_str("<table><tr><th>Fecha</th><th>Acción</th><th>Equipo</th><th>Error</th></tr>");
        for r in &errors {
            h.push_str(&format!(
                "<tr><td>{}</td><td>{}</td><td>{}</td><td class=\"err\">{}</td></tr>",
                esc(&r.fecha),
                esc(&r.accion),
                esc(&r.equipo),
                esc(r.error.as_deref().unwrap_or(&r.resultado))
            ));
        }
        h.push_str("</table>");
    }

    h.push_str(&format!("<h2>Transferencias ({})</h2>", transfers.len()));
    if transfers.is_empty() {
        h.push_str("<p>No se realizaron transferencias.</p>");
    } else {
        h.push_str("<table><tr><th>Acción</th><th>Origen → destino</th><th>Bytes</th><th>Tiempos (conexión / transferencia / verificación)</th><th>Integridad</th></tr>");
        for r in &transfers {
            let ev = r.evidencia.as_deref().unwrap_or("");
            h.push_str(&format!(
                "<tr><td>{}<br>{}</td><td class=\"mono\">{}<br>→ {}</td><td>{}</td><td>{} / {} / {} ms</td><td class=\"{}\">{}<br><span class=\"mono\">{}</span></td></tr>",
                esc(&r.accion),
                esc(&r.resultado),
                esc(r.origen.as_deref().unwrap_or("-")),
                esc(r.destino.as_deref().unwrap_or("-")),
                field(ev, "bytes").unwrap_or("-"),
                field(ev, "t_conexion_ms").unwrap_or("-"),
                field(ev, "t_transferencia_ms").unwrap_or("-"),
                field(ev, "t_verificacion_ms").unwrap_or("-"),
                if r.verificado { "ok" } else { "err" },
                if r.verificado { "SHA-256 verificado" } else { "Sin verificar" },
                esc(field(ev, "sha256_destino").unwrap_or("-"))
            ));
        }
        h.push_str("</table>");
    }

    h.push_str("<h2>Evidencias</h2><table><tr><th>Fecha</th><th>Operación</th><th>Acción</th><th>Equipo</th><th>Resultado</th><th>Verificada</th><th>Registro</th><th>Evidencia</th></tr>");
    for r in records {
        let registro = if pending_ids.contains(&r.operacion) {
            "<span class=\"warn\">pendiente</span>"
        } else {
            match r.registro {
                RegistroEstado::Remoto | RegistroEstado::Pendiente => "en el equipo",
                RegistroEstado::Local => "local",
            }
        };
        h.push_str(&format!(
            "<tr><td>{}</td><td class=\"mono\">{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td class=\"mono\">{}</td></tr>",
            esc(&r.fecha),
            esc(&r.operacion[..8.min(r.operacion.len())]),
            esc(&r.accion),
            esc(&r.equipo),
            esc(&r.resultado),
            if r.verificado { "sí" } else { "no" },
            registro,
            esc(r.evidencia.as_deref().unwrap_or(""))
        ));
    }
    h.push_str("</table></body></html>");
    h
}

async fn read_pending_reports(dir: &Path) -> Vec<PendingReport> {
    match tokio::fs::read(dir.join(PENDING_REPORTS_FILE)).await {
        Ok(bytes) => serde_json::from_slice(&bytes).unwrap_or_default(),
        Err(_) => Vec::new(),
    }
}

/// Copia el informe en `Informes` del equipo y compara el SHA-256 remoto con el local.
async fn copy_to_device(store: &AppStore, session: &SessionState, device_id: &str, local: &Path, name: &str, local_sha: &str) -> Result<(String, String), String> {
    let space = open_space(store, session, device_id).await?;
    let result = async {
        let informes = space.resolve(&["Informes".to_string()]).await?;
        let remote = format!("{}/{}", informes.trim_end_matches('/'), name);
        let bytes = tokio::fs::read(local).await.map_err(|e| format!("No se pudo leer el informe local: {e}"))?;
        space.fs.write(remote.clone(), &bytes).await.map_err(|e| sftp_err(e, "No se pudo escribir el informe"))?;
        let native = space.native(&remote);
        let cmd = space.adapter().hash_file(&native);
        let (code, out, err) = run_remote(&space.conn, &cmd, space.timeout, &CancellationToken::new()).await?;
        let remote_sha = files::parse_hash(&out).filter(|_| code == Some(0)).ok_or_else(|| format!("No se pudo verificar la copia: {err}"))?;
        if remote_sha != local_sha {
            return Err("La suma SHA-256 de la copia remota no coincide con la local.".into());
        }
        Ok((native, remote_sha))
    }
    .await;
    let _ = space.fs.close().await;
    result
}

fn device_ready(session: &SessionState, device_id: &str) -> Result<(), &'static str> {
    match session.connection(device_id) {
        None => Err("sin sesión autenticada"),
        Some(c) if !c.is_alive() => Err("sesión perdida"),
        Some(c) if !c.folder_ready.load(std::sync::atomic::Ordering::SeqCst) => Err("espacio de trabajo sin preparar en esta sesión"),
        Some(_) => Ok(()),
    }
}

#[tauri::command]
pub async fn generate_report(store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<ReportResult>, String> {
    let start = Instant::now();
    let fail = |msg: String| Ok(OperationResult::failed("informe", msg, elapsed_ms(start)));
    let student = match session.require_student() {
        Ok(s) => s,
        Err(e) => return fail(e),
    };
    let Some(base) = store.preferences().carpeta_local else {
        return fail("Elige la carpeta local de trabajo: el informe se guarda en <ID>/Informes.".into());
    };
    let data_dir = store.data_dir()?;
    let records: Vec<EvidenceRecord> = evidence::read_full_history(&data_dir).await.into_iter().filter(|r| r.sesion == student.sesion).collect();
    let pending_ids: Vec<String> = evidence::read_jsonl(&data_dir.join(PENDING_FILE)).await.into_iter().map(|r| r.operacion).collect();
    let devices: Vec<(Device, String)> = store
        .devices()
        .into_iter()
        .map(|d| {
            let estado = match device_ready(&session, &d.id) {
                Ok(()) => "disponible: se intentará la copia del informe".to_string(),
                Err(why) => format!("copia del informe pendiente ({why})"),
            };
            (d, estado)
        })
        .collect();
    let fecha = now_rfc3339();
    let nombre = format!("informe_{}_{}.html", student.sesion, chrono::Local::now().format("%Y%m%d-%H%M%S"));
    let html = build_html(&student, &devices, &records, &pending_ids, &fecha);

    // Copia local.
    let local_dir: PathBuf = Path::new(&base).join(&student.id).join("Informes");
    if let Err(e) = tokio::fs::create_dir_all(&local_dir).await {
        return fail(format!("No se pudo preparar {}: {e}", local_dir.display()));
    }
    let local = local_dir.join(&nombre);
    if let Err(e) = tokio::fs::write(&local, html.as_bytes()).await {
        return fail(format!("No se pudo guardar el informe local: {e}"));
    }
    let sha = match transfer::sha256_local(&local).await {
        Ok(s) => s,
        Err(e) => return fail(e),
    };

    // Copias remotas verificadas; las no disponibles quedan pendientes.
    let mut pending = read_pending_reports(&data_dir).await;
    let mut copias = Vec::new();
    for (d, _) in &devices {
        let copy = match device_ready(&session, &d.id) {
            Err(why) => RemoteCopy { device_id: d.id.clone(), equipo: d.nombre.clone(), estado: "pendiente".into(), ruta: None, sha256: None, detalle: Some(why.into()) },
            Ok(()) => match copy_to_device(&store, &session, &d.id, &local, &nombre, &sha).await {
                Ok((ruta, remote_sha)) => RemoteCopy { device_id: d.id.clone(), equipo: d.nombre.clone(), estado: "verificada".into(), ruta: Some(ruta), sha256: Some(remote_sha), detalle: None },
                Err(e) => RemoteCopy { device_id: d.id.clone(), equipo: d.nombre.clone(), estado: "fallida".into(), ruta: None, sha256: None, detalle: Some(e) },
            },
        };
        if copy.estado != "verificada" {
            let entry = PendingReport {
                device_id: d.id.clone(),
                equipo: d.nombre.clone(),
                estudiante: student.id.clone(),
                nombre: nombre.clone(),
                archivo_local: local.display().to_string(),
                motivo: copy.detalle.clone().unwrap_or_default(),
            };
            if !pending.iter().any(|p| p.device_id == entry.device_id && p.nombre == entry.nombre) {
                pending.push(entry);
            }
        }
        let mut rec = EvidenceRecord::new(&session, "30 Copia remota del informe", &d.nombre, Some(&d.id));
        rec.origen = Some(local.display().to_string());
        rec.destino = copy.ruta.clone();
        rec.resultado = copy.estado.clone();
        rec.verificado = copy.estado == "verificada";
        rec.error = copy.detalle.clone();
        rec.evidencia = copy.sha256.as_ref().map(|s| format!("sha256={s}"));
        evidence::record(&store, &session, rec).await;
        copias.push(copy);
    }
    {
        let _guard = store.write_lock.lock().await;
        let _ = write_json_atomic(&data_dir.join(PENDING_REPORTS_FILE), &pending).await;
    }

    let mut rec = EvidenceRecord::new(&session, "30 Generar informe de evaluación", "local", None);
    rec.destino = Some(local.display().to_string());
    rec.resultado = "completado".into();
    rec.verificado = true;
    rec.evidencia = Some(format!(
        "sha256={sha}; registros={}; copias_verificadas={}; copias_pendientes={}",
        records.len(),
        copias.iter().filter(|c| c.estado == "verificada").count(),
        copias.iter().filter(|c| c.estado != "verificada").count()
    ));
    evidence::record(&store, &session, rec).await;

    Ok(OperationResult::completed(
        "informe",
        ReportResult { nombre, archivo_local: local.display().to_string(), sha256: sha, bytes: html.len() as u64, registros: records.len(), copias, fecha },
        elapsed_ms(start),
    ))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportSync {
    pub copiadas: usize,
    pub pendientes: Vec<PendingReport>,
    pub errores: Vec<String>,
}

/// Envía las copias pendientes de informes a los equipos que ahora están disponibles (sin duplicar).
#[tauri::command]
pub async fn sync_pending_reports(store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<ReportSync>, String> {
    let start = Instant::now();
    let data_dir = store.data_dir()?;
    let current = session.student().map(|s| s.id);
    let pending = read_pending_reports(&data_dir).await;
    let mut remaining = Vec::new();
    let mut report = ReportSync { copiadas: 0, pendientes: Vec::new(), errores: Vec::new() };
    for p in pending {
        let eligible = current.as_deref() == Some(p.estudiante.as_str()) && device_ready(&session, &p.device_id).is_ok();
        if !eligible {
            remaining.push(p);
            continue;
        }
        let local = PathBuf::from(&p.archivo_local);
        let sha = match transfer::sha256_local(&local).await {
            Ok(s) => s,
            Err(e) => {
                report.errores.push(format!("{}: el informe local ya no existe ({e})", p.equipo));
                remaining.push(p);
                continue;
            }
        };
        match copy_to_device(&store, &session, &p.device_id, &local, &p.nombre, &sha).await {
            Ok((ruta, remote_sha)) => {
                report.copiadas += 1;
                let mut rec = EvidenceRecord::new(&session, "30 Copia remota del informe", &p.equipo, Some(&p.device_id));
                rec.origen = Some(p.archivo_local.clone());
                rec.destino = Some(ruta);
                rec.resultado = "verificada".into();
                rec.verificado = true;
                rec.evidencia = Some(format!("sha256={remote_sha}; sincronizada=si"));
                evidence::record(&store, &session, rec).await;
            }
            Err(e) => {
                report.errores.push(format!("{}: {e}", p.equipo));
                remaining.push(p);
            }
        }
    }
    {
        let _guard = store.write_lock.lock().await;
        let _ = write_json_atomic(&data_dir.join(PENDING_REPORTS_FILE), &remaining).await;
    }
    report.pendientes = remaining;
    Ok(OperationResult::completed("informe", report, elapsed_ms(start)))
}

#[tauri::command]
pub async fn list_pending_reports(store: State<'_, AppStore>) -> Result<Vec<PendingReport>, String> {
    Ok(read_pending_reports(&store.data_dir()?).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::Platform;

    #[test]
    fn html_escapes_and_summarizes() {
        let student = StudentIdentity { id: "AMartinez".into(), nombre_completo: "Alonso <Martínez>".into(), grupo: "SO".into(), sesion: "S1".into(), registrado_en: "hoy".into() };
        let device = Device { id: "d1".into(), nombre: "raspi01".into(), direccion: "192.168.1.11".into(), sistema: Platform::Linux, descripcion: String::new(), puerto_ssh: 22, protocolo: crate::store::Protocolo::Ssh, servicios_autorizados: vec![], recuperacion_autorizada: false, local: false };
        let mut ok = EvidenceRecord { operacion: "op-1".into(), sesion: "S1".into(), estudiante: "AMartinez".into(), equipo: "raspi01".into(), equipo_id: Some("d1".into()), fecha: "f".into(), accion: "22 Enviar archivo".into(), origen: Some("a".into()), destino: Some("b".into()), parametros: String::new(), resultado: "completado".into(), verificado: true, error: None, evidencia: Some("bytes=10; t_conexion_ms=5; t_transferencia_ms=7; t_verificacion_ms=3; sha256_origen=x; sha256_destino=x".into()), registro: RegistroEstado::Remoto };
        let mut bad = ok.clone();
        bad.operacion = "op-2".into();
        bad.resultado = "fallido".into();
        bad.error = Some("<script>".into());
        ok.registro = RegistroEstado::Pendiente;
        let html = build_html(&student, &[(device, "disponible".into())], &[ok, bad], &["op-1".into()], "ahora");
        assert!(html.contains("Alonso &lt;Martínez&gt;"));
        assert!(!html.contains("<script>"), "el contenido se escapa");
        assert!(html.contains("&lt;script&gt;"));
        assert!(html.contains("5 / 7 / 3 ms"), "tiempos separados de la transferencia");
        assert!(html.contains("pendiente"));
        assert!(html.contains("Errores (1)"));
    }
}
