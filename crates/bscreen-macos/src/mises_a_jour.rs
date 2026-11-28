//! Mises à jour automatiques (28/11/2026) : Sparkle, le système standard des apps Mac hors App
//! Store, joint à l'app (`Contents/Frameworks/Sparkle.framework`) et chargé au lancement.
//!
//! Sparkle lit dans `Info.plist` l'adresse de la liste des versions (`SUFeedURL`, sur le serveur
//! de l'éditeur) et la clé publique de l'éditeur (`SUPublicEDKey`) : une version dont la signature
//! ne correspond pas à cette clé est refusée. Sans ces deux clés (compilation de développement),
//! rien n'est fait.

use std::sync::atomic::{AtomicPtr, Ordering};

use anyhow::{Context, Result, bail};
use objc2::msg_send;
use objc2::runtime::{AnyClass, AnyObject, Bool};
use objc2_foundation::{NSBundle, NSString};

/// Le contrôleur de Sparkle, gardé toute la vie de l'app.
static CONTROLEUR: AtomicPtr<AnyObject> = AtomicPtr::new(std::ptr::null_mut());

fn cle_info(cle: &str) -> Option<String> {
    let valeur = NSBundle::mainBundle().objectForInfoDictionaryKey(&NSString::from_str(cle))?;
    let texte = valeur.downcast_ref::<NSString>()?.to_string();
    (!texte.trim().is_empty()).then_some(texte)
}

/// Cette app sait-elle se mettre à jour (adresse et clé publique présentes) ?
pub fn disponibles() -> bool {
    cle_info("SUFeedURL").is_some() && cle_info("SUPublicEDKey").is_some()
}

/// Charge Sparkle et lance ses vérifications (une par jour) ; `auto` : installer sans demander.
/// Fil principal.
pub fn demarrer(auto: bool) -> Result<()> {
    if !disponibles() {
        tracing::info!("mises à jour : pas d'adresse ni de clé dans cette version");
        return Ok(());
    }
    let cadres = NSBundle::mainBundle()
        .privateFrameworksPath()
        .context("dossier Frameworks introuvable")?
        .to_string();
    let sparkle = NSBundle::bundleWithPath(&NSString::from_str(&format!("{cadres}/Sparkle.framework")))
        .context("Sparkle.framework absent de l'app")?;
    // SAFETY : charge le framework signé joint à l'app (même signature qu'elle).
    unsafe { sparkle.loadAndReturnError() }
        .map_err(|e| anyhow::anyhow!("Sparkle ne se charge pas : {}", e.localizedDescription()))?;
    let Some(classe) = AnyClass::get(c"SPUStandardUpdaterController") else {
        bail!("Sparkle chargé sans son contrôleur");
    };
    // SAFETY : API publique de Sparkle 2 ; le contrôleur est gardé pour toujours (jamais libéré).
    unsafe {
        let alloue: *mut AnyObject = msg_send![classe, alloc];
        let rien = std::ptr::null_mut::<AnyObject>();
        let controleur: *mut AnyObject =
            msg_send![alloue, initWithStartingUpdater: Bool::YES, updaterDelegate: rien, userDriverDelegate: rien];
        if controleur.is_null() {
            bail!("Sparkle ne démarre pas");
        }
        CONTROLEUR.store(controleur, Ordering::SeqCst);
    }
    changer_auto(auto);
    tracing::info!(auto, "mises à jour : Sparkle en service");
    Ok(())
}

fn mise_a_jour() -> Option<*mut AnyObject> {
    let controleur = CONTROLEUR.load(Ordering::SeqCst);
    if controleur.is_null() {
        return None;
    }
    // SAFETY : le contrôleur vit toute l'app ; `updater` est une propriété en lecture.
    let updater: *mut AnyObject = unsafe { msg_send![controleur, updater] };
    (!updater.is_null()).then_some(updater)
}

/// Installer les mises à jour sans demander (vrai) ou les proposer (faux). Fil principal.
pub fn changer_auto(auto: bool) {
    let Some(updater) = mise_a_jour() else { return };
    // SAFETY : propriétés publiques de SPUUpdater.
    unsafe {
        let _: () = msg_send![updater, setAutomaticallyChecksForUpdates: Bool::YES];
        let _: () = msg_send![updater, setAutomaticallyDownloadsUpdates: Bool::new(auto)];
    }
}

/// « Rechercher une mise à jour » : Sparkle montre ce qu'il trouve (ou qu'il n'y a rien). Rend faux
/// si cette version ne sait pas se mettre à jour. Fil principal.
pub fn verifier_maintenant() -> bool {
    let controleur = CONTROLEUR.load(Ordering::SeqCst);
    if controleur.is_null() {
        return false;
    }
    // SAFETY : action publique du contrôleur ; l'expéditeur peut être nul.
    unsafe {
        let _: () = msg_send![controleur, checkForUpdates: std::ptr::null_mut::<AnyObject>()];
    }
    true
}
