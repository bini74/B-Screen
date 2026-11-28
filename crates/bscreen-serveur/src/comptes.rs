//! Les comptes et les appareils : `comptes.sqlite`.
//!
//! Le mot de passe est haché (Argon2id) ; chaque Mac connecté reçoit un jeton dont seule
//! l'empreinte est gardée. Un compte supprimé disparaît avec sa mémoire.

use std::path::Path;

use anyhow::{Result, bail};
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use bscreen_core::synchro::{Compte, Formule};
use rusqlite::{Connection, OptionalExtension, params};

use crate::coffre::{empreinte, jeton_au_hasard};

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS comptes (
    id             INTEGER PRIMARY KEY,
    email          TEXT    NOT NULL UNIQUE,
    mot_de_passe   TEXT    NOT NULL,
    formule        TEXT    NOT NULL DEFAULT 'gratuite',
    stockage_local INTEGER NOT NULL DEFAULT 0,
    octets         INTEGER NOT NULL DEFAULT 0,
    cree_ms        INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS appareils (
    id          TEXT    PRIMARY KEY,
    compte      INTEGER NOT NULL REFERENCES comptes(id) ON DELETE CASCADE,
    nom         TEXT    NOT NULL,
    jeton       TEXT    NOT NULL UNIQUE,
    cree_ms     INTEGER NOT NULL,
    vu_ms       INTEGER NOT NULL
);
";

pub fn ouvrir(fichier: &Path) -> Result<Connection> {
    let base = Connection::open(fichier)?;
    base.execute_batch("PRAGMA journal_mode = WAL; PRAGMA foreign_keys = ON; PRAGMA busy_timeout = 5000;")?;
    base.execute_batch(SCHEMA)?;
    Ok(base)
}

fn maintenant_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Une adresse plausible, ramenée en minuscules.
pub fn email_propre(email: &str) -> Option<String> {
    let e = email.trim().to_lowercase();
    let (avant, apres) = e.split_once('@')?;
    (!avant.is_empty() && apres.contains('.') && !apres.starts_with('.') && !apres.ends_with('.') && e.len() <= 254
        && !e.chars().any(char::is_whitespace))
    .then_some(e)
}

pub const MOT_DE_PASSE_MIN: usize = 10;

fn hacher(mot_de_passe: &str) -> Result<String> {
    use ring::rand::SecureRandom;
    let mut octets = [0u8; 16];
    ring::rand::SystemRandom::new().fill(&mut octets).map_err(|_| anyhow::anyhow!("hasard indisponible"))?;
    let sel = SaltString::encode_b64(&octets).map_err(|e| anyhow::anyhow!("sel : {e}"))?;
    Ok(Argon2::default()
        .hash_password(mot_de_passe.as_bytes(), &sel)
        .map_err(|e| anyhow::anyhow!("hachage : {e}"))?
        .to_string())
}

fn verifier_mot_de_passe(mot_de_passe: &str, hache: &str) -> bool {
    PasswordHash::new(hache).is_ok_and(|h| Argon2::default().verify_password(mot_de_passe.as_bytes(), &h).is_ok())
}

/// Crée un compte (formule gratuite) ; rend son numéro.
pub fn inscrire(base: &Connection, email: &str, mot_de_passe: &str) -> Result<i64> {
    let Some(email) = email_propre(email) else { bail!("adresse e-mail invalide") };
    if mot_de_passe.chars().count() < MOT_DE_PASSE_MIN {
        bail!("mot de passe trop court ({MOT_DE_PASSE_MIN} caractères au moins)");
    }
    let existe: bool = base.query_row("SELECT EXISTS(SELECT 1 FROM comptes WHERE email = ?1)", [&email], |r| r.get(0))?;
    if existe {
        bail!("un compte existe déjà avec cette adresse");
    }
    base.execute(
        "INSERT INTO comptes (email, mot_de_passe, cree_ms) VALUES (?1, ?2, ?3)",
        params![email, hacher(mot_de_passe)?, maintenant_ms()],
    )?;
    Ok(base.last_insert_rowid())
}

/// Vérifie le mot de passe ; rend le numéro du compte.
pub fn authentifier(base: &Connection, email: &str, mot_de_passe: &str) -> Result<i64> {
    let email = email_propre(email).unwrap_or_default();
    let trouve: Option<(i64, String)> = base
        .query_row("SELECT id, mot_de_passe FROM comptes WHERE email = ?1", [&email], |r| Ok((r.get(0)?, r.get(1)?)))
        .optional()?;
    match trouve {
        Some((id, hache)) if verifier_mot_de_passe(mot_de_passe, &hache) => Ok(id),
        Some(_) => bail!("adresse ou mot de passe incorrect"),
        None => {
            // Même temps de calcul qu'un vrai compte : on ne devine pas quelles adresses existent.
            let _ = hacher(mot_de_passe);
            bail!("adresse ou mot de passe incorrect")
        }
    }
}

/// Ouvre une session pour un Mac : rend (appareil, jeton). Le jeton n'est rendu qu'ici.
pub fn ouvrir_session(base: &Connection, compte: i64, nom_appareil: &str) -> Result<(String, String)> {
    let appareil = jeton_au_hasard(9);
    let jeton = jeton_au_hasard(32);
    let nom: String = nom_appareil.chars().filter(|c| !c.is_control()).take(80).collect();
    base.execute(
        "INSERT INTO appareils (id, compte, nom, jeton, cree_ms, vu_ms) VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![appareil, compte, if nom.trim().is_empty() { "Mac".to_string() } else { nom }, empreinte(jeton.as_bytes()), maintenant_ms()],
    )?;
    Ok((appareil, jeton))
}

/// Le compte et l'appareil d'un jeton (et l'appareil est noté « vu »).
pub fn session(base: &Connection, jeton: &str) -> Result<Option<(i64, String)>> {
    let trouve: Option<(i64, String)> = base
        .query_row("SELECT compte, id FROM appareils WHERE jeton = ?1", [empreinte(jeton.as_bytes())], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .optional()?;
    if let Some((_, appareil)) = &trouve {
        base.execute("UPDATE appareils SET vu_ms = ?1 WHERE id = ?2", params![maintenant_ms(), appareil])?;
    }
    Ok(trouve)
}

pub fn fermer_session(base: &Connection, appareil: &str) -> Result<()> {
    base.execute("DELETE FROM appareils WHERE id = ?1", [appareil])?;
    Ok(())
}

pub fn compte(base: &Connection, id: i64) -> Result<Compte> {
    Ok(base.query_row("SELECT email, formule, stockage_local, octets FROM comptes WHERE id = ?1", [id], |r| {
        Ok(Compte {
            email: r.get(0)?,
            formule: if r.get::<_, String>(1)? == "payante" { Formule::Payante } else { Formule::Gratuite },
            stockage_local: r.get(2)?,
            octets: r.get::<_, i64>(3)? as u64,
        })
    })?)
}

pub fn id_par_email(base: &Connection, email: &str) -> Result<i64> {
    let email = email_propre(email).unwrap_or_default();
    base.query_row("SELECT id FROM comptes WHERE email = ?1", [&email], |r| r.get(0))
        .optional()?
        .ok_or_else(|| anyhow::anyhow!("aucun compte pour {email}"))
}

pub fn changer_formule(base: &Connection, id: i64, formule: &Formule) -> Result<()> {
    let nom = if *formule == Formule::Payante { "payante" } else { "gratuite" };
    // Revenir à la formule gratuite remet la copie sur le serveur.
    base.execute(
        "UPDATE comptes SET formule = ?1, stockage_local = CASE WHEN ?1 = 'payante' THEN stockage_local ELSE 0 END WHERE id = ?2",
        params![nom, id],
    )?;
    Ok(())
}

/// Tout garder sur le Mac (formule payante seulement).
pub fn changer_stockage_local(base: &Connection, id: i64, actif: bool) -> Result<()> {
    if actif && compte(base, id)?.formule != Formule::Payante {
        bail!("garder tout sur le Mac est réservé à la formule payante");
    }
    base.execute("UPDATE comptes SET stockage_local = ?1 WHERE id = ?2", params![actif, id])?;
    Ok(())
}

pub fn ajouter_octets(base: &Connection, id: i64, octets: i64) -> Result<()> {
    base.execute("UPDATE comptes SET octets = max(0, octets + ?1) WHERE id = ?2", params![octets, id])?;
    Ok(())
}

pub fn supprimer(base: &Connection, id: i64) -> Result<()> {
    base.execute("DELETE FROM comptes WHERE id = ?1", [id])?;
    Ok(())
}

/// (id, email, formule, stockage local, octets, appareils) de tous les comptes.
pub fn tous(base: &Connection) -> Result<Vec<(i64, String, String, bool, i64, i64)>> {
    let mut r = base.prepare(
        "SELECT c.id, c.email, c.formule, c.stockage_local, c.octets, (SELECT count(*) FROM appareils a WHERE a.compte = c.id)
         FROM comptes c ORDER BY c.id",
    )?;
    let lignes = r.query_map([], |l| Ok((l.get(0)?, l.get(1)?, l.get(2)?, l.get(3)?, l.get(4)?, l.get(5)?)))?;
    Ok(lignes.collect::<rusqlite::Result<_>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inscription_connexion_session() {
        let base = ouvrir(Path::new(":memory:")).unwrap();
        assert!(inscrire(&base, "pas-une-adresse", "motdepasse-long").is_err());
        assert!(inscrire(&base, "a@b.fr", "court").is_err());
        let id = inscrire(&base, " Camille@Exemple.fr ", "un mot de passe long").unwrap();
        assert!(inscrire(&base, "camille@exemple.fr", "un mot de passe long").is_err(), "pas deux fois");
        assert!(authentifier(&base, "camille@exemple.fr", "mauvais mot de passe").is_err());
        assert_eq!(authentifier(&base, "CAMILLE@exemple.fr", "un mot de passe long").unwrap(), id);
        let (appareil, jeton) = ouvrir_session(&base, id, "MacBook").unwrap();
        assert_eq!(session(&base, &jeton).unwrap(), Some((id, appareil.clone())));
        assert!(changer_stockage_local(&base, id, true).is_err(), "gratuit : pas de stockage local");
        changer_formule(&base, id, &Formule::Payante).unwrap();
        changer_stockage_local(&base, id, true).unwrap();
        assert!(!compte(&base, id).unwrap().copie_sur_le_serveur());
        fermer_session(&base, &appareil).unwrap();
        assert_eq!(session(&base, &jeton).unwrap(), None);
    }
}
