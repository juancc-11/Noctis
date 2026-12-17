//! Acciones 27 y 28: analizar y limpiar únicamente la carpeta Temporales del estudiante.
//! El análisis no modifica nada; la limpieza elimina solo lo seleccionado y confirmado,
//! revalidando cada ruta, sin seguir enlaces, y mide el espacio liberado comparando antes y después.

use std::collections::BTreeSet;
use std::time::Instant;

use crate::remote_fs::{Kind, RemoteFs};
use serde::Serialize;
use tauri::State;

use super::files_cmd::{is_not_found, kind_label, mtime_rfc3339, open_space, sftp_err, Space};
use crate::evidence::{self, now_rfc3339, EvidenceRecord};
use crate::models::{elapsed_ms, OperationResult};
use crate::paths;
use crate::session::SessionState;
use crate::store::AppStore;

const TEMPORALES: &str = "Temporales";
const MAX_ENTRIES: usize = 5000;
const MAX_DEPTH: usize = 12;

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TempEntry {
    /// Ruta relativa a Temporales, con «/».
    pub ruta: String,
    pub nombre: String,
    /// archivo, carpeta, enlace u otro (los enlaces no se recorren ni se sigue su destino).
    pub tipo: String,
    /// Bytes del archivo o, en carpetas, la suma de su contenido.
    pub bytes: u64,
    pub modificado: Option<String>,
    pub nivel: usize,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TempAnalysis {
    pub carpeta: String,
    pub entradas: Vec<TempEntry>,
    pub total_bytes: u64,
    pub archivos: usize,
    pub carpetas: usize,
    pub enlaces: usize,
    /// Se alcanzó el límite de recorrido: el listado no está completo.
    pub truncado: bool,
    pub fecha: String,
}

/// Recorrido en profundidad con `lstat` (los enlaces no se siguen).
pub(crate) async fn walk(fs: &RemoteFs, root_real: &str) -> Result<(Vec<TempEntry>, bool), String> {
    let mut out = Vec::new();
    let mut truncated = false;
    // (ruta real, ruta relativa, nivel)
    let mut stack = vec![(root_real.to_string(), String::new(), 0usize)];
    while let Some((dir, rel, level)) = stack.pop() {
        let mut children: Vec<(String, Kind, u64, Option<u32>)> = fs
            .read_dir(&dir)
            .await
            .map_err(|e| sftp_err(e, "Temporales"))?
            .into_iter()
            .map(|e| (e.name, e.meta.kind, e.meta.size.unwrap_or(0), e.meta.mtime))
            .collect();
        children.sort_by_key(|(n, t, _, _)| (*t != Kind::Dir, n.to_lowercase()));
        let mut subdirs = Vec::new();
        for (name, kind, size, mtime) in children {
            if out.len() >= MAX_ENTRIES {
                truncated = true;
                break;
            }
            let ruta = if rel.is_empty() { name.clone() } else { format!("{rel}/{name}") };
            let tipo = kind_label(kind);
            out.push(TempEntry { ruta: ruta.clone(), nombre: name.clone(), tipo: tipo.into(), bytes: if tipo == "archivo" { size } else { 0 }, modificado: mtime_rfc3339(mtime), nivel: level });
            if kind == Kind::Dir {
                if level + 1 > MAX_DEPTH {
                    truncated = true;
                } else {
                    subdirs.push((format!("{}/{}", dir.trim_end_matches('/'), name), ruta, level + 1));
                }
            }
        }
        // Se apilan en orden inverso para recorrer en orden alfabético.
        stack.extend(subdirs.into_iter().rev());
    }
    // Orden de árbol: cada carpeta seguida de su contenido.
    out.sort_by_key(|e| e.ruta.to_lowercase());
    // Tamaño de cada carpeta = suma de sus archivos.
    let files: Vec<(String, u64)> = out.iter().filter(|e| e.tipo == "archivo").map(|e| (e.ruta.clone(), e.bytes)).collect();
    for e in out.iter_mut().filter(|e| e.tipo == "carpeta") {
        let prefix = format!("{}/", e.ruta);
        e.bytes = files.iter().filter(|(r, _)| r.starts_with(&prefix)).map(|(_, b)| b).sum();
    }
    Ok((out, truncated))
}

async fn analyze_space(space: &Space) -> Result<TempAnalysis, String> {
    let temp_real = space.resolve(&[TEMPORALES.to_string()]).await?;
    let (entradas, truncado) = walk(&space.fs, &temp_real).await?;
    Ok(TempAnalysis {
        carpeta: space.native(&temp_real),
        total_bytes: entradas.iter().filter(|e| e.tipo == "archivo").map(|e| e.bytes).sum(),
        archivos: entradas.iter().filter(|e| e.tipo == "archivo").count(),
        carpetas: entradas.iter().filter(|e| e.tipo == "carpeta").count(),
        enlaces: entradas.iter().filter(|e| e.tipo == "enlace").count(),
        entradas,
        truncado,
        fecha: now_rfc3339(),
    })
}

/// Acción 27: listado de candidatos con tamaños y total, sin modificar nada.
#[tauri::command]
pub async fn analyze_temp(device_id: String, store: State<'_, AppStore>, session: State<'_, SessionState>) -> Result<OperationResult<TempAnalysis>, String> {
    let start = Instant::now();
    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => return Ok(OperationResult::failed("mantenimiento", e, elapsed_ms(start))),
    };
    let outcome = analyze_space(&space).await;
    let _ = space.fs.close().await;
    let mut rec = EvidenceRecord::new(&session, "27 Analizar temporales de práctica", &space.device.nombre, Some(&space.device.id));
    match &outcome {
        Ok(a) => {
            rec.origen = Some(a.carpeta.clone());
            rec.resultado = "completado".into();
            rec.verificado = !a.truncado;
            rec.evidencia = Some(format!("archivos={}; carpetas={}; enlaces={}; total_bytes={}; sin_modificaciones=si", a.archivos, a.carpetas, a.enlaces, a.total_bytes));
        }
        Err(e) => {
            rec.resultado = "fallido".into();
            rec.error = Some(e.clone());
        }
    }
    evidence::record(&store, &session, rec).await;
    Ok(match outcome {
        Ok(a) => OperationResult::completed(space.device.nombre, a, elapsed_ms(start)),
        Err(e) => OperationResult::failed(space.device.nombre, e, elapsed_ms(start)),
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanItem {
    pub ruta: String,
    /// eliminado, fallido, no_existe u omitido (ya incluido en una carpeta seleccionada).
    pub estado: String,
    pub bytes: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanReport {
    pub carpeta: String,
    pub antes_bytes: u64,
    pub despues_bytes: u64,
    pub antes_archivos: usize,
    pub despues_archivos: usize,
    /// Diferencia real entre el análisis previo y el posterior.
    pub liberado_bytes: u64,
    pub resultados: Vec<CleanItem>,
    pub fallidos: usize,
}

/// Elimina un elemento de Temporales sin seguir enlaces (un enlace se borra a sí mismo, no su destino).
pub(crate) async fn delete_entry(sftp: &RemoteFs, target: &str) -> Result<u64, String> {
    let meta = sftp.symlink_metadata(target.to_string()).await.map_err(|e| sftp_err(e, "Elemento"))?;
    if !meta.is_dir() {
        let size = if meta.is_regular() { meta.size.unwrap_or(0) } else { 0 };
        sftp.remove_file(target.to_string()).await.map_err(|e| sftp_err(e, "No se pudo eliminar"))?;
        return Ok(size);
    }
    // Carpeta: archivos y enlaces primero, luego subcarpetas de la más profunda a la más externa.
    let (entries, truncated) = walk(sftp, target).await?;
    if truncated {
        return Err("La carpeta supera el límite de recorrido; elimina su contenido por partes.".into());
    }
    let mut freed = 0;
    for e in entries.iter().filter(|e| e.tipo != "carpeta") {
        let path = format!("{}/{}", target.trim_end_matches('/'), e.ruta);
        sftp.remove_file(path).await.map_err(|err| sftp_err(err, &format!("No se pudo eliminar «{}»", e.ruta)))?;
        freed += e.bytes;
    }
    let mut dirs: Vec<&TempEntry> = entries.iter().filter(|e| e.tipo == "carpeta").collect();
    dirs.sort_by_key(|e| std::cmp::Reverse(e.nivel));
    for d in dirs {
        let path = format!("{}/{}", target.trim_end_matches('/'), d.ruta);
        sftp.remove_dir(path).await.map_err(|err| sftp_err(err, &format!("No se pudo eliminar la carpeta «{}»", d.ruta)))?;
    }
    sftp.remove_dir(target.to_string()).await.map_err(|e| sftp_err(e, "No se pudo eliminar la carpeta"))?;
    Ok(freed)
}

/// Acción 28: limpia solo los elementos seleccionados y confirmados.
#[tauri::command]
pub async fn clean_temp(
    device_id: String,
    rutas: Vec<String>,
    confirmado: bool,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<CleanReport>, String> {
    let start = Instant::now();
    if !confirmado {
        return Ok(OperationResult::failed("mantenimiento", "Confirma la eliminación de los elementos seleccionados.", elapsed_ms(start)));
    }
    if rutas.is_empty() {
        return Ok(OperationResult::failed("mantenimiento", "Selecciona al menos un elemento de Temporales.", elapsed_ms(start)));
    }
    let space = match open_space(&store, &session, &device_id).await {
        Ok(s) => s,
        Err(e) => return Ok(OperationResult::failed("mantenimiento", e, elapsed_ms(start))),
    };
    let outcome: Result<CleanReport, String> = async {
        let before = analyze_space(&space).await?;
        let temp_real = space.resolve(&[TEMPORALES.to_string()]).await?;
        // Normalizar y quitar elementos ya incluidos en una carpeta seleccionada.
        let selected: BTreeSet<String> = rutas.iter().map(|r| r.trim().trim_matches('/').to_string()).filter(|r| !r.is_empty()).collect();
        let mut resultados = Vec::new();
        for ruta in &selected {
            if selected.iter().any(|other| other != ruta && ruta.starts_with(&format!("{other}/"))) {
                resultados.push(CleanItem { ruta: ruta.clone(), estado: "omitido".into(), bytes: 0, error: Some("Incluido en una carpeta seleccionada.".into()) });
                continue;
            }
            let item = async {
                // Revalidación: segmentos válidos y carpeta contenedora resuelta dentro de Temporales.
                let segments = paths::parse_relative(ruta)?;
                let (name, parents) = segments.split_last().ok_or("Ruta vacía.")?;
                let mut parent_path = vec![TEMPORALES.to_string()];
                parent_path.extend(parents.iter().cloned());
                let parent_real = space.resolve(&parent_path).await?;
                if !paths::is_inside(space.platform(), &temp_real, &parent_real) {
                    return Err(format!("«{ruta}» queda fuera de Temporales."));
                }
                let target = format!("{}/{}", parent_real.trim_end_matches('/'), name);
                match space.fs.symlink_metadata(target.clone()).await {
                    Err(e) if is_not_found(&e) => Ok(None),
                    Err(e) => Err(sftp_err(e, "Elemento")),
                    Ok(_) => delete_entry(&space.fs, &target).await.map(Some),
                }
            }
            .await;
            resultados.push(match item {
                Ok(Some(bytes)) => CleanItem { ruta: ruta.clone(), estado: "eliminado".into(), bytes, error: None },
                Ok(None) => CleanItem { ruta: ruta.clone(), estado: "no_existe".into(), bytes: 0, error: Some("Ya no existía.".into()) },
                Err(e) => CleanItem { ruta: ruta.clone(), estado: "fallido".into(), bytes: 0, error: Some(e) },
            });
        }
        // Espacio efectivamente liberado: nuevo análisis, no la suma esperada.
        let after = analyze_space(&space).await?;
        Ok(CleanReport {
            carpeta: before.carpeta,
            antes_bytes: before.total_bytes,
            despues_bytes: after.total_bytes,
            antes_archivos: before.archivos,
            despues_archivos: after.archivos,
            liberado_bytes: before.total_bytes.saturating_sub(after.total_bytes),
            fallidos: resultados.iter().filter(|r| r.estado == "fallido").count(),
            resultados,
        })
    }
    .await;
    let _ = space.fs.close().await;

    let mut rec = EvidenceRecord::new(&session, "28 Limpiar temporales seleccionados", &space.device.nombre, Some(&space.device.id));
    rec.parametros = format!("seleccionados={}", rutas.len());
    match &outcome {
        Ok(r) => {
            rec.origen = Some(r.carpeta.clone());
            rec.resultado = if r.fallidos == 0 { "completado".into() } else { "parcial".into() };
            rec.verificado = true;
            rec.evidencia = Some(format!(
                "antes_bytes={}; despues_bytes={}; liberado_bytes={}; eliminados={}; fallidos={}",
                r.antes_bytes,
                r.despues_bytes,
                r.liberado_bytes,
                r.resultados.iter().filter(|i| i.estado == "eliminado").count(),
                r.fallidos
            ));
            if r.fallidos > 0 {
                rec.error = Some(r.resultados.iter().filter_map(|i| i.error.as_ref().filter(|_| i.estado == "fallido").map(|e| format!("{}: {e}", i.ruta))).collect::<Vec<_>>().join(" | "));
            }
        }
        Err(e) => {
            rec.resultado = "fallido".into();
            rec.error = Some(e.clone());
        }
    }
    evidence::record(&store, &session, rec).await;
    Ok(match outcome {
        Ok(r) if r.fallidos == 0 => OperationResult::completed(space.device.nombre, r, elapsed_ms(start)),
        Ok(r) => {
            let msg = format!("{} elemento(s) no se pudieron eliminar.", r.fallidos);
            OperationResult::failed_with(space.device.nombre, r, msg, elapsed_ms(start))
        }
        Err(e) => OperationResult::failed(space.device.nombre, e, elapsed_ms(start)),
    })
}
