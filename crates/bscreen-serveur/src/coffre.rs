//! Le chiffrement au repos des fichiers (vidéos, voix) avec la clé du serveur.
//!
//! La clé (32 octets) vit dans un fichier à part, hors du dossier des données : une sauvegarde des
//! données seule ne se lit pas. Chaque fichier : « BSC1 », 12 octets de nonce, puis le contenu
//! chiffré AES-256-GCM, lié à son compte et à son chemin (données associées) : un fichier déplacé
//! d'un compte à un autre ne se déchiffre plus.

use std::path::Path;

use anyhow::{Context, Result, bail};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, Nonce, UnboundKey};
use ring::rand::{SecureRandom, SystemRandom};

const ENTETE: &[u8; 4] = b"BSC1";

pub struct Coffre {
    cle: LessSafeKey,
    hasard: SystemRandom,
}

impl Coffre {
    /// Lit la clé, ou la crée (droits 600) si le fichier n'existe pas encore.
    pub fn ouvrir(fichier: &Path) -> Result<Self> {
        let hasard = SystemRandom::new();
        if !fichier.exists() {
            let mut octets = [0u8; 32];
            hasard.fill(&mut octets).map_err(|_| anyhow::anyhow!("hasard indisponible"))?;
            if let Some(dossier) = fichier.parent() {
                std::fs::create_dir_all(dossier)?;
            }
            std::fs::write(fichier, octets)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                std::fs::set_permissions(fichier, std::fs::Permissions::from_mode(0o600))?;
            }
            tracing::warn!(fichier = %fichier.display(), "clé du serveur créée : à sauvegarder à part, hors des données");
        }
        let octets = std::fs::read(fichier).context("clé du serveur illisible")?;
        if octets.len() != 32 {
            bail!("clé du serveur : 32 octets attendus, {} lus", octets.len());
        }
        let cle = LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &octets).map_err(|_| anyhow::anyhow!("clé refusée"))?);
        Ok(Self { cle, hasard })
    }

    pub fn chiffrer(&self, contexte: &str, clair: &[u8]) -> Result<Vec<u8>> {
        let mut nonce = [0u8; 12];
        self.hasard.fill(&mut nonce).map_err(|_| anyhow::anyhow!("hasard indisponible"))?;
        let mut contenu = clair.to_vec();
        self.cle
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(contexte.as_bytes()), &mut contenu)
            .map_err(|_| anyhow::anyhow!("chiffrement impossible"))?;
        let mut sortie = Vec::with_capacity(4 + 12 + contenu.len());
        sortie.extend_from_slice(ENTETE);
        sortie.extend_from_slice(&nonce);
        sortie.extend_from_slice(&contenu);
        Ok(sortie)
    }

    pub fn dechiffrer(&self, contexte: &str, chiffre: &[u8]) -> Result<Vec<u8>> {
        if chiffre.len() < 16 + 16 || &chiffre[..4] != ENTETE {
            bail!("fichier chiffré mal formé");
        }
        let nonce = Nonce::try_assume_unique_for_key(&chiffre[4..16]).map_err(|_| anyhow::anyhow!("nonce"))?;
        let mut contenu = chiffre[16..].to_vec();
        let clair = self
            .cle
            .open_in_place(nonce, Aad::from(contexte.as_bytes()), &mut contenu)
            .map_err(|_| anyhow::anyhow!("déchiffrement refusé (clé, compte ou chemin différent)"))?;
        Ok(clair.to_vec())
    }
}

/// L'empreinte SHA-256 en hexadécimal.
pub fn empreinte(octets: &[u8]) -> String {
    ring::digest::digest(&ring::digest::SHA256, octets).as_ref().iter().map(|o| format!("{o:02x}")).collect()
}

/// `n` octets au hasard, en base64 sans remplissage (pour les jetons).
pub fn jeton_au_hasard(n: usize) -> String {
    use base64::Engine;
    let mut octets = vec![0u8; n];
    SystemRandom::new().fill(&mut octets).expect("hasard du système");
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(octets)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aller_retour() {
        let dossier = std::env::temp_dir().join(format!("bscreen-coffre-{}", std::process::id()));
        let coffre = Coffre::ouvrir(&dossier.join("cle")).unwrap();
        let chiffre = coffre.chiffrer("1/video/a.mp4", b"bonjour").unwrap();
        assert_eq!(coffre.dechiffrer("1/video/a.mp4", &chiffre).unwrap(), b"bonjour");
        assert!(coffre.dechiffrer("2/video/a.mp4", &chiffre).is_err(), "autre compte : refusé");
        // La même clé est relue au lancement suivant.
        let encore = Coffre::ouvrir(&dossier.join("cle")).unwrap();
        assert_eq!(encore.dechiffrer("1/video/a.mp4", &chiffre).unwrap(), b"bonjour");
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
