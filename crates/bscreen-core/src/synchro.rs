//! Ce que l'app et le serveur de l'éditeur s'échangent (28/11/2026) : le compte, et la mémoire
//! copiée sur le serveur.
//!
//! - Formule gratuite : toute la mémoire est copiée sur le serveur (sauf les moments privés, qui ne
//!   quittent jamais le Mac).
//! - Formule payante : au choix, la même copie, ou tout gardé sur le Mac seulement.
//!
//! L'app envoie des lots (les lignes de la base locale, par plage de temps déjà close), puis les
//! fichiers que le serveur n'a pas encore (vidéos, voix). Chaque ligne garde son numéro local : le
//! serveur range par (appareil, numéro), un lot renvoyé deux fois ne double rien.

use serde::{Deserialize, Serialize};

/// Taille maximale d'un fichier envoyé (un morceau de vidéo dépasse rarement 30 Mo).
pub const FICHIER_MAX: u64 = 256 * 1024 * 1024;
/// Taille maximale d'un lot (JSON).
pub const LOT_MAX: usize = 32 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Formule {
    Gratuite,
    Payante,
}

/// Ce que l'app sait du compte.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Compte {
    pub email: String,
    pub formule: Formule,
    /// Tout garder sur le Mac seulement (permis à la formule payante).
    pub stockage_local: bool,
    /// Place prise sur le serveur.
    pub octets: u64,
}

impl Compte {
    /// La mémoire de ce compte part-elle sur le serveur ?
    pub fn copie_sur_le_serveur(&self) -> bool {
        !(self.formule == Formule::Payante && self.stockage_local)
    }
}

/// Inscription ou connexion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Identifiants {
    pub email: String,
    pub mot_de_passe: String,
    /// Le nom du Mac (« MacBook Pro de Camille »), pour la liste des appareils.
    pub appareil: String,
}

/// La réponse à une inscription ou une connexion : le jeton de ce Mac (à garder dans le
/// Trousseau) et le compte.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub jeton: String,
    pub appareil: String,
    pub compte: Compte,
}

/// Une erreur rendue par le serveur, lisible telle quelle.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Erreur {
    pub erreur: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Lot {
    pub morceaux: Vec<Morceau>,
    pub images: Vec<Image>,
    pub textes: Vec<Texte>,
    pub apparitions: Vec<Apparition>,
    pub voix: Vec<Voix>,
    pub recherches: Vec<Recherche>,
}

impl Lot {
    pub fn est_vide(&self) -> bool {
        self.morceaux.is_empty()
            && self.images.is_empty()
            && self.textes.is_empty()
            && self.apparitions.is_empty()
            && self.voix.is_empty()
            && self.recherches.is_empty()
    }
}

/// Un morceau de vidéo d'un écran (le fichier part à part).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Morceau {
    pub id: i64,
    pub ecran: i64,
    /// Chemin relatif (« video/2026-11-28/ecran1-192353.mp4 »).
    pub fichier: String,
    pub debut_ms: i64,
    pub fin_ms: Option<i64>,
    pub largeur: i64,
    pub hauteur: i64,
    pub octets: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Image {
    pub id: i64,
    pub morceau: i64,
    pub quand_ms: i64,
    pub position_ms: i64,
    pub ecran: i64,
    pub app_bundle: Option<String>,
    pub app_nom: Option<String>,
    pub fenetre: Option<String>,
    pub url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Texte {
    pub id: i64,
    pub contenu: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Apparition {
    pub id: i64,
    pub texte: i64,
    pub ecran: i64,
    pub debut_ms: i64,
    pub fin_ms: i64,
    /// 0 : accessibilité, 1 : OCR.
    pub source: i64,
    pub vu: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Voix {
    pub id: i64,
    /// 0 : micro, 1 : son du Mac.
    pub source: i64,
    pub debut_ms: i64,
    pub fin_ms: i64,
    /// Chemin relatif du son (« audio/… »).
    pub fichier: String,
    pub texte: Option<String>,
    /// Le nom de la voix, s'il est connu.
    pub locuteur: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recherche {
    pub id: i64,
    pub quand_ms: i64,
    pub moteur: String,
    pub requete: String,
    pub url: Option<String>,
}

/// La réponse à un lot : les fichiers que le serveur n'a pas encore.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ReponseLot {
    pub fichiers_manquants: Vec<String>,
}

/// Un chemin de fichier acceptable : relatif, sous `video/` ou `audio/`, sans « .. ».
pub fn chemin_permis(chemin: &str) -> bool {
    (chemin.starts_with("video/") || chemin.starts_with("audio/"))
        && !chemin.contains("..")
        && !chemin.contains('\\')
        && !chemin.contains("//")
        && chemin.len() < 300
        && chemin.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '/' | '-' | '_' | '.'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chemins() {
        assert!(chemin_permis("video/2026-11-28/ecran1-192353.mp4"));
        assert!(chemin_permis("audio/2026-11-28/micro-1.aac"));
        assert!(!chemin_permis("../etc/passwd"));
        assert!(!chemin_permis("video/../../x"));
        assert!(!chemin_permis("/video/x.mp4"));
        assert!(!chemin_permis("prive/2026/1.bsp"));
        assert!(!chemin_permis("video/a b.mp4"));
    }

    #[test]
    fn copie_selon_la_formule() {
        let mut c = Compte { email: "a@b.c".into(), formule: Formule::Gratuite, stockage_local: true, octets: 0 };
        assert!(c.copie_sur_le_serveur(), "la formule gratuite copie toujours");
        c.formule = Formule::Payante;
        assert!(!c.copie_sur_le_serveur());
        c.stockage_local = false;
        assert!(c.copie_sur_le_serveur());
    }
}
