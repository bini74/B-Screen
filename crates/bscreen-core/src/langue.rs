//! La langue de l'interface (français ou anglais) et le prénom de la personne.
//!
//! Les textes sont écrits dans le code, les deux langues côte à côte : `t!("Réglages", "Settings")`,
//! `tf!("{n} endroits", "{n} places")`. Rien à tenir à jour ailleurs, aucune clé oubliée.
//! Le journal technique reste en français (il sert à l'éditeur pour les rapports de bug).

use std::sync::RwLock;
use std::sync::atomic::{AtomicBool, Ordering};

static ANGLAIS: AtomicBool = AtomicBool::new(false);
static PRENOM: RwLock<String> = RwLock::new(String::new());

/// L'interface est-elle en anglais ?
pub fn anglais() -> bool {
    ANGLAIS.load(Ordering::Relaxed)
}

/// Fixe la langue : `reglage` vaut « fr », « en », ou vide (alors `systeme`, la langue préférée du
/// Mac : « fr-FR », « en-US »…). Tout ce qui n'est pas du français passe en anglais.
pub fn fixer(reglage: &str, systeme: &str) {
    let code = if reglage.is_empty() { systeme } else { reglage };
    ANGLAIS.store(!code.to_ascii_lowercase().starts_with("fr"), Ordering::Relaxed);
}

/// Le prénom de la personne (réglage, sinon le compte macOS), pour les consignes d'Ask et des
/// résumés : « Camille ». Vide : « l'utilisateur » / « the user ».
pub fn prenom() -> String {
    let p = PRENOM.read().unwrap_or_else(|e| e.into_inner()).clone();
    if p.trim().is_empty() {
        crate::t!("l'utilisateur", "the user").to_string()
    } else {
        p
    }
}

pub fn fixer_prenom(prenom: &str) {
    *PRENOM.write().unwrap_or_else(|e| e.into_inner()) = prenom.trim().to_string();
}

/// Le premier mot d'un nom complet (« Camille Martin » → « Camille »).
pub fn premier_mot(nom_complet: &str) -> String {
    nom_complet.split_whitespace().next().unwrap_or_default().to_string()
}

/// Un texte dans la langue de l'interface : `t!("français", "english")`.
#[macro_export]
macro_rules! t {
    ($fr:expr, $en:expr $(,)?) => {
        if $crate::langue::anglais() { $en } else { $fr }
    };
}

/// Un texte formaté dans la langue de l'interface : `tf!("{n} endroits", "{n} places")`.
#[macro_export]
macro_rules! tf {
    ($fr:literal, $en:literal $(, $($arg:tt)*)?) => {
        if $crate::langue::anglais() { format!($en $(, $($arg)*)?) } else { format!($fr $(, $($arg)*)?) }
    };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn langue_et_prenom() {
        fixer("", "fr-FR");
        assert!(!anglais());
        assert_eq!(t!("Réglages", "Settings"), "Réglages");
        fixer("en", "fr-FR");
        assert!(anglais());
        let n = 3;
        assert_eq!(tf!("{n} endroits", "{n} places"), "3 places");
        fixer("", "de-DE");
        assert!(anglais(), "une autre langue que le français : l'anglais");
        fixer("", "fr");
        fixer_prenom("");
        assert_eq!(prenom(), "l'utilisateur");
        fixer_prenom("Camille ");
        assert_eq!(prenom(), "Camille");
        assert_eq!(premier_mot("Camille Martin"), "Camille");
    }
}
