//! Le parcours d'un compte, de l'inscription à la suppression, contre le vrai routeur.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bscreen_core::synchro::{Apparition, Formule, Identifiants, Image, Lot, Morceau, ReponseLot, Session, Texte, Voix};
use bscreen_serveur::{Etat, comptes, journal, routeur};
use http_body_util::BodyExt;
use tower::ServiceExt;

async fn appel(app: &axum::Router, methode: &str, chemin: &str, jeton: Option<&str>, corps: Body, entetes: &[(&str, &str)]) -> (StatusCode, Vec<u8>) {
    let mut r = Request::builder().method(methode).uri(chemin).header("content-type", "application/json");
    if let Some(j) = jeton {
        r = r.header("authorization", format!("Bearer {j}"));
    }
    for (k, v) in entetes {
        r = r.header(*k, *v);
    }
    let reponse = app.clone().oneshot(r.body(corps).unwrap()).await.unwrap();
    let code = reponse.status();
    (code, reponse.into_body().collect().await.unwrap().to_bytes().to_vec())
}

fn json<T: serde::Serialize>(v: &T) -> Body {
    Body::from(serde_json::to_vec(v).unwrap())
}

#[tokio::test]
async fn parcours_complet() {
    let dossier = std::env::temp_dir().join(format!("bscreen-serveur-essai-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dossier);
    let etat = Etat::ouvrir(dossier.join("donnees"), &dossier.join("cle")).unwrap();
    let app = routeur(etat.clone());

    // Inscription.
    let id = Identifiants { email: "camille@exemple.fr".into(), mot_de_passe: "un mot de passe long".into(), appareil: "MacBook".into() };
    let (code, corps) = appel(&app, "POST", "/api/compte/inscription", None, json(&id), &[]).await;
    assert_eq!(code, StatusCode::OK, "{}", String::from_utf8_lossy(&corps));
    let session: Session = serde_json::from_slice(&corps).unwrap();
    assert_eq!(session.compte.formule, Formule::Gratuite);
    let jeton = session.jeton.as_str();
    // Sans jeton : refusé.
    assert_eq!(appel(&app, "GET", "/api/compte", None, Body::empty(), &[]).await.0, StatusCode::UNAUTHORIZED);

    // Un lot : un morceau fini, une image, un texte vu, une voix.
    let lot = Lot {
        morceaux: vec![Morceau { id: 1, ecran: 1, fichier: "video/2026-11-28/ecran1-100000.mp4".into(), debut_ms: 1_000, fin_ms: Some(61_000), largeur: 100, hauteur: 80, octets: Some(4) }],
        images: vec![Image { id: 7, morceau: 1, quand_ms: 2_000, position_ms: 1_000, ecran: 1, app_bundle: Some("com.apple.Safari".into()), app_nom: Some("Safari".into()), fenetre: Some("Factures".into()), url: Some("https://exemple.fr".into()) }],
        textes: vec![Texte { id: 3, contenu: "votre facture d'électricité de novembre".into() }],
        apparitions: vec![Apparition { id: 9, texte: 3, ecran: 1, debut_ms: 2_000, fin_ms: 5_000, source: 0, vu: true }],
        voix: vec![Voix { id: 4, source: 0, debut_ms: 3_000, fin_ms: 6_000, fichier: "audio/2026-11-28/micro-1.aac".into(), texte: Some("il faut payer la facture vendredi".into()), locuteur: Some("Toi".into()) }],
        recherches: vec![],
    };
    let (code, corps) = appel(&app, "POST", "/api/synchro/lot", Some(jeton), json(&lot), &[]).await;
    assert_eq!(code, StatusCode::OK, "{}", String::from_utf8_lossy(&corps));
    let reponse: ReponseLot = serde_json::from_slice(&corps).unwrap();
    assert_eq!(reponse.fichiers_manquants.len(), 2);
    // Le même lot renvoyé ne double rien.
    assert_eq!(appel(&app, "POST", "/api/synchro/lot", Some(jeton), json(&lot), &[]).await.0, StatusCode::OK);

    // Un fichier : refusé si l'empreinte ne va pas, puis gardé chiffré.
    let video = b"MP4!".to_vec();
    let empreinte = bscreen_serveur::coffre::empreinte(&video);
    let chemin = "/api/synchro/fichier?chemin=video/2026-11-28/ecran1-100000.mp4";
    assert_eq!(appel(&app, "PUT", chemin, Some(jeton), Body::from(video.clone()), &[("x-empreinte", "00")]).await.0, StatusCode::BAD_REQUEST);
    assert_eq!(appel(&app, "PUT", chemin, Some(jeton), Body::from(video.clone()), &[("x-empreinte", &empreinte)]).await.0, StatusCode::OK);
    let (_, corps) = appel(&app, "POST", "/api/synchro/lot", Some(jeton), json(&lot), &[]).await;
    let reponse: ReponseLot = serde_json::from_slice(&corps).unwrap();
    assert_eq!(reponse.fichiers_manquants, vec!["audio/2026-11-28/micro-1.aac".to_string()]);
    // Sur le disque, le fichier n'est pas en clair.
    let sur_disque: Vec<_> = walk(&dossier.join("donnees/utilisateurs"));
    let chiffre = sur_disque.iter().find(|p| p.to_string_lossy().ends_with(".mp4.bsc")).expect("fichier chiffré");
    assert!(!std::fs::read(chiffre).unwrap().windows(4).any(|w| w == b"MP4!"));
    // Relu en clair par la personne.
    let (code, corps) = appel(&app, "GET", "/api/fichier?chemin=video/2026-11-28/ecran1-100000.mp4", Some(jeton), Body::empty(), &[]).await;
    assert_eq!((code, corps), (StatusCode::OK, video));
    // Chemin hors de video/ et audio/ : refusé.
    assert_eq!(appel(&app, "PUT", "/api/synchro/fichier?chemin=../../cle", Some(jeton), Body::from("x"), &[("x-empreinte", "x")]).await.0, StatusCode::BAD_REQUEST);

    // Chercher à distance : le texte vu et la voix.
    let (code, corps) = appel(&app, "GET", "/api/chercher?q=facture", Some(jeton), Body::empty(), &[]).await;
    assert_eq!(code, StatusCode::OK);
    let trouves: serde_json::Value = serde_json::from_slice(&corps).unwrap();
    assert_eq!(trouves.as_array().unwrap().len(), 2, "{trouves}");
    // Les plus récents d'abord : le texte vu jusqu'à 5 s, puis la voix commencée à 3 s.
    assert_eq!((trouves[0]["genre"].as_str(), trouves[0]["app"].as_str()), (Some("ecran"), Some("Safari")));
    assert_eq!(trouves[1]["genre"], "voix");

    // Export : une base SQLite.
    let (code, corps) = appel(&app, "GET", "/api/compte/export", Some(jeton), Body::empty(), &[]).await;
    assert_eq!(code, StatusCode::OK);
    assert!(corps.starts_with(b"SQLite format 3"));

    // Gratuit : tout garder sur le Mac est refusé ; payant : permis, et plus rien n'est reçu.
    let actif = serde_json::json!({"actif": true});
    assert_eq!(appel(&app, "POST", "/api/compte/stockage-local", Some(jeton), json(&actif), &[]).await.0, StatusCode::FORBIDDEN);
    comptes::changer_formule(&etat.comptes.lock().unwrap(), 1, &Formule::Payante).unwrap();
    assert_eq!(appel(&app, "POST", "/api/compte/stockage-local", Some(jeton), json(&actif), &[]).await.0, StatusCode::OK);
    assert_eq!(appel(&app, "POST", "/api/synchro/lot", Some(jeton), json(&lot), &[]).await.0, StatusCode::CONFLICT);

    // Connexion : mauvais mot de passe refusé ; 10 essais au plus.
    let mauvais = Identifiants { mot_de_passe: "pas le bon mot de passe".into(), ..id.clone() };
    assert_eq!(appel(&app, "POST", "/api/compte/connexion", None, json(&mauvais), &[]).await.0, StatusCode::UNAUTHORIZED);

    // Suppression (mot de passe redemandé) : tout disparaît.
    let mdp = serde_json::json!({"mot_de_passe": "un mot de passe long"});
    assert_eq!(appel(&app, "POST", "/api/compte/supprimer", Some(jeton), json(&mdp), &[]).await.0, StatusCode::OK);
    assert!(!dossier.join("donnees/utilisateurs/1").exists());
    assert_eq!(appel(&app, "GET", "/api/compte", Some(jeton), Body::empty(), &[]).await.0, StatusCode::UNAUTHORIZED);

    // Le journal a tout noté, et sa chaîne est intacte.
    let n = journal::verifier(&dossier.join("donnees/journal")).unwrap();
    assert!(n >= 10, "{n} entrées");
    let texte: String = std::fs::read_dir(dossier.join("donnees/journal")).unwrap().flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".jsonl"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
    assert!(!texte.contains("facture"), "le journal ne contient pas la mémoire");
    for action in ["inscription", "envoi", "lecture-fichier", "recherche", "export", "suppression"] {
        assert!(texte.contains(&format!("\"action\":\"{action}\"")), "{action} manque au journal");
    }
    std::fs::remove_dir_all(&dossier).unwrap();
}

fn walk(d: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut v = Vec::new();
    if let Ok(e) = std::fs::read_dir(d) {
        for x in e.flatten() {
            let p = x.path();
            if p.is_dir() { v.extend(walk(&p)); } else { v.push(p); }
        }
    }
    v
}
