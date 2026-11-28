//! `bscreen-serveur` : le service, et les commandes d'administration de l'éditeur.
//!
//!   bscreen-serveur servir                      le service HTTP (derrière le proxy HTTPS)
//!   bscreen-serveur admin comptes               les comptes (adresse, formule, place, appareils)
//!   bscreen-serveur admin formule EMAIL payante|gratuite
//!   bscreen-serveur admin lire EMAIL --motif "…" --vers DOSSIER
//!                                               copie en clair d'une mémoire (maintenance,
//!                                               réquisition) : le motif est écrit au journal
//!   bscreen-serveur admin supprimer EMAIL --motif "…"
//!   bscreen-serveur admin verifier-journal      la chaîne du journal des accès est-elle intacte ?
//!
//! Réglages (variables d'environnement) : BSCREEN_DONNEES (/srv/bscreen), BSCREEN_CLE
//! (/etc/bscreen/cle, hors des données), BSCREEN_ECOUTE (127.0.0.1:47400).

use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use bscreen_core::synchro::Formule;
use bscreen_serveur::{Etat, comptes, journal, memoire, routeur};

fn reglage(nom: &str, defaut: &str) -> String {
    std::env::var(nom).unwrap_or_else(|_| defaut.to_string())
}

fn option(arguments: &[String], nom: &str) -> Option<String> {
    arguments.iter().position(|a| a == nom).and_then(|i| arguments.get(i + 1)).cloned()
}

fn qui() -> String {
    format!("admin:{}", std::env::var("SUDO_USER").or_else(|_| std::env::var("USER")).unwrap_or_else(|_| "?".into()))
}

#[tokio::main]
async fn main() -> Result<()> {
    tracing_subscriber::fmt().with_target(false).init();
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let donnees = PathBuf::from(reglage("BSCREEN_DONNEES", "/srv/bscreen"));
    let cle = PathBuf::from(reglage("BSCREEN_CLE", "/etc/bscreen/cle"));
    match arguments.first().map(String::as_str) {
        Some("servir") => {
            let etat = Etat::ouvrir(donnees, &cle)?;
            let adresse = reglage("BSCREEN_ECOUTE", "127.0.0.1:47400");
            let ecoute = tokio::net::TcpListener::bind(&adresse).await.with_context(|| format!("écoute sur {adresse}"))?;
            tracing::info!(adresse, "serveur B-Screen prêt");
            axum::serve(ecoute, routeur(etat))
                .with_graceful_shutdown(async {
                    let _ = tokio::signal::ctrl_c().await;
                })
                .await?;
            Ok(())
        }
        Some("admin") => admin(&arguments[1..], donnees, &cle),
        _ => {
            println!("{}", include_str!("main.rs").lines().skip(1).take(12).map(|l| l.trim_start_matches("//!")).collect::<Vec<_>>().join("\n"));
            Ok(())
        }
    }
}

fn admin(arguments: &[String], donnees: PathBuf, cle: &std::path::Path) -> Result<()> {
    let etat = Etat::ouvrir(donnees.clone(), cle)?;
    let base = comptes::ouvrir(&donnees.join("comptes.sqlite"))?;
    match arguments.first().map(String::as_str) {
        Some("comptes") => {
            for (id, email, formule, local, octets, appareils) in comptes::tous(&base)? {
                println!(
                    "{id:>5}  {email:<40} {formule:<9} {:<14} {:>8} Mo  {appareils} appareil(s)",
                    if local { "garde sur Mac" } else { "copie serveur" },
                    octets / 1_048_576
                );
            }
            Ok(())
        }
        Some("formule") => {
            let email = arguments.get(1).context("adresse manquante")?;
            let formule = match arguments.get(2).map(String::as_str) {
                Some("payante") => Formule::Payante,
                Some("gratuite") => Formule::Gratuite,
                _ => bail!("payante ou gratuite"),
            };
            let id = comptes::id_par_email(&base, email)?;
            comptes::changer_formule(&base, id, &formule)?;
            etat.journal.noter(&qui(), "formule", Some(id), &format!("{formule:?}"), None)?;
            println!("{email} : formule {formule:?}");
            Ok(())
        }
        Some("lire") => {
            let email = arguments.get(1).context("adresse manquante")?;
            let motif = option(arguments, "--motif").filter(|m| m.trim().len() >= 5).context("--motif obligatoire (5 caractères au moins)")?;
            let vers = PathBuf::from(option(arguments, "--vers").context("--vers DOSSIER")?);
            let id = comptes::id_par_email(&base, email)?;
            // Le journal d'abord : pas de lecture sans trace.
            etat.journal.noter(&qui(), "lecture", Some(id), &format!("copie en clair vers {}", vers.display()), Some(&motif))?;
            std::fs::create_dir_all(&vers)?;
            let memoire_base = memoire::ouvrir(&donnees, id)?;
            memoire_base.execute("VACUUM INTO ?1", [vers.join("memoire.sqlite").to_string_lossy()])?;
            let mut n = 0;
            for (appareil, chemin) in memoire::fichiers(&memoire_base)? {
                let cible = vers.join(&appareil).join(&chemin);
                if let Some(p) = cible.parent() {
                    std::fs::create_dir_all(p)?;
                }
                std::fs::write(&cible, memoire::lire_fichier(&donnees, &etat.coffre, id, &appareil, &chemin)?)?;
                n += 1;
            }
            println!("{email} : base + {n} fichier(s) copiés en clair dans {} (motif écrit au journal)", vers.display());
            Ok(())
        }
        Some("supprimer") => {
            let email = arguments.get(1).context("adresse manquante")?;
            let motif = option(arguments, "--motif").filter(|m| m.trim().len() >= 5).context("--motif obligatoire")?;
            let id = comptes::id_par_email(&base, email)?;
            etat.journal.noter(&qui(), "suppression", Some(id), "compte et mémoire effacés par l'éditeur", Some(&motif))?;
            comptes::supprimer(&base, id)?;
            std::fs::remove_dir_all(memoire::dossier(&donnees, id)).ok();
            println!("{email} : supprimé");
            Ok(())
        }
        Some("verifier-journal") => {
            let n = journal::verifier(&donnees.join("journal"))?;
            println!("journal intact : {n} entrée(s)");
            Ok(())
        }
        _ => bail!("admin comptes | formule | lire | supprimer | verifier-journal"),
    }
}
