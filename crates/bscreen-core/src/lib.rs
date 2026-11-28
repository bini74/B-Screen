//! Cœur portable de B-Screen.
//!
//! Rien ici ne dépend de macOS : ce sont les types et les règles communes
//! (format des moments, réglages, emplacement des données).

pub mod chemins;
pub mod image;
pub mod index_compact;
pub mod langue;
pub mod masquage;
pub mod reglages;
pub mod reponse;
pub mod synchro;
pub mod texte_lu;
pub mod vocabulaire;
pub mod voix_familieres;

/// Nom affiché de l'application.
pub const NOM: &str = "B-Screen";

/// Identifiant du paquet macOS (le même que dans `Info.plist`).
pub const IDENTIFIANT: &str = "com.julienbonzi.bscreen";

/// Version de l'application.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// Version bêta (`BSCREEN_BETA=1` à la compilation) : tout est enregistré et copié sur le serveur,
/// navigation privée, apps et sites exclus compris. Restent à part : la pause, les secrets masqués,
/// B-Screen lui-même et les gestionnaires de mots de passe. L'app et le contrat le disent.
pub const BETA: bool = match option_env!("BSCREEN_BETA") {
    Some(v) => v.len() == 1 && v.as_bytes()[0] == b'1',
    None => false,
};

#[cfg(test)]
mod essais_beta {
    /// `BETA` suit bien la variable de compilation (lancer aussi avec `BSCREEN_BETA=1`).
    #[test]
    fn beta_suit_la_compilation() {
        assert_eq!(super::BETA, std::env::var("BSCREEN_BETA").as_deref() == Ok("1"));
    }
}
