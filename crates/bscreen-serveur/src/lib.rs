//! Le serveur de B-Screen (28/11/2026).
//!
//! - Comptes : inscription et connexion depuis l'app (adresse + mot de passe), un jeton par Mac.
//! - Mémoire : tout est copié ici (et reste sur le Mac), 10 Go par compte gratuit, 30 Go par abonné ;
//!   au-delà, le plus ancien part. Une base par compte, fichiers chiffrés avec la clé du serveur.
//! - Journal : chaque accès à une mémoire (par la personne ou par l'éditeur) est écrit, chaîné.
//! - Rapports de plantage (`POST /rapports`) et mises à jour (`GET /maj/…`).
//!
//! Il écoute en HTTP sur une adresse locale ; le HTTPS et le nom public sont faits par le proxy
//! (Nginx Proxy Manager). Personne n'a besoin de Teleport pour s'en servir.

pub mod coffre;
pub mod comptes;
pub mod journal;
pub mod memoire;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::Json;
use axum::Router;
use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path as Chemin, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use bscreen_core::synchro::{self, Compte, Erreur, Identifiants, Lot, ReponseLot, Session};
use rusqlite::Connection;
use serde::Deserialize;

pub struct Etat {
    pub donnees: PathBuf,
    pub comptes: Mutex<Connection>,
    pub coffre: coffre::Coffre,
    pub journal: journal::Journal,
    /// Essais de connexion récents, par adresse IP et par e-mail.
    essais: Mutex<HashMap<String, (Instant, u32)>>,
    /// Place permise par formule (essais : plus petite).
    pub quotas: Mutex<Option<(u64, u64)>>,
}

impl Etat {
    pub fn ouvrir(donnees: PathBuf, cle: &std::path::Path) -> anyhow::Result<Arc<Self>> {
        std::fs::create_dir_all(&donnees)?;
        Ok(Arc::new(Self {
            comptes: Mutex::new(comptes::ouvrir(&donnees.join("comptes.sqlite"))?),
            coffre: coffre::Coffre::ouvrir(cle)?,
            journal: journal::Journal::ouvrir(&donnees.join("journal"))?,
            essais: Mutex::new(HashMap::new()),
            quotas: Mutex::new(None),
            donnees,
        }))
    }

    /// La place d'une formule (10 Go, 30 Go ; autre chose pour les essais).
    fn quota(&self, formule: &bscreen_core::synchro::Formule) -> u64 {
        match *self.quotas.lock().unwrap_or_else(|e| e.into_inner()) {
            Some((gratuit, payant)) => if *formule == bscreen_core::synchro::Formule::Payante { payant } else { gratuit },
            None => formule.quota(),
        }
    }

    fn base(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.comptes.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn noter(&self, compte: i64, action: &str, detail: &str) {
        if let Err(e) = self.journal.noter(&format!("compte:{compte}"), action, Some(compte), detail, None) {
            tracing::error!(%e, "journal des accès : écriture impossible");
        }
    }

    /// Trop d'essais pour cette clé (10 en 10 minutes) ?
    fn trop_d_essais(&self, cle: &str) -> bool {
        let mut essais = self.essais.lock().unwrap_or_else(|e| e.into_inner());
        let maintenant = Instant::now();
        essais.retain(|_, (debut, _)| maintenant.duration_since(*debut) < Duration::from_secs(600));
        let (_, n) = essais.entry(cle.to_string()).or_insert((maintenant, 0));
        *n += 1;
        *n > 10
    }
}

type Reponse<T> = Result<Json<T>, (StatusCode, Json<Erreur>)>;

fn erreur(code: StatusCode, texte: impl Into<String>) -> (StatusCode, Json<Erreur>) {
    (code, Json(Erreur { erreur: texte.into() }))
}

fn interne(e: impl std::fmt::Display) -> (StatusCode, Json<Erreur>) {
    tracing::error!(%e, "erreur interne");
    erreur(StatusCode::INTERNAL_SERVER_ERROR, "erreur du serveur")
}

/// L'adresse du client (posée par le proxy).
fn ip(entetes: &HeaderMap) -> String {
    entetes
        .get("x-real-ip")
        .or_else(|| entetes.get("x-forwarded-for"))
        .and_then(|v| v.to_str().ok())
        .map(|v| v.split(',').next().unwrap_or_default().trim().to_string())
        .unwrap_or_else(|| "local".to_string())
}

/// Le compte et l'appareil du jeton (`Authorization: Bearer …`).
fn authentifie(etat: &Etat, entetes: &HeaderMap) -> Result<(i64, String), (StatusCode, Json<Erreur>)> {
    let jeton = entetes
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .ok_or_else(|| erreur(StatusCode::UNAUTHORIZED, "connexion demandée"))?;
    comptes::session(&etat.base(), jeton)
        .map_err(interne)?
        .ok_or_else(|| erreur(StatusCode::UNAUTHORIZED, "session expirée : reconnecte-toi"))
}

pub fn routeur(etat: Arc<Etat>) -> Router {
    Router::new()
        .route("/sante", get(|| async { "ok" }))
        .route("/api/compte/inscription", post(inscription))
        .route("/api/compte/connexion", post(connexion))
        .route("/api/compte/deconnexion", post(deconnexion))
        .route("/api/compte", get(lire_compte))
        .route("/api/compte/supprimer", post(supprimer))
        .route("/api/compte/export", get(exporter))
        .route("/api/synchro/lot", post(recevoir_lot))
        .route("/api/synchro/fichier", put(recevoir_fichier))
        .route("/api/fichier", get(rendre_fichier))
        .route("/api/chercher", get(chercher))
        .route("/rapports", post(recevoir_rapport))
        .route("/maj/{*fichier}", get(mise_a_jour))
        .layer(DefaultBodyLimit::max(synchro::FICHIER_MAX as usize))
        .with_state(etat)
}

async fn bloquant<T: Send + 'static>(
    f: impl FnOnce() -> Result<T, (StatusCode, Json<Erreur>)> + Send + 'static,
) -> Result<T, (StatusCode, Json<Erreur>)> {
    tokio::task::spawn_blocking(f).await.map_err(interne)?
}

async fn inscription(State(etat): State<Arc<Etat>>, entetes: HeaderMap, Json(id): Json<Identifiants>) -> Reponse<Session> {
    if etat.trop_d_essais(&format!("ip:{}", ip(&entetes))) {
        return Err(erreur(StatusCode::TOO_MANY_REQUESTS, "trop d'essais : réessaie dans quelques minutes"));
    }
    bloquant(move || {
        let base = etat.base();
        let compte = comptes::inscrire(&base, &id.email, &id.mot_de_passe).map_err(|e| erreur(StatusCode::BAD_REQUEST, e.to_string()))?;
        let (appareil, jeton) = comptes::ouvrir_session(&base, compte, &id.appareil).map_err(interne)?;
        let c = comptes::compte(&base, compte).map_err(interne)?;
        drop(base);
        etat.noter(compte, "inscription", &format!("appareil {appareil} ({})", id.appareil));
        Ok(Json(Session { jeton, appareil, compte: c }))
    })
    .await
}

async fn connexion(State(etat): State<Arc<Etat>>, entetes: HeaderMap, Json(id): Json<Identifiants>) -> Reponse<Session> {
    if etat.trop_d_essais(&format!("ip:{}", ip(&entetes))) || etat.trop_d_essais(&format!("email:{}", id.email.trim().to_lowercase())) {
        return Err(erreur(StatusCode::TOO_MANY_REQUESTS, "trop d'essais : réessaie dans quelques minutes"));
    }
    let adresse_ip = ip(&entetes);
    bloquant(move || {
        let base = etat.base();
        let compte = match comptes::authentifier(&base, &id.email, &id.mot_de_passe) {
            Ok(c) => c,
            Err(e) => {
                let _ = etat.journal.noter(
                    &format!("ip:{adresse_ip}"),
                    "connexion-refusee",
                    None,
                    &format!("adresse {}", id.email.trim().to_lowercase()),
                    None,
                );
                return Err(erreur(StatusCode::UNAUTHORIZED, e.to_string()));
            }
        };
        let (appareil, jeton) = comptes::ouvrir_session(&base, compte, &id.appareil).map_err(interne)?;
        let c = comptes::compte(&base, compte).map_err(interne)?;
        drop(base);
        etat.noter(compte, "connexion", &format!("appareil {appareil} ({})", id.appareil));
        Ok(Json(Session { jeton, appareil, compte: c }))
    })
    .await
}

async fn deconnexion(State(etat): State<Arc<Etat>>, entetes: HeaderMap) -> Reponse<()> {
    let (compte, appareil) = authentifie(&etat, &entetes)?;
    comptes::fermer_session(&etat.base(), &appareil).map_err(interne)?;
    etat.noter(compte, "deconnexion", &format!("appareil {appareil}"));
    Ok(Json(()))
}

async fn lire_compte(State(etat): State<Arc<Etat>>, entetes: HeaderMap) -> Reponse<Compte> {
    let (compte, _) = authentifie(&etat, &entetes)?;
    Ok(Json(comptes::compte(&etat.base(), compte).map_err(interne)?))
}

#[derive(Deserialize)]
struct MotDePasse {
    mot_de_passe: String,
}

/// Supprime le compte et toute sa mémoire (mot de passe redemandé).
async fn supprimer(State(etat): State<Arc<Etat>>, entetes: HeaderMap, Json(m): Json<MotDePasse>) -> Reponse<()> {
    let (compte, _) = authentifie(&etat, &entetes)?;
    bloquant(move || {
        let base = etat.base();
        let email = comptes::compte(&base, compte).map_err(interne)?.email;
        comptes::authentifier(&base, &email, &m.mot_de_passe).map_err(|_| erreur(StatusCode::FORBIDDEN, "mot de passe incorrect"))?;
        comptes::supprimer(&base, compte).map_err(interne)?;
        drop(base);
        let _ = std::fs::remove_dir_all(memoire::dossier(&etat.donnees, compte));
        etat.noter(compte, "suppression", "compte et mémoire effacés à la demande de la personne");
        Ok(Json(()))
    })
    .await
}

/// Export (droit d'accès et de portabilité) : la base de la mémoire, en SQLite. Les fichiers se
/// récupèrent un à un par `/api/fichier`.
async fn exporter(State(etat): State<Arc<Etat>>, entetes: HeaderMap) -> Result<Response, (StatusCode, Json<Erreur>)> {
    let (compte, _) = authentifie(&etat, &entetes)?;
    let octets = bloquant(move || {
        let base = memoire::ouvrir(&etat.donnees, compte).map_err(interne)?;
        let copie = std::env::temp_dir().join(format!("bscreen-export-{compte}-{}.sqlite", std::process::id()));
        let _ = std::fs::remove_file(&copie);
        base.execute("VACUUM INTO ?1", [copie.to_string_lossy()]).map_err(interne)?;
        let octets = std::fs::read(&copie).map_err(interne)?;
        let _ = std::fs::remove_file(&copie);
        etat.noter(compte, "export", &memoire::resume(&base).map_err(interne)?);
        Ok(octets)
    })
    .await?;
    Ok(([(header::CONTENT_TYPE, "application/vnd.sqlite3")], octets).into_response())
}

async fn recevoir_lot(State(etat): State<Arc<Etat>>, entetes: HeaderMap, Json(lot): Json<Lot>) -> Reponse<ReponseLot> {
    let (compte, appareil) = authentifie(&etat, &entetes)?;
    bloquant(move || {
        let mut base = memoire::ouvrir(&etat.donnees, compte).map_err(interne)?;
        let manquants = memoire::ranger(&mut base, &appareil, &lot).map_err(interne)?;
        etat.noter(
            compte,
            "envoi",
            &format!(
                "appareil {appareil} : {} images, {} textes, {} voix, {} recherches",
                lot.images.len(),
                lot.textes.len(),
                lot.voix.len(),
                lot.recherches.len()
            ),
        );
        Ok(Json(ReponseLot { fichiers_manquants: manquants }))
    })
    .await
}

#[derive(Deserialize)]
struct ParChemin {
    chemin: String,
}

async fn recevoir_fichier(
    State(etat): State<Arc<Etat>>,
    entetes: HeaderMap,
    Query(q): Query<ParChemin>,
    corps: Bytes,
) -> Reponse<()> {
    let (compte, appareil) = authentifie(&etat, &entetes)?;
    let empreinte = entetes.get("x-empreinte").and_then(|v| v.to_str().ok()).unwrap_or_default().to_string();
    bloquant(move || {
        let mut base = memoire::ouvrir(&etat.donnees, compte).map_err(interne)?;
        memoire::ranger_fichier(&etat.donnees, &etat.coffre, &base, compte, &appareil, &q.chemin, &empreinte, &corps)
            .map_err(|e| erreur(StatusCode::BAD_REQUEST, e.to_string()))?;
        // La place du compte : au-delà, le plus ancien part.
        let formule = comptes::compte(&etat.base(), compte).map_err(interne)?.formule;
        let quota = etat.quota(&formule);
        let (rotation, prise) = memoire::faire_de_la_place(&etat.donnees, &mut base, compte, quota).map_err(interne)?;
        if rotation.fichiers > 0 || rotation.avant_ms.is_some() {
            etat.noter(
                compte,
                "rotation",
                &format!("place pleine ({} Mo permis) : {} fichier(s) les plus anciens effacés ({} Mo)", quota / 1_048_576, rotation.fichiers, rotation.octets / 1_048_576),
            );
        }
        comptes::fixer_octets(&etat.base(), compte, prise).map_err(interne)?;
        Ok(Json(()))
    })
    .await
}

/// Un fichier de sa propre mémoire, en clair (la personne seulement).
async fn rendre_fichier(
    State(etat): State<Arc<Etat>>,
    entetes: HeaderMap,
    Query(q): Query<ParChemin>,
) -> Result<Response, (StatusCode, Json<Erreur>)> {
    let (compte, _) = authentifie(&etat, &entetes)?;
    let octets = bloquant(move || {
        let base = memoire::ouvrir(&etat.donnees, compte).map_err(interne)?;
        let appareil = memoire::appareil_du_fichier(&base, &q.chemin)
            .map_err(interne)?
            .ok_or_else(|| erreur(StatusCode::NOT_FOUND, "fichier inconnu"))?;
        let octets = memoire::lire_fichier(&etat.donnees, &etat.coffre, compte, &appareil, &q.chemin).map_err(interne)?;
        etat.noter(compte, "lecture-fichier", &q.chemin);
        Ok(octets)
    })
    .await?;
    Ok(([(header::CONTENT_TYPE, "application/octet-stream")], octets).into_response())
}

#[derive(Deserialize)]
struct Question {
    q: String,
}

async fn chercher(State(etat): State<Arc<Etat>>, entetes: HeaderMap, Query(q): Query<Question>) -> Reponse<Vec<memoire::Trouve>> {
    let (compte, _) = authentifie(&etat, &entetes)?;
    bloquant(move || {
        let base = memoire::ouvrir(&etat.donnees, compte).map_err(interne)?;
        let trouves = memoire::chercher(&base, &q.q, 60).map_err(interne)?;
        etat.noter(compte, "recherche", &format!("{} résultats", trouves.len()));
        Ok(Json(trouves))
    })
    .await
}

/// Un rapport de plantage ou de bug (texte, 2 Mo au plus), rangé par jour et par heure.
async fn recevoir_rapport(State(etat): State<Arc<Etat>>, entetes: HeaderMap, corps: Bytes) -> StatusCode {
    if corps.len() > 2 * 1024 * 1024 || etat.trop_d_essais(&format!("rapport:{}", ip(&entetes))) {
        return StatusCode::PAYLOAD_TOO_LARGE;
    }
    let installation: String = entetes
        .get("x-bscreen-installation")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("inconnue")
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .take(32)
        .collect();
    let maintenant = chrono::Utc::now();
    let dossier = etat.donnees.join("rapports").join(maintenant.format("%Y-%m-%d").to_string());
    let fichier = dossier.join(format!("{}-{installation}.txt", maintenant.format("%H%M%S")));
    match std::fs::create_dir_all(&dossier).and_then(|_| std::fs::write(&fichier, &corps)) {
        Ok(()) => {
            tracing::info!(fichier = %fichier.display(), "rapport reçu");
            StatusCode::NO_CONTENT
        }
        Err(e) => {
            tracing::error!(%e, "rapport pas rangé");
            StatusCode::INTERNAL_SERVER_ERROR
        }
    }
}

/// Les mises à jour (liste des versions, archives, DMG) : fichiers simples, publics.
async fn mise_a_jour(State(etat): State<Arc<Etat>>, Chemin(fichier): Chemin<String>) -> Response {
    let permis = !fichier.contains("..")
        && fichier.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    if !permis {
        return StatusCode::NOT_FOUND.into_response();
    }
    match tokio::fs::read(etat.donnees.join("maj").join(&fichier)).await {
        Ok(octets) => {
            let genre = match fichier.rsplit('.').next() {
                Some("xml") => "application/xml",
                Some("html") => "text/html; charset=utf-8",
                Some("dmg") => "application/x-apple-diskimage",
                Some("zip") => "application/zip",
                _ => "application/octet-stream",
            };
            ([(header::CONTENT_TYPE, genre)], octets).into_response()
        }
        Err(_) => StatusCode::NOT_FOUND.into_response(),
    }
}
