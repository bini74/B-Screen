//! Le compte et la copie de la mémoire sur le serveur de l'éditeur (28/11/2026).
//!
//! Connecté, tout est copié sur le serveur (sauf les moments privés) et reste aussi sur le Mac. Le
//! serveur garde 10 Go par compte gratuit, 30 Go par abonné, et efface le plus ancien au-delà.
//!
//! Le jeton de ce Mac est rangé dans le Trousseau ; l'état de la copie (jusqu'où elle est faite)
//! dans les données chiffrées (`synchro.json`). L'envoi se fait par tranches de 15 minutes, et
//! seulement pour ce qui a plus de 30 minutes : les images privées ont été retirées des vidéos
//! entre-temps. Une vidéo qui en contient encore ne part pas.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::{Context, Result, bail};
use bscreen_core::chemins;
use bscreen_core::synchro::{Compte, Erreur, Formule, Identifiants, ReponseLot, Session};
use bscreen_store::Base;
use serde::{Deserialize, Serialize};

const SERVICE: &str = "B-Screen compte";
const COMPTE_TROUSSEAU: &str = "jeton";
/// Ce qui a moins de 30 minutes attend (les moments privés sont rangés entre-temps).
const ATTENTE_MS: i64 = 30 * 60_000;
const TRANCHE_MS: i64 = 15 * 60_000;
/// Au plus ce nombre de tranches par passage (un passage toutes les 5 minutes).
const TRANCHES_PAR_PASSAGE: usize = 24;

/// L'adresse du serveur : fixée à la compilation (`BSCREEN_SERVEUR_URL`), ou `BSCREEN_SERVEUR`
/// pour les essais. Aucune : pas de compte (compilation de développement).
pub fn adresse() -> Option<String> {
    std::env::var("BSCREEN_SERVEUR")
        .ok()
        .or_else(|| option_env!("BSCREEN_SERVEUR_URL").map(str::to_string))
        .map(|a| a.trim_end_matches('/').to_string())
        .filter(|a| !a.is_empty())
}

/// Ce que l'app sait du compte et de la copie.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct EtatCompte {
    pub email: String,
    pub formule: Option<Formule>,
    /// Place prise sur le serveur, et place permise (relues après chaque passage).
    pub place: u64,
    pub quota: u64,
    /// La copie est faite jusqu'à ce moment.
    pub jusqu_ms: i64,
    pub dernier_envoi_ms: i64,
    pub octets_envoyes: u64,
    pub erreur: Option<String>,
}

impl EtatCompte {
    pub fn connecte(&self) -> bool {
        !self.email.is_empty() && jeton().is_some()
    }

    /// Connecté : tout est copié (formule gratuite comme abonnement).
    pub fn copie(&self) -> bool {
        self.connecte()
    }
}

fn fichier_etat() -> PathBuf {
    chemins::donnees().join("synchro.json")
}

pub fn etat() -> EtatCompte {
    std::fs::read(fichier_etat()).ok().and_then(|o| serde_json::from_slice(&o).ok()).unwrap_or_default()
}

fn enregistrer(e: &EtatCompte) {
    if let Err(err) = serde_json::to_vec_pretty(e).map_err(anyhow::Error::from).and_then(|o| Ok(std::fs::write(fichier_etat(), o)?)) {
        tracing::warn!(%err, "état du compte pas enregistré");
    }
}

fn jeton() -> Option<String> {
    security_framework::passwords::get_generic_password(SERVICE, COMPTE_TROUSSEAU)
        .ok()
        .and_then(|o| String::from_utf8(o).ok())
}

/// Un appel au serveur : rend (code HTTP, corps). `fichier` : un corps lu sur le disque (envoi de
/// vidéo) plutôt qu'en mémoire.
fn appeler(methode: &str, chemin: &str, corps: Option<&[u8]>, fichier: Option<&std::path::Path>, entetes: &[String]) -> Result<(u16, Vec<u8>)> {
    let base = adresse().context("pas de serveur dans cette version")?;
    let mut curl = Command::new("/usr/bin/curl");
    curl.args(["-sS", "--max-time", "600", "-X", methode, "-w", "\n%{http_code}"]);
    curl.args(["-H", "Content-Type: application/json"]);
    if let Some(j) = jeton() {
        curl.args(["-H", &format!("Authorization: Bearer {j}")]);
    }
    for e in entetes {
        curl.args(["-H", e]);
    }
    if let Some(f) = fichier {
        curl.arg("--data-binary").arg(format!("@{}", f.display()));
    } else if corps.is_some() {
        curl.args(["--data-binary", "@-"]);
    }
    curl.arg(format!("{base}{chemin}"));
    let mut fils = curl.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn().context("curl")?;
    if let (Some(c), None) = (corps, fichier) {
        fils.stdin.take().context("entrée de curl")?.write_all(c)?;
    }
    drop(fils.stdin.take());
    let sortie = fils.wait_with_output()?;
    if !sortie.status.success() {
        bail!("serveur injoignable : {}", String::from_utf8_lossy(&sortie.stderr).trim());
    }
    let texte = sortie.stdout;
    let coupe = texte.iter().rposition(|&o| o == b'\n').unwrap_or(0);
    let code: u16 = String::from_utf8_lossy(&texte[coupe..]).trim().parse().unwrap_or(0);
    Ok((code, texte[..coupe].to_vec()))
}

fn lire<T: for<'a> Deserialize<'a>>((code, corps): (u16, Vec<u8>)) -> Result<T> {
    if (200..300).contains(&code) {
        return serde_json::from_slice(&corps).context("réponse du serveur illisible");
    }
    let message = serde_json::from_slice::<Erreur>(&corps).map(|e| e.erreur).unwrap_or_else(|_| format!("erreur {code}"));
    bail!(message)
}

fn nom_du_mac() -> String {
    Command::new("/usr/sbin/scutil")
        .args(["--get", "ComputerName"])
        .output()
        .ok()
        .map(|s| String::from_utf8_lossy(&s.stdout).trim().to_string())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| "Mac".to_string())
}

fn ouvrir_session(chemin: &str, email: &str, mot_de_passe: &str) -> Result<Compte> {
    let id = Identifiants { email: email.trim().to_string(), mot_de_passe: mot_de_passe.to_string(), appareil: nom_du_mac() };
    let session: Session = lire(appeler("POST", chemin, Some(&serde_json::to_vec(&id)?), None, &[])?)?;
    security_framework::passwords::set_generic_password(SERVICE, COMPTE_TROUSSEAU, session.jeton.as_bytes())
        .context("jeton pas rangé dans le Trousseau")?;
    let mut e = etat();
    // Un autre compte : la copie repart du début pour lui.
    if e.email != session.compte.email {
        e = EtatCompte::default();
    }
    e.email = session.compte.email.clone();
    e.formule = Some(session.compte.formule.clone());
    e.place = session.compte.octets;
    e.quota = session.compte.quota;
    e.erreur = None;
    enregistrer(&e);
    tracing::info!(appareil = session.appareil, "compte connecté");
    Ok(session.compte)
}

pub fn inscrire(email: &str, mot_de_passe: &str) -> Result<Compte> {
    ouvrir_session("/api/compte/inscription", email, mot_de_passe)
}

pub fn connecter(email: &str, mot_de_passe: &str) -> Result<Compte> {
    ouvrir_session("/api/compte/connexion", email, mot_de_passe)
}

pub fn deconnecter() -> Result<()> {
    let _ = appeler("POST", "/api/compte/deconnexion", Some(b""), None, &[]);
    let _ = security_framework::passwords::delete_generic_password(SERVICE, COMPTE_TROUSSEAU);
    let mut e = etat();
    e.formule = None;
    e.email.clear();
    enregistrer(&e);
    tracing::info!("compte déconnecté");
    Ok(())
}

/// Relit le compte sur le serveur (formule, choix du stockage).
pub fn rafraichir() -> Result<Compte> {
    let compte: Compte = lire(appeler("GET", "/api/compte", None, None, &[])?)?;
    let mut e = etat();
    e.formule = Some(compte.formule.clone());
    e.place = compte.octets;
    e.quota = compte.quota;
    enregistrer(&e);
    Ok(compte)
}

/// La copie reprend à partir de ce moment (essais, ou pour ne pas tout renvoyer).
pub fn partir_de(quand_ms: i64) {
    let mut e = etat();
    e.jusqu_ms = quand_ms;
    enregistrer(&e);
}

/// Ce qu'un passage a envoyé.
#[derive(Debug, Default)]
pub struct Bilan {
    pub tranches: usize,
    pub lignes: usize,
    pub fichiers: usize,
    pub octets: u64,
}

/// Au plus ce nombre de vidéos et de voix par passage (un passage toutes les 5 minutes).
const FICHIERS_PAR_PASSAGE: usize = 300;

/// Un passage : les lignes en retard (par tranches de 15 min, 24 au plus), puis les vidéos et les
/// voix pas encore envoyées (les plus récentes d'abord, 300 au plus). Rien n'est oublié : une
/// vidéo qui attendait le retrait de ses images privées, ou une voix transcrite tard, part au
/// passage suivant.
pub fn envoyer(jusqu_au_plus: Option<i64>) -> Result<Bilan> {
    let mut e = etat();
    if !e.copie() {
        bail!("pas connecté : rien n'est copié");
    }
    let donnees = chemins::donnees();
    let base = Base::ouvrir(&donnees.join("index.sqlite"))?;
    let maintenant = chrono::Local::now().timestamp_millis();
    let fin_max = jusqu_au_plus.unwrap_or(maintenant - ATTENTE_MS).min(maintenant - ATTENTE_MS);
    if e.jusqu_ms == 0 {
        e.jusqu_ms = base.premier_moment_ms()?.unwrap_or(maintenant) - 1;
    }
    let mut bilan = Bilan::default();
    // 1. Les lignes (images, textes, voix, recherches), dans l'ordre du temps.
    while e.jusqu_ms < fin_max && bilan.tranches < TRANCHES_PAR_PASSAGE {
        let fin = (e.jusqu_ms + TRANCHE_MS).min(fin_max);
        let lot = base.lot_pour_le_serveur(e.jusqu_ms, fin)?;
        if !lot.est_vide() {
            let _: ReponseLot = lire(appeler("POST", "/api/synchro/lot", Some(&serde_json::to_vec(&lot)?), None, &[])?)?;
            bilan.lignes += lot.images.len() + lot.apparitions.len() + lot.voix.len() + lot.recherches.len();
        }
        e.jusqu_ms = fin;
        e.dernier_envoi_ms = maintenant;
        bilan.tranches += 1;
        enregistrer(&e);
    }
    // 2. Les fichiers, chacun noté quand il est parti.
    let fichiers_max = std::env::var("BSCREEN_FICHIERS_MAX").ok().and_then(|n| n.parse().ok()).unwrap_or(FICHIERS_PAR_PASSAGE);
    while bilan.fichiers < fichiers_max {
        let lot = base.fichiers_a_envoyer(fin_max, 20.min(fichiers_max.saturating_sub(bilan.fichiers)).max(1))?;
        if lot.est_vide() {
            break;
        }
        let reponse: ReponseLot = lire(appeler("POST", "/api/synchro/lot", Some(&serde_json::to_vec(&lot)?), None, &[])?)?;
        let chemins: Vec<String> = lot.morceaux.iter().map(|m| m.fichier.clone()).chain(lot.voix.iter().map(|v| v.fichier.clone())).collect();
        for chemin in chemins {
            if !reponse.fichiers_manquants.contains(&chemin) {
                // Déjà sur le serveur.
                base.noter_envoye(&chemin, 1)?;
                continue;
            }
            let local = donnees.join(&chemin);
            // Absent du Mac (parti sur l'archive du homelab, effacé) : noté, pour ne pas boucler.
            let Ok(octets) = std::fs::read(&local) else {
                base.noter_envoye(&chemin, 2)?;
                continue;
            };
            let empreinte = empreinte(&octets);
            let taille = octets.len() as u64;
            drop(octets);
            let reponse = appeler(
                "PUT",
                &format!("/api/synchro/fichier?chemin={chemin}"),
                None,
                Some(&local),
                &[format!("X-Empreinte: {empreinte}"), "Content-Type: application/octet-stream".into()],
            )?;
            let _: () = lire(reponse)?;
            base.noter_envoye(&chemin, 1)?;
            bilan.fichiers += 1;
            bilan.octets += taille;
        }
    }
    e.octets_envoyes += bilan.octets;
    e.erreur = None;
    enregistrer(&e);
    Ok(bilan)
}

/// Combien de vidéos et de voix attendent encore d'être envoyées.
pub fn en_attente() -> u64 {
    Base::ouvrir(&chemins::donnees().join("index.sqlite"))
        .and_then(|b| b.fichiers_en_attente())
        .map(|n| n.max(0) as u64)
        .unwrap_or(0)
}

fn empreinte(octets: &[u8]) -> String {
    use sha2_ring::Empreinte;
    octets.empreinte()
}

/// SHA-256 par CommonCrypto (sans dépendance de plus).
mod sha2_ring {
    pub trait Empreinte {
        fn empreinte(&self) -> String;
    }
    impl Empreinte for [u8] {
        fn empreinte(&self) -> String {
            unsafe extern "C" {
                fn CC_SHA256(data: *const u8, len: u32, md: *mut u8) -> *mut u8;
            }
            let mut sortie = [0u8; 32];
            // SAFETY : CommonCrypto (libSystem), tampon de 32 octets ; les fichiers font moins de 4 Go.
            unsafe { CC_SHA256(self.as_ptr(), self.len() as u32, sortie.as_mut_ptr()) };
            sortie.iter().map(|o| format!("{o:02x}")).collect()
        }
    }
}

/// La copie en fond : un passage toutes les 5 minutes, si un compte est connecté et copie.
pub fn demarrer() {
    if adresse().is_none() {
        return;
    }
    let _ = std::thread::Builder::new().name("bscreen-synchro".into()).spawn(|| {
        loop {
            std::thread::sleep(std::time::Duration::from_secs(300));
            if !etat().copie() {
                continue;
            }
            match envoyer(None) {
                Ok(b) => {
                    if b.tranches > 0 || b.fichiers > 0 {
                        tracing::info!(tranches = b.tranches, lignes = b.lignes, fichiers = b.fichiers, mo = b.octets / 1_048_576, "copie sur le serveur");
                    }
                    // La formule et la place peuvent changer côté serveur (abonnement, rotation).
                    if let Err(err) = rafraichir() {
                        tracing::warn!(%err, "compte pas relu");
                    }
                }
                Err(err) => {
                    tracing::warn!(%err, "copie sur le serveur");
                    let mut e = etat();
                    e.erreur = Some(err.to_string());
                    enregistrer(&e);
                }
            }
        }
    });
}

#[cfg(test)]
mod tests {
    #[test]
    fn empreinte_sha256() {
        assert_eq!(super::empreinte(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
    }
}
