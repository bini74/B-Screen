//! La mémoire d'un compte sur le serveur : `utilisateurs/<compte>/memoire.sqlite` (les lignes) et
//! `utilisateurs/<compte>/fichiers/<appareil>/<chemin>.bsc` (vidéos et voix, chiffrées).

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use bscreen_core::synchro::{Lot, chemin_permis};
use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;

use crate::coffre::Coffre;

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS morceaux (
    appareil TEXT NOT NULL, id INTEGER NOT NULL, ecran INTEGER NOT NULL, fichier TEXT NOT NULL,
    debut_ms INTEGER NOT NULL, fin_ms INTEGER, largeur INTEGER, hauteur INTEGER, octets INTEGER,
    PRIMARY KEY (appareil, id)
);
CREATE TABLE IF NOT EXISTS images (
    appareil TEXT NOT NULL, id INTEGER NOT NULL, morceau INTEGER NOT NULL, quand_ms INTEGER NOT NULL,
    position_ms INTEGER NOT NULL, ecran INTEGER NOT NULL, app_bundle TEXT, app_nom TEXT, fenetre TEXT, url TEXT,
    PRIMARY KEY (appareil, id)
);
CREATE INDEX IF NOT EXISTS images_quand ON images(quand_ms);
CREATE TABLE IF NOT EXISTS textes (
    cle INTEGER PRIMARY KEY, appareil TEXT NOT NULL, id INTEGER NOT NULL, contenu TEXT NOT NULL,
    UNIQUE (appareil, id)
);
CREATE VIRTUAL TABLE IF NOT EXISTS textes_fts USING fts5(
    contenu, content='textes', content_rowid='cle', tokenize='unicode61 remove_diacritics 2', prefix='3'
);
CREATE TRIGGER IF NOT EXISTS textes_ajout AFTER INSERT ON textes BEGIN
    INSERT INTO textes_fts(rowid, contenu) VALUES (new.cle, new.contenu);
END;
CREATE TRIGGER IF NOT EXISTS textes_retrait AFTER DELETE ON textes BEGIN
    INSERT INTO textes_fts(textes_fts, rowid, contenu) VALUES ('delete', old.cle, old.contenu);
END;
CREATE TABLE IF NOT EXISTS apparitions (
    appareil TEXT NOT NULL, id INTEGER NOT NULL, texte INTEGER NOT NULL, ecran INTEGER NOT NULL,
    debut_ms INTEGER NOT NULL, fin_ms INTEGER NOT NULL, source INTEGER NOT NULL, vu INTEGER NOT NULL,
    PRIMARY KEY (appareil, id)
);
CREATE INDEX IF NOT EXISTS apparitions_texte ON apparitions(appareil, texte);
CREATE TABLE IF NOT EXISTS voix (
    cle INTEGER PRIMARY KEY, appareil TEXT NOT NULL, id INTEGER NOT NULL, source INTEGER NOT NULL,
    debut_ms INTEGER NOT NULL, fin_ms INTEGER NOT NULL, fichier TEXT NOT NULL, texte TEXT, locuteur TEXT,
    UNIQUE (appareil, id)
);
CREATE VIRTUAL TABLE IF NOT EXISTS voix_fts USING fts5(
    texte, content='voix', content_rowid='cle', tokenize='unicode61 remove_diacritics 2', prefix='3'
);
CREATE TRIGGER IF NOT EXISTS voix_ajout AFTER INSERT ON voix BEGIN
    INSERT INTO voix_fts(rowid, texte) VALUES (new.cle, coalesce(new.texte, ''));
END;
CREATE TRIGGER IF NOT EXISTS voix_retrait AFTER DELETE ON voix BEGIN
    INSERT INTO voix_fts(voix_fts, rowid, texte) VALUES ('delete', old.cle, coalesce(old.texte, ''));
END;
CREATE TABLE IF NOT EXISTS recherches (
    appareil TEXT NOT NULL, id INTEGER NOT NULL, quand_ms INTEGER NOT NULL, moteur TEXT NOT NULL,
    requete TEXT NOT NULL, url TEXT,
    PRIMARY KEY (appareil, id)
);
CREATE TABLE IF NOT EXISTS fichiers (
    appareil TEXT NOT NULL, chemin TEXT NOT NULL, octets INTEGER NOT NULL, empreinte TEXT NOT NULL,
    recu_ms INTEGER NOT NULL,
    -- le moment du fichier (début du morceau ou de la voix) : le plus ancien part en premier
    quand_ms INTEGER NOT NULL,
    PRIMARY KEY (appareil, chemin)
);
CREATE INDEX IF NOT EXISTS fichiers_quand ON fichiers(quand_ms);
";

pub fn dossier(donnees: &Path, compte: i64) -> PathBuf {
    donnees.join("utilisateurs").join(compte.to_string())
}

pub fn ouvrir(donnees: &Path, compte: i64) -> Result<Connection> {
    let d = dossier(donnees, compte);
    std::fs::create_dir_all(&d)?;
    let base = Connection::open(d.join("memoire.sqlite"))?;
    base.execute_batch("PRAGMA journal_mode = WAL; PRAGMA busy_timeout = 10000;")?;
    base.execute_batch(SCHEMA)?;
    Ok(base)
}

/// Range un lot ; rend les fichiers (vidéos de morceaux finis, voix) que le serveur n'a pas.
pub fn ranger(base: &mut Connection, appareil: &str, lot: &Lot) -> Result<Vec<String>> {
    let t = base.transaction()?;
    for m in &lot.morceaux {
        t.execute(
            "INSERT INTO morceaux VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT (appareil, id) DO UPDATE SET fin_ms = excluded.fin_ms, octets = excluded.octets",
            params![appareil, m.id, m.ecran, m.fichier, m.debut_ms, m.fin_ms, m.largeur, m.hauteur, m.octets],
        )?;
    }
    for i in &lot.images {
        t.execute(
            "INSERT OR IGNORE INTO images VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![appareil, i.id, i.morceau, i.quand_ms, i.position_ms, i.ecran, i.app_bundle, i.app_nom, i.fenetre, i.url],
        )?;
    }
    for x in &lot.textes {
        t.execute("INSERT OR IGNORE INTO textes (appareil, id, contenu) VALUES (?1, ?2, ?3)", params![appareil, x.id, x.contenu])?;
    }
    for a in &lot.apparitions {
        t.execute(
            "INSERT INTO apparitions VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
             ON CONFLICT (appareil, id) DO UPDATE SET fin_ms = max(fin_ms, excluded.fin_ms)",
            params![appareil, a.id, a.texte, a.ecran, a.debut_ms, a.fin_ms, a.source, a.vu],
        )?;
    }
    for v in &lot.voix {
        t.execute(
            "INSERT OR IGNORE INTO voix (appareil, id, source, debut_ms, fin_ms, fichier, texte, locuteur)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![appareil, v.id, v.source, v.debut_ms, v.fin_ms, v.fichier, v.texte, v.locuteur],
        )?;
    }
    for r in &lot.recherches {
        t.execute(
            "INSERT OR IGNORE INTO recherches VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![appareil, r.id, r.quand_ms, r.moteur, r.requete, r.url],
        )?;
    }
    t.commit()?;
    let attendus = lot
        .morceaux
        .iter()
        .filter(|m| m.fin_ms.is_some())
        .map(|m| m.fichier.clone())
        .chain(lot.voix.iter().map(|v| v.fichier.clone()))
        .filter(|c| chemin_permis(c));
    let mut manquants = Vec::new();
    for chemin in attendus {
        let la: bool = base.query_row(
            "SELECT EXISTS(SELECT 1 FROM fichiers WHERE appareil = ?1 AND chemin = ?2)",
            params![appareil, chemin],
            |r| r.get(0),
        )?;
        if !la && !manquants.contains(&chemin) {
            manquants.push(chemin);
        }
    }
    Ok(manquants)
}

fn fichier_chiffre(donnees: &Path, compte: i64, appareil: &str, chemin: &str) -> PathBuf {
    dossier(donnees, compte).join("fichiers").join(appareil).join(format!("{chemin}.bsc"))
}

fn contexte(compte: i64, appareil: &str, chemin: &str) -> String {
    format!("{compte}/{appareil}/{chemin}")
}

/// Range un fichier reçu (vérifié par son empreinte, chiffré) ; rend sa taille chiffrée.
pub fn ranger_fichier(
    donnees: &Path,
    coffre: &Coffre,
    base: &Connection,
    compte: i64,
    appareil: &str,
    chemin: &str,
    empreinte_annoncee: &str,
    octets: &[u8],
) -> Result<u64> {
    if !chemin_permis(chemin) {
        bail!("chemin refusé");
    }
    let vue = crate::coffre::empreinte(octets);
    if !vue.eq_ignore_ascii_case(empreinte_annoncee) {
        bail!("empreinte différente : fichier abîmé en route");
    }
    let chiffre = coffre.chiffrer(&contexte(compte, appareil, chemin), octets)?;
    let cible = fichier_chiffre(donnees, compte, appareil, chemin);
    if let Some(parent) = cible.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let provisoire = cible.with_extension("bsc.part");
    std::fs::write(&provisoire, &chiffre)?;
    std::fs::rename(&provisoire, &cible)?;
    // Le moment du fichier : celui de son morceau ou de sa voix (sinon : maintenant).
    let maintenant = chrono::Utc::now().timestamp_millis();
    let quand: i64 = base
        .query_row(
            "SELECT coalesce((SELECT debut_ms FROM morceaux WHERE appareil = ?1 AND fichier = ?2),
                             (SELECT debut_ms FROM voix WHERE appareil = ?1 AND fichier = ?2), ?3)",
            params![appareil, chemin, maintenant],
            |r| r.get(0),
        )?;
    base.execute(
        "INSERT OR REPLACE INTO fichiers VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![appareil, chemin, chiffre.len() as i64, vue, maintenant, quand],
    )?;
    Ok(chiffre.len() as u64)
}

/// La place prise par un compte : ses fichiers chiffrés et sa base (pages utilisées).
pub fn place(base: &Connection) -> Result<u64> {
    let fichiers: i64 = base.query_row("SELECT coalesce(sum(octets), 0) FROM fichiers", [], |r| r.get(0))?;
    let pages: i64 = base.query_row(
        "SELECT (SELECT page_count FROM pragma_page_count()) - (SELECT freelist_count FROM pragma_freelist_count())",
        [],
        |r| r.get(0),
    )?;
    let taille_page: i64 = base.query_row("SELECT page_size FROM pragma_page_size()", [], |r| r.get(0))?;
    Ok((fichiers + pages * taille_page).max(0) as u64)
}

/// Ce qu'une rotation a effacé.
#[derive(Debug, Default, PartialEq)]
pub struct Rotation {
    pub fichiers: u64,
    pub octets: u64,
    /// Tout ce qui est plus ancien que ce moment a été effacé du serveur.
    pub avant_ms: Option<i64>,
}

/// Fait de la place : tant que le compte dépasse `quota`, le plus ancien part (fichiers d'abord,
/// puis les lignes de la même période). Rend ce qui a été effacé et la place prise ensuite.
pub fn faire_de_la_place(donnees: &Path, base: &mut Connection, compte: i64, quota: u64) -> Result<(Rotation, u64)> {
    let mut rotation = Rotation::default();
    let mut prise = place(base)?;
    while prise > quota {
        let plus_vieux: Option<(String, String, i64, i64)> = base
            .query_row(
                "SELECT appareil, chemin, octets, quand_ms FROM fichiers ORDER BY quand_ms, chemin LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()?;
        let avant = match plus_vieux {
            Some((appareil, chemin, octets, quand)) => {
                let _ = std::fs::remove_file(fichier_chiffre(donnees, compte, &appareil, &chemin));
                base.execute("DELETE FROM fichiers WHERE appareil = ?1 AND chemin = ?2", params![appareil, chemin])?;
                rotation.fichiers += 1;
                rotation.octets += octets as u64;
                // Tout ce qui précède le plus ancien fichier gardé part avec lui.
                let suivant: Option<i64> = base.query_row("SELECT min(quand_ms) FROM fichiers", [], |r| r.get(0))?;
                suivant.unwrap_or(quand + 1)
            }
            None => {
                // Plus aucun fichier : les lignes du plus vieux jour partent.
                let premier: Option<i64> = base.query_row("SELECT min(quand_ms) FROM images", [], |r| r.get(0))?;
                match premier {
                    Some(p) => p + 86_400_000,
                    None => break,
                }
            }
        };
        // Les lignes de la période effacée partent avec ses fichiers.
        let t = base.transaction()?;
        t.execute("DELETE FROM images WHERE quand_ms < ?1", [avant])?;
        t.execute("DELETE FROM apparitions WHERE fin_ms < ?1", [avant])?;
        t.execute("DELETE FROM voix WHERE debut_ms < ?1 AND NOT EXISTS (SELECT 1 FROM fichiers f WHERE f.appareil = voix.appareil AND f.chemin = voix.fichier)", [avant])?;
        t.execute("DELETE FROM recherches WHERE quand_ms < ?1", [avant])?;
        t.execute("DELETE FROM morceaux WHERE coalesce(fin_ms, debut_ms) < ?1", [avant])?;
        t.execute(
            "DELETE FROM textes WHERE NOT EXISTS (SELECT 1 FROM apparitions a WHERE a.appareil = textes.appareil AND a.texte = textes.id)",
            [],
        )?;
        t.commit()?;
        rotation.avant_ms = Some(avant);
        prise = place(base)?;
    }
    Ok((rotation, prise))
}

/// Relit un fichier en clair (export, lecture par l'éditeur).
pub fn lire_fichier(donnees: &Path, coffre: &Coffre, compte: i64, appareil: &str, chemin: &str) -> Result<Vec<u8>> {
    if !chemin_permis(chemin) {
        bail!("chemin refusé");
    }
    let chiffre = std::fs::read(fichier_chiffre(donnees, compte, appareil, chemin))?;
    coffre.dechiffrer(&contexte(compte, appareil, chemin), &chiffre)
}

/// Un endroit trouvé par la recherche à distance.
#[derive(Debug, Serialize, PartialEq)]
pub struct Trouve {
    pub quand_ms: i64,
    /// « ecran » ou « voix ».
    pub genre: String,
    pub extrait: String,
    pub app: Option<String>,
    pub url: Option<String>,
}

/// La requête plein texte : chaque mot en préfixe, guillemets retirés.
fn requete_fts(q: &str) -> Option<String> {
    let mots: Vec<String> = q
        .split(|c: char| !c.is_alphanumeric())
        .filter(|m| m.chars().count() >= 2)
        .take(8)
        .map(|m| format!("\"{m}\"*"))
        .collect();
    (!mots.is_empty()).then(|| mots.join(" "))
}

/// Cherche dans le texte vu et les voix ; les plus récents d'abord.
pub fn chercher(base: &Connection, q: &str, limite: usize) -> Result<Vec<Trouve>> {
    let Some(fts) = requete_fts(q) else { return Ok(Vec::new()) };
    let mut trouves = Vec::new();
    let mut ecran = base.prepare(
        "SELECT x.fin, x.extrait,
                (SELECT i.app_nom FROM images i WHERE i.appareil = x.appareil AND i.quand_ms <= x.fin ORDER BY i.quand_ms DESC LIMIT 1),
                (SELECT i.url FROM images i WHERE i.appareil = x.appareil AND i.quand_ms <= x.fin ORDER BY i.quand_ms DESC LIMIT 1)
         FROM (SELECT t.appareil AS appareil, max(a.fin_ms) AS fin, substr(t.contenu, 1, 200) AS extrait
               FROM textes_fts f JOIN textes t ON t.cle = f.rowid
               JOIN apparitions a ON a.appareil = t.appareil AND a.texte = t.id
               WHERE textes_fts MATCH ?1 GROUP BY t.cle ORDER BY fin DESC LIMIT ?2) x",
    )?;
    for r in ecran.query_map(params![fts, limite as i64], |r| {
        Ok(Trouve { quand_ms: r.get(0)?, genre: "ecran".into(), extrait: r.get(1)?, app: r.get(2)?, url: r.get(3)? })
    })? {
        trouves.push(r?);
    }
    let mut voix = base.prepare(
        "SELECT v.debut_ms, substr(v.texte, 1, 200) FROM voix_fts f JOIN voix v ON v.cle = f.rowid
         WHERE voix_fts MATCH ?1 ORDER BY v.debut_ms DESC LIMIT ?2",
    )?;
    for r in voix.query_map(params![fts, limite as i64], |r| {
        Ok(Trouve { quand_ms: r.get(0)?, genre: "voix".into(), extrait: r.get(1)?, app: None, url: None })
    })? {
        trouves.push(r?);
    }
    trouves.sort_by(|a, b| b.quand_ms.cmp(&a.quand_ms));
    trouves.truncate(limite);
    Ok(trouves)
}

/// Combien de lignes et de fichiers (pour le journal et l'export).
pub fn resume(base: &Connection) -> Result<String> {
    let n = |table: &str| -> Result<i64> { Ok(base.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get(0))?) };
    Ok(format!(
        "{} images, {} textes, {} voix, {} recherches, {} fichiers",
        n("images")?,
        n("textes")?,
        n("voix")?,
        n("recherches")?,
        n("fichiers")?
    ))
}

/// La liste (appareil, chemin) des fichiers gardés.
pub fn fichiers(base: &Connection) -> Result<Vec<(String, String)>> {
    let mut r = base.prepare("SELECT appareil, chemin FROM fichiers ORDER BY appareil, chemin")?;
    let l = r.query_map([], |l| Ok((l.get(0)?, l.get(1)?)))?;
    Ok(l.collect::<rusqlite::Result<_>>()?)
}

pub fn appareil_du_fichier(base: &Connection, chemin: &str) -> Result<Option<String>> {
    Ok(base
        .query_row("SELECT appareil FROM fichiers WHERE chemin = ?1 LIMIT 1", [chemin], |r| r.get(0))
        .optional()?)
}
