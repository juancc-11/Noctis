//! Acción 6: identificar al estudiante. Cada sesión de trabajo recibe un identificador único.

use std::time::Instant;

use serde::Deserialize;
use tauri::State;

use super::lock_err;
use crate::evidence::{self, now_rfc3339, EvidenceRecord};
use crate::models::{elapsed_ms, OperationResult};
use crate::session::{SessionState, StudentIdentity};
use crate::store::{write_json_atomic, AppStore, LastStudent, PREFERENCES_FILE};
use crate::validators;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StudentInput {
    pub nombre_completo: String,
    pub grupo: String,
    pub id: String,
}

fn new_session_id() -> String {
    let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
    let suffix = uuid::Uuid::new_v4().simple().to_string();
    format!("S{stamp}-{}", &suffix[..6])
}

#[tauri::command]
pub async fn register_student(
    input: StudentInput,
    store: State<'_, AppStore>,
    session: State<'_, SessionState>,
) -> Result<OperationResult<StudentIdentity>, String> {
    let start = Instant::now();
    let fail = |msg: String| Ok(OperationResult::failed("local", msg, elapsed_ms(start)));

    let id = match validators::validate_student_id(&input.id) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let nombre_completo = match validators::validate_full_name(&input.nombre_completo) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    let grupo = match validators::validate_group(&input.grupo) {
        Ok(v) => v,
        Err(e) => return fail(e),
    };
    if !session.all_connections().is_empty() {
        return fail("Cierra todas las conexiones antes de cambiar la identidad: cada sesión queda asociada a un perfil.".into());
    }

    let identity = StudentIdentity {
        id: id.clone(),
        nombre_completo: nombre_completo.clone(),
        grupo: grupo.clone(),
        sesion: new_session_id(),
        registrado_en: now_rfc3339(),
    };
    *session.student.lock().map_err(lock_err)? = Some(identity.clone());

    // Recordar el último estudiante solo para precargar el formulario.
    let mut prefs = store.preferences();
    prefs.ultimo_estudiante = Some(LastStudent { id, nombre_completo, grupo });
    if let Ok(dir) = store.data_dir() {
        let _guard = store.write_lock.lock().await;
        let _ = write_json_atomic(&dir.join(PREFERENCES_FILE), &prefs).await;
    }
    *store.preferences.lock().map_err(lock_err)? = prefs;

    let mut rec = EvidenceRecord::new(&session, "6 Identificar al estudiante", "local", None);
    rec.parametros = format!("grupo={}; sesion={}", identity.grupo, identity.sesion);
    rec.resultado = "completado".into();
    rec.verificado = true;
    evidence::record(&store, &session, rec).await;

    Ok(OperationResult::completed("local", identity, elapsed_ms(start)))
}
