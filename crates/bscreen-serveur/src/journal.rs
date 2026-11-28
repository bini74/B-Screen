//! Le journal des accès : chaque connexion, envoi, lecture, export, suppression, et surtout chaque
//! lecture par l'éditeur (maintenance, réquisition) avec son motif.
//!
//! Une ligne JSON par accès, dans `journal/acces-AAAA-MM.jsonl`. Chaque ligne porte l'empreinte de
//! la précédente (chaîne) : retirer ou modifier une ligne se voit (`bscreen-serveur admin
//! verifier-journal`). Le journal ne contient jamais de contenu de la mémoire.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::coffre::empreinte;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Entree {
    pub n: u64,
    pub quand: String,
    /// « compte:12 », « admin:julien », « serveur ».
    pub qui: String,
    pub action: String,
    /// Le compte concerné.
    pub compte: Option<i64>,
    pub detail: String,
    /// Obligatoire pour une lecture par l'éditeur.
    pub motif: Option<String>,
    /// Empreinte de la ligne précédente (« 0 » pour la première).
    pub prec: String,
}

/// Le journal. Le serveur et les commandes d'administration y écrivent en même temps : chaque
/// écriture prend un verrou de fichier et relit la dernière ligne (la chaîne ne casse pas).
pub struct Journal {
    dossier: PathBuf,
}

impl Journal {
    pub fn ouvrir(dossier: &Path) -> Result<Self> {
        std::fs::create_dir_all(dossier)?;
        Ok(Self { dossier: dossier.to_path_buf() })
    }

    /// (numéro, empreinte) de la dernière ligne écrite.
    fn dernier(&self) -> Result<(u64, String)> {
        let Some(fichier) = fichiers(&self.dossier)?.pop() else { return Ok((0, "0".to_string())) };
        let texte = std::fs::read(&fichier)?;
        // Seulement la fin du fichier : la dernière ligne complète.
        let fin = &texte[texte.len().saturating_sub(65_536)..];
        let Some(ligne) = String::from_utf8_lossy(fin).lines().filter(|l| !l.trim().is_empty()).last().map(str::to_string) else {
            return Ok((0, "0".to_string()));
        };
        let e: Entree = serde_json::from_str(&ligne).context("dernière ligne du journal illisible")?;
        Ok((e.n, empreinte(ligne.as_bytes())))
    }

    /// Écrit une ligne (et la force sur le disque).
    pub fn noter(&self, qui: &str, action: &str, compte: Option<i64>, detail: &str, motif: Option<&str>) -> Result<()> {
        let verrou = std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(self.dossier.join(".verrou"))?;
        verrou.lock()?;
        let (n, prec) = self.dernier()?;
        let maintenant = chrono::Utc::now();
        let entree = Entree {
            n: n + 1,
            quand: maintenant.to_rfc3339(),
            qui: qui.to_string(),
            action: action.to_string(),
            compte,
            detail: detail.to_string(),
            motif: motif.map(str::to_string),
            prec,
        };
        let ligne = serde_json::to_string(&entree)?;
        let fichier = self.dossier.join(format!("acces-{}.jsonl", maintenant.format("%Y-%m")));
        let mut f = std::fs::OpenOptions::new().create(true).append(true).open(&fichier)?;
        writeln!(f, "{ligne}")?;
        f.sync_data()?;
        verrou.unlock()?;
        Ok(())
    }
}

fn fichiers(dossier: &Path) -> Result<Vec<PathBuf>> {
    let mut liste: Vec<PathBuf> = std::fs::read_dir(dossier)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("acces-") && n.ends_with(".jsonl")))
        .collect();
    liste.sort();
    Ok(liste)
}

/// Relit tout le journal et vérifie la chaîne ; rend le nombre de lignes.
pub fn verifier(dossier: &Path) -> Result<u64> {
    let (mut attendu, mut n) = ("0".to_string(), 0u64);
    for fichier in fichiers(dossier)? {
        for (i, ligne) in std::io::BufReader::new(std::fs::File::open(&fichier)?).lines().enumerate() {
            let ligne = ligne?;
            let e: Entree = serde_json::from_str(&ligne)
                .with_context(|| format!("{} ligne {} illisible", fichier.display(), i + 1))?;
            if e.prec != attendu || e.n != n + 1 {
                bail!("chaîne rompue dans {} ligne {} (entrée n° {})", fichier.display(), i + 1, e.n);
            }
            attendu = empreinte(ligne.as_bytes());
            n = e.n;
        }
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chaine_et_falsification() {
        let dossier = std::env::temp_dir().join(format!("bscreen-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dossier);
        let j = Journal::ouvrir(&dossier).unwrap();
        j.noter("compte:1", "connexion", Some(1), "MacBook", None).unwrap();
        j.noter("admin:julien", "lecture", Some(1), "export complet", Some("réquisition 2026-123")).unwrap();
        // Rouvert : la chaîne continue.
        let j = Journal::ouvrir(&dossier).unwrap();
        j.noter("compte:1", "envoi", Some(1), "lot", None).unwrap();
        assert_eq!(verifier(&dossier).unwrap(), 3);
        // Une ligne retirée se voit.
        let fichier = fichiers(&dossier).unwrap().pop().unwrap();
        let texte = std::fs::read_to_string(&fichier).unwrap();
        let sans: Vec<&str> = texte.lines().enumerate().filter(|(i, _)| *i != 1).map(|(_, l)| l).collect();
        std::fs::write(&fichier, sans.join("\n") + "\n").unwrap();
        assert!(verifier(&dossier).is_err());
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
