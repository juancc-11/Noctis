//! Manifiestos de respaldo y comparación de integridad (acciones 24 a 26).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::store::Platform;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ManifestEntry {
    /// Ruta relativa con «/».
    pub ruta: String,
    pub bytes: u64,
    pub sha256: String,
}

/// Extrae un SHA-256 (64 hex) de la salida de `sha256sum` o `Get-FileHash`.
pub fn parse_hash(stdout: &str) -> Option<String> {
    stdout
        .split_whitespace()
        .map(|t| t.trim_start_matches('\\').to_ascii_lowercase())
        .find(|t| t.len() == 64 && t.chars().all(|c| c.is_ascii_hexdigit()))
}

/// Interpreta la lista de archivos con tamaño y SHA-256 del adaptador (Linux: secciones #TAM/#SHA; Windows: JSON).
pub fn parse_hash_tree(platform: Platform, stdout: &str) -> Result<Vec<ManifestEntry>, String> {
    let mut entries = match platform {
        Platform::Linux => {
            let mut sizes: BTreeMap<String, u64> = BTreeMap::new();
            let mut hashes: BTreeMap<String, String> = BTreeMap::new();
            let mut section = "";
            for line in stdout.lines() {
                match line.trim_end() {
                    "#TAM" => section = "tam",
                    "#SHA" => section = "sha",
                    l if section == "tam" => {
                        if let Some((size, path)) = l.split_once('\t') {
                            if let Ok(n) = size.parse() {
                                sizes.insert(path.to_string(), n);
                            }
                        }
                    }
                    l if section == "sha" => {
                        // "<hash>  ./ruta" (sha256sum antepone «\» si la ruta tiene caracteres especiales)
                        if let Some((hash, path)) = l.trim_start_matches('\\').split_once("  ") {
                            hashes.insert(path.trim_start_matches("./").to_string(), hash.to_ascii_lowercase());
                        }
                    }
                    _ => {}
                }
            }
            if section.is_empty() {
                return Err("La lista de archivos no tiene el formato esperado.".into());
            }
            sizes
                .into_iter()
                .filter_map(|(ruta, bytes)| Some(ManifestEntry { sha256: hashes.get(&ruta)?.clone(), ruta, bytes }))
                .collect::<Vec<_>>()
        }
        Platform::Windows => {
            let t = stdout.trim();
            let Some(start) = t.find(['[', '{']) else {
                return if t.is_empty() { Ok(Vec::new()) } else { Err("La respuesta no contiene datos JSON.".into()) };
            };
            let payload = &t[start..];
            if payload.starts_with('[') {
                serde_json::from_str(payload)
            } else {
                serde_json::from_str::<ManifestEntry>(payload).map(|e| vec![e])
            }
            .map_err(|e| format!("Respuesta inesperada: {e}"))?
        }
    };
    entries.sort_by(|a, b| a.ruta.cmp(&b.ruta));
    Ok(entries)
}

/// Manifiesto CSV del respaldo: encabezado con metadatos y una fila por archivo.
pub fn manifest_csv(respaldo: &str, fecha: &str, origen: &str, paquete_sha256: &str, entries: &[ManifestEntry], newline: &str) -> String {
    let q = |s: &str| format!("\"{}\"", s.replace('"', "\"\""));
    let mut out = format!(
        "# respaldo={respaldo}{newline}# fecha={fecha}{newline}# origen={origen}{newline}# paquete_sha256={paquete_sha256}{newline}# archivos={}{newline}ruta,bytes,sha256{newline}",
        entries.len()
    );
    for e in entries {
        out.push_str(&format!("{},{},{}{newline}", q(&e.ruta), e.bytes, e.sha256));
    }
    out
}

pub fn parse_manifest_csv(text: &str) -> Result<Vec<ManifestEntry>, String> {
    let mut entries = Vec::new();
    for line in text.lines().map(str::trim_end).filter(|l| !l.starts_with('#') && !l.is_empty()) {
        if line == "ruta,bytes,sha256" {
            continue;
        }
        // "ruta con ""comillas""",bytes,sha256
        let (path, rest) = if let Some(stripped) = line.strip_prefix('"') {
            let end = stripped.rfind("\",").ok_or("Fila de manifiesto mal formada.")?;
            (stripped[..end].replace("\"\"", "\""), &stripped[end + 2..])
        } else {
            let (p, r) = line.split_once(',').ok_or("Fila de manifiesto mal formada.")?;
            (p.to_string(), r)
        };
        let (bytes, sha) = rest.split_once(',').ok_or("Fila de manifiesto mal formada.")?;
        entries.push(ManifestEntry { ruta: path, bytes: bytes.parse().map_err(|_| "Tamaño inválido en el manifiesto.")?, sha256: sha.to_string() });
    }
    Ok(entries)
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum FileCheck {
    Coincide,
    Diferente,
    Falta,
    Adicional,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileComparison {
    pub ruta: String,
    pub estado: FileCheck,
    pub esperado: Option<String>,
    pub obtenido: Option<String>,
}

/// Compara archivo por archivo (ruta + SHA-256) lo restaurado con el manifiesto.
pub fn compare(manifest: &[ManifestEntry], restored: &[ManifestEntry]) -> Vec<FileComparison> {
    let got: BTreeMap<&str, &ManifestEntry> = restored.iter().map(|e| (e.ruta.as_str(), e)).collect();
    let mut out: Vec<FileComparison> = manifest
        .iter()
        .map(|m| match got.get(m.ruta.as_str()) {
            Some(r) if r.sha256 == m.sha256 && r.bytes == m.bytes => FileComparison { ruta: m.ruta.clone(), estado: FileCheck::Coincide, esperado: Some(m.sha256.clone()), obtenido: Some(r.sha256.clone()) },
            Some(r) => FileComparison { ruta: m.ruta.clone(), estado: FileCheck::Diferente, esperado: Some(m.sha256.clone()), obtenido: Some(r.sha256.clone()) },
            None => FileComparison { ruta: m.ruta.clone(), estado: FileCheck::Falta, esperado: Some(m.sha256.clone()), obtenido: None },
        })
        .collect();
    let expected: std::collections::BTreeSet<&str> = manifest.iter().map(|m| m.ruta.as_str()).collect();
    out.extend(restored.iter().filter(|r| !expected.contains(r.ruta.as_str())).map(|r| FileComparison {
        ruta: r.ruta.clone(),
        estado: FileCheck::Adicional,
        esperado: None,
        obtenido: Some(r.sha256.clone()),
    }));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const H1: &str = "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855";
    const H2: &str = "2c26b46b68ffc68ff99b453c1d30413413422d706483bfa0f98a5e886266e7ae";

    #[test]
    fn hashes_and_trees() {
        assert_eq!(parse_hash(&format!("{H1}  /srv/x.txt\n")).as_deref(), Some(H1));
        assert_eq!(parse_hash(&H1.to_uppercase()).as_deref(), Some(H1));
        let linux = format!("#TAM\n0\tvacio.txt\n3\tsub/foo bar.txt\n#SHA\n{H1}  ./vacio.txt\n{H2}  ./sub/foo bar.txt\n");
        let t = parse_hash_tree(Platform::Linux, &linux).unwrap();
        assert_eq!(t.len(), 2);
        assert_eq!(t[0].ruta, "sub/foo bar.txt");
        assert_eq!(t[1].bytes, 0);
        let win = format!(r#"[{{"ruta":"a.txt","bytes":3,"sha256":"{H2}"}}]"#);
        assert_eq!(parse_hash_tree(Platform::Windows, &win).unwrap()[0].sha256, H2);
        assert!(parse_hash_tree(Platform::Windows, "").unwrap().is_empty());
    }

    #[test]
    fn manifest_roundtrip_and_compare() {
        let entries = vec![
            ManifestEntry { ruta: "a \"x\".txt".into(), bytes: 3, sha256: H2.into() },
            ManifestEntry { ruta: "b.txt".into(), bytes: 0, sha256: H1.into() },
        ];
        let csv = manifest_csv("r1", "2026-11-23T10:00:00-05:00", "/srv/lab/A/Archivos", H1, &entries, "\n");
        assert_eq!(parse_manifest_csv(&csv).unwrap(), entries);
        let restored = vec![
            ManifestEntry { ruta: "a \"x\".txt".into(), bytes: 3, sha256: H2.into() },
            ManifestEntry { ruta: "extra.txt".into(), bytes: 1, sha256: H1.into() },
        ];
        let c = compare(&entries, &restored);
        assert_eq!(c[0].estado, FileCheck::Coincide);
        assert_eq!(c[1].estado, FileCheck::Falta);
        assert_eq!(c[2].estado, FileCheck::Adicional);
    }
}
