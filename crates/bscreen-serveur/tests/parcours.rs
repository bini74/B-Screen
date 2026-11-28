//! Le parcours d'un compte, de l'inscription à la suppression, contre le vrai routeur.

use axum::body::Body;
use axum::http::{Request, StatusCode};
use bscreen_core::synchro::{Apparition, Formule, Identifiants, Image, Lot, Morceau, ReponseLot, Session, Texte, Voix};
use bscreen_serveur::{Etat, journal, memoire, routeur};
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
    assert!(n >= 8, "{n} entrées");
    let texte: String = std::fs::read_dir(dossier.join("donnees/journal")).unwrap().flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".jsonl"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
    assert!(!texte.contains("facture"), "le journal ne contient pas la mémoire");
    for action in ["inscription", "envoi", "lecture-fichier", "recherche", "export", "connexion-refusee", "suppression"] {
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

/// La place pleine : les plus anciens fichiers (et leurs lignes) partent pour faire de la place.
#[tokio::test]
async fn rotation_quand_la_place_est_pleine() {
    let dossier = std::env::temp_dir().join(format!("bscreen-serveur-rotation-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dossier);
    let etat = Etat::ouvrir(dossier.join("donnees"), &dossier.join("cle")).unwrap();
    let app = routeur(etat.clone());
    let id = Identifiants { email: "a@exemple.fr".into(), mot_de_passe: "un mot de passe long".into(), appareil: "Mac".into() };
    let session: Session = serde_json::from_slice(&appel(&app, "POST", "/api/compte/inscription", None, json(&id), &[]).await.1).unwrap();
    let jeton = session.jeton.as_str();
    // Quatre morceaux d'une minute, chacun avec une image.
    let lot = Lot {
        morceaux: (1..=4).map(|i| Morceau { id: i, ecran: 1, fichier: format!("video/j/m{i}.mp4"), debut_ms: i * 60_000, fin_ms: Some(i * 60_000 + 59_000), largeur: 1, hauteur: 1, octets: None }).collect(),
        images: (1..=4).map(|i| Image { id: i, morceau: i, quand_ms: i * 60_000 + 1_000, position_ms: 0, ecran: 1, app_bundle: None, app_nom: None, fenetre: None, url: None }).collect(),
        ..Lot::default()
    };
    assert_eq!(appel(&app, "POST", "/api/synchro/lot", Some(jeton), json(&lot), &[]).await.0, StatusCode::OK);
    // Place : la base, plus de quoi garder deux fichiers de 100 ko.
    let base_seule = memoire::place(&memoire::ouvrir(&dossier.join("donnees"), 1).unwrap()).unwrap();
    *etat.quotas.lock().unwrap() = Some((base_seule + 250_000, base_seule + 750_000));
    // Envoyés dans le désordre : c'est le moment des morceaux qui compte, pas l'ordre d'arrivée.
    for i in [2, 1, 4, 3] {
        let octets: Vec<u8> = (0..100_000u32).map(|n| (n.wrapping_mul(2_654_435_761).wrapping_add(i) >> 13) as u8).collect();
        let e = bscreen_serveur::coffre::empreinte(&octets);
        let code = appel(&app, "PUT", &format!("/api/synchro/fichier?chemin=video/j/m{i}.mp4"), Some(jeton), Body::from(octets), &[("x-empreinte", &e)]).await.0;
        assert_eq!(code, StatusCode::OK);
    }
    let base = memoire::ouvrir(&dossier.join("donnees"), 1).unwrap();
    let restes: Vec<String> = memoire::fichiers(&base).unwrap().into_iter().map(|(_, c)| c).collect();
    assert_eq!(restes, vec!["video/j/m3.mp4".to_string(), "video/j/m4.mp4".to_string()], "les deux plus récents restent");
    let images: i64 = base.query_row("SELECT count(*) FROM images", [], |r| r.get(0)).unwrap();
    assert_eq!(images, 2, "les images des morceaux effacés partent avec eux");
    assert!(memoire::place(&base).unwrap() <= base_seule + 250_000);
    let (_, corps) = appel(&app, "GET", "/api/compte", Some(jeton), Body::empty(), &[]).await;
    let compte: bscreen_core::synchro::Compte = serde_json::from_slice(&corps).unwrap();
    assert!(compte.octets <= base_seule + 250_000 && compte.octets > 200_000, "{}", compte.octets);
    let journal: String = std::fs::read_dir(dossier.join("donnees/journal")).unwrap().flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".jsonl"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap()).collect();
    assert!(journal.contains("\"action\":\"rotation\""));
    std::fs::remove_dir_all(&dossier).unwrap();
}
