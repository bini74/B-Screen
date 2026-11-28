//! Rapports de plantage et de bug (28/11/2026).
//!
//! - Un plantage (panique Rust) est noté tout de suite dans `~/Library/Logs/B-Screen/plantages/` :
//!   le message, l'endroit, la pile d'appels. Les plantages natifs, eux, sont écrits par macOS dans
//!   `~/Library/Logs/DiagnosticReports/` (fichiers `.ips`).
//! - Au lancement suivant, B-Screen propose d'envoyer le rapport (ou l'envoie seul, au choix).
//! - « Signaler un problème » (réglages) prépare un rapport autour d'une heure choisie.
//!
//! Un rapport contient le journal technique de B-Screen autour de l'heure (ce que l'app a fait, ses
//! erreurs, ses temps), la version, le Mac, et les réglages sans adresse ni compte. Jamais d'image,
//! de texte lu à l'écran ni de voix. Il est écrit dans `~/Library/Logs/B-Screen/rapports/`, lisible
//! avant l'envoi. L'adresse du serveur de réception vient de la compilation
//! (`BSCREEN_RAPPORTS_URL`) : sans elle, le rapport reste sur le Mac.

use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::SystemTime;

use anyhow::{Context, Result, bail};
use bscreen_core::chemins;
use chrono::{DateTime, Local, TimeZone};

/// Le serveur qui reçoit les rapports, fixé à la compilation (vide : pas d'envoi).
pub const ADRESSE: &str = match option_env!("BSCREEN_RAPPORTS_URL") {
    Some(a) => a,
    None => "",
};

/// Le journal autour de l'heure : 30 min avant, 5 min après.
const AVANT_MS: i64 = 30 * 60_000;
const APRES_MS: i64 = 5 * 60_000;
/// Au plus ce nombre de lignes de journal dans un rapport.
const LIGNES_MAX: usize = 4_000;

fn dossier_plantages() -> PathBuf {
    chemins::journaux().join("plantages")
}

pub fn dossier_rapports() -> PathBuf {
    chemins::journaux().join("rapports")
}

/// Note chaque panique (même sur un fil secondaire) avant le comportement habituel.
pub fn installer_crochet() {
    let precedent = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let pile = std::backtrace::Backtrace::force_capture();
        let fil = std::thread::current();
        let texte = format!(
            "B-Screen {} — panique le {}\nfil : {}\n{}\n\n{}\n",
            bscreen_core::VERSION,
            Local::now().format("%Y-%m-%d %H:%M:%S%.3f %z"),
            fil.name().unwrap_or("?"),
            info,
            pile
        );
        let dossier = dossier_plantages();
        let _ = std::fs::create_dir_all(&dossier);
        let _ = std::fs::write(dossier.join(format!("panique-{}.txt", Local::now().format("%Y%m%d-%H%M%S"))), texte);
        precedent(info);
    }));
}

/// Un plantage pas encore traité : quand, et son détail (panique ou rapport de macOS).
#[derive(Debug, Clone)]
pub struct Plantage {
    pub quand_ms: i64,
    pub fichier: PathBuf,
}

/// Les plantages depuis le dernier passage (paniques notées, rapports `.ips` de macOS), du plus
/// ancien au plus récent ; chacun n'est rendu qu'une fois.
pub fn plantages_en_attente() -> Vec<Plantage> {
    let marque = dossier_plantages().join(".vus");
    let Ok(depuis) = std::fs::metadata(&marque).and_then(|m| m.modified()) else {
        // Toute première fois : les plantages d'avant les rapports ne sont pas remontés.
        let _ = std::fs::create_dir_all(dossier_plantages());
        let _ = std::fs::write(&marque, b"");
        return Vec::new();
    };
    let mut trouves = Vec::new();
    let dossiers = [
        dossier_plantages(),
        dirs_maison().join("Library/Logs/DiagnosticReports"),
    ];
    for dossier in dossiers {
        let Ok(entrees) = std::fs::read_dir(&dossier) else { continue };
        for e in entrees.flatten() {
            let nom = e.file_name().to_string_lossy().to_lowercase();
            let a_nous = nom.starts_with("panique-") || (nom.starts_with("bscreen") && nom.ends_with(".ips"));
            let Ok(quand) = e.metadata().and_then(|m| m.modified()) else { continue };
            if a_nous && quand > depuis {
                let ms = quand.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis() as i64);
                trouves.push(Plantage { quand_ms: ms, fichier: e.path() });
            }
        }
    }
    let _ = std::fs::create_dir_all(dossier_plantages());
    let _ = std::fs::write(&marque, b"");
    trouves.sort_by_key(|p| p.quand_ms);
    trouves
}

fn dirs_maison() -> PathBuf {
    std::env::var_os("HOME").map(PathBuf::from).unwrap_or_default()
}

/// Un rapport prêt : son fichier (lisible avant l'envoi) et son texte.
#[derive(Debug, Clone)]
pub struct Rapport {
    pub fichier: PathBuf,
    pub texte: String,
}

/// Prépare un rapport autour de `autour_ms` : `raison` (« plantage », « signalé »), la description
/// de la personne, et les fichiers joints (panique, rapport de macOS).
pub fn preparer(autour_ms: i64, raison: &str, description: &str, joints: &[PathBuf]) -> Result<Rapport> {
    let quand = Local.timestamp_millis_opt(autour_ms).single().unwrap_or_else(Local::now);
    let mut texte = String::new();
    texte.push_str(&format!("# Rapport B-Screen — {raison}\n\n"));
    texte.push_str(&format!("autour de    {}\n", quand.format("%Y-%m-%d %H:%M:%S %z")));
    texte.push_str(&format!("préparé le   {}\n", Local::now().format("%Y-%m-%d %H:%M:%S %z")));
    texte.push_str(&format!("installation {}\n", identifiant_installation()));
    texte.push_str(&format!("B-Screen     {}\n", bscreen_core::VERSION));
    texte.push_str(&format!("macOS        {}\n", commande("/usr/bin/sw_vers", &["-productVersion"])));
    texte.push_str(&format!("Mac          {}\n", commande("/usr/sbin/sysctl", &["-n", "hw.model"])));
    texte.push_str(&format!("puce         {}\n", commande("/usr/sbin/sysctl", &["-n", "machdep.cpu.brand_string"])));
    let memoire: u64 = commande("/usr/sbin/sysctl", &["-n", "hw.memsize"]).parse().unwrap_or(0);
    texte.push_str(&format!("mémoire      {} Go\n", memoire / 1_073_741_824));
    texte.push_str(&format!("langue       {}\n", if bscreen_core::langue::anglais() { "en" } else { "fr" }));
    if !description.trim().is_empty() {
        texte.push_str(&format!("\n## Ce que la personne décrit\n\n{}\n", description.trim()));
    }
    texte.push_str("\n## Réglages (sans adresse ni compte)\n\n");
    texte.push_str(&reglages_sans_secret());
    for joint in joints {
        let contenu = std::fs::read_to_string(joint).unwrap_or_default();
        texte.push_str(&format!(
            "\n## {}\n\n{}\n",
            joint.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default(),
            nettoyer(&contenu)
        ));
    }
    texte.push_str(&format!(
        "\n## Journal de {} à {}\n\n",
        Local.timestamp_millis_opt(autour_ms - AVANT_MS).single().map(|d| d.format("%H:%M").to_string()).unwrap_or_default(),
        Local.timestamp_millis_opt(autour_ms + APRES_MS).single().map(|d| d.format("%H:%M").to_string()).unwrap_or_default(),
    ));
    texte.push_str(&nettoyer(&journal_autour(&chemins::journaux().join("bscreen.log"), autour_ms)?));
    let dossier = dossier_rapports();
    std::fs::create_dir_all(&dossier)?;
    let fichier = dossier.join(format!("rapport-{}.txt", Local::now().format("%Y%m%d-%H%M%S")));
    std::fs::write(&fichier, &texte)?;
    tracing::info!(fichier = %fichier.display(), octets = texte.len(), raison, "rapport préparé");
    Ok(Rapport { fichier, texte })
}

/// Les lignes du journal entre 30 min avant et 5 min après (les lignes commencent par l'heure UTC).
fn journal_autour(journal: &Path, autour_ms: i64) -> Result<String> {
    let fichier = std::fs::File::open(journal).context("journal introuvable")?;
    let (debut, fin) = (autour_ms - AVANT_MS, autour_ms + APRES_MS);
    let mut lignes: std::collections::VecDeque<String> = std::collections::VecDeque::new();
    let mut dedans = false;
    for ligne in std::io::BufReader::new(fichier).lines().map_while(Result::ok) {
        // Une ligne sans heure (suite d'un message) suit la précédente.
        if let Some(ms) = heure_de(&ligne) {
            dedans = ms >= debut && ms <= fin;
            if ms > fin {
                break;
            }
        }
        if dedans {
            lignes.push_back(ligne);
            if lignes.len() > LIGNES_MAX {
                lignes.pop_front();
            }
        }
    }
    if lignes.is_empty() {
        return Ok("(rien dans le journal à cette heure-là)\n".to_string());
    }
    Ok(lignes.into_iter().collect::<Vec<_>>().join("\n") + "\n")
}

fn heure_de(ligne: &str) -> Option<i64> {
    let debut = ligne.get(..27)?;
    DateTime::parse_from_rfc3339(debut).ok().map(|d| d.timestamp_millis())
}

/// Le dossier personnel devient « ~ », le nom du compte « <compte> ».
fn nettoyer(texte: &str) -> String {
    let maison = dirs_maison().to_string_lossy().to_string();
    let compte = std::env::var("USER").unwrap_or_default();
    let mut propre = if maison.len() > 1 { texte.replace(&maison, "~") } else { texte.to_string() };
    if compte.len() > 2 {
        propre = propre.replace(&compte, "<compte>");
    }
    propre
}

/// Les réglages utiles pour comprendre un bug, sans adresse de serveur, compte, site ni mot.
fn reglages_sans_secret() -> String {
    let r = bscreen_core::reglages::Reglages::charger();
    let mut v = serde_json::to_value(&r).unwrap_or_default();
    if let Some(o) = v.as_object_mut() {
        for cle in [
            "archive_proxy",
            "archive_hote",
            "page_web_nom",
            "page_web_proxy",
            "page_web_comptes",
            "vocabulaire",
            "sites_exclus",
            "sites_caches",
            "apps_exclues",
            "prenom",
        ] {
            if let Some(valeur) = o.get_mut(cle) {
                let n = valeur.as_array().map(Vec::len);
                *valeur = match n {
                    Some(n) => serde_json::json!(format!("({n})")),
                    None if valeur.as_str().is_some_and(|s| !s.is_empty()) => serde_json::json!("(réglé)"),
                    None => valeur.clone(),
                };
            }
        }
    }
    serde_json::to_string_pretty(&v).unwrap_or_default() + "\n"
}

/// Un numéro tiré au hasard une fois par installation : relie les rapports d'un même Mac sans dire
/// qui c'est.
pub fn identifiant_installation() -> String {
    let fichier = chemins::support().join(".installation");
    if let Ok(id) = std::fs::read_to_string(&fichier)
        && id.trim().len() >= 16
    {
        return id.trim().to_string();
    }
    let mut octets = [0u8; 12];
    let _ = security_framework::random::SecRandom::default().copy_bytes(&mut octets);
    let id: String = octets.iter().map(|o| format!("{o:02x}")).collect();
    let _ = std::fs::create_dir_all(chemins::support());
    let _ = std::fs::write(&fichier, &id);
    id
}

fn commande(programme: &str, arguments: &[&str]) -> String {
    Command::new(programme)
        .args(arguments)
        .output()
        .ok()
        .map(|s| String::from_utf8_lossy(&s.stdout).trim().to_string())
        .unwrap_or_default()
}

/// Envoie le rapport au serveur de l'éditeur (`ADRESSE`). Bloque : hors du fil principal.
pub fn envoyer(rapport: &Rapport) -> Result<()> {
    if ADRESSE.is_empty() {
        bail!("pas de serveur de rapports dans cette version : le rapport reste sur le Mac");
    }
    let mut curl = Command::new("/usr/bin/curl")
        .args(["-sS", "--fail", "--max-time", "60", "-X", "POST"])
        .args(["-H", "Content-Type: text/plain; charset=utf-8"])
        .args(["-H", &format!("X-BScreen-Installation: {}", identifiant_installation())])
        .args(["-H", &format!("X-BScreen-Version: {}", bscreen_core::VERSION)])
        .args(["--data-binary", "@-"])
        .arg(ADRESSE)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .context("curl")?;
    curl.stdin.take().context("entrée de curl")?.write_all(rapport.texte.as_bytes())?;
    let sortie = curl.wait_with_output()?;
    if !sortie.status.success() {
        bail!("envoi refusé : {}", String::from_utf8_lossy(&sortie.stderr).trim());
    }
    let envoye = rapport.fichier.with_extension("envoye.txt");
    let _ = std::fs::rename(&rapport.fichier, envoye);
    tracing::info!("rapport envoyé");
    Ok(())
}

/// Au lancement : s'il y a eu un plantage, prépare son rapport, puis l'envoie (réglage « envoyer
/// sans demander ») ou demande. Fil principal (la question est une fenêtre de macOS).
pub fn verifier_au_lancement(sans_demander: bool) {
    let plantages = plantages_en_attente();
    let Some(dernier) = plantages.last().cloned() else { return };
    tracing::warn!(n = plantages.len(), "plantage depuis le dernier lancement");
    let joints: Vec<PathBuf> = plantages.iter().map(|p| p.fichier.clone()).collect();
    let rapport = match preparer(dernier.quand_ms, "plantage", "", &joints) {
        Ok(r) => r,
        Err(e) => {
            tracing::warn!(%e, "rapport de plantage pas préparé");
            return;
        }
    };
    if sans_demander {
        envoyer_en_fond(rapport);
        return;
    }
    match demander_envoi() {
        Choix::Envoyer => envoyer_en_fond(rapport),
        Choix::Voir => {
            let _ = Command::new("/usr/bin/open").arg("-R").arg(&rapport.fichier).status();
        }
        Choix::Non => tracing::info!("rapport de plantage gardé sur le Mac, pas envoyé"),
    }
}

pub fn envoyer_en_fond(rapport: Rapport) {
    let _ = std::thread::Builder::new().name("bscreen-rapport".into()).spawn(move || {
        if let Err(e) = envoyer(&rapport) {
            tracing::warn!(%e, "rapport pas envoyé");
        }
    });
}

enum Choix {
    Envoyer,
    Voir,
    Non,
}

fn demander_envoi() -> Choix {
    use bscreen_core::t;
    use objc2_app_kit::{NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSApplication};
    use objc2_foundation::NSString;
    let Some(mtm) = objc2::MainThreadMarker::new() else { return Choix::Non };
    let alerte = NSAlert::new(mtm);
    alerte.setMessageText(&NSString::from_str(t!(
        "B-Screen s'est arrêté de façon inattendue",
        "B-Screen quit unexpectedly"
    )));
    alerte.setInformativeText(&NSString::from_str(t!(
        "Un rapport est prêt : le journal technique de B-Screen autour du plantage, la version et le modèle du Mac. \
         Jamais ton écran, ce qui y était écrit, ni tes voix. L'envoyer aide à corriger le problème.",
        "A report is ready: B-Screen's technical log around the crash, the version and the Mac model. \
         Never your screen, what was written on it, or your voices. Sending it helps fix the problem."
    )));
    alerte.addButtonWithTitle(&NSString::from_str(t!("Envoyer", "Send")));
    alerte.addButtonWithTitle(&NSString::from_str(t!("Voir le rapport", "Show report")));
    alerte.addButtonWithTitle(&NSString::from_str(t!("Ne pas envoyer", "Don't send")));
    NSApplication::sharedApplication(mtm).activate();
    let reponse = alerte.runModal();
    if reponse == NSAlertFirstButtonReturn {
        Choix::Envoyer
    } else if reponse == NSAlertSecondButtonReturn {
        Choix::Voir
    } else {
        Choix::Non
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn journal_autour_d_une_heure() {
        let dossier = std::env::temp_dir().join(format!("bscreen-rapport-{}", std::process::id()));
        std::fs::create_dir_all(&dossier).unwrap();
        let journal = dossier.join("bscreen.log");
        std::fs::write(
            &journal,
            "2026-11-28T10:00:00.000000Z  INFO trop tôt\n\
             2026-11-28T11:40:00.000000Z  INFO dedans\n\
             suite du message\n\
             2026-11-28T12:00:00.000000Z  WARN au moment\n\
             2026-11-28T12:30:00.000000Z  INFO trop tard\n",
        )
        .unwrap();
        let midi = DateTime::parse_from_rfc3339("2026-11-28T12:00:00Z").unwrap().timestamp_millis();
        let extrait = journal_autour(&journal, midi).unwrap();
        assert_eq!(extrait, "2026-11-28T11:40:00.000000Z  INFO dedans\nsuite du message\n2026-11-28T12:00:00.000000Z  WARN au moment\n");
        std::fs::remove_dir_all(&dossier).unwrap();
    }
}
